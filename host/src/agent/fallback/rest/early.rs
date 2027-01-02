//! A usage limit the provider resets before its time (#1873). New turns pass over a resting login, so nothing would find
//! out until the time the limit had named, days after the usage was back.
//!
//! A check of the login tells (`Check`): one of its windows was used up while it rested, and now has room again. Two
//! things don't tell. A limit no window showed: the agent refused with room in all of them, so room says nothing about
//! it. And a reading that isn't a check (Claude Code's status line): it repeats what its session last heard, which may be
//! from before the limit.

use super::{Reason, Rest, USED_UP, all, holds_login, key, login, model, save};
use crate::store::Store;
use crate::usage::{Usage, Window};
use codync_agent::models_chain::Family;
use serde::{Deserialize, Serialize};

/// Used less than this, a window has room again. Not just less than `USED_UP`: one that slides (OpenCode Go's 5-hour
/// one) frees a little at a time, and the next turn would run into the limit again.
const ROOM: f64 = 90.0;

/// The window a check saw used up while a login, or one model on it, rested (`rest_window.<the rest's key>`): what the
/// rest that began at `since` is for.
#[derive(Serialize, Deserialize)]
struct UsedUp {
    since: i64,
    window: String,
}

/// A check of one login that just landed.
pub struct Check<'a> {
    /// Its agent (a harness id) and login profile (none: the computer's own login).
    pub agent: &'a str,
    pub login_profile: Option<&'a str>,
    /// When it was asked. A rest that began since is for a limit it may not have seen.
    pub asked: i64,
    /// Every window the login has.
    pub windows: &'a [Window],
    /// What was known of them until now.
    pub before: &'a [Window],
}

impl Check<'_> {
    /// Ends the login's rest, and its models' ones, whose limit this check shows was reset early. They are over at `now`
    /// as if their time had come, so going back is noted as after any other (`flap`). The logins, each once.
    pub fn end_rests(&self, store: &Store, now: i64) -> Vec<String> {
        let mut ended = Vec::new();
        for (login, rest) in all(store).filter(|(login, _)| self.is_of(login)) {
            // One model's window counts when the login rests until it resets: no other model was left to try.
            let holds = |w: &Window| holds_login(rest.family, &w.id);
            if self.ends(store, &key(&login), rest, holds, now) {
                ended.push(login);
            }
        }
        for (login, model, rest) in model::all(store).into_iter().filter(|(login, ..)| self.is_of(login)) {
            let own = Family::of(self.agent, Some(&model)).and_then(Family::scoped_window);
            if self.ends(store, &model::key(&login, &model), rest, |w| Some(w.id.as_str()) == own, now) {
                ended.push(login);
            }
        }
        ended.sort();
        ended.dedup();
        ended
    }

    fn is_of(&self, login: &str) -> bool {
        codync_agent::backends::agent_id(login::backend_of(login)) == self.agent
            && login::login_profile(login) == self.login_profile
    }

    /// Ends `rest`, kept at `key`, when the window its limit showed in has room now, and says so. Else that window is
    /// kept beside it, so a check after a host restart still knows. `holds`: the windows it can be for.
    fn ends(&self, store: &Store, key: &str, rest: Rest, holds: impl Fn(&Window) -> bool, now: i64) -> bool {
        if rest.reason != Reason::UsageLimit || rest.until <= now || rest.since >= self.asked {
            return false;
        }
        // One that reset before the login began to rest isn't what it rests for.
        let running = |w: &Window| w.resets_at.is_none_or(|at| at > rest.since);
        let used_up = |windows: &[Window]| {
            let full = windows.iter().filter(|w| w.percent >= USED_UP && running(w) && holds(w));
            full.max_by_key(|w| w.resets_at).map(|w| w.id.clone())
        };
        let kept_at = format!("rest_window.{key}");
        let kept = store.kv_get_json::<UsedUp>(&kept_at).filter(|k| k.since == rest.since).map(|k| k.window);
        let limit = used_up(self.windows).or_else(|| kept.clone()).or_else(|| used_up(self.before));
        let Some(limit) = limit else { return false };
        let reset = self.windows.iter().any(|w| w.id == limit && w.percent < ROOM);
        if reset {
            save(store, key, &Rest { until: now, ..rest });
        } else if kept.as_ref() != Some(&limit) {
            save(store, &kept_at, &UsedUp { since: rest.since, window: limit });
        }
        reset
    }
}

/// Whether every window that holds `family` back on `backend`'s login (`login_profile`'s, or the default one's) had room
/// when it was last read, and there is one.
pub fn has_room(usage: &Usage, backend: &str, login_profile: Option<&str>, family: Option<Family>) -> bool {
    let holds = |w: &&Window| w.text.is_none() && holds_login(family, &w.id);
    let mut windows = usage.windows(backend, login_profile).unwrap_or_default().iter().filter(holds).peekable();
    windows.peek().is_some() && windows.all(|w| w.percent < ROOM)
}

#[cfg(test)]
mod tests {
    use super::super::{get, model_resting, record, record_model, returning};
    use super::*;

    const DAY: i64 = 24 * 60 * 60_000;
    /// When the limits below were hit, and the reset they named.
    const HIT: i64 = DAY;
    const NAMED: i64 = 7 * DAY;

    fn store() -> Store {
        Store::open(std::path::Path::new(":memory:")).expect("a store")
    }

    fn window(id: &str, percent: f64) -> Window {
        Window::new(id, id, percent, Some(NAMED))
    }

    /// `agent`'s own login, checked at `asked` and read then: the logins whose rest that ended.
    fn check(store: &Store, agent: &str, asked: i64, windows: &[Window], before: &[Window]) -> Vec<String> {
        Check { agent, login_profile: None, asked, windows, before }.end_rests(store, asked)
    }

    #[test]
    fn a_window_used_up_while_the_login_rested_ends_the_rest_once_it_has_room() {
        let store = store();
        record(&store, "codex", Reason::UsageLimit, HIT, Some(NAMED)).expect("rests");
        let used_up = [window("weekly", 100.0)];
        assert_eq!(check(&store, "codex", HIT + 1, &used_up, &[]), [] as [&str; 0], "still used up");
        // The host started again since, and knows no window: what the rest is for is kept with it.
        let given_back = [Window::new("weekly", "Weekly", 10.0, Some(NAMED + 3 * DAY))];
        assert_eq!(check(&store, "codex", 2 * DAY, &given_back, &[]), ["codex"]);
        assert_eq!(get(&store, "codex", 2 * DAY), None, "the next turn tries it");
        assert!(returning(&store, "codex", 2 * DAY), "failing again at once still counts as a flap");
        assert_eq!(check(&store, "codex", 2 * DAY + 1, &given_back, &[]), [] as [&str; 0], "over once");
    }

    #[test]
    fn a_reading_that_does_not_show_the_reset_leaves_the_rest() {
        let store = store();
        record(&store, "codex", Reason::UsageLimit, HIT, Some(NAMED)).expect("rests");
        let used_up = [window("weekly", 100.0)];
        let room = [window("weekly", 10.0)];
        assert_eq!(check(&store, "codex", HIT, &room, &used_up), [] as [&str; 0], "asked before the limit was hit");
        for (windows, why) in [
            (vec![window("weekly", 95.0)], "a sliding window freed a little"),
            (vec![window("five_hour", 10.0)], "it isn't there: the check misread it, or failed"),
            (vec![window("weekly", 10.0), window("five_hour", 100.0)], "another one is used up"),
        ] {
            assert_eq!(check(&store, "codex", 2 * DAY, &windows, &used_up), [] as [&str; 0], "{why}");
        }
        assert_eq!(get(&store, "codex", 2 * DAY).map(|r| r.until), Some(NAMED));

        record(&store, "kimi", Reason::UsageLimit, HIT, Some(NAMED)).expect("rests");
        assert_eq!(check(&store, "kimi", 2 * DAY, &room, &room), [] as [&str; 0], "no window ever showed its limit");
        let last_week = [Window::new("weekly", "Weekly", 100.0, Some(HIT - 1))];
        assert_eq!(check(&store, "kimi", 2 * DAY, &room, &last_week), [] as [&str; 0], "used up a period ago");
        record(&store, "grok", Reason::Overloaded, HIT, None).expect("rests");
        assert_eq!(check(&store, "grok", HIT + 1, &room, &used_up), [] as [&str; 0], "it isn't out of usage");
    }

    #[test]
    fn a_check_tells_only_of_its_own_login() {
        let store = store();
        let work = login::key("codex", None, Some("work"));
        for login in ["codex", work.as_str()] {
            record(&store, login, Reason::UsageLimit, HIT, Some(NAMED)).expect("rests");
        }
        let (used_up, room) = ([window("weekly", 100.0)], [window("weekly", 10.0)]);
        let on_work =
            Check { agent: "codex", login_profile: Some("work"), asked: 2 * DAY, windows: &room, before: &used_up };
        assert_eq!(on_work.end_rests(&store, 2 * DAY), [work]);
        assert!(get(&store, "codex", 2 * DAY).is_some(), "the computer's own login is still out of usage");
    }

    #[test]
    fn a_models_own_week_reset_early_ends_what_rests_for_it() {
        let store = store();
        record_model(&store, "claude", "opus", Reason::UsageLimit, HIT, Some(NAMED)).expect("rests");
        let before = [window("seven_day", 60.0), window("seven_day_opus", 100.0)];
        // Another limit of the login says nothing about Opus's.
        let login_used_up = [window("seven_day", 100.0), window("seven_day_opus", 0.0)];
        assert_eq!(check(&store, "claude", 2 * DAY, &login_used_up, &before), ["claude"]);
        assert_eq!(model_resting(&store, "claude", "opus", 2 * DAY), None);
    }

    #[test]
    fn only_sonnets_reset_releases_a_login_waiting_for_sonnet() {
        // Sonnet has no model after it to go on with, so its week rests the login.
        for reset in [Some(NAMED), Some(NAMED - 60_000), None] {
            let store = store();
            super::super::record_for(&store, "claude", Reason::UsageLimit, HIT, Some(NAMED), Some(Family::Sonnet))
                .expect("rests");
            let opus = window("seven_day_opus", 100.0);
            let sonnet = Window::new("seven_day_sonnet", "Weekly", 100.0, reset);
            let before = [opus.clone(), sonnet.clone()];
            let opus_back = [window("seven_day_opus", 0.0), sonnet];
            assert_eq!(check(&store, "claude", HIT + 1, &opus_back, &before), [] as [&str; 0]);
            let sonnet_back = [opus, window("seven_day_sonnet", 0.0)];
            assert_eq!(check(&store, "claude", 2 * DAY, &sonnet_back, &[]), ["claude"]);
        }
    }

    #[test]
    fn the_login_waits_until_sonnets_reset_even_if_opus_resets_later() {
        let store = store();
        super::super::record_for(&store, "claude", Reason::UsageLimit, HIT, None, Some(Family::Sonnet)).expect("rests");
        let mut usage = Usage::default();
        usage.land_for_test(
            "claude",
            vec![window("seven_day_opus", 100.0), Window::new("seven_day_sonnet", "Weekly", 100.0, Some(NAMED - DAY))],
        );
        super::super::retime(&store, &usage, HIT + 1);
        assert_eq!(get(&store, "claude", HIT + 1).map(|r| r.until), Some(NAMED - DAY));
    }

    #[tokio::test]
    async fn a_manual_return_counts_as_missed_only_while_resting_with_room() {
        use crate::agent::fallback::rests_with_room;
        let hub = crate::chat::calls::context::tests::hub();
        let bot = serde_json::from_value(serde_json::json!({"id":"b", "name":"b", "backend":"claude"})).unwrap();
        hub.claude_usage_for_test(10.0);
        assert!(!rests_with_room(&hub, &bot));
        record(&hub.store, "claude", Reason::UsageLimit, crate::store::now_ms(), None).expect("rests");
        assert!(rests_with_room(&hub, &bot));
        hub.claude_usage_for_test(100.0);
        assert!(!rests_with_room(&hub, &bot));
    }
}
