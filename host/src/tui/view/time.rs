//! Times as the roster and chat print them, in local time.

use std::sync::LazyLock;

use chrono::NaiveDate;

use super::super::l10n::{day_formats, tr};

pub(super) fn now_ms() -> i64 {
    crate::store::now_ms()
}

/// Local UTC offset in seconds, read once.
fn utc_offset() -> i64 {
    static OFF: LazyLock<i64> = LazyLock::new(|| i64::from(chrono::Local::now().offset().local_minus_utc()));
    *OFF
}

/// (days since epoch, seconds into the local day)
pub(super) fn local(ms: i64) -> (i64, i64) {
    let s = ms.div_euclid(1000) + utc_offset();
    (s.div_euclid(86_400), s.rem_euclid(86_400))
}

/// A local day as the terminal's language writes it: "Oct 20".
pub(super) fn date(day: i64) -> String {
    let (language, date, _) = day_formats();
    written(day, date, language)
}

/// The day of the week: "Tue".
pub(super) fn weekday(day: i64) -> String {
    let (language, _, weekday) = day_formats();
    written(day, weekday, language)
}

fn written(day: i64, format: &str, language: chrono::Locale) -> String {
    let day = i32::try_from(day).ok().and_then(NaiveDate::from_epoch_days).unwrap_or_default();
    day.format_localized(format, language).to_string()
}

pub fn clock(ms: i64) -> String {
    let (_, secs) = local(ms);
    format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
}

/// Roster time: 12:31 today, Tue this week, Sep 19 before.
pub fn when(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let (day, _) = local(ms);
    let (today, _) = local(now_ms());
    if now_ms() - ms < 60_000 {
        tr("now").into_owned()
    } else if day == today {
        clock(ms)
    } else if today - day < 7 {
        weekday(day)
    } else {
        date(day)
    }
}

pub fn elapsed(start: Option<i64>) -> String {
    start.map_or_else(String::new, |start| span(start, now_ms()))
}

/// The time from `start` to `end` (epoch ms), as the working line counts it.
pub fn span(start: i64, end: i64) -> String {
    let s = ((end - start) / 1000).max(0);
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m{:02}s", s / 60, s % 60)
    } else {
        format!("{}h{:02}m", s / 3600, s % 3600 / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::l10n::set_language;
    use super::*;

    #[test]
    fn a_day_is_written_as_the_terminals_language_writes_it() {
        assert_eq!(date(0), "Jan 1");
        // 2026-09-25, a Friday.
        for (language, day, of_the_week) in [
            ("en", "Sep 25", "Fri"),
            ("zh", "9月25日", "周五"),
            ("zh-Hant", "9月25日", "週五"),
            ("ja", "9月25日", "金"),
            ("ko", "9월 25일", "금"),
            ("de", "25. Sep", "Fr"),
            ("fr", "25 sept.", "ven."),
            ("es", "25 sep", "vie"),
            ("pt-BR", "25 set", "sex"),
            ("ru", "25 сен", "Пт"),
            ("it", "25 set", "ven"),
        ] {
            set_language(language);
            assert_eq!((date(20_721).as_str(), weekday(20_721).as_str()), (day, of_the_week), "{language}");
        }
    }
}
