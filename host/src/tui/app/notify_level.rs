//! Notifications in the terminal: the palette's level rows (kept by this terminal, `choice`), the bot form's own
//! level, and the toast for each of the host's `alert` events that level sounds for
//! ([levels](../../../../docs/design/push-and-live-activity.md#levels)).

use std::borrow::Cow;

use serde_json::Value;

use super::super::choice;
use super::super::l10n::tr;
use super::App;
use crate::analytics::reported::{LevelPick, Reported};
use crate::store::NotificationLevel;

/// The saved level's file under `data_dir()`.
const CHOICE: &str = "notification-level";

/// Everything, until the user picks: a terminal open beside the work always toasted.
pub(super) fn saved() -> LevelPick {
    choice::read(CHOICE).and_then(|v| serde_json::from_value(v.trim().into()).ok()).unwrap_or(LevelPick::All)
}

const fn name(level: LevelPick) -> &'static str {
    match level {
        LevelPick::Off => "Off",
        LevelPick::All => "All",
        LevelPick::Important => "Important",
        LevelPick::Needed => "Only when needed",
    }
}

/// What picking a level says it does.
const fn detail(level: LevelPick) -> &'static str {
    match level {
        LevelPick::Off => "No alerts on this computer",
        LevelPick::All => "Every reply and report",
        LevelPick::Important => "Results you're waiting for, and what needs you",
        LevelPick::Needed => "Only questions, approvals and errors",
    }
}

/// A palette row's words, from the phrases the apps translate.
pub(super) fn palette_label(level: LevelPick) -> Cow<'static, str> {
    Cow::Owned(format!("{}: {}", tr("Notifications"), tr(name(level))))
}

/// The bot form's choice after `level` (`None`: follow each device), stepping by `d`.
pub(super) fn step(level: Option<NotificationLevel>, d: isize) -> Option<NotificationLevel> {
    const ORDER: [Option<NotificationLevel>; 4] =
        [None, Some(NotificationLevel::All), Some(NotificationLevel::Important), Some(NotificationLevel::Needed)];
    let at = ORDER.iter().position(|l| *l == level).unwrap_or(0);
    ORDER[super::cycle(at, d, ORDER.len())]
}

pub(in crate::tui) const fn bot_level_name(level: Option<NotificationLevel>) -> &'static str {
    match level {
        None => "Follow device",
        Some(NotificationLevel::All) => "All",
        Some(NotificationLevel::Important) => "Important",
        Some(NotificationLevel::Needed) => "Only when needed",
    }
}

/// Whether this terminal's `level` toasts an alert: the host names the levels that sound for it.
fn toasts(level: LevelPick, rings: &Value) -> bool {
    level != LevelPick::Off
        && rings.as_array().is_none_or(|rings| serde_json::to_value(level).is_ok_and(|level| rings.contains(&level)))
}

impl App {
    pub(super) fn pick_notification_level(&mut self, level: LevelPick) {
        match serde_json::to_value(level)
            .map_err(std::io::Error::from)
            .and_then(|v| choice::write(CHOICE, v.as_str().unwrap_or_default()))
        {
            Ok(()) => {
                self.notification_level = level;
                self.track(Reported::NotificationLevelSet { level });
                self.flash(&format!("{} — {}", palette_label(level), tr(detail(level))));
            }
            Err(error) => self.flash(&format!("Couldn't save notifications: {error}")),
        }
    }

    /// The host's `alert` event, toasted unless that conversation is on screen.
    pub(super) fn on_alert(&mut self, alert: &Value) {
        if !toasts(self.notification_level, &alert["rings"]) {
            return;
        }
        let bot = alert["botId"].as_str().unwrap_or_default();
        if self.selected.as_deref() == Some(bot) && self.chat_visible() && self.term_focused {
            return;
        }
        let title = alert["title"].as_str().unwrap_or_default();
        let name = if alert["workflowId"].is_string() && !title.is_empty() {
            title
        } else {
            self.bots.get(bot).map_or(title, |b| b.name.as_str())
        };
        match alert["kind"].as_str() {
            Some("needsInput") => self.toast(format!("{name} needs you"), true),
            Some("done") => self.toast(format!("{name} is done"), false),
            Some("failed") => self.toast(format!("{name} hit an error"), true),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_terminal_toasts_what_its_level_sounds_for() {
        let rings = json!(["all"]);
        assert!(toasts(LevelPick::All, &rings));
        assert!(!toasts(LevelPick::Important, &rings));
        assert!(!toasts(LevelPick::Off, &rings));
        assert!(toasts(LevelPick::Needed, &Value::Null), "a host from before levels names none");
    }
}
