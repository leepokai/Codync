//! The palette's "Delete old threads": how many days after it last ended a thread is deleted, 30 until the user
//! chooses (`setThreadKeepDays`, kept by the host for every app; [older threads](../../../../docs/features/work.md#older-threads)).
//! Each choice is a row of its own, so nothing is sent but the one picked.

use std::borrow::Cow;

use serde_json::{Value, json};

use super::super::l10n::tr;
use super::{Action, After, App};

/// What keeping threads this long is called.
fn keep_name(days: u32) -> Cow<'static, str> {
    if days == 0 { "Keep forever".into() } else { format!("After {days} days").into() }
}

/// The choice a palette row makes; none for a row that isn't one choice of a setting.
fn choice(action: Action) -> Option<Cow<'static, str>> {
    match action {
        Action::ThreadKeep(days) => Some(keep_name(days)),
        Action::NotifyLevel(level) => Some(super::notify_level::name(level).into()),
        Action::Appearance(mode) => Some(mode.name().into()),
        _ => None,
    }
}

/// A palette row's words: its label, and for a row that is one choice of a setting, that choice.
pub fn palette_label(label: &str, action: Action) -> Cow<'_, str> {
    match choice(action) {
        Some(choice) => format!("{}: {}", tr(label), tr(&choice)).into(),
        None => tr(label),
    }
}

/// The same in English, which finds the row in every language.
pub(super) fn palette_english(label: &str, action: Action) -> Cow<'_, str> {
    match choice(action) {
        Some(choice) => format!("{label}: {choice}").into(),
        None => label.into(),
    }
}

impl App {
    /// Sets the picked choice; nothing before the `hello` says where it stands (or from a host without it).
    pub(super) fn set_thread_keep(&mut self, days: u32) {
        if self.thread_keep_days.is_some() {
            self.call("setThreadKeepDays", json!({"days": days}), After::ThreadKeep);
        }
    }

    pub(super) fn thread_keep_set(&mut self, v: &Value) {
        self.thread_keep_days = days(&v["days"]);
        let kept = self.thread_keep_days.map(keep_name).unwrap_or_default();
        let shown = format!("{}: {}", tr("Delete old threads"), tr(&kept));
        self.flash(&shown);
    }
}

/// `hello.threadKeepDays` or the event's `days`.
pub(super) fn days(v: &Value) -> Option<u32> {
    v.as_u64().and_then(|d| u32::try_from(d).ok())
}

#[cfg(test)]
mod tests {
    use super::super::ACTIONS;
    use super::*;
    use crate::tui::{appearance::Appearance, l10n::set_language};

    #[test]
    fn a_row_that_is_a_choice_names_it_in_the_terminals_language() {
        set_language("zh-Hant");
        assert_eq!(palette_label("Appearance", Action::Appearance(Appearance::Dark)), "外觀: 深色");
    }

    #[test]
    fn the_palette_offers_each_choice_as_its_own_row() {
        let offered: Vec<u32> = ACTIONS
            .iter()
            .filter_map(|(_, _, a)| if let Action::ThreadKeep(d) = a { Some(*d) } else { None })
            .collect();
        assert_eq!(offered, [0, 7, 30, 90], "never first, as the apps' menus");
        assert!(palette_label("", Action::ThreadKeep(30)).contains("30"));
        assert_eq!(days(&json!(30)), Some(30));
        assert_eq!(days(&Value::Null), None);
    }
}
