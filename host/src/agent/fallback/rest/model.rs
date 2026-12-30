//! One model's own rest on a login: only that model rests (`rest_model.<login>.<model>`, `model_key`), and the login
//! goes on with its other models: Claude Code's weekly Fable or Opus limit (`codync_agent::models_chain`), a limit of a
//! model the chain has another step on the same login for (`agent::bot::fallback`), or whatever keeps another
//! provider's model in OpenCode from answering (its quota, credit, key or outage: `fallback::failed`).

use super::{Rest, save, wait};
use crate::agent::fallback::Reason;
use crate::store::Store;
use codync_agent::models_chain::Family;

const PREFIX: &str = "rest_model.";

fn key(login: &str, model: &str) -> String {
    format!("{PREFIX}{login}.{model}")
}

/// How a rest names model `model` of agent `backend`: Claude Code's family ("opus"; its default is Opus), else the
/// model's id, `default` for the agent's own.
pub fn model_key(backend: &str, model: Option<&str>) -> String {
    Family::of(backend, model)
        .map_or_else(|| model.filter(|m| !m.is_empty()).unwrap_or("default").to_owned(), |f| f.as_str().to_owned())
}

/// Records that model `model` (a `model_key`) on `login` couldn't answer for `reason` at `now`: it rests as a login
/// would (`rest::record`: until `resets_at` for a usage limit, an hour when that isn't known; a backoff for a rate
/// limit). `None` for a reason that doesn't rest it.
pub fn record_model(
    store: &Store,
    login: &str,
    model: &str,
    reason: Reason,
    now: i64,
    resets_at: Option<i64>,
) -> Option<Rest> {
    let key = key(login, model);
    let (wait, failures) = wait(store.kv_get_json(&key), login, reason, now, resets_at)?;
    let rest = Rest { until: now + wait, reason, failures, since: now, flapped: false, window: None };
    save(store, &key, &rest);
    Some(rest)
}

/// Model `model` answered on `login`, or the user asked for it again: its rest and backoff are over. Whether it was
/// resting.
pub fn clear_model(store: &Store, login: &str, model: &str) -> bool {
    let key = key(login, model);
    if store.kv_get(&key).is_none() {
        return false;
    }
    if let Err(error) = store.kv_delete(&key) {
        tracing::warn!(login, model, error = format!("{error:#}"), "couldn't clear a model's rest");
    }
    true
}

/// Ends the rests of models whose provider refused them (`Reason::ProviderAuth`) on the logins `is` picks out: the user
/// gave the agent a key or signed in there (`fallback::given_keys`). Those logins, each once.
pub fn clear_refused(store: &Store, is: impl Fn(&str) -> bool) -> Vec<String> {
    let mut logins = clear_where(store, |login, rest| is(login) && rest.reason == Reason::ProviderAuth);
    logins.dedup();
    logins
}

/// Ends the rests of models that `ends` picks out by their login and the rest. The login of each, in order.
pub(super) fn clear_where(store: &Store, ends: impl Fn(&str, &Rest) -> bool) -> Vec<String> {
    let mut logins = Vec::new();
    for key in store.kv_prefix(PREFIX) {
        let Some((login, model)) = key.strip_prefix(PREFIX).and_then(|k| k.split_once('.')) else { continue };
        if store.kv_get_json::<Rest>(&key).is_some_and(|rest| ends(login, &rest)) {
            clear_model(store, login, model);
            logins.push(login.to_owned());
        }
    }
    logins
}

/// Model `model`'s rest on `login` at `now`, while it lasts.
pub fn model_resting(store: &Store, login: &str, model: &str, now: i64) -> Option<Rest> {
    store.kv_get_json::<Rest>(&key(login, model)).filter(|r| r.until > now)
}

/// The models resting on `login` at `now`, with their rests.
pub fn model_rests(store: &Store, login: &str, now: i64) -> Vec<(String, Rest)> {
    let prefix = format!("{PREFIX}{login}.");
    store
        .kv_prefix(&prefix)
        .iter()
        .filter_map(|k| k.strip_prefix(&prefix))
        .filter_map(|model| Some((model.to_owned(), model_resting(store, login, model, now)?)))
        .collect()
}

/// Every model rest kept, over or not, with its login. A login holds no dot (an agent's id, a profile's uuid, a hash);
/// a model id may (`gpt-5.5`).
pub(super) fn all(store: &Store) -> Vec<(String, Rest)> {
    store
        .kv_prefix(PREFIX)
        .into_iter()
        .filter_map(|k| {
            let (login, _) = k.strip_prefix(PREFIX)?.split_once('.')?;
            Some((login.to_owned(), store.kv_get_json(&k)?))
        })
        .collect()
}
