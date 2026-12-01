//! How long an agent rests after it couldn't answer. Usage belongs to the agent's login, not to one bot, so a
//! rest is the computer's: once one bot finds Claude Code out of usage, every bot skips it until it resets. A usage
//! limit rests until the reset time the agent reported (`usage`); other failures rest longer each time in a row.
//! Kept in `kv` (`rest.<login>`, see `login`), so a host restart remembers them.
//!
//! One model's own limit (Claude Code's weekly Opus limit, `codync_agent::models_chain`) rests only that model on the
//! login (`rest.<login>@<family>`): its other models still answer. A login that fails again right after its rest ended
//! (`back.<login>`, see `note_return`) rests at least twice as long as before, so it doesn't flap.

use super::{Reason, login};
use crate::store::Store;
use crate::usage::Usage;
use serde::{Deserialize, Serialize};

const MINUTE: i64 = 60_000;
/// Transient failures in a row rest 1, 5, 25, then 60 minutes.
const BACKOFF: [i64; 4] = [MINUTE, 5 * MINUTE, 25 * MINUTE, 60 * MINUTE];
/// A usage limit whose reset time isn't known: try again in an hour.
const UNKNOWN_RESET: i64 = 60 * MINUTE;
/// No credits: the user has to add some, so don't look again for a while.
const OUT_OF_CREDITS: i64 = 6 * 60 * MINUTE;
/// Signed out of an agent Codync signs in to: signing in ends it sooner (`fallback::signed_in`), so look again only
/// now and then (a sign-in outside Codync).
const SIGNED_OUT: i64 = 60 * MINUTE;
/// Signed out of one it can't sign in to (not in `backends::HARNESSES`): only a sign-in outside Codync helps, so look
/// again soon.
const SIGNED_OUT_ELSEWHERE: i64 = 10 * MINUTE;
const NOT_STARTING: i64 = 5 * MINUTE;
/// A failure this soon after a login came back from a rest is the same limit: it rests twice as long.
const FLAP: i64 = 10 * MINUTE;
/// The longest a flapping login's rest grows to.
const MAX_REST: i64 = 7 * 24 * 60 * MINUTE;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Rest {
    pub until: i64,
    pub reason: Reason,
    /// Failures in a row, for the backoff.
    pub failures: u32,
    /// When it started; 0 for a rest saved before this was kept.
    #[serde(default)]
    pub since: i64,
    /// It failed again right after its last rest ended, so this one is at least twice that long.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flapped: bool,
}

/// `login` came back from a rest of `wait` ms at `at`.
#[derive(Serialize, Deserialize)]
struct Back {
    at: i64,
    wait: i64,
}

fn key(login: &str) -> String {
    format!("rest.{login}")
}

/// Between a login and the model family a rest of its is about. Never in a login (`login::key`).
const ON_MODEL: char = '@';

fn model_key(login: &str, family: &str) -> String {
    format!("rest.{login}{ON_MODEL}{family}")
}

fn back_key(login: &str) -> String {
    format!("back.{login}")
}

/// `login`'s last rest, over or not.
fn saved(store: &Store, login: &str) -> Option<Rest> {
    serde_json::from_str(&store.kv_get(&key(login))?).ok()
}

/// `login`'s rest at `now`, while it lasts.
pub fn get(store: &Store, login: &str, now: i64) -> Option<Rest> {
    saved(store, login).filter(|rest| rest.until > now)
}

/// Records that `login` couldn't answer for `reason` at `now`. `resets_at`: when its usage limit resets, if it
/// said. A model the agent lacks is the bot's setup, not the agent's, so it doesn't rest the agent.
pub fn record(store: &Store, login: &str, reason: Reason, now: i64, resets_at: Option<i64>) -> Option<Rest> {
    let before = saved(store, login);
    // An hour after its last rest ended, a failure starts the backoff over.
    let failures = before.filter(|r| now - r.until < BACKOFF[3]).map_or(0, |r| r.failures) + 1;
    let wait = match reason {
        Reason::ModelMissing | Reason::ModeMissing => return None,
        Reason::UsageLimit => resets_at.filter(|t| *t > now).map_or(UNKNOWN_RESET, |t| t - now),
        Reason::OutOfCredits => OUT_OF_CREDITS,
        Reason::SignedOut if codync_agent::backends::harness(login::backend_of(login)).is_some() => SIGNED_OUT,
        Reason::SignedOut => SIGNED_OUT_ELSEWHERE,
        Reason::NotStarting => NOT_STARTING,
        Reason::RateLimited | Reason::Overloaded => BACKOFF[(failures as usize - 1).min(BACKOFF.len() - 1)],
    };
    let (wait, flapped) = match came_back(store, login, now) {
        Some(back) => (wait.max(2 * back.wait).min(MAX_REST), true),
        None => (wait, false),
    };
    let rest = Rest { until: now + wait, reason, failures, since: now, flapped };
    save(store, &key(login), &rest);
    Some(rest)
}

/// When `login` last came back from a rest, if that was under `FLAP` before `now`. Reading it uses it up.
fn came_back(store: &Store, login: &str, now: i64) -> Option<Back> {
    let saved = store.kv_get(&back_key(login))?;
    if let Err(error) = store.kv_delete(&back_key(login)) {
        tracing::warn!(login, error = format!("{error:#}"), "couldn't clear the agent's return");
    }
    serde_json::from_str::<Back>(&saved).ok().filter(|b| now - b.at < FLAP)
}

fn save(store: &Store, key: &str, value: &impl Serialize) {
    let saved = serde_json::to_string(value).map_err(anyhow::Error::from).and_then(|v| store.kv_set(key, &v));
    if let Err(error) = saved {
        tracing::warn!(key, error = format!("{error:#}"), "couldn't record the agent's rest");
    }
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

/// Records that model `family`'s own limit on `login` is used up at `now`: that model rests until `resets_at`, or
/// an hour when it isn't known.
pub fn record_model(store: &Store, login: &str, family: &str, now: i64, resets_at: Option<i64>) -> Rest {
    let until = resets_at.filter(|t| *t > now).unwrap_or(now + UNKNOWN_RESET);
    let rest = Rest { until, reason: Reason::UsageLimit, failures: 1, since: now, flapped: false };
    save(store, &model_key(login, family), &rest);
    rest
}

/// Model `family`'s rest on `login` is over: the user asked for it again (Switch back, a pick).
pub fn clear_model(store: &Store, login: &str, family: &str) {
    if let Err(error) = store.kv_delete(&model_key(login, family)) {
        tracing::warn!(login, family, error = format!("{error:#}"), "couldn't clear a model's rest");
    }
}

/// Model `family`'s rest on `login` at `now`, while it lasts.
pub fn model_resting(store: &Store, login: &str, family: &str, now: i64) -> Option<Rest> {
    let saved: Rest = serde_json::from_str(&store.kv_get(&model_key(login, family))?).ok()?;
    Some(saved).filter(|r| r.until > now)
}

/// The model families resting on `login` at `now`, with their rests.
pub fn model_rests(store: &Store, login: &str, now: i64) -> Vec<(String, Rest)> {
    let prefix = format!("{}{ON_MODEL}", key(login));
    store
        .kv_prefix(&prefix)
        .iter()
        .filter_map(|k| k.strip_prefix(&prefix))
        .filter_map(|family| Some((family.to_owned(), model_resting(store, login, family, now)?)))
        .collect()
}

/// Usage-limit rests whose login's windows (`usage`, just read) now give a reset time other than their own end take
/// it, so a rest guessed at an hour (no reset known when it began) ends when the limit really resets. The logins whose
/// rest changed.
pub fn retime(store: &Store, usage: &Usage, now: i64) -> Vec<String> {
    let mut changed = Vec::new();
    for k in store.kv_prefix("rest.") {
        let Some(login) = k.strip_prefix("rest.").filter(|l| !l.contains(ON_MODEL)) else { continue };
        let Some(mut rest) = get(store, login, now).filter(|r| r.reason == Reason::UsageLimit) else { continue };
        let Some(resets) = reset_time(usage, login::backend_of(login), login::login_profile(login), now) else {
            continue;
        };
        if resets != rest.until {
            rest.until = resets;
            save(store, &k, &rest);
            changed.push(login.to_owned());
        }
    }
    changed
}

/// The logins whose rest (theirs, or one of their models') ended after `after` and by `now`.
pub fn ended_between(store: &Store, after: i64, now: i64) -> Vec<String> {
    let mut logins: Vec<String> = store
        .kv_prefix("rest.")
        .iter()
        .filter_map(|k| {
            let saved: Rest = serde_json::from_str(&store.kv_get(k)?).ok()?;
            let login = k.strip_prefix("rest.")?;
            (saved.until > after && saved.until <= now)
                .then(|| login.split(ON_MODEL).next().unwrap_or(login).to_owned())
        })
        .collect();
    logins.sort();
    logins.dedup();
    logins
}

/// When the usage limit of `backend`'s login (`login_profile`'s, or the default one's) resets, from the windows it
/// last reported (`usage`): the latest reset of a window that is used up. `None` when none is, or none said when.
pub fn reset_time(usage: &Usage, backend: &str, login_profile: Option<&str>, now: i64) -> Option<i64> {
    let windows = usage.windows(backend, login_profile)?;
    windows.iter().filter(|w| w.percent >= 99.5).filter_map(|w| w.resets_at).filter(|t| *t > now).max()
}

/// Agent `backend`'s accounts on one login (`login_profile`'s, or the computer's own, which a command of its own
/// runs on too) whose last rest was for being signed out.
pub fn signed_out(store: &Store, backend: &str, login_profile: Option<&str>) -> Vec<String> {
    // The prefix also finds agents whose name starts with `backend`'s.
    store
        .kv_prefix(&key(backend))
        .iter()
        .filter_map(|k| k.strip_prefix("rest."))
        .filter(|a| !a.contains(ON_MODEL))
        .filter(|a| login::backend_of(a) == backend && login::login_profile(a) == login_profile)
        .filter(|a| saved(store, a).is_some_and(|r| r.reason == Reason::SignedOut))
        .map(str::to_owned)
        .collect()
}

/// The agent answered (or the user asked for it again): its rest and backoff are over. Whether it was resting.
pub fn clear(store: &Store, login: &str) -> bool {
    if store.kv_get(&key(login)).is_none() {
        return false;
    }
    if let Err(error) = store.kv_delete(&key(login)) {
        tracing::warn!(login, error = format!("{error:#}"), "couldn't clear the agent's rest");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signing_in_ends_only_a_signed_out_rest() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let wrapped = login::key("claude", Some("claude-wrapper"), None);
        for login in ["claude", wrapped.as_str(), "claudette"] {
            assert_eq!(record(&store, login, Reason::SignedOut, 0, None).map(|r| r.reason), Some(Reason::SignedOut));
        }
        record(&store, "codex", Reason::UsageLimit, 0, None);
        let mut on_profile: crate::store::BotConfig = serde_json::from_value(
            serde_json::json!({"id": "b", "name": "B", "backend": "claude", "loginProfile": "a1"}),
        )
        .expect("a bot");
        let a1 = login::of(&on_profile);
        record(&store, &a1, Reason::SignedOut, 0, None);
        let mut ended = signed_out(&store, "claude", None);
        ended.sort();
        assert_eq!(ended, ["claude".to_owned(), wrapped], "a command of its own signs in with the agent");
        assert_eq!(
            signed_out(&store, "claude", Some("a1")),
            std::slice::from_ref(&a1),
            "a login profile signs in by itself"
        );
        assert_eq!(
            get(&store, &a1, 0).map(|r| r.until),
            Some(SIGNED_OUT),
            "a login profile of an agent Codync signs in"
        );
        on_profile.login_profile = None;
        assert_eq!(login::of(&on_profile), "claude");
        assert!(signed_out(&store, "codex", None).is_empty(), "signing in doesn't give usage back");
        // One Codync can't sign in to looks again sooner.
        assert_eq!(get(&store, "claudette", 0).map(|r| r.until), Some(SIGNED_OUT_ELSEWHERE));
        assert_eq!(record(&store, "claude", Reason::SignedOut, 0, None).map(|r| r.until), Some(SIGNED_OUT));
    }

    #[test]
    fn a_usage_limit_rests_until_its_reset_and_transient_failures_back_off() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let rest = record(&store, "claude", Reason::UsageLimit, 1_000, Some(7_201_000)).expect("rests");
        assert_eq!(rest.until, 7_201_000);
        assert_eq!(get(&store, "claude", 7_200_999).map(|r| r.reason), Some(Reason::UsageLimit));
        assert_eq!(get(&store, "claude", 7_201_000), None, "over at the reset");
        assert_eq!(record(&store, "codex", Reason::UsageLimit, 0, None).map(|r| r.until), Some(UNKNOWN_RESET));

        let waits: Vec<i64> =
            (0..5).filter_map(|_| record(&store, "gemini", Reason::Overloaded, 0, None)).map(|r| r.until).collect();
        assert_eq!(waits, [MINUTE, 5 * MINUTE, 25 * MINUTE, 60 * MINUTE, 60 * MINUTE]);
        assert!(clear(&store, "gemini"));
        assert_eq!(record(&store, "gemini", Reason::Overloaded, 0, None).map(|r| r.until), Some(MINUTE));
        assert!(!clear(&store, "cursor"));
        assert_eq!(record(&store, "cursor", Reason::ModelMissing, 0, None), None);
        assert_eq!(record(&store, "opencode", Reason::ModeMissing, 0, None), None);

        let mut custom: crate::store::BotConfig =
            serde_json::from_value(serde_json::json!({"id": "b", "name": "B", "backend": "custom", "command": "a"}))
                .expect("a bot");
        let a = login::of(&custom);
        custom.command = Some("b".into());
        assert!(a.starts_with("custom#") && a != login::of(&custom), "two custom commands are two agents");
        custom.backend = "codex".into();
        custom.command = None;
        assert_eq!(login::of(&custom), "codex");
    }

    #[test]
    fn a_models_own_limit_rests_only_that_model() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let rest = record_model(&store, "claude", "opus", 1_000, Some(5_000_000));
        assert_eq!((rest.until, rest.reason), (5_000_000, Reason::UsageLimit));
        assert_eq!(record_model(&store, "claude", "fable", 1_000, None).until, 1_000 + UNKNOWN_RESET);
        assert_eq!(model_resting(&store, "claude", "opus", 4_999_999).map(|r| r.until), Some(5_000_000));
        assert_eq!(model_resting(&store, "claude", "opus", 5_000_000), None, "over at the reset");
        assert_eq!(model_resting(&store, "claude", "sonnet", 1_000), None);
        assert_eq!(get(&store, "claude", 1_000), None, "the login itself isn't resting");
        assert!(!returning(&store, "claude", 6_000_000), "a model's rest isn't the login's");
        let mut families: Vec<_> = model_rests(&store, "claude", 2_000).into_iter().map(|(f, _)| f).collect();
        families.sort();
        assert_eq!(families, ["fable", "opus"]);
        let profile = login::key("claude", None, Some("a1"));
        assert!(model_rests(&store, &profile, 2_000).is_empty(), "another login's models still answer");

        record_model(&store, &profile, "opus", 0, None);
        record(&store, &profile, Reason::SignedOut, 0, None);
        assert_eq!(
            signed_out(&store, "claude", Some("a1")),
            std::slice::from_ref(&profile),
            "a model's rest isn't a sign-out"
        );
        assert!(signed_out(&store, "claude", None).is_empty(), "nor another login's");
        assert!(clear(&store, &profile));
        assert!(model_resting(&store, &profile, "opus", 1).is_some(), "answering on another model keeps it");
    }

    #[test]
    fn failing_right_after_a_rest_ends_rests_twice_as_long() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let hour = 60 * MINUTE;
        let first = record(&store, "claude", Reason::UsageLimit, 1_000, Some(1_000 + hour)).expect("rests");
        assert_eq!((first.since, first.flapped), (1_000, false));
        assert!(!returning(&store, "claude", 1_000 + hour - 1), "still resting");
        assert!(returning(&store, "claude", 1_000 + hour));
        assert!(!returning(&store, "codex", 0), "never rested");

        let back = 1_000 + hour;
        note_return(&store, "claude", back);
        // The reset it reports is minutes away, but the limit came back at once: twice the last rest.
        let again =
            record(&store, "claude", Reason::UsageLimit, back + MINUTE, Some(back + 5 * MINUTE)).expect("rests");
        assert!(again.flapped);
        assert_eq!(again.until, back + MINUTE + 2 * hour);
        // Coming back is used up by that failure: the next one, without a return, isn't a flap.
        let later = record(&store, "claude", Reason::UsageLimit, back + 2 * MINUTE, None).expect("rests");
        assert!(!later.flapped);

        // A failure long after the return is a new limit.
        note_return(&store, "claude", back);
        let new = record(&store, "claude", Reason::UsageLimit, back + FLAP, Some(back + FLAP + MINUTE)).expect("rests");
        assert_eq!((new.until, new.flapped), (back + FLAP + MINUTE, false));

        // It grows no longer than a week, and a rest saved without its start isn't measured.
        record(&store, "codex", Reason::UsageLimit, 1, Some(1 + 5 * MAX_REST));
        note_return(&store, "codex", 1 + 5 * MAX_REST);
        let capped = record(&store, "codex", Reason::Overloaded, 1 + 5 * MAX_REST, None).expect("rests");
        assert_eq!((capped.until, capped.flapped), (1 + 6 * MAX_REST, true));
        store.kv_set(&key("gemini"), r#"{"until":10,"reason":"usageLimit","failures":1}"#).expect("saved");
        note_return(&store, "gemini", 10);
        assert_eq!(record(&store, "gemini", Reason::Overloaded, 11, None).map(|r| r.flapped), Some(false));
        assert!(!serde_json::to_string(&new).expect("json").contains("flapped"), "only said when it flapped");
    }

    #[test]
    fn a_rest_guessed_at_an_hour_ends_when_the_reading_says_the_limit_resets() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        record(&store, "claude", Reason::UsageLimit, 0, None);
        record(&store, "codex", Reason::RateLimited, 0, None);
        let mut usage = Usage::default();
        let full = codync_agent::usage::Window::new("seven_day", "Weekly", 100.0, Some(5 * UNKNOWN_RESET));
        usage.land_for_test("claude", vec![full]);
        assert_eq!(retime(&store, &usage, 1), ["claude".to_owned()]);
        assert_eq!(get(&store, "claude", 1).map(|r| r.until), Some(5 * UNKNOWN_RESET));
        assert!(retime(&store, &usage, 1).is_empty(), "already on it");
        assert_eq!(get(&store, "codex", 1).map(|r| r.until), Some(MINUTE), "only a usage limit's rest");
    }
}
