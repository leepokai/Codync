//! One model's own limit on a login (Claude Code's weekly Fable or Opus limit, `codync_agent::models_chain`): only that
//! model rests (`rest_model.<login>.<family>`), and the login goes on with its next model.

use super::{Rest, UNKNOWN_RESET, save};
use crate::agent::fallback::Reason;
use crate::store::Store;
use codync_agent::models_chain::Family;

const PREFIX: &str = "rest_model.";

fn key(login: &str, family: Family) -> String {
    format!("{PREFIX}{login}.{}", family.as_str())
}

/// Records that model `family`'s own limit on `login` is used up at `now`: that model rests until `resets_at`, or
/// an hour when it isn't known.
pub fn record_model(store: &Store, login: &str, family: Family, now: i64, resets_at: Option<i64>) -> Rest {
    let until = resets_at.filter(|t| *t > now).unwrap_or(now + UNKNOWN_RESET);
    let rest = Rest { until, reason: Reason::UsageLimit, failures: 1, since: now, flapped: false };
    save(store, &key(login, family), &rest);
    rest
}

/// Model `family`'s rest on `login` is over: the user asked for it again (Switch back, a pick).
pub fn clear_model(store: &Store, login: &str, family: Family) {
    if let Err(error) = store.kv_delete(&key(login, family)) {
        tracing::warn!(login, family = family.as_str(), error = format!("{error:#}"), "couldn't clear a model's rest");
    }
}

/// Model `family`'s rest on `login` at `now`, while it lasts.
pub fn model_resting(store: &Store, login: &str, family: Family, now: i64) -> Option<Rest> {
    store.kv_get_json::<Rest>(&key(login, family)).filter(|r| r.until > now)
}

/// The model families resting on `login` at `now`, with their rests.
pub fn model_rests(store: &Store, login: &str, now: i64) -> Vec<(Family, Rest)> {
    let prefix = format!("{PREFIX}{login}.");
    store
        .kv_prefix(&prefix)
        .iter()
        .filter_map(|k| serde_json::from_value::<Family>(k.strip_prefix(&prefix)?.into()).ok())
        .filter_map(|family| Some((family, model_resting(store, login, family, now)?)))
        .collect()
}

/// Every model rest kept, over or not, with its login.
pub(super) fn all(store: &Store) -> Vec<(String, Rest)> {
    store
        .kv_prefix(PREFIX)
        .into_iter()
        .filter_map(|k| {
            let (login, _) = k.strip_prefix(PREFIX)?.rsplit_once('.')?;
            Some((login.to_owned(), store.kv_get_json(&k)?))
        })
        .collect()
}
