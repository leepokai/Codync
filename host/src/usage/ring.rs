//! The plan window a thread's header ring shows (`work[].plan`): how much of its plan the account the thread runs on
//! has used. The weekly window, the one Claude's apps lead with and the one that changes slowly enough to read at a
//! glance; but once another window that holds the thread back (the 5-hour one, the model's own week) is past
//! [`NEAR_PERCENT`] and fuller than the week, that one, since it is what will stop the thread first.

use super::{Checked, Usage, Window, running};
use serde::{Deserialize, Serialize};

/// Past this the ring turns amber: a look, not a brake (the brakes go by the percents each bot sets).
const NEAR_PERCENT: f64 = 75.0;

/// How close the ring's window is to its limit, which its color follows: ink, amber, coral.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Room left.
    Low,
    /// Past [`NEAR_PERCENT`].
    Near,
    /// Used up: the thread can't run on it until it resets.
    Exhausted,
}

/// The ring of one thread: its window, the whole percent used, and whether the reading is current.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Ring {
    /// The window's id (`seven_day`, `five_hour`, `seven_day_opus`, Codex's `secondary`…).
    pub id: String,
    /// Its name as the Usage tab shows it ("Weekly", "5-hour", "Weekly Opus").
    pub label: String,
    /// Whole percent used, 0 to 100.
    pub percent: u8,
    pub level: Level,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<i64>,
    /// The agent's checks fail since its last reading, which this is: the Usage tab's "Out of date".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub out_of_date: bool,
}

/// Whether `w` is a plan's whole week: Claude's `seven_day`, Gemini's `weekly`/`weekly_all`, Antigravity's week of the
/// limit Claude and GPT models share (`claude_seven_day`; its Gemini week is `seven_day`), Codex's window that lasts a
/// week (named by its length, either `primary` or `secondary`). A model's own week is not the whole plan's.
fn weekly(w: &Window) -> bool {
    matches!(w.id.as_str(), "seven_day" | "claude_seven_day" | "weekly" | "weekly_all") || w.label == "Weekly"
}

impl Usage {
    /// The ring of a thread running `model` on `backend`'s login `profile` (none: the default one), at `now`; none
    /// when the computer has no reading of that login's plan, none that is a limit still running, or the user turned
    /// the agent's usage off (as the Usage tab and the thread's Usage sheet then show none of it).
    pub fn ring(&self, backend: &str, profile: Option<&str>, model: &str, now: i64) -> Option<Ring> {
        if self.hidden(codync_agent::backends::agent_id(backend)) {
            return None;
        }
        let (windows, checked) = self.plan_for(backend, profile, model)?;
        ring_of(&windows, checked, now)
    }
}

fn ring_of(windows: &[Window], checked: Checked, now: i64) -> Option<Ring> {
    let limits: Vec<&Window> = windows.iter().filter(|w| running(w, now)).collect();
    let tightest = limits.iter().copied().max_by(|a, b| a.percent.total_cmp(&b.percent))?;
    let week = limits.iter().copied().find(|w| weekly(w));
    let shown = match week {
        Some(week) if !(tightest.percent > NEAR_PERCENT && tightest.percent > week.percent) => week,
        _ => tightest,
    };
    let percent = shown.percent.clamp(0.0, 100.0);
    let level = if percent >= 100.0 {
        Level::Exhausted
    } else if percent > NEAR_PERCENT {
        Level::Near
    } else {
        Level::Low
    };
    Some(Ring {
        id: shown.id.clone(),
        label: shown.label.clone(),
        // Floor, so the ring reads 100 only once the window is used up.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=100 above")]
        percent: percent.floor() as u8,
        level,
        resets_at: shown.resets_at,
        out_of_date: checked.failed_at.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000;
    const CURRENT: Checked = Checked { updated_at: 900, failed_at: None, complete: true };

    fn w(id: &str, label: &str, percent: f64) -> Window {
        Window::new(id, label, percent, Some(NOW + 10_000))
    }

    fn shown(windows: &[Window]) -> Option<(String, u8, Level)> {
        ring_of(windows, CURRENT, NOW).map(|r| (r.id, r.percent, r.level))
    }

    #[test]
    fn the_week_leads_until_another_window_is_fuller_past_the_headroom() {
        let five = |p| w("five_hour", "5-hour", p);
        let week = w("seven_day", "Weekly", 42.4);
        assert_eq!(shown(&[five(60.0), week.clone()]), Some(("seven_day".into(), 42, Level::Low)), "calm: the week");
        assert_eq!(
            shown(&[five(90.0), week.clone()]),
            Some(("five_hour".into(), 90, Level::Near)),
            "what stops it next"
        );
        let full_week = w("seven_day", "Weekly", 95.0);
        assert_eq!(shown(&[five(90.0), full_week]).map(|s| s.0), Some("seven_day".into()), "the week is fuller still");
        assert_eq!(shown(&[five(100.0), week]), Some(("five_hour".into(), 100, Level::Exhausted)));
    }

    #[test]
    fn codex_names_its_week_by_length_and_an_agent_without_one_shows_its_tightest() {
        let codex = [w("primary", "5-hour", 12.0), w("secondary", "Weekly", 21.0)];
        assert_eq!(shown(&codex).map(|s| s.0), Some("secondary".into()));
        let antigravity = [w("claude_five_hour", "Claude 5h", 60.0), w("claude_seven_day", "Claude 7d", 20.0)];
        assert_eq!(shown(&antigravity).map(|s| s.0), Some("claude_seven_day".into()), "Antigravity's Claude week");
        assert_eq!(
            shown(&[w("monthly", "Monthly", 30.0), w("daily", "Daily", 50.0)]).map(|s| s.0),
            Some("daily".into())
        );
    }

    #[test]
    fn notes_reset_windows_and_no_reading_show_no_ring() {
        assert_eq!(shown(&[Window::note("today", "Today", "1.2M tokens")]), None, "a note is not a limit");
        let reset = Window::new("seven_day", "Weekly", 99.0, Some(NOW - 1));
        assert_eq!(shown(&[reset]), None, "a window that reset since says nothing");
        assert_eq!(shown(&[]), None);
    }

    #[test]
    fn a_reading_whose_checks_fail_is_out_of_date() {
        let failing = Checked { updated_at: 900, failed_at: Some(950), complete: true };
        let ring = ring_of(&[w("seven_day", "Weekly", 10.0)], failing, NOW).expect("still shown");
        assert!(ring.out_of_date);
        assert!(!ring_of(&[w("seven_day", "Weekly", 10.0)], CURRENT, NOW).expect("shown").out_of_date);
    }

    #[test]
    fn a_models_own_week_counts_only_for_that_model() {
        let mut usage = Usage::default();
        let windows = vec![w("seven_day", "Weekly", 20.0), w("seven_day_opus", "Weekly Opus", 90.0)];
        super::super::tests::land(&mut usage, "claude", "claude", None, super::super::Reading::All(windows));
        let id = |model| usage.ring("claude", None, model, NOW).map(|r| r.id);
        assert_eq!(id("claude-opus-4-5"), Some("seven_day_opus".into()), "on Opus, its own full week");
        assert_eq!(id("sonnet"), Some("seven_day".into()));
        assert_eq!(usage.ring("codex", None, "", NOW), None, "no reading of that agent");
    }
}
