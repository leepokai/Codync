//! A login that fails again right after its rest ended is still at the same limit: its next rest is at least twice
//! as long as the last one (up to a week), so the chain doesn't bounce back to it every turn. Using a login whose rest
//! ended (`returning`) notes the return (`back.<login>`, `note_return`); a failure within `FLAP` of it lengthens the
//! rest (`lengthen`).

use super::{MINUTE, save, saved};
use crate::store::Store;
use serde::{Deserialize, Serialize};

/// A failure this soon after a login came back from a rest is the same limit: it rests twice as long.
pub(super) const FLAP: i64 = 10 * MINUTE;
/// The longest a flapping login's rest grows to.
pub(super) const MAX_REST: i64 = 7 * 24 * 60 * MINUTE;

/// `login` came back from a rest of `wait` ms at `at`.
#[derive(Serialize, Deserialize)]
struct Back {
    at: i64,
    wait: i64,
}

fn back_key(login: &str) -> String {
    format!("back.{login}")
}

/// Whether using `login` at `now` brings it back from a rest: it has one saved, and it has ended.
pub fn returning(store: &Store, login: &str, now: i64) -> bool {
    saved(store, login).is_some_and(|r| r.until <= now)
}

/// `login` is used again at `now` after its rest ended (`returning`): a failure within `FLAP` rests it at least
/// twice as long as that rest.
pub fn note_return(store: &Store, login: &str, now: i64) {
    let Some(rest) = saved(store, login).filter(|r| r.since > 0 && r.until > r.since) else { return };
    save(store, &back_key(login), &Back { at: now, wait: rest.until - rest.since });
}

/// A rest of `wait` ms for `login` failing at `now`: twice the last one when it came back under `FLAP` ago, and
/// whether it did. The return is used up.
pub(super) fn lengthen(store: &Store, login: &str, now: i64, wait: i64) -> (i64, bool) {
    match came_back(store, login, now) {
        Some(back) => (wait.max(2 * back.wait).min(MAX_REST), true),
        None => (wait, false),
    }
}

/// When `login` last came back from a rest, if that was under `FLAP` before `now`. Reading it uses it up.
fn came_back(store: &Store, login: &str, now: i64) -> Option<Back> {
    let back: Option<Back> = store.kv_get_json(&back_key(login));
    if let Err(error) = store.kv_delete(&back_key(login)) {
        tracing::warn!(login, error = format!("{error:#}"), "couldn't clear the agent's return");
    }
    back.filter(|b| now - b.at < FLAP)
}
