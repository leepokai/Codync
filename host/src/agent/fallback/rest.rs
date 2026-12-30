//! How long an agent rests after it couldn't answer. Usage belongs to the agent's login, not to one bot, so a
//! rest is the computer's: once one bot finds Claude Code out of usage, every bot skips it until it resets. A usage
//! limit rests until the reset time the agent reported (`usage`); other failures rest longer each time in a row.
//! Kept in `kv` (`rest.<login>`, see `login`), so a host restart remembers them.
//!
//! What stops one model alone (Claude Code's weekly Opus limit, a limit of a model the chain has another step on the
//! login for, or anything of another provider's in OpenCode) rests only that model on the login (`model`): its other
//! models still answer. A login that fails again right after its rest ended rests at least twice as long as before, so
//! it doesn't flap (`flap`).

mod flap;
mod model;

pub use flap::{note_return, returning};
pub use model::{clear_model, clear_refused, model_key, model_resting, model_rests, record_model};

use super::{Reason, login};
use crate::store::Store;
use crate::usage::{Usage, Window};
use codync_agent::models_chain::{self, Family};

use serde::{Deserialize, Serialize};

const MINUTE: i64 = 60_000;
/// A window read at this percent or more is used up.
const USED_UP: f64 = 99.5;
/// Transient failures in a row rest 1, 5, 25, then 60 minutes.
const BACKOFF: [i64; 4] = [MINUTE, 5 * MINUTE, 25 * MINUTE, 60 * MINUTE];
/// A usage limit whose reset time isn't known: try again in an hour.
const UNKNOWN_RESET: i64 = 60 * MINUTE;
/// No credits: the user has to add some, so don't look again for a while.
const OUT_OF_CREDITS: i64 = 6 * 60 * MINUTE;
/// Signed out of an agent Codync signs in to: signing in ends it sooner (`fallback::signed_in`), so look again only
/// now and then (a sign-in outside Codync).
const SIGNED_OUT: i64 = 60 * MINUTE;
/// Signed out of one it can't sign in to (not in `backends::HARNESSES`), or the key of one of its providers refused:
/// only the user outside Codync helps, so look again soon.
const SIGNED_OUT_ELSEWHERE: i64 = 10 * MINUTE;
const NOT_STARTING: i64 = 5 * MINUTE;
/// How long before an outage was found its failures count as its own: the agents retry for minutes first.
const OUTAGE_LEAD: i64 = 30 * MINUTE;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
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
    /// The login's window a reading during a usage limit's rest showed used up (its id): once that one has room again,
    /// the provider reset the limit early (`retime`). None while no reading did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
}

const PREFIX: &str = "rest.";

fn key(login: &str) -> String {
    format!("{PREFIX}{login}")
}

/// Every login's last rest, over or not.
fn all(store: &Store) -> impl Iterator<Item = (String, Rest)> + '_ {
    store.kv_prefix(PREFIX).into_iter().filter_map(|k| {
        let login = k.strip_prefix(PREFIX)?;
        Some((login.to_owned(), saved(store, login)?))
    })
}

/// `login`'s last rest, over or not.
fn saved(store: &Store, login: &str) -> Option<Rest> {
    store.kv_get_json(&key(login))
}

/// `login`'s rest at `now`, while it lasts.
pub fn get(store: &Store, login: &str, now: i64) -> Option<Rest> {
    saved(store, login).filter(|rest| rest.until > now)
}

/// Records that `login` couldn't answer for `reason` at `now`. `resets_at`: when its usage limit resets, if it
/// said. A model the agent lacks is the bot's setup, not the agent's, so it doesn't rest the agent.
pub fn record(store: &Store, login: &str, reason: Reason, now: i64, resets_at: Option<i64>) -> Option<Rest> {
    let (wait, failures) = wait(saved(store, login), login, reason, now, resets_at)?;
    let (wait, flapped) = flap::lengthen(store, login, now, wait);
    let rest = Rest { until: now + wait, reason, failures, since: now, flapped, window: None };
    save(store, &key(login), &rest);
    Some(rest)
}

/// How long `login` (or one of its models) rests for `reason` at `now`, after `before`, its last rest; and its
/// failures in a row. `None` for a reason that doesn't rest it.
fn wait(before: Option<Rest>, login: &str, reason: Reason, now: i64, resets_at: Option<i64>) -> Option<(i64, u32)> {
    // An hour after its last rest ended, a failure starts the backoff over.
    let failures = before.filter(|r| now - r.until < BACKOFF[3]).map_or(0, |r| r.failures) + 1;
    let wait = match reason {
        Reason::ModelMissing | Reason::OptionRefused | Reason::ModeMissing => return None,
        Reason::UsageLimit => resets_at.filter(|t| *t > now).map_or(UNKNOWN_RESET, |t| t - now),
        Reason::OutOfCredits => OUT_OF_CREDITS,
        Reason::SignedOut if codync_agent::backends::harness(login::backend_of(login)).is_some() => SIGNED_OUT,
        Reason::SignedOut | Reason::ProviderAuth => SIGNED_OUT_ELSEWHERE,
        Reason::NotStarting => NOT_STARTING,
        Reason::RateLimited | Reason::Overloaded => BACKOFF[(failures as usize - 1).min(BACKOFF.len() - 1)],
    };
    Some((wait, failures))
}

fn save(store: &Store, key: &str, value: &impl Serialize) {
    if let Err(error) = store.kv_set_json(key, value) {
        tracing::warn!(key, error = format!("{error:#}"), "couldn't record the agent's rest");
    }
}

/// Usage-limit rests whose login's windows (`usage`, just read) now give a reset time other than their own end take
/// it, so a rest guessed at an hour (no reset known when it began) ends when the limit really resets. One whose window
/// was read as used up and now has room ends at once: the provider reset the limit early. The logins whose rest changed.
pub fn retime(store: &Store, usage: &Usage, now: i64) -> Vec<String> {
    let mut changed = Vec::new();
    for (login, before) in all(store).filter(|(_, r)| r.until > now && r.reason == Reason::UsageLimit) {
        let windows = usage.windows(login::backend_of(&login), login::login_profile(&login)).unwrap_or_default();
        let mut rest = before.clone();
        if let Some((window, resets)) = used_up(windows, None, now) {
            rest.until = resets;
            rest.window = Some(window.id.clone());
        } else if before.window.as_deref().is_some_and(|id| has_room(windows, id)) {
            rest.until = now;
        }
        if rest == before {
            continue;
        }
        save(store, &key(&login), &rest);
        if rest.until != before.until {
            changed.push(login);
        }
    }
    changed
}

/// Whether window `id` was read with room left, and none of the whole login's windows (`windows`) used up.
fn has_room(windows: &[Window], id: &str) -> bool {
    let full = |w: &Window| w.percent >= USED_UP;
    windows.iter().any(|w| w.id == id && !full(w))
        && !windows.iter().any(|w| full(w) && !models_chain::is_scoped(&w.id))
}

/// The logins whose rest (theirs, or one of their models') ended after `after` and by `now`.
pub fn ended_between(store: &Store, after: i64, now: i64) -> Vec<String> {
    let ended = |r: &Rest| r.until > after && r.until <= now;
    let own = all(store).filter(|(_, r)| ended(r)).map(|(login, _)| login);
    let models = model::all(store).into_iter().filter(|(_, r)| ended(r)).map(|(login, _)| login);
    let mut logins: Vec<String> = own.chain(models).collect();
    logins.sort();
    logins.dedup();
    logins
}

/// When the usage limit of `backend`'s login (`login_profile`'s, or the default one's) resets, from the windows it
/// last reported (`usage`): the latest reset of a window that is used up. Only the whole login's windows count, and
/// `family`'s own one (the model the login would run): another model's weekly limit doesn't hold the login back.
/// `None` when none is, or none said when.
pub fn reset_time(
    usage: &Usage,
    backend: &str,
    login_profile: Option<&str>,
    family: Option<Family>,
    now: i64,
) -> Option<i64> {
    used_up(usage.windows(backend, login_profile)?, family, now).map(|(_, resets)| resets)
}

/// The window that `reset_time` goes by, with its reset.
fn used_up(windows: &[Window], family: Option<Family>, now: i64) -> Option<(&Window, i64)> {
    let own = family.and_then(Family::scoped_window);
    let holds = |id: &str| !models_chain::is_scoped(id) || Some(id) == own;
    windows
        .iter()
        .filter(|w| w.percent >= USED_UP && holds(&w.id))
        .filter_map(|w| Some((w, w.resets_at.filter(|t| *t > now)?)))
        .max_by_key(|(_, resets)| *resets)
}

/// Agent `backend`'s accounts on one login (`login_profile`'s, or the computer's own, which a command of its own
/// runs on too) whose last rest was for being signed out.
pub fn signed_out(store: &Store, backend: &str, login_profile: Option<&str>) -> Vec<String> {
    // The prefix also finds agents whose name starts with `backend`'s.
    store
        .kv_prefix(&key(backend))
        .iter()
        .filter_map(|k| k.strip_prefix(PREFIX))
        .filter(|a| login::backend_of(a) == backend && login::login_profile(a) == login_profile)
        .filter(|a| saved(store, a).is_some_and(|r| r.reason == Reason::SignedOut))
        .map(str::to_owned)
        .collect()
}

/// The network, down since `since`, is back: the rests it caused end (an overload or a start failure from about then;
/// a network failure reads as either), a login's or one of its models'. The login of each, in order: one twice where
/// two of its models rested.
pub fn end_outage(store: &Store, since: i64) -> Vec<String> {
    let now = crate::store::now_ms();
    // A signed-out rest stays: a sign-in ends it (`signed_in`).
    let caused = |r: &Rest| {
        let network = r.reason.may_be_network() && r.reason != Reason::SignedOut;
        network && r.until > now && r.since >= since - OUTAGE_LEAD
    };
    let own: Vec<String> = all(store).filter(|(_, r)| caused(r)).map(|(login, _)| login).collect();
    let models = model::clear_where(store, |_, r| caused(r));
    let mut logins: Vec<String> = own.into_iter().filter(|login| clear(store, login)).chain(models).collect();
    logins.sort();
    logins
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
    use super::flap::{FLAP, MAX_REST};
    use super::*;

    #[test]
    fn the_network_coming_back_ends_only_the_rests_it_caused() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let now = crate::store::now_ms();
        record(&store, "claude", Reason::Overloaded, now - 10_000, None);
        record(&store, "gemini", Reason::NotStarting, now - MINUTE, None);
        record(&store, "codex", Reason::UsageLimit, now - MINUTE, Some(now + 60 * MINUTE));
        let long_before = Rest {
            until: now + MINUTE,
            reason: Reason::Overloaded,
            failures: 4,
            since: now - 50 * MINUTE,
            flapped: false,
            window: None,
        };
        save(&store, &key("qwen"), &long_before);
        for (model, reason) in [
            ("gateway/glm", Reason::Overloaded),
            ("gateway/qwen", Reason::Overloaded),
            ("gateway/used-up", Reason::UsageLimit),
        ] {
            record_model(&store, "opencode", model, reason, now - 10_000, None);
        }
        let ended = end_outage(&store, now - 2 * MINUTE);
        let each = ["claude", "gemini", "opencode", "opencode"];
        assert_eq!(ended, each, "one per rest; a usage limit stays, and so does a rest from long before");
        assert!(get(&store, "claude", now).is_none());
        assert!(get(&store, "codex", now).is_some());
        let models: Vec<String> = model_rests(&store, "opencode", now).into_iter().map(|(model, _)| model).collect();
        assert_eq!(models, ["gateway/used-up"], "one model's rest ends as its login's would");
    }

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
        let usage = |store: &Store, login: &str, model: &str, resets| {
            record_model(store, login, model, Reason::UsageLimit, 1_000, resets).expect("rests")
        };
        let rest = usage(&store, "claude", "opus", Some(5_000_000));
        assert_eq!((rest.until, rest.reason), (5_000_000, Reason::UsageLimit));
        assert_eq!(usage(&store, "claude", "fable", None).until, 1_000 + UNKNOWN_RESET);
        assert_eq!(model_resting(&store, "claude", "opus", 4_999_999).map(|r| r.until), Some(5_000_000));
        assert_eq!(model_resting(&store, "claude", "opus", 5_000_000), None, "over at the reset");
        assert_eq!(model_resting(&store, "claude", "sonnet", 1_000), None);
        assert_eq!(get(&store, "claude", 1_000), None, "the login itself isn't resting");
        assert!(!returning(&store, "claude", 6_000_000), "a model's rest isn't the login's");
        let mut models: Vec<_> = model_rests(&store, "claude", 2_000).into_iter().map(|(m, _)| m).collect();
        models.sort();
        assert_eq!(models, ["fable", "opus"]);
        let profile = login::key("claude", None, Some("a1"));
        assert!(model_rests(&store, &profile, 2_000).is_empty(), "another login's models still answer");

        record_model(&store, &profile, "opus", Reason::UsageLimit, 0, None);
        record(&store, &profile, Reason::SignedOut, 0, None);
        assert_eq!(
            signed_out(&store, "claude", Some("a1")),
            std::slice::from_ref(&profile),
            "a model's rest isn't a sign-out"
        );
        assert!(signed_out(&store, "claude", None).is_empty(), "nor another login's");
        record_model(&store, &profile, "gateway/glm", Reason::ProviderAuth, 0, None);
        assert_eq!(clear_refused(&store, |l| l == "claude"), Vec::<String>::new(), "another login signed in");
        assert_eq!(clear_refused(&store, |l| l == profile), std::slice::from_ref(&profile));
        assert!(model_resting(&store, &profile, "gateway/glm", 1).is_none(), "its provider may have its key now");
        assert!(clear(&store, &profile));
        assert!(model_resting(&store, &profile, "opus", 1).is_some(), "answering on another model keeps it");

        // Any agent's model, by its id (dots and all), backs off like a login.
        let rests: Vec<i64> = (0..2)
            .filter_map(|_| record_model(&store, "codex", "gpt-5.5", Reason::RateLimited, 0, None))
            .map(|r| r.until)
            .collect();
        assert_eq!(rests, [MINUTE, 5 * MINUTE]);
        assert_eq!(model_rests(&store, "codex", 0).into_iter().map(|(m, _)| m).collect::<Vec<_>>(), ["gpt-5.5"]);
        assert_eq!(ended_between(&store, 0, 5 * MINUTE), ["codex"], "a model id's dots aren't its login's");
        assert_eq!(
            record_model(&store, "codex", "o3", Reason::ModelMissing, 0, None),
            None,
            "a missing model doesn't rest"
        );
        assert_eq!(
            (model_key("claude", None), model_key("claude", Some("claude-sonnet-4-5"))),
            ("opus".into(), "sonnet".into())
        );
        assert_eq!(
            (model_key("codex", Some("default")), model_key("codex", Some("o3"))),
            ("default".into(), "o3".into())
        );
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
        let full = Window::new("seven_day", "Weekly", 100.0, Some(5 * UNKNOWN_RESET));
        usage.land_for_test("claude", vec![full]);
        assert_eq!(retime(&store, &usage, 1), ["claude".to_owned()]);
        assert_eq!(get(&store, "claude", 1).map(|r| r.until), Some(5 * UNKNOWN_RESET));
        assert!(retime(&store, &usage, 1).is_empty(), "already on it");
        assert_eq!(get(&store, "codex", 1).map(|r| r.until), Some(MINUTE), "only a usage limit's rest");
    }

    #[test]
    fn a_limit_the_provider_resets_early_ends_its_rest() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let window = |id: &str, percent, resets| Window::new(id, id, percent, resets);
        let (reset, next_reset) = (100 * UNKNOWN_RESET, 200 * UNKNOWN_RESET);
        let mut usage = Usage::default();
        record(&store, "codex", Reason::UsageLimit, 1_000, Some(reset));
        usage.land_for_test("codex", vec![window("seven_day", 100.0, Some(reset))]);
        assert!(retime(&store, &usage, 2_000).is_empty(), "used up until the reset it already rests to");

        // A reading that doesn't bring that window, or says it is used up without a reset, tells nothing new.
        usage.land_for_test("codex", vec![window("five_hour", 10.0, Some(reset))]);
        assert!(retime(&store, &usage, 3_000).is_empty(), "the window isn't in it");
        usage.land_for_test("codex", vec![window("seven_day", 100.0, None)]);
        assert!(retime(&store, &usage, 3_000).is_empty(), "still used up");
        assert_eq!(get(&store, "codex", 3_000).map(|r| r.until), Some(reset));

        usage.land_for_test("codex", vec![window("seven_day", 10.0, Some(next_reset))]);
        assert_eq!(retime(&store, &usage, 4_000), ["codex".to_owned()]);
        assert_eq!(get(&store, "codex", 4_000), None, "the next turn tries it again");
        assert!(returning(&store, "codex", 4_000), "failing again at once is still a flap");
        assert!(retime(&store, &usage, 5_000).is_empty(), "ended once");
    }

    #[test]
    fn a_limit_no_window_shows_keeps_its_rest() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let mut usage = Usage::default();
        record(&store, "codex", Reason::UsageLimit, 1_000, Some(9 * UNKNOWN_RESET));
        let room = Window::new("seven_day", "Weekly", 40.0, Some(20 * UNKNOWN_RESET));
        usage.land_for_test("codex", vec![room]);
        assert!(retime(&store, &usage, 2_000).is_empty(), "the agent refused with room in every window it reports");
        assert_eq!(get(&store, "codex", 2_000).map(|r| r.until), Some(9 * UNKNOWN_RESET));
    }

    #[test]
    fn one_models_weekly_limit_doesnt_hold_the_login_back() {
        let mut usage = Usage::default();
        let fable = Window::new("seven_day_fable", "Weekly · Fable", 100.0, Some(9 * UNKNOWN_RESET));
        let five_hour = |percent| Window::new("five_hour", "5-hour", percent, Some(UNKNOWN_RESET));
        usage.land_for_test("claude", vec![five_hour(40.0), fable.clone()]);
        assert_eq!(reset_time(&usage, "claude", None, None, 1), None, "the login has room");
        assert_eq!(reset_time(&usage, "claude", None, Some(Family::Opus), 1), None, "Opus still answers");
        assert_eq!(reset_time(&usage, "claude", None, Some(Family::Fable), 1), Some(9 * UNKNOWN_RESET));
        usage.land_for_test("claude", vec![five_hour(100.0), fable]);
        assert_eq!(reset_time(&usage, "claude", None, None, 1), Some(UNKNOWN_RESET), "the login's own window");

        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        record(&store, "claude", Reason::UsageLimit, 0, Some(UNKNOWN_RESET));
        assert!(retime(&store, &usage, 1).is_empty(), "a model's week doesn't stretch the login's rest");
    }
}
