//! Only agent-reported turn usage counts. Context occupancy is not a token bill.
use crate::store::Store;
use anyhow::{Result, ensure};
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

// Leave room for every step and schema retry without overflowing a JS safe integer.
pub(super) const MAX_TOKENS: i64 = 1_000_000_000_000;

pub(super) fn limit(params: &Value) -> Result<Option<i64>> {
    if params["budget"].is_null() {
        return Ok(None);
    }
    let total = params["budget"].as_i64();
    ensure!(total.is_some_and(|n| (1..=MAX_TOKENS).contains(&n)), "Invalid workflow token budget");
    Ok(total)
}

fn count(usage: &Value) -> Option<i64> {
    let tokens = usage["totalTokens"].as_i64().or_else(|| {
        let input = usage["inputTokens"].as_i64()?;
        let output = usage["outputTokens"].as_i64()?;
        (input >= 0 && output >= 0).then_some(input.saturating_add(output))
    })?;
    (0..=MAX_TOKENS).contains(&tokens).then_some(tokens)
}

pub(crate) struct Usage<'a> {
    pub report: &'a Value,
    pub cumulative_session: Option<&'a str>,
}

pub(super) fn record(tx: &Transaction<'_>, step: &str, usage: Option<Usage<'_>>) -> Result<()> {
    let mut tokens = usage.as_ref().and_then(|u| count(u.report));
    // A schema correction uses the same session. A handoff may start a new counter.
    let baseline = usage.and_then(|u| u.cumulative_session).zip(tokens);
    if let Some((session, total)) = baseline {
        let previous: Option<i64> = tx
            .query_row(
                "SELECT tokens FROM workflow_usage_baselines WHERE step_id=?1 AND session=?2",
                [step, session],
                |row| row.get(0),
            )
            .optional()?;
        tokens = Some(total - previous.filter(|n| *n <= total).unwrap_or_default());
    }
    tx.execute(
        "INSERT INTO workflow_usage(step_id,tokens,incomplete) VALUES(?1,?2,?3)
         ON CONFLICT(step_id) DO UPDATE SET tokens=tokens+excluded.tokens,incomplete=incomplete OR excluded.incomplete",
        params![step, tokens.unwrap_or_default(), tokens.is_none()],
    )?;
    if let Some((session, total)) = baseline {
        tx.execute(
            "INSERT INTO workflow_usage_baselines(step_id,session,tokens) VALUES(?1,?2,?3)
            ON CONFLICT(step_id,session) DO UPDATE SET tokens=excluded.tokens",
            params![step, session, total],
        )?;
    }
    Ok(())
}

// A retry is a new request even though its call site is the same.
pub(super) fn exhausted(tx: &Transaction<'_>, run: &str) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM workflow_budgets b WHERE b.run_id=?1
         AND b.tokens <= (SELECT COALESCE(SUM(u.tokens),0) FROM workflow_usage u
         JOIN workflow_steps s ON s.id=u.step_id WHERE s.run_id=?1))",
        [run],
        |row| row.get(0),
    )?)
}

pub(super) fn total(store: &Store, run: &str) -> Result<Option<i64>> {
    store.with_immediate(|tx| {
        Ok(tx.query_row("SELECT tokens FROM workflow_budgets WHERE run_id=?1", [run], |row| row.get(0)).optional()?)
    })
}

pub(super) fn detail(store: &Store, run: &str) -> Result<Value> {
    let total = total(store, run)?;
    store.with_immediate(|tx| {
        Ok(tx.query_row(
            "SELECT COALESCE(SUM(u.tokens),0),COALESCE(MAX(COALESCE(u.incomplete,1)),0)
             FROM workflow_steps s LEFT JOIN workflow_usage u ON u.step_id=s.id
             WHERE s.run_id=?1 AND s.kind='agent' AND s.status IN ('done','failed','stopped')",
            [run],
            |row| {
                let spent: i64 = row.get(0)?;
                let incomplete: bool = row.get(1)?;
                Ok(json!({"total": total, "spent": spent, "incomplete": incomplete}))
            },
        )?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_cumulative_session_charges_only_new_tokens_on_correction() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store
            .with_immediate(|tx| {
                for (session, total, expected) in [("a", 100, 100), ("a", 150, 150), ("b", 40, 190), ("b", 10, 200)] {
                    record(
                        tx,
                        "step",
                        Some(Usage { report: &json!({"totalTokens":total}), cumulative_session: Some(session) }),
                    )?;
                    let spent: i64 =
                        tx.query_row("SELECT tokens FROM workflow_usage WHERE step_id='step'", [], |r| r.get(0))?;
                    assert_eq!(spent, expected);
                }
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn reported_total_wins_over_partial_counts_and_missing_is_unknown() {
        assert_eq!(count(&json!({"totalTokens":22,"inputTokens":2,"outputTokens":4})), Some(22));
        assert_eq!(count(&json!({"inputTokens":2,"outputTokens":4})), Some(6));
        assert_eq!(count(&json!({"inputTokens":2})), None);
        assert_eq!(count(&json!({"totalTokens":-1})), None);
        assert_eq!(count(&json!({"used":50})), None);
    }
}
