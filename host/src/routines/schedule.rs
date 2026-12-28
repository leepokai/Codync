//! Validated schedules. Calendar schedules retain their IANA time zone across restarts.
use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use croner::parser::{CronParser, FixedTimeRule};
use croner::{Cron, CronError};
use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// This computer's IANA time zone (routines run on the host's clock in it): `TZ`, else the system's, else UTC.
pub fn local_zone() -> String {
    let valid = |z: &str| Tz::from_str(z).is_ok();
    if let Ok(tz) = std::env::var("TZ")
        && valid(tz.trim_start_matches(':'))
    {
        return tz.trim_start_matches(':').to_owned();
    }
    iana_time_zone::get_timezone().ok().filter(|z| valid(z)).unwrap_or_else(|| "UTC".into())
}

/// `at` (Unix milliseconds) on this computer's clock, with its zone: what a bot tells the user.
pub(super) fn local_time(at: i64) -> Option<String> {
    let zone = Tz::from_str(&local_zone()).ok()?;
    Some(DateTime::from_timestamp_millis(at)?.with_timezone(&zone).format("%Y-%m-%d %H:%M (%Z)").to_string())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Trigger {
    Interval {
        seconds: i64,
    },
    Once {
        at: i64,
    },
    Cron {
        expression: String,
        time_zone: String,
    },
    Webhook,
    Event {
        source: String,
        event: String,
        #[serde(default)]
        filters: std::collections::BTreeMap<String, String>,
    },
}

impl Trigger {
    pub fn validate(&self, now: i64) -> Result<()> {
        match self {
            Self::Interval { seconds } if !(1..=31_536_000).contains(seconds) => {
                bail!("An interval is from 1 second to 365 days.")
            }
            Self::Once { at } if *at <= now => bail!("Choose a time in the future."),
            Self::Cron { expression, time_zone } => {
                if expression.split_whitespace().count() != 5 {
                    bail!("A cron expression has five fields.");
                }
                parse_cron(expression).map_err(|e| anyhow!("This isn't a valid cron expression: {e:#}"))?;
                time_zone.parse::<Tz>().map_err(|_| anyhow!("No time zone matches “{time_zone}”."))?;
                self.next(now)?.context("This schedule never runs.")?;
            }
            Self::Event { source, event, filters } => {
                if !["slack", "github", "origin", "microsoftTeams", "linear", "sentry", "pagerduty", "email"]
                    .contains(&source.as_str())
                {
                    bail!("unsupported event source");
                }
                if event.is_empty()
                    || event.len() > 200
                    || filters.len() > 20
                    || filters.iter().any(|(k, v)| k.is_empty() || k.len() > 200 || v.len() > 4000)
                {
                    bail!("invalid event filter");
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub fn next(&self, after: i64) -> Result<Option<i64>> {
        Ok(match self {
            Self::Interval { seconds } => Some(
                after
                    .checked_add(seconds.checked_mul(1000).context("interval overflow")?)
                    .context("schedule overflow")?,
            ),
            Self::Once { at } => (*at > after).then_some(*at),
            Self::Cron { expression, time_zone } => {
                let zone = time_zone.parse::<Tz>().context("invalid time zone")?;
                let date = DateTime::<Utc>::from_timestamp_millis(after)
                    .context("invalid schedule timestamp")?
                    .with_timezone(&zone);
                Some(parse_cron(expression)?.find_next_occurrence(&date, false)?.timestamp_millis())
            }
            Self::Webhook | Self::Event { .. } => None,
        })
    }

    /// Skip missed intervals without moving the original cadence forward on each tick.
    pub fn advance(&self, due: i64, now: i64) -> Result<Option<i64>> {
        if let Self::Interval { seconds } = self {
            let step = seconds.checked_mul(1000).filter(|v| *v > 0).context("invalid interval")?;
            let elapsed = now.checked_sub(due).context("schedule overflow")?.max(0);
            let count = elapsed.checked_div(step).and_then(|n| n.checked_add(1)).context("schedule overflow")?;
            return Ok(Some(
                due.checked_add(count.checked_mul(step).context("schedule overflow")?).context("schedule overflow")?,
            ));
        }
        self.next(now)
    }

    pub fn description(&self) -> String {
        match self {
            Self::Interval { seconds } if seconds % 86400 == 0 => format!("Every {} days", seconds / 86400),
            Self::Interval { seconds } if seconds % 3600 == 0 => format!("Every {} hours", seconds / 3600),
            Self::Interval { seconds } if seconds % 60 == 0 => format!("Every {} minutes", seconds / 60),
            Self::Interval { seconds } => format!("Every {seconds} seconds"),
            Self::Once { at } => local_time(*at).map_or_else(|| "Once".into(), |time| format!("Once at {time}")),
            Self::Cron { expression, time_zone } => {
                if let Some(minutes) = every_minutes(expression) {
                    return Self::Interval { seconds: minutes.saturating_mul(60) }.description();
                }
                let phrase = calendar_phrase(expression).unwrap_or_else(|| {
                    parse_cron(expression)
                        .map_or_else(|_| expression.clone(), |cron| cron.describe().trim_end_matches('.').to_owned())
                });
                format!("{phrase} · {time_zone}")
            }
            Self::Webhook => "When a webhook fires".into(),
            Self::Event { source, event, .. } => format!("{source} · {event}"),
        }
    }

    pub fn matches(&self, payload: &serde_json::Value) -> bool {
        let Self::Event { source, event, filters } = self else { return false };
        payload["source"].as_str() == Some(source)
            && (event == "*" || payload["event"].as_str() == Some(event))
            && filters.iter().all(|(key, value)| {
                if key == "messageContains" {
                    payload["text"].as_str().is_some_and(|text| text.contains(value))
                } else {
                    payload[key].as_str() == Some(value)
                }
            })
    }

    /// Why a stored schedule no longer runs, for analytics (`routine_schedule_unreadable`): what croner says of its
    /// cron, else `time_zone`; `None` while it still has a next time or never had one (webhooks, events, a past once).
    pub fn unreadable(&self, now: i64) -> Option<&'static str> {
        let Self::Cron { expression, time_zone } = self else { return None };
        if time_zone.parse::<Tz>().is_err() {
            return Some("time_zone");
        }
        let error = match parse_cron(expression) {
            Ok(_) => self.next(now).err()?.downcast::<CronError>().ok(),
            Err(error) => Some(error),
        };
        Some(match error {
            Some(CronError::IllegalCharacters(_)) => "illegal_characters",
            Some(CronError::ComponentError(_)) => "component",
            Some(CronError::TimeSearchLimitExceeded) => "no_occurrence",
            _ => "other",
        })
    }
}

/// A five-field cron as Codync saved it under croner 3: a step from one number (`5/15`) runs to the field's end, an
/// empty list entry (`1,,2`) is skipped, and a list or range of times (`0 9,18 * * *`) runs once in a repeated
/// (fall-back) hour like a single time. Croner 5 rejects the first two and runs a list in both passes by default.
fn parse_cron(expression: &str) -> Result<Cron, CronError> {
    let fields = expression
        .split_whitespace()
        .map(|field| field.split(',').filter(|entry| !entry.is_empty()).collect::<Vec<_>>().join(","))
        .collect::<Vec<_>>()
        .join(" ");
    CronParser::builder().sloppy_ranges(true).fixed_time_rule(FixedTimeRule::NoWildcard).build().parse(&fields)
}

const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// The minutes between the runs of `*/15 * * * *`, the same in every zone; none when an hour doesn't divide into them.
fn every_minutes(expression: &str) -> Option<i64> {
    let fields: Vec<&str> = expression.split_whitespace().collect();
    let [minute, "*", "*", "*", "*"] = fields.as_slice() else { return None };
    minute.strip_prefix("*/")?.parse().ok().filter(|step| (2..=30).contains(step) && 60 % step == 0)
}

/// The editor's calendar styles in fixed sentences the clients' catalogs translate
/// (`Every day at 09:00, 18:00`, `Every Monday at 09:00`). Anything else stays on croner's sentence.
fn calendar_phrase(expression: &str) -> Option<String> {
    let fields: Vec<&str> = expression.split_whitespace().collect();
    let [minute, hour, day, "*", weekday] = fields.as_slice() else { return None };
    let minute = minute.parse::<u8>().ok().filter(|minute| *minute <= 59)?;
    if [*hour, *day, *weekday] == ["*"; 3] {
        return Some(format!("Every hour at minute {minute}"));
    }
    let times = hour
        .split(',')
        .map(|hour| hour.parse::<u8>().ok().filter(|hour| *hour <= 23).map(|hour| format!("{hour:02}:{minute:02}")))
        .collect::<Option<Vec<_>>>()?
        .join(", ");
    match (*day, *weekday) {
        ("*", "*") => Some(format!("Every day at {times}")),
        ("*", "1-5") => Some(format!("Every weekday at {times}")),
        ("*", weekday) => Some(format!("Every {} at {times}", WEEKDAYS.get(weekday.parse::<usize>().ok()?)?)),
        (day, "*") => {
            let day = day.parse::<u8>().ok().filter(|day| (1..=31).contains(day))?;
            Some(format!("Every month on day {day} at {times}"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn taipei_sunday_afternoon_uses_correct_utc_time() {
        let t = Trigger::Cron { expression: "20 14 * * 0".into(), time_zone: "Asia/Taipei".into() };
        let now = DateTime::parse_from_rfc3339("2026-09-26T12:00:00Z").unwrap().timestamp_millis();
        let expected = DateTime::parse_from_rfc3339("2026-09-27T06:20:00Z").unwrap().timestamp_millis();
        assert_eq!(t.next(now).unwrap(), Some(expected));
    }
    #[test]
    fn calendar_presets_follow_clock_boundaries() {
        let now = DateTime::parse_from_rfc3339("2026-09-27T01:07:00Z").unwrap().timestamp_millis();
        for (expression, expected) in [
            ("*/15 * * * *", "2026-09-27T01:15:00Z"),
            ("37 * * * *", "2026-09-27T01:37:00Z"),
            ("0 9 * * 1,3,5", "2026-09-28T01:00:00Z"),
            ("0 9 31 * *", "2026-10-31T01:00:00Z"),
        ] {
            let trigger = Trigger::Cron { expression: expression.into(), time_zone: "Asia/Taipei".into() };
            trigger.validate(now).unwrap();
            let expected = DateTime::parse_from_rfc3339(expected).unwrap().timestamp_millis();
            assert_eq!(trigger.next(now).unwrap(), Some(expected), "{expression}");
        }
    }

    #[test]
    fn editor_styles_read_as_fixed_sentences() {
        let described = |expression: &str| {
            Trigger::Cron { expression: expression.into(), time_zone: "Europe/Rome".into() }.description()
        };
        assert_eq!(described("0 9 * * *"), "Every day at 09:00 · Europe/Rome");
        assert_eq!(described("0 9,18 * * *"), "Every day at 09:00, 18:00 · Europe/Rome");
        assert_eq!(described("0 09 * * *"), "Every day at 09:00 · Europe/Rome");
        assert_eq!(described("47 * * * *"), "Every hour at minute 47 · Europe/Rome");
        assert_eq!(described("30 8 * * 1-5"), "Every weekday at 08:30 · Europe/Rome");
        assert_eq!(described("0 9 * * 1"), "Every Monday at 09:00 · Europe/Rome");
        assert_eq!(described("0 9 * * 0"), "Every Sunday at 09:00 · Europe/Rome");
        assert_eq!(described("15 23 31 * *"), "Every month on day 31 at 23:15 · Europe/Rome");
        assert_eq!(described("*/15 * * * *"), "Every 15 minutes");
        for other in ["*/25 * * * *", "*/15 9 * * *", "0 9 * * 1,3", "0 9 1 6 *", "0 9 1 * 1"] {
            let text = described(other);
            assert!(text.ends_with(" · Europe/Rome") && !text.starts_with("Every day at"), "{text}");
        }
    }

    /// A one-time routine read "Once at 2026-11-23T09:30:00+00:00", in UTC whatever the computer's zone.
    #[test]
    fn a_one_time_schedule_reads_on_the_computers_clock() {
        let once = at("2026-11-23T09:30:00Z");
        let zone: Tz = local_zone().parse().unwrap();
        let clock = DateTime::from_timestamp_millis(once).unwrap().with_timezone(&zone).format("%Y-%m-%d %H:%M (%Z)");
        assert_eq!(Trigger::Once { at: once }.description(), format!("Once at {clock}"));
    }

    fn at(rfc3339: &str) -> i64 {
        DateTime::parse_from_rfc3339(rfc3339).unwrap().timestamp_millis()
    }

    /// The next `count` fire times after `from`, as RFC 3339 in UTC.
    fn fires(expression: &str, zone: &str, from: &str, count: usize) -> Vec<String> {
        let trigger = Trigger::Cron { expression: expression.into(), time_zone: zone.into() };
        let mut after = at(from);
        (0..count)
            .map(|_| {
                after = trigger.next(after).unwrap().unwrap();
                DateTime::from_timestamp_millis(after).unwrap().to_rfc3339()
            })
            .collect()
    }

    #[test]
    fn schedules_saved_under_croner_3_still_run_as_before() {
        let now = at("2026-12-01T05:00:00Z");
        for (expression, first) in [
            ("0 9 * * *", "2026-12-01T14:00:00+00:00"),
            ("0 09 * * *", "2026-12-01T14:00:00+00:00"),
            ("0 9,18 * * *", "2026-12-01T14:00:00+00:00"),
            ("30 8 * * 1-5", "2026-12-01T13:30:00+00:00"),
            ("0 9 * * MON-FRI", "2026-12-01T14:00:00+00:00"),
            ("0 9 * JAN,DEC *", "2026-12-01T14:00:00+00:00"),
            ("0 9 * * 7", "2026-12-06T14:00:00+00:00"),
            ("0 9 L * *", "2026-12-31T14:00:00+00:00"),
            ("0 9 15W * *", "2026-12-15T14:00:00+00:00"),
            ("0 9 * * 5L", "2026-12-25T14:00:00+00:00"),
            ("0 9 * * 1#2", "2026-12-14T14:00:00+00:00"),
            ("0 9 ? * 1", "2026-12-07T14:00:00+00:00"),
            ("*/15 * * * *", "2026-12-01T05:15:00+00:00"),
            ("1-10/2 9 * * *", "2026-12-01T14:01:00+00:00"),
            // Croner 5 rejects these two forms; Codync keeps reading them as croner 3 did.
            ("5/15 9 * * *", "2026-12-01T14:05:00+00:00"),
            ("0 9 1,,15 * *", "2026-12-01T14:00:00+00:00"),
            ("0 9, * * *", "2026-12-01T14:00:00+00:00"),
        ] {
            let trigger = Trigger::Cron { expression: expression.into(), time_zone: "America/New_York".into() };
            trigger.validate(now).unwrap_or_else(|e| panic!("{expression}: {e:#}"));
            assert_eq!(trigger.unreadable(now), None, "{expression}");
            assert_eq!(fires(expression, "America/New_York", "2026-12-01T05:00:00Z", 1), [first], "{expression}");
        }
    }

    #[test]
    fn taipei_has_no_dst_so_a_daily_time_keeps_its_utc_hour() {
        // Taiwan keeps UTC+8 all year: across the dates other zones change, 02:30 stays 18:30 UTC the day before.
        for from in ["2026-03-07T00:00:00Z", "2026-10-31T00:00:00Z"] {
            let fired = fires("30 2 * * *", "Asia/Taipei", from, 3);
            assert!(fired.iter().all(|t| t.ends_with("T18:30:00+00:00")), "{fired:?}");
        }
        assert_eq!(
            fires("0 9,18 * * *", "Asia/Taipei", "2026-03-08T00:00:00Z", 2),
            ["2026-03-08T01:00:00+00:00", "2026-03-08T10:00:00+00:00"]
        );
    }

    #[test]
    fn new_york_spring_forward_runs_each_time_once() {
        // 2026-03-08 02:00 EST jumps to 03:00 EDT. A time in the gap runs right after it; one before it runs once
        // (croner 3 also ran 01:00 again at 03:00).
        assert_eq!(
            fires("30 2 * * *", "America/New_York", "2026-03-07T12:00:00Z", 2),
            ["2026-03-08T07:00:00+00:00", "2026-03-09T06:30:00+00:00"]
        );
        assert_eq!(
            fires("0 1 * * *", "America/New_York", "2026-03-07T12:00:00Z", 2),
            ["2026-03-08T06:00:00+00:00", "2026-03-09T05:00:00+00:00"]
        );
        assert_eq!(
            fires("0 9,18 * * *", "America/New_York", "2026-03-07T20:00:00Z", 3),
            ["2026-03-07T23:00:00+00:00", "2026-03-08T13:00:00+00:00", "2026-03-08T22:00:00+00:00"]
        );
    }

    #[test]
    fn new_york_fall_back_runs_a_repeated_time_once() {
        // 2026-11-01 02:00 EDT falls back to 01:00 EST, so 01:15 happens twice: a single time and a list both run once.
        assert_eq!(
            fires("15 1 * * *", "America/New_York", "2026-10-31T12:00:00Z", 2),
            ["2026-11-01T05:15:00+00:00", "2026-11-02T06:15:00+00:00"]
        );
        assert_eq!(
            fires("15 1,9 * * *", "America/New_York", "2026-10-31T12:00:00Z", 3),
            ["2026-10-31T13:15:00+00:00", "2026-11-01T05:15:00+00:00", "2026-11-01T14:15:00+00:00"]
        );
        // A stepped minute runs in both passes of the repeated hour (croner 3 skipped the second pass).
        let half_hours = fires("*/30 * * * *", "America/New_York", "2026-11-01T04:50:00Z", 4);
        assert_eq!(
            half_hours,
            [
                "2026-11-01T05:00:00+00:00",
                "2026-11-01T05:30:00+00:00",
                "2026-11-01T06:00:00+00:00",
                "2026-11-01T06:30:00+00:00"
            ]
        );
    }

    #[test]
    fn schedules_croner_5_no_longer_reads_say_why() {
        let now = at("2026-12-01T05:00:00Z");
        let cron =
            |expression: &str, zone: &str| Trigger::Cron { expression: expression.into(), time_zone: zone.into() };
        for (expression, category) in [
            ("0 9 * * jan", "illegal_characters"),
            ("MON 9 * * *", "illegal_characters"),
            ("0 9 15 * L", "component"),
            ("0 9 * * JAN-MAR", "illegal_characters"),
        ] {
            assert!(cron(expression, "UTC").validate(now).is_err(), "{expression}");
            assert_eq!(cron(expression, "UTC").unreadable(now), Some(category), "{expression}");
        }
        assert_eq!(cron("0 9 * * *", "Mars/Base").unreadable(now), Some("time_zone"));
        assert_eq!(cron("0 9 31 2 *", "UTC").unreadable(now), Some("no_occurrence"));
        assert_eq!(Trigger::Once { at: 0 }.unreadable(now), None);
        assert_eq!(Trigger::Webhook.unreadable(now), None);
    }

    #[test]
    fn event_filters_require_all_fields() {
        let t = Trigger::Event {
            source: "github".into(),
            event: "pull_request.opened".into(),
            filters: [("repo".into(), "owner/repo".into())].into(),
        };
        assert!(t.matches(&serde_json::json!({"source":"github","event":"pull_request.opened","repo":"owner/repo"})));
        assert!(!t.matches(&serde_json::json!({"source":"github","event":"pull_request.opened","repo":"other/repo"})));
    }
    #[test]
    fn invalid_schedules_are_rejected() {
        assert!(Trigger::Interval { seconds: 0 }.validate(0).is_err());
        assert!(Trigger::Once { at: 0 }.validate(0).is_err());
        assert!(Trigger::Cron { expression: "* * * * *".into(), time_zone: "not-a-zone".into() }.validate(0).is_err());
    }
}
