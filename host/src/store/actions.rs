//! Codync's own actions a bot asked for and the user allows on a card (`crate::actions`): one row each, so a card
//! outlives the host that showed it. Every change of state is a compare-and-set, with the card's entry in the same
//! transaction, so neither a double tap nor a second host can move one twice.

use super::entries::{ENTRY_COLS, OPEN_CARD, row_entry};
use super::{Entry, Store, next_rev, now_ms};
use crate::LockExt;
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

/// The table, made with the others (`Store::open`).
pub(super) const TABLES: &str = "CREATE TABLE IF NOT EXISTS actions(
        id TEXT PRIMARY KEY, bot TEXT NOT NULL, call TEXT UNIQUE, kind TEXT NOT NULL, version INTEGER NOT NULL,
        payload TEXT NOT NULL, access TEXT NOT NULL, state TEXT NOT NULL, card TEXT, result TEXT,
        created INTEGER NOT NULL, updated INTEGER NOT NULL, deadline INTEGER NOT NULL);
    CREATE INDEX IF NOT EXISTS actions_open ON actions(state) WHERE state IN ('pending', 'approved', 'executing');";

/// Where an action is: `pending → approved → executing → done`, or it ends `denied`, `expired` or `failed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionState {
    Pending,
    Approved,
    Executing,
    Done,
    Failed,
    Denied,
    Expired,
}

impl ActionState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Executing => "executing",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Denied => "denied",
            Self::Expired => "expired",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "pending" => Self::Pending,
            "approved" => Self::Approved,
            "executing" => Self::Executing,
            "done" => Self::Done,
            "denied" => Self::Denied,
            "expired" => Self::Expired,
            // A state this host doesn't know is one it can't finish.
            _ => Self::Failed,
        }
    }

    /// Whether nothing more happens to it: its result is final.
    pub fn ended(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Denied | Self::Expired)
    }
}

/// One action.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionRow {
    pub id: String,
    /// Whose turn asked, where its card is: a thread's in its bot's chat.
    pub bot: String,
    /// The key the bridge gave the tool call, so a call asked again after a restart finds its row.
    pub call: Option<String>,
    pub kind: String,
    /// The payload's format, raised when a kind's payload changes.
    pub version: i64,
    /// Everything its execution needs.
    pub payload: Value,
    /// The level that held the turn as it asked (`Access::word`).
    pub access: String,
    pub state: ActionState,
    pub card: Option<String>,
    /// What the call answers once it ended: `{"ok": …}` or `{"error": …, "category": …}`.
    pub result: Option<Value>,
    pub created: i64,
    pub updated: i64,
    /// Wall-clock ms past which a pending one expires.
    pub deadline: i64,
}

const COLS: &str = "id, bot, call, kind, version, payload, access, state, card, result, created, updated, deadline";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ActionRow> {
    let json = |text: Option<String>| text.and_then(|t| serde_json::from_str(&t).ok());
    Ok(ActionRow {
        id: r.get(0)?,
        bot: r.get(1)?,
        call: r.get(2)?,
        kind: r.get(3)?,
        version: r.get(4)?,
        payload: json(r.get(5)?).unwrap_or(Value::Null),
        access: r.get(6)?,
        state: ActionState::parse(&r.get::<_, String>(7)?),
        card: r.get(8)?,
        result: json(r.get(9)?),
        created: r.get(10)?,
        updated: r.get(11)?,
        deadline: r.get(12)?,
    })
}

/// A change of an action's state ([`Store::move_action`]).
pub struct Move<'a> {
    pub id: &'a str,
    pub from: ActionState,
    pub to: ActionState,
    pub result: Option<&'a Value>,
    /// The card's entry as it reads after the change.
    pub card: Option<(&'a str, &'a Value)>,
}

impl Store {
    pub fn insert_action(&self, action: &ActionRow) -> Result<()> {
        let c = self.db.locked();
        c.execute(
            &format!("INSERT INTO actions({COLS}) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)"),
            params![
                action.id,
                action.bot,
                action.call,
                action.kind,
                action.version,
                action.payload.to_string(),
                action.access,
                action.state.as_str(),
                action.card,
                action.result.as_ref().map(Value::to_string),
                action.created,
                action.updated,
                action.deadline,
            ],
        )?;
        Ok(())
    }

    fn action_where(&self, column: &str, value: &str) -> Result<Option<ActionRow>> {
        let c = self.db.locked();
        Ok(c.query_row(&format!("SELECT {COLS} FROM actions WHERE {column} = ?1"), [value], row).optional()?)
    }

    pub fn action(&self, id: &str) -> Result<Option<ActionRow>> {
        self.action_where("id", id)
    }

    pub fn action_by_call(&self, call: &str) -> Result<Option<ActionRow>> {
        self.action_where("call", call)
    }

    /// The actions in `state`, oldest first.
    pub fn actions_in(&self, state: ActionState) -> Result<Vec<ActionRow>> {
        let c = self.db.locked();
        let mut st = c.prepare(&format!("SELECT {COLS} FROM actions WHERE state = ?1 ORDER BY created"))?;
        Ok(st.query_map([state.as_str()], row)?.collect::<rusqlite::Result<_>>()?)
    }

    /// Links `card` to a pending action. Whether it is the action's card: also when a press that came first linked and
    /// answered it ([`Self::move_action`]), but not while it still waits on an action that ended.
    pub fn set_action_card(&self, id: &str, card: &str) -> Result<bool> {
        let c = self.db.locked();
        let linked = c.execute(
            &format!(
                "UPDATE actions SET card = ?2, updated = ?3 WHERE id = ?1 AND (state = 'pending' OR
                   (card = ?2 AND NOT EXISTS (SELECT 1 FROM entries WHERE entries.id = ?2 AND ({OPEN_CARD}))))"
            ),
            params![id, card, now_ms()],
        )?;
        Ok(linked == 1)
    }

    /// Removes the actions that ended before `before` (ms).
    pub fn forget_actions(&self, before: i64) -> Result<usize> {
        let c = self.db.locked();
        Ok(c.execute(
            "DELETE FROM actions WHERE state IN ('done', 'failed', 'denied', 'expired') AND updated < ?1",
            [before],
        )?)
    }

    /// Moves an action from `from` to `to`, and links its card and writes the card's entry, in one transaction; nothing
    /// when it was no longer in `from`. Whether it moved, and the card as written.
    pub fn move_action(&self, change: &Move<'_>) -> Result<(bool, Option<Entry>)> {
        let mut c = self.db.locked();
        let tx = c.transaction()?;
        let moved = tx.execute(
            "UPDATE actions SET state = ?3, result = COALESCE(?4, result), updated = ?5, card = COALESCE(?6, card) \
             WHERE id = ?1 AND state = ?2",
            params![
                change.id,
                change.from.as_str(),
                change.to.as_str(),
                change.result.map(Value::to_string),
                now_ms(),
                change.card.map(|(id, _)| id)
            ],
        )? == 1;
        if !moved {
            return Ok((false, None));
        }
        let mut card = None;
        if let Some((id, data)) = change.card {
            let rev = next_rev(&tx)?;
            tx.execute(
                "UPDATE entries SET rev = ?2, data = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, rev, data.to_string(), now_ms()],
            )?;
            card =
                tx.query_row(&format!("SELECT {ENTRY_COLS} FROM entries WHERE id = ?1"), [id], row_entry).optional()?;
        }
        tx.commit()?;
        Ok((true, card))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pending(id: &str, call: &str) -> ActionRow {
        ActionRow {
            id: id.into(),
            bot: "b".into(),
            call: Some(call.into()),
            kind: "devServer".into(),
            version: 1,
            payload: json!({"command": "npm run dev"}),
            access: "allow".into(),
            state: ActionState::Pending,
            card: None,
            result: None,
            created: 1,
            updated: 1,
            deadline: 2,
        }
    }

    #[test]
    fn an_action_moves_only_from_the_state_it_is_in_so_a_second_press_changes_nothing() {
        let s = Store::open(std::path::Path::new(":memory:")).expect("store");
        s.insert_action(&pending("a", "call-1")).expect("insert");
        let allow = Move { id: "a", from: ActionState::Pending, to: ActionState::Approved, result: None, card: None };
        assert!(s.move_action(&allow).expect("move").0);
        assert!(!s.move_action(&allow).expect("move").0, "a second press found it approved already");
        let deny = Move { to: ActionState::Denied, ..allow };
        assert!(!s.move_action(&deny).expect("move").0);
        assert_eq!(s.action_by_call("call-1").expect("read").map(|a| a.state), Some(ActionState::Approved));
        assert!(s.insert_action(&pending("b", "call-1")).is_err(), "one row per call");
    }
}
