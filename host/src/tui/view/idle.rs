//! How the bot form shows *Compact while idle*'s time and size: the value, and under it why the recommended one is or
//! what the user's own costs.

use codync_mem::compaction::{Sizes, Threshold};

use super::super::app::{IdleChoices, IdlePart};
use crate::tui::l10n::{fill, tr};

/// `part`'s value: "Recommended · 55 minutes", or the user's own.
pub(super) fn value(choices: &IdleChoices, part: IdlePart) -> String {
    let recommended = |value: &str| fill(&tr("Recommended · {value}"), &[("value", value)]);
    match (part, choices.own(part)) {
        (IdlePart::Time, None) => recommended(&tr(&choices.advice.time.text)),
        (IdlePart::Time, Some(minutes)) => minutes_label(minutes),
        (IdlePart::Size, None) => match choices.advice.size.tokens {
            Some(tokens) => recommended(&size_label(tokens)),
            None => tr("Recommended").into_owned(),
        },
        (IdlePart::Size, Some(tokens)) => size_label(tokens),
    }
}

/// Under `part`'s field: the reason for the recommended one, or what the user's own costs; then what can be typed.
pub(super) fn help(choices: &IdleChoices, part: IdlePart, sizes: Option<&Sizes>) -> String {
    let advice = &choices.advice;
    let (about, typing) = match part {
        IdlePart::Time => {
            let about = match choices.own(part) {
                None => Some(&advice.time.reason),
                // The last cost it reaches holds.
                Some(minutes) => advice.time.past.iter().rfind(|p| minutes >= p.minutes).map(|p| &p.note),
            };
            let (min, max) = (advice.minutes.min.to_string(), advice.minutes.max.to_string());
            let bounds = [("min", min.as_str()), ("max", max.as_str())];
            (about, fill(&tr("Minutes the chat is idle first, from {min} to {max}."), &bounds))
        }
        IdlePart::Size => {
            let about = match choices.own(part) {
                None => Some(&advice.size.reason),
                Some(tokens) => (tokens < advice.size.under.tokens).then_some(&advice.size.under.note),
            };
            let typing = match sizes {
                Some(s) => format!("{} {}–{}", tr("Or type a size in K:"), size_label(s.min), size_label(s.max)),
                None => tr("Sizes show after the bot's next reply").into_owned(),
            };
            (about, typing)
        }
    };
    [about.map(|a| tr(a).into_owned()), Some(typing)].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

fn size_label(tokens: u64) -> String {
    super::compaction_label(Threshold::Tokens(tokens), None)
}

/// Whole hours as hours, else minutes.
fn minutes_label(minutes: u64) -> String {
    let (count, one, more) = match minutes {
        m if m >= 60 && m.is_multiple_of(60) => (m / 60, "1 hour", "{count} hours"),
        m => (m, "1 minute", "{count} minutes"),
    };
    if count == 1 { tr(one).into_owned() } else { fill(&tr(more), &[("count", &count.to_string())]) }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::Bot;
    use super::*;
    use serde_json::json;

    /// Codex's cache: sure for half an hour, surely gone after a day.
    fn choices(after: Option<u64>, size: Option<u64>, recommended: Option<u64>) -> IdleChoices {
        let bot = json!({"id": "b", "idleCompactionAfter": after, "idleCompactionSize": size, "idleCompactionAdvice": {
            "time": {"text": "Soon", "reason": "Kept for 30", "past": [
                {"minutes": 31, "note": "Maybe"}, {"minutes": 1440, "note": "Gone"}]},
            "size": {"tokens": recommended, "reason": "Pays off", "under": {"tokens": 100_000, "note": "Too small"}},
            "minutes": {"min": 5, "max": 1440, "presets": [30, 60]}}});
        Bot::parse(&bot).expect("a bot").idle_choices.expect("the host has them")
    }

    // Other tests switch the language: only the names, the numbers and the host's words here (which no catalog has) are
    // checked.
    #[test]
    fn the_recommended_ones_say_their_value_and_why() {
        let recommended = choices(None, None, Some(110_000));
        assert!(value(&recommended, IdlePart::Time).ends_with("Soon"));
        assert!(value(&recommended, IdlePart::Size).ends_with("110K"));
        assert!(help(&recommended, IdlePart::Time, None).starts_with("Kept for 30 "));
        let sizes = Sizes { min: 50_000, max: 960_000, step: 10_000, presets: vec![] };
        let size = help(&recommended, IdlePart::Size, Some(&sizes));
        assert!(size.starts_with("Pays off ") && size.ends_with("50K–960K"), "{size}");
        assert_eq!(value(&choices(None, None, None), IdlePart::Size), tr("Recommended"), "its window isn't known yet");
    }

    #[test]
    fn the_users_own_ones_say_what_they_cost() {
        let time = |minutes| help(&choices(Some(minutes), None, None), IdlePart::Time, None);
        assert!(!time(30).contains("Maybe"));
        assert!(time(31).starts_with("Maybe ") && time(1439).starts_with("Maybe "));
        assert!(time(1440).starts_with("Gone "), "the last one it reaches");
        let size = |tokens| help(&choices(None, Some(tokens), None), IdlePart::Size, None);
        assert!(size(99_000).starts_with("Too small "));
        assert!(!size(100_000).contains("Too small"));
        let shown = |minutes| value(&choices(Some(minutes), None, None), IdlePart::Time);
        assert!(shown(90).contains("90") && shown(120).contains('2') && !shown(120).contains("120"), "whole hours");
        assert_eq!(value(&choices(None, Some(130_000), None), IdlePart::Size), "130K");
    }
}
