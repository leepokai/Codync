//! How a remote connector's last connection went: `ok`, `rejected` (its server refused the credential, or its sign-in
//! ended) or `failed` (anything else). The `codync-host mcp remote` bridge reports what its server answered
//! (`connectorHealth`), only when that differs from what's recorded; signing in or replacing a key clears it. Kept in
//! the plain key-value table, never the vault: it holds no secret, and its error is written here from a status code,
//! never from text a server or the bridge sent.

use super::Connector;
use crate::LockExt;
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;

const SLOT: &str = "connector_health";
/// Per connector, how many times its outcome was cleared (a sign-in, new keys): see [`epoch`].
const EPOCH_SLOT: &str = "connector_health_epoch";

/// What a connection came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ok,
    /// The server refused the credential (401/403 after a fresh token), or the sign-in ended: it needs Reconnect.
    Rejected,
    /// Anything else: the server was down, unreachable or answered an error.
    Failed,
}

/// One connector's last outcome. `revision`: the connection it was about; one from before an edit is not shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Unix seconds.
    pub at: u64,
    #[serde(default)]
    pub revision: String,
}

impl Health {
    /// What clients see.
    pub fn public(&self) -> Value {
        json!({"state": self.state, "status": self.status, "error": self.error, "at": self.at})
    }
}

/// A change `record` made: the state before (none: nothing recorded) and now.
#[derive(Debug, PartialEq, Eq)]
pub struct Change {
    pub from: Option<State>,
    pub to: State,
}

/// One read-modify-write at a time.
static LOCK: Mutex<()> = Mutex::new(());

fn all(store: &Store) -> BTreeMap<String, Health> {
    store.kv_get_json(SLOT).unwrap_or_default()
}

/// `c`'s outcome, when it's about its current connection.
pub fn of(store: &Store, c: &Connector) -> Option<Health> {
    all(store).remove(&c.id).filter(|h| h.revision == c.auth_revision)
}

/// The words for an outcome: written here, so no server's text (or a URL with a key in it) is ever shown.
fn words(state: State, status: Option<u16>) -> Option<String> {
    let status = status.map(|s| reqwest::StatusCode::from_u16(s).map_or_else(|_| s.to_string(), |s| s.to_string()));
    match (state, status) {
        (State::Ok, _) => None,
        (State::Rejected, Some(status)) => Some(format!("The server refused the saved credential ({status}).")),
        (State::Rejected, None) => Some("The sign-in ended. Reconnect to use this connector again.".into()),
        (State::Failed, Some(status)) => Some(format!("The server answered {status}.")),
        (State::Failed, None) => Some("Couldn't reach the server.".into()),
    }
}

fn epochs(store: &Store) -> BTreeMap<String, u64> {
    store.kv_get_json(EPOCH_SLOT).unwrap_or_default()
}

/// How many times connector `id`'s outcome was cleared. A report carries the one its request started under, so a
/// request begun before a sign-in (with the old token) can't mark the new sign-in refused when it ends after it.
pub fn epoch(store: &Store, id: &str) -> u64 {
    epochs(store).get(id).copied().unwrap_or(0)
}

/// [`record_in`] for a caller that has no request in flight (the host's own).
pub fn record(store: &Store, id: &str, revision: &str, state: State, status: Option<u16>) -> Result<Option<Change>> {
    record_in(store, id, revision, None, state, status)
}

/// Records `state` for connector `id` at `revision` (its connection then). Nothing when the connector moved on since,
/// the outcome was cleared since `epoch` (a request from before a sign-in), or the state is what's recorded (an `ok`
/// with nothing recorded too).
pub fn record_in(
    store: &Store,
    id: &str,
    revision: &str,
    epoch_then: Option<u64>,
    state: State,
    status: Option<u16>,
) -> Result<Option<Change>> {
    let current = super::connectors(store)?.into_iter().find(|c| c.id == id && c.auth_revision == revision);
    if current.is_none() {
        return Ok(None);
    }
    let _guard = LOCK.locked();
    if epoch_then.is_some_and(|then| then != epoch(store, id)) {
        return Ok(None);
    }
    let mut saved = all(store);
    let from = saved.get(id).filter(|h| h.revision == revision).map(|h| h.state);
    if from == Some(state) || (from.is_none() && state == State::Ok) {
        return Ok(None);
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let error = words(state, status);
    saved.insert(id.to_owned(), Health { state, status, error, at, revision: revision.to_owned() });
    store.kv_set_json(SLOT, &saved)?;
    Ok(Some(Change { from, to: state }))
}

/// Forgets connector `id`'s outcome: it signed in again, got a new key, was installed again or removed.
pub fn clear(store: &Store, id: &str) {
    let _guard = LOCK.locked();
    let mut counted = epochs(store);
    *counted.entry(id.to_owned()).or_insert(0) += 1;
    if let Err(e) = store.kv_set_json(EPOCH_SLOT, &counted) {
        tracing::warn!(connector = id, error = format!("{e:#}"), "couldn't count a connector's health clear");
    }
    let mut saved = all(store);
    if saved.remove(id).is_some()
        && let Err(e) = store.kv_set_json(SLOT, &saved)
    {
        tracing::warn!(connector = id, error = format!("{e:#}"), "couldn't clear a connector's health");
    }
}

/// Whether `c`, whose last outcome is `health` ([`of`]), needs Reconnect before a bot can use it: its sign-in ended, or
/// its server refused the key.
pub(super) fn needs_reconnect(c: &Connector, health: Option<&Health>) -> bool {
    c.oauth.as_ref().is_some_and(|o| !o.signed_in()) || health.is_some_and(|h| h.state == State::Rejected)
}

/// `c`'s listing with its health and whether it [needs Reconnect](needs_reconnect).
pub fn annotate(store: &Store, c: &Connector, public: &mut Value) {
    let health = of(store, c);
    public["needsReconnect"] = needs_reconnect(c, health.as_ref()).into();
    public["health"] = health.map_or(Value::Null, |h| h.public());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_with(c: &Connector) -> Store {
        let store = Store::open(std::path::Path::new(":memory:")).expect("store");
        super::super::save_connectors(&store, std::slice::from_ref(c)).expect("save");
        store
    }

    fn keyed() -> Connector {
        serde_json::from_value(json!({
            "id": "posthog", "name": "PostHog", "url": "https://mcp.example.com/mcp?key=private-query",
            "headers": {"Authorization": "Bearer test-private-key"}, "authRevision": "r1",
        }))
        .expect("connector")
    }

    #[test]
    fn a_refused_key_needs_reconnect_until_it_is_replaced() {
        let c = keyed();
        let store = store_with(&c);
        let listed = || {
            let mut v = c.public();
            annotate(&store, &c, &mut v);
            v
        };
        assert_eq!(listed()["needsReconnect"], false);
        assert_eq!(record(&store, "posthog", "r1", State::Ok, None).expect("record"), None, "nothing to say");
        let change = record(&store, "posthog", "r1", State::Rejected, Some(401)).expect("record");
        assert_eq!(change, Some(Change { from: None, to: State::Rejected }));
        assert_eq!(record(&store, "posthog", "r1", State::Rejected, Some(401)).expect("again"), None, "only changes");
        let v = listed();
        assert_eq!((v["needsReconnect"].clone(), v["auth"].clone()), (json!(true), json!("none")));
        assert_eq!(v["health"]["state"], "rejected");
        assert!(v["health"]["error"].as_str().expect("error").contains("401 Unauthorized"), "{v}");
        assert!(!v.to_string().contains("private"), "no key or query in the listing: {v}");

        assert_eq!(record(&store, "posthog", "old", State::Failed, None).expect("stale"), None, "an old connection");
        clear(&store, "posthog");
        assert_eq!(listed()["needsReconnect"], false, "a new key clears it");
        assert!(listed()["health"].is_null());
    }

    #[test]
    fn a_report_from_a_request_begun_before_a_sign_in_is_ignored() {
        let c = keyed();
        let store = store_with(&c);
        let before = epoch(&store, "posthog");
        clear(&store, "posthog");
        let late = record_in(&store, "posthog", "r1", Some(before), State::Rejected, Some(403)).expect("record");
        assert_eq!(late, None, "the old token's refusal says nothing of the new sign-in");
        assert!(of(&store, &c).is_none());
        let now = epoch(&store, "posthog");
        assert!(record_in(&store, "posthog", "r1", Some(now), State::Rejected, Some(403)).expect("record").is_some());
    }

    #[test]
    fn an_outcome_from_before_an_edit_is_not_shown() {
        let mut c = keyed();
        let store = store_with(&c);
        record(&store, "posthog", "r1", State::Failed, Some(503)).expect("record");
        assert_eq!(
            of(&store, &c).expect("recorded").error.as_deref(),
            Some("The server answered 503 Service Unavailable.")
        );
        c.auth_revision = "r2".into();
        assert!(of(&store, &c).is_none(), "the edited connection hasn't been heard from");
    }
}
