//! Observed local token usage, separate from subscription plan limits ([`super`]).
//!
//! Opt-in per supported agent (`usage.localTokens.<agent>`), off by default. Files are read incrementally and
//! deduplicated by stable event key across restarts and imports; only aggregate numbers ever reach paired clients.
//! Unknown values stay `null` (never zero), and no cost is estimated from a guessed price list.

use crate::LockExt;
use crate::hub::Hub;
use crate::store::Store;
use codync_agent::usage::local_tokens::{self, Adapter, Agent, UsageEvent};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;

const OPT_IN_PREFIX: &str = "usage.localTokens.";
/// Events older than 35 days are dropped from the in-memory ledger; the UI's widest window is 30 days.
const RETAIN_MS: i64 = 35 * 24 * 60 * 60 * 1000;
/// One file's read cap, before a suspiciously large or truncated log is skipped.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// How long a successful read holds back another one from the same agent.
const THROTTLE: std::time::Duration = std::time::Duration::from_secs(60);

/// The aggregate wire shape, carried as `usage.localTokens` (additive; older clients ignore it).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LocalTokens {
    /// Per-agent opt-in and availability, for every supported agent.
    pub agents: Vec<AgentState>,
    /// Combined totals across opted-in agents in the selected window (only when a filter asks for it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<Totals>,
    /// Per agent / provider / model breakdown.
    pub rows: Vec<Row>,
    /// The filter the host applied, echoed so a client can label the numbers.
    pub filter: Filter,
    /// The moment these aggregates were computed, epoch milliseconds.
    pub updated_at: i64,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AgentState {
    pub id: &'static str,
    pub name: &'static str,
    /// Whether the host read this agent's metadata on this request.
    pub enabled: bool,
    /// What its metadata could provide: `ok`, `unavailable` (no metadata found), `unsupported` or `corrupt`.
    pub status: &'static str,
    /// How many files were skipped as unreadable or unsupported; zero never means "read everything".
    #[serde(skip_serializing_if = "skip_zero")]
    pub skipped_files: usize,
}

fn skip_zero<T: PartialEq + Default>(n: &T) -> bool {
    *n == T::default()
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    /// `today`, `7d`, `30d`, or `custom` with `fromMs`/`toMs`.
    pub range: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub input: Option<u64>,
    pub cached_input: Option<u64>,
    pub output: Option<u64>,
    pub total: Option<u64>,
    pub requests: Option<u64>,
    pub sessions: u64,
    /// Sum of cost reported by the agents themselves, only when every contributing event reported one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub agent: &'static str,
    pub agent_name: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub input: Option<u64>,
    pub cached_input: Option<u64>,
    pub output: Option<u64>,
    pub total: Option<u64>,
    pub requests: Option<u64>,
    pub sessions: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
}

/// Everything the host holds for local token usage: opt-in state is in the store, the ledger is memory only
/// (no raw content, no paths, and nothing durable that could leak if the host is stopped).
#[derive(Default)]
pub struct Ledger {
    /// `agent -> stable event key -> event`, so re-reads and imports never double count.
    events: HashMap<Agent, BTreeMap<String, UsageEvent>>,
    /// Last seen timestamp for each agent's incremental read.
    cursor_ms: HashMap<Agent, i64>,
    /// Last successful read's instant and result status, to throttle repeated requests.
    last_read: HashMap<Agent, (std::time::Instant, &'static str, usize)>,
}

impl Ledger {
    fn ingest(&mut self, agent: Agent, events: Vec<UsageEvent>, now_ms: i64) {
        let bucket = self.events.entry(agent).or_default();
        let cutoff = now_ms - RETAIN_MS;
        bucket.retain(|_, e| e.at_ms > cutoff);
        let cursor = self.cursor_ms.entry(agent).or_default();
        for event in events {
            if event.at_ms <= cutoff || event.at_ms > now_ms + 60_000 {
                // Fail closed on a clock-skewed future record rather than freezing the cursor on it.
                continue;
            }
            if bucket.insert(event.key.clone(), event.clone()).is_none() {
                *cursor = (*cursor).max(event.at_ms);
            }
        }
    }
}

/// UI-side stored state, always updated under `Hub::update_usage` so `usage` events carry it atomically with limits.
pub struct State {
    ledger: Mutex<Ledger>,
}

impl State {
    pub fn new() -> Self {
        Self { ledger: Mutex::new(Ledger::default()) }
    }

    fn read(&self) -> std::sync::MutexGuard<'_, Ledger> {
        self.ledger.locked()
    }
}

/// Called at every usage poll: reads only opted-in agents, incrementally and no more than once a minute each.
/// Never touches an agent the user didn't opt into, and never starts a model turn.
pub async fn poll(hub: std::sync::Arc<Hub>) {
    loop {
        read_opted_in(&hub, Filter::default()).await;
        tokio::time::sleep(std::time::Duration::from_mins(5)).await;
    }
}

/// Whether agent `id` has been opted into local token collection.
pub fn opted_in(store: &Store, id: &str) -> bool {
    store.kv_get(&format!("{OPT_IN_PREFIX}{id}")).as_deref() == Some("1")
}

/// The user's choice for one agent, or `None` to clear it back to the default (off).
pub fn set_opt_in(hub: &Hub, id: &str, enabled: Option<bool>) -> anyhow::Result<()> {
    let agent = Agent::from_id(id).ok_or_else(|| anyhow::anyhow!("unknown local token source"))?;
    let key = format!("{OPT_IN_PREFIX}{}", agent.id());
    match enabled {
        Some(true) => hub.store.kv_set(&key, "1")?,
        _ => hub.store.kv_delete(&key)?,
    }
    let local = read_opted_in_sync(hub, active_filter(hub), false);
    hub.update_usage(|usage| usage.local_tokens = Some(local));
    Ok(())
}

/// Computes (and incrementally reads) the aggregate for a client's filter. Called by `api::host` on `usage` and
/// `setLocalTokensOptIn`; never returns a path, credential or raw content.
pub async fn aggregate(hub: &std::sync::Arc<Hub>, filter: Filter) -> LocalTokens {
    read_opted_in(hub, filter.clone()).await
}

/// Plain `Filter` with `range: "30d"` as the default when a client sends no filter.
pub fn default_filter() -> Filter {
    Filter { range: "30d".into(), ..Filter::default() }
}

/// Home directory used to locate agent session metadata. `CODYNC_LOCAL_TOKENS_HOME` overrides it for
/// tests and isolated sandboxes, so a test never reads the machine's real session logs.
fn home() -> Option<PathBuf> {
    std::env::var_os("CODYNC_LOCAL_TOKENS_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(dirs::home_dir)
}

fn adapters() -> Vec<Box<dyn Adapter>> {
    local_tokens::adapters()
}

/// The synchronous core, shared with tests and opt-in changes. `force` bypasses the per-agent throttle.
fn read_opted_in_sync(hub: &Hub, mut filter: Filter, force: bool) -> LocalTokens {
    let now_ms = crate::store::now_ms();
    let home = home();
    let mut agents = Vec::new();
    for adapter in adapters() {
        let agent = adapter.agent();
        let enabled = opted_in(&hub.store, agent.id());
        let root = home.as_deref().and_then(|home| adapter.root(home));
        let (status, skipped) = if enabled {
            let mut ledger = hub.local_tokens.read();
            let last = ledger.last_read.get(&agent).copied();
            if !force && last.is_some_and(|(at, _, _)| at.elapsed() < THROTTLE) {
                let (_, status, skipped) = last.expect("checked");
                (status, skipped)
            } else if let Some(root) = root {
                let cursor = ledger.cursor_ms.get(&agent).copied().unwrap_or(0);
                let result = adapter.read(&root, cursor, MAX_FILE_BYTES);
                let status = if result.events.is_empty() && result.skipped_files > 0 {
                    "corrupt"
                } else if result.events.is_empty() && cursor == 0 {
                    "unavailable"
                } else {
                    "ok"
                };
                ledger.ingest(agent, result.events, now_ms);
                ledger.last_read.insert(agent, (std::time::Instant::now(), status, result.skipped_files));
                (status, result.skipped_files)
            } else {
                ledger.last_read.insert(agent, (std::time::Instant::now(), "unavailable", 0));
                ("unavailable", 0)
            }
        } else {
            ("disabled", 0)
        };
        agents.push(AgentState { id: agent.id(), name: agent.name(), enabled, status, skipped_files: skipped });
    }
    normalize_filter(&mut filter, now_ms);
    let ledger = hub.local_tokens.read();
    let rows = compute_rows(&ledger, &filter, &agents);
    let summary = (filter.agent.is_none() && filter.model.is_none()).then(|| totals_of(&rows));
    LocalTokens { agents, summary, rows, filter, updated_at: now_ms }
}

async fn read_opted_in(hub: &std::sync::Arc<Hub>, filter: Filter) -> LocalTokens {
    let hub = hub.clone();
    tokio::task::spawn_blocking(move || {
        let local = read_opted_in_sync(&hub, filter, false);
        hub.update_usage(|usage| usage.local_tokens = Some(local.clone()));
        local
    })
    .await
    .unwrap_or_else(|_| LocalTokens { filter: default_filter(), ..LocalTokens::default() })
}

/// Turns a client's range into an inclusive `[from_ms, to_ms]` window, failing closed on nonsense.
fn normalize_filter(filter: &mut Filter, now_ms: i64) {
    let day = 24 * 60 * 60 * 1000;
    let (from, to) = match filter.range.as_str() {
        "today" => (now_ms - (now_ms % day), now_ms),
        "7d" => (now_ms - 7 * day, now_ms),
        "custom" => (filter.from_ms.unwrap_or(now_ms - day), filter.to_ms.unwrap_or(now_ms)),
        _ => (now_ms - 30 * day, now_ms),
    };
    filter.from_ms = Some(from.min(to));
    filter.to_ms = Some(to);
    filter.agent = filter.agent.as_deref().and_then(|s| {
        Agent::from_id(s).map(|a| a.id().to_owned()).or_else(|| (!s.is_empty() && s.len() <= 64).then(|| s.to_owned()))
    });
    filter.model = filter.model.as_deref().filter(|s| !s.is_empty() && s.len() <= 200).map(str::to_owned);
}

/// `(agent, provider, model)` identifies one breakdown row.
type Group = (&'static str, Option<String>, Option<String>);

fn compute_rows(ledger: &Ledger, filter: &Filter, agents: &[AgentState]) -> Vec<Row> {
    let mut groups: BTreeMap<Group, Vec<&UsageEvent>> = BTreeMap::new();
    let mut sessions: BTreeMap<Group, BTreeSet<String>> = BTreeMap::new();
    let enabled: BTreeSet<&str> = agents.iter().filter(|a| a.enabled).map(|a| a.id).collect();
    let from = filter.from_ms.unwrap_or(i64::MIN);
    let to = filter.to_ms.unwrap_or(i64::MAX);
    for (agent, events) in &ledger.events {
        let id = agent.id();
        if !enabled.contains(id) || filter.agent.as_deref().is_some_and(|a| a != id) {
            continue;
        }
        for event in events.values() {
            if event.at_ms < from || event.at_ms > to {
                continue;
            }
            let model = filter.model.as_deref();
            if model.is_some_and(|m| event.model.as_deref() != Some(m)) {
                continue;
            }
            let group = (id, event.provider.clone(), event.model.clone());
            groups.entry(group.clone()).or_default().push(event);
            sessions.entry(group).or_default().insert(event.session.clone());
        }
    }
    groups
        .into_iter()
        .map(|((id, provider, model), events)| {
            let totals = totals_of_events(&events);
            Row {
                agent: id,
                agent_name: Agent::from_id(id).map_or(id, Agent::name),
                provider,
                model,
                input: totals.input,
                cached_input: totals.cached_input,
                output: totals.output,
                total: totals.total,
                requests: totals.requests,
                sessions: sessions
                    .get(&(id, events[0].provider.clone(), events[0].model.clone()))
                    .map_or(0, BTreeSet::len) as u64,
                cost: totals.cost,
                currency: totals.currency,
            }
        })
        .collect()
}

fn totals_of(rows: &[Row]) -> Totals {
    // An unknown field in any row must not be presented as a known zero in the combined summary.
    let sum = |pick: fn(&Row) -> Option<u64>| {
        let mut total = 0u64;
        for row in rows {
            total = total.checked_add(pick(row)?)?;
        }
        Some(total)
    };
    let mut cost = 0.0;
    let mut currency: Option<String> = None;
    let mut all_cost = true;
    for row in rows {
        match (row.cost, row.currency.as_deref()) {
            (Some(c), Some(unit)) if currency.as_deref().is_none_or(|u| u == unit) => {
                cost += c;
                currency = Some(unit.to_owned());
            }
            _ => all_cost = false,
        }
    }
    Totals {
        input: sum(|r| r.input),
        cached_input: sum(|r| r.cached_input),
        output: sum(|r| r.output),
        total: sum(|r| r.total),
        requests: sum(|r| r.requests),
        sessions: rows.iter().map(|r| r.sessions).sum(),
        cost: all_cost.then_some(cost),
        currency,
    }
}

fn totals_of_events(events: &[&UsageEvent]) -> Totals {
    let sum = |pick: fn(&UsageEvent) -> Option<u64>| {
        let mut total = 0u64;
        for event in events {
            total = total.checked_add(pick(event)?)?;
        }
        Some(total)
    };
    let mut cost = 0.0;
    let mut currency: Option<String> = None;
    let mut all_cost = true;
    for event in events {
        match (event.reported_cost, event.currency.as_deref()) {
            (Some(c), Some(unit)) if currency.as_deref().is_none_or(|u| u == unit) => {
                cost += c;
                currency = Some(unit.to_owned());
            }
            _ => all_cost = false,
        }
    }
    Totals {
        input: sum(|e| e.input),
        cached_input: sum(|e| e.cached_input),
        output: sum(|e| e.output),
        total: sum(|e| e.total),
        requests: sum(|e| e.requests),
        sessions: 0,
        cost: all_cost.then_some(cost),
        currency,
    }
}

/// Parse a client's filter, failing closed on an unknown shape rather than returning all data.
pub fn parse_filter(value: &Value) -> Filter {
    let Some(object) = value.as_object() else { return default_filter() };
    Filter {
        range: object.get("range").and_then(Value::as_str).unwrap_or("30d").to_owned(),
        from_ms: object.get("fromMs").and_then(Value::as_i64),
        to_ms: object.get("toMs").and_then(Value::as_i64),
        agent: object.get("agent").and_then(Value::as_str).map(str::to_owned),
        model: object.get("model").and_then(Value::as_str).map(str::to_owned),
    }
}

/// The filter the wire currently carries, or the default when no client picked one yet.
pub fn active_filter(hub: &Hub) -> Filter {
    hub.usage.locked().local_tokens.as_ref().map_or_else(default_filter, |local| local.filter.clone())
}

/// Uses the filter the client asked for, or keeps the one already on the wire so a plain `usage` call (a refresh,
/// another client's opt-in) doesn't reset the user's chosen window.
pub fn requested_filter(hub: &Hub, value: &Value) -> Filter {
    if value.is_object() { parse_filter(value) } else { active_filter(hub) }
}

/// Exposed for host tests that seed a synthetic ledger without touching real session metadata.
#[cfg(test)]
pub fn ingest_for_test(hub: &Hub, agent: Agent, events: Vec<UsageEvent>) {
    hub.local_tokens.read().ingest(agent, events, crate::store::now_ms());
    let report = report_for_test(hub, default_filter());
    hub.update_usage(|usage| usage.local_tokens = Some(report));
}

/// Exposed for host tests to read the ledger-backed report with a given filter.
#[cfg(test)]
pub fn report_for_test(hub: &Hub, filter: Filter) -> LocalTokens {
    let mut filter = filter;
    normalize_filter(&mut filter, crate::store::now_ms());
    let ledger = hub.local_tokens.read();
    let agents = Agent::ALL
        .into_iter()
        .map(|agent| AgentState {
            id: agent.id(),
            name: agent.name(),
            enabled: opted_in(&hub.store, agent.id()),
            status: "ok",
            skipped_files: 0,
        })
        .collect::<Vec<_>>();
    let rows = compute_rows(&ledger, &filter, &agents);
    let summary = (filter.agent.is_none() && filter.model.is_none()).then(|| totals_of(&rows));
    LocalTokens { agents, summary, rows, filter, updated_at: crate::store::now_ms() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::devices::Caller;
    use crate::remote::identity::Identity;
    use crate::store::Scope;

    fn hub() -> std::sync::Arc<Hub> {
        let dir = std::env::temp_dir().join(format!("codync-local-tokens-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // Isolate every adapter from the real computer's session logs.
        // SAFETY: tests run in their own process and never spawn threads that read this variable concurrently.
        unsafe { std::env::set_var("CODYNC_LOCAL_TOKENS_HOME", &dir) };
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = Identity::load_or_create(&dir).unwrap();
        Hub::new(store, "h".into(), identity, "t".into(), 0)
    }

    fn event(key: &str, model: &str, input: u64, cached: u64, output: u64, at_ms: i64) -> UsageEvent {
        UsageEvent {
            key: key.into(),
            at_ms,
            provider: Some("anthropic".into()),
            model: Some(model.into()),
            input: Some(input),
            cached_input: Some(cached),
            output: Some(output),
            total: Some(input + cached + output),
            requests: Some(1),
            reported_cost: None,
            currency: None,
            session: "s1".into(),
            session_start: false,
        }
    }

    #[test]
    fn off_by_default_and_opt_in_is_per_agent() {
        let hub = hub();
        assert_eq!(Agent::ALL.map(|a| opted_in(&hub.store, a.id())), [false, false, false]);
        set_opt_in(&hub, "pi", Some(true)).unwrap();
        assert_eq!(Agent::ALL.map(|a| opted_in(&hub.store, a.id())), [false, true, false]);
        assert!(set_opt_in(&hub, "cursor", Some(true)).is_err());
        set_opt_in(&hub, "pi", None).unwrap();
        assert!(!opted_in(&hub.store, "pi"));
    }

    #[test]
    fn deduplicates_repeated_and_cumulative_entries_across_reads() {
        let mut ledger = Ledger::default();
        let now = crate::store::now_ms();
        let e = event("resp:1", "gpt-5.4", 100, 20, 10, now - 1000);
        ledger.ingest(Agent::Codex, vec![e.clone(), e.clone()], now);
        ledger.ingest(Agent::Codex, vec![e], now);
        assert_eq!(ledger.events[&Agent::Codex].len(), 1);
        assert_eq!(ledger.cursor_ms[&Agent::Codex], now - 1000);
    }

    #[test]
    fn unknown_values_stay_unknown_and_cost_is_only_summed_when_all_rows_report_it() {
        let hub = hub();
        set_opt_in(&hub, "claude", Some(true)).unwrap();
        set_opt_in(&hub, "pi", Some(true)).unwrap();
        let now = crate::store::now_ms();
        let mut with_cost = event("a1", "claude-opus-5-6", 100, 50, 20, now - 1000);
        with_cost.reported_cost = Some(0.5);
        with_cost.currency = Some("USD".into());
        let without = event("p1", "group/model-a", 200, 0, 10, now - 2000);
        ingest_for_test(&hub, Agent::ClaudeCode, vec![with_cost.clone()]);
        let first = report_for_test(&hub, Filter { range: "7d".into(), ..Filter::default() });
        let claude_only =
            report_for_test(&hub, Filter { range: "7d".into(), agent: Some("claude".into()), ..Filter::default() });
        assert_eq!(claude_only.rows[0].cost, Some(0.5));
        assert_eq!(first.summary.as_ref().unwrap().cost, Some(0.5));
        ingest_for_test(&hub, Agent::Pi, vec![without]);
        let both = report_for_test(&hub, Filter { range: "7d".into(), ..Filter::default() });
        assert_eq!(both.summary.as_ref().unwrap().cost, None, "never guess a price for the row without one");
        assert_eq!(both.summary.as_ref().unwrap().input, Some(300));
        assert_eq!(both.summary.as_ref().unwrap().cached_input, Some(50));
        assert_eq!(both.summary.as_ref().unwrap().output, Some(30));
        assert_eq!(both.summary.as_ref().unwrap().total, Some(380));
        let filtered =
            report_for_test(&hub, Filter { range: "7d".into(), agent: Some("pi".into()), ..Filter::default() });
        assert_eq!(filtered.rows.len(), 1);
        assert_eq!(filtered.rows[0].model.as_deref(), Some("group/model-a"));
        assert_eq!(filtered.summary, None, "no combined summary when filtered to one agent");
        let by_model = report_for_test(
            &hub,
            Filter { range: "7d".into(), model: Some("claude-opus-5-6".into()), ..Filter::default() },
        );
        assert_eq!(by_model.rows.len(), 1);
        assert_eq!(by_model.rows[0].agent, "claude");
    }

    #[test]
    fn time_windows_and_unknown_fields_are_not_zeros() {
        let hub = hub();
        set_opt_in(&hub, "codex", Some(true)).unwrap();
        let now = crate::store::now_ms();
        let mut old = event("old", "m", 10, 0, 1, now - 10 * 24 * 60 * 60 * 1000);
        old.input = None;
        old.total = None;
        ingest_for_test(&hub, Agent::Codex, vec![old, event("recent", "m", 5, 1, 2, now - 1000)]);
        let today = report_for_test(&hub, Filter { range: "today".into(), ..Filter::default() });
        assert_eq!(today.rows.len(), 1);
        assert_eq!(today.summary.as_ref().unwrap().input, Some(5));
        let week = report_for_test(&hub, Filter { range: "7d".into(), ..Filter::default() });
        assert_eq!(week.summary.as_ref().unwrap().input, Some(5), "unknown from an old row never becomes zero");
        assert_eq!(week.summary.as_ref().unwrap().cached_input, Some(1));
    }

    #[tokio::test]
    async fn local_tokens_are_additive_on_the_usage_wire() {
        let hub = hub();
        set_and_read(&hub);
        let device = Caller::Device { key: "paired".into(), scopes: vec![Scope::Control] };
        let answer = crate::api::dispatch(&hub, &device, "usage", serde_json::json!({"localTokens": {"range": "7d"}}))
            .await
            .unwrap();
        assert_eq!(answer["localTokens"]["filter"]["range"], "7d");
        assert_eq!(answer["localTokens"]["agents"].as_array().unwrap().len(), 3);
        assert_eq!(answer["providers"].as_array().unwrap(), &Vec::<Value>::new());
        let wire = serde_json::to_value(hub.usage.locked().visible()).unwrap();
        assert_eq!(wire["localTokens"]["filter"]["range"], "7d");
        // A plain usage call (a refresh or another client) keeps the chosen window.
        let plain = crate::api::dispatch(&hub, &device, "usage", serde_json::json!({})).await.unwrap();
        assert_eq!(plain["localTokens"]["filter"]["range"], "7d");
        // Pairing channels and sandboxed tokens cannot read the opt-in toggle or the aggregate.
        let pairing = Caller::Pairing { key: "pairing".into() };
        assert!(crate::api::dispatch(&hub, &pairing, "usage", serde_json::json!({})).await.is_err());
        assert!(
            crate::api::dispatch(
                &hub,
                &pairing,
                "setLocalTokensOptIn",
                serde_json::json!({"id": "codex", "enabled": true})
            )
            .await
            .is_err()
        );
        let sandbox = Caller::Device { key: "sandboxed".into(), scopes: vec![] };
        assert!(
            crate::api::dispatch(
                &hub,
                &sandbox,
                "setLocalTokensOptIn",
                serde_json::json!({"id": "codex", "enabled": true})
            )
            .await
            .is_err()
        );
        assert!(opted_in(&hub.store, "codex"));
    }

    fn set_and_read(hub: &Hub) -> LocalTokens {
        set_opt_in(hub, "codex", Some(true)).unwrap();
        let local = read_opted_in_sync(hub, default_filter(), true);
        hub.update_usage(|usage| usage.local_tokens = Some(local.clone()));
        local
    }
}
