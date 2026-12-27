//! The registry build's (`antigravity-acp`) `/usage` report.

use super::LIMITS;
use crate::usage::Window;

/// The quota part of the ACP server's `/usage` report: `### Quota Limits` up to agy 1.5.29, `### Quota` since (1.5.32),
/// up to the next heading. `None`: it has no numbers this time, or its format changed. A plan with no limits at all,
/// or a login with no plan quota (an API key), is an empty reading.
pub(super) fn parse_report(text: &str) -> Option<Vec<Window>> {
    let (_, quota) = text.split_once("### Quota")?;
    let limits = quota.split_once("\n### ").map_or(quota, |(limits, _)| limits);
    let mut group = "";
    let mut windows = Vec::new();
    for line in limits.lines() {
        if let Some(name) = line.strip_prefix("- **").and_then(|rest| rest.strip_suffix("**")) {
            group = name;
        } else if let Some(window) = report_window(group, line) {
            windows.push(window);
        }
    }
    let none_to_report =
        ["Not applicable", "No quota limits", "quota is not available"].iter().any(|text| limits.contains(text));
    (!windows.is_empty() || none_to_report).then_some(windows)
}

/// `  - **Weekly Limit Remaining:** 42% remaining (resets Nov 06, 2026, 05:21 UTC)`.
fn report_window(group: &str, line: &str) -> Option<Window> {
    let (bucket, reading) = line.trim_start().strip_prefix("- **")?.split_once(":** ")?;
    let (left, reset) = reading.split_once("% remaining")?;
    let used = (100.0 - left.trim().parse::<f64>().ok()?).clamp(0.0, 100.0);
    let (id, label) = report_names(group, bucket);
    Some(Window::new(id, label, used, report_reset(reset)))
}

fn report_names(group: &str, bucket: &str) -> (String, String) {
    let span = if bucket.contains("Five Hour") {
        "5h"
    } else if bucket.contains("Weekly") {
        "7d"
    } else {
        bucket.trim_end_matches(" Limit Remaining")
    };
    if let Some(limit) = LIMITS.iter().find(|limit| group.contains(limit.group) && span == limit.span) {
        return (limit.id.to_owned(), limit.label.to_owned());
    }
    // A group Google adds later still gets its row.
    let label = format!("{} {span}", group.trim_end_matches(" Models").trim_end_matches(" models"));
    (crate::usage::slug(&label), label)
}

fn report_reset(text: &str) -> Option<i64> {
    let at = text.trim().strip_prefix("(resets ")?.strip_suffix(')')?;
    let parsed = chrono::NaiveDateTime::parse_from_str(at, "%b %d, %Y, %H:%M UTC").ok()?;
    Some(parsed.and_utc().timestamp_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "### Session Usage\n- **Session total:** data not available yet\n\n### Quota Limits\n\
        - **Gemini Models**\n  *(Models within this group: Gemini Flash, Gemini Pro)*\n  \
        - **Weekly Limit Remaining:** 91% remaining (resets Nov 07, 2026, 05:50 UTC)\n  \
        - **Five Hour Limit Remaining:** 100% remaining (resets Nov 05, 2026, 21:08 UTC)\n\
        - **Claude and GPT models**\n  *(Models within this group: Claude Opus, Claude Sonnet, GPT-OSS)*\n  \
        - **Weekly Limit Remaining:** 42% remaining (resets Nov 06, 2026, 05:21 UTC)\n\
        - **Gemini 4 Argon**\n  *(For paid Pro plans, Argon quota is separate.)*\n  \
        - **Gemini 4 Argon Weekly Limit:** 100% remaining\n\
        - **Flash Lite Models**\n  - **Weekly Limit Remaining:** 25% remaining\n  \
        - **Daily Limit Remaining:** Disabled: not on this plan\n";

    #[test]
    fn the_acp_report_is_the_share_used_named_like_the_language_servers_reading() {
        let w = parse_report(REPORT).unwrap();
        let names: Vec<_> = w.iter().map(|w| (w.id.as_str(), w.label.as_str())).collect();
        assert_eq!(
            names,
            [
                ("seven_day", "Gemini 7d"),
                ("five_hour", "Gemini 5h"),
                ("claude_seven_day", "Claude 7d"),
                ("argon", "Argon Weekly"),
                ("flash_lite_7d", "Flash Lite 7d"),
            ]
        );
        assert!((w[0].percent - 9.0).abs() < 1e-9);
        assert!((w[2].percent - 58.0).abs() < 1e-9);
        assert_eq!(w[0].resets_at, crate::usage::iso_ms("2026-11-07T05:50:00Z"));
        assert_eq!(w[3].resets_at, None, "no reset was reported");
    }

    #[test]
    fn a_report_without_numbers_keeps_the_last_reading() {
        assert_eq!(parse_report("### Quota Limits\n- Unable to retrieve quota status (offline)"), None);
        assert_eq!(parse_report("### Quota Limits\n- data not available yet"), None);
        assert_eq!(parse_report("something else entirely"), None, "the format changed");
    }

    #[test]
    fn a_login_with_no_limits_is_an_empty_reading() {
        assert_eq!(parse_report("### Quota Limits\n- Not applicable for current authentication method."), Some(vec![]));
        assert_eq!(parse_report("### Quota Limits\n- No quota limits reported."), Some(vec![]));
    }

    /// agy 1.5.32's `/usage`: the session's tokens, then `### Quota`, which on an API key names no plan.
    const REPORT_1_5_32_API_KEY: &str = "### Session\n- Context: 0 / 1048576 tokens (0%)\n- Total tokens: 0\n\n### Quota\n\
        - Account quota is not available with a Gemini API key; see https://aistudio.google.com/usage for the key's usage.\n";

    #[test]
    fn the_quota_heading_of_agy_1_5_32_is_read() {
        assert_eq!(parse_report(REPORT_1_5_32_API_KEY), Some(vec![]), "an API key has no plan quota: an empty reading");
        let signed_in = REPORT.replace("### Quota Limits", "### Quota");
        assert_eq!(parse_report(&signed_in), parse_report(REPORT), "the same limits under the new heading");
        let followed = format!("{signed_in}\n### Tips\n- **Weekly Limit Remaining:** 1% remaining\n");
        assert_eq!(parse_report(&followed), parse_report(REPORT), "a later section's lines aren't limits");
    }
}
