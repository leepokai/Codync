//! `agy usage --json` (agy 1.5.22 or later): one login's quota, asked by `agy` with that login.

use serde_json::Value;
use std::path::Path;
use std::time::Duration;

use super::usage_home::UsageHome;
use crate::backends::antigravity::Cli;
use crate::usage::Window;
use crate::usage::reading::Stage;

/// `agy usage` asks Google for the login's eligibility and then its quota: 20 s cut off slow but working readings.
const TIMEOUT: Duration = Duration::from_secs(45);

/// The login whose CLI token files are in `slot`, read with a private `HOME` holding copies of only those files.
pub(super) async fn file_login_reading(cli: &Cli, slot: &Path) -> Result<Option<Vec<Window>>, Stage> {
    let slot = slot.to_path_buf();
    let copied = tokio::task::spawn_blocking(move || UsageHome::from_slot(&slot))
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)));
    let home = match copied {
        Ok(Some(home)) => home,
        Ok(None) => return Ok(None),
        Err(e) => {
            tracing::warn!(error = format!("{e:#}"), "couldn't copy an Antigravity login for its usage reading");
            return Err(Stage::Start);
        }
    };
    let mut cmd = usage_command(cli);
    cmd.current_dir(&home.root).env("HOME", &home.root).env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1");
    #[cfg(windows)]
    cmd.env("USERPROFILE", &home.root);
    run(cmd).await
}

/// The default login when its token is in the OS keychain: the real `HOME`, so `agy` reaches the keychain.
pub(super) async fn keychain_login_reading(cli: &Cli) -> Result<Option<Vec<Window>>, Stage> {
    let mut cmd = usage_command(cli);
    cmd.env_remove("AGY_CLI_FORCE_FILE_TOKEN_STORAGE");
    if let Some(home) = dirs::home_dir() {
        cmd.current_dir(home);
    }
    run(cmd).await
}

/// `agy usage --json` with no auto-update, no browser sign-in and none of the variables that would override a login.
fn usage_command(cli: &Cli) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(&cli.path);
    cmd.args(["usage", "--json"])
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .env("BROWSER", "true")
        .env_remove("GEMINI_HOME")
        .env_remove("GEMINI_API_KEY")
        .env_remove("GOOGLE_API_KEY")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    cmd
}

async fn run(mut cmd: tokio::process::Command) -> Result<Option<Vec<Window>>, Stage> {
    let child = cmd.spawn().map_err(|error| {
        tracing::debug!(error = format!("{error:#}"), "failed to spawn agy usage");
        Stage::Start
    })?;
    let output = tokio::time::timeout(TIMEOUT, child.wait_with_output()).await.map_err(|_| Stage::Timeout)?.map_err(
        |error| {
            tracing::debug!(error = format!("{error:#}"), "agy usage wait failed");
            Stage::Prompt
        },
    )?;
    let stdout = crate::shell::strip_ansi(&String::from_utf8_lossy(&output.stdout));
    let stderr = crate::shell::strip_ansi(&String::from_utf8_lossy(&output.stderr));
    let classified = classify(&stdout, &stderr, output.status.success());
    if let Err(stage) = classified {
        let (stdout, stderr) = (stdout.len(), stderr.len());
        tracing::debug!(?stage, stdout, stderr, status = ?output.status, "agy usage gave no reading");
    }
    classified
}

/// What a run of `agy usage --json` said: its windows, `Ok(None)` for a login that is missing or dead (nothing to
/// report), or the stage that failed.
fn classify(stdout: &str, stderr: &str, success: bool) -> Result<Option<Vec<Window>>, Stage> {
    let doc = serde_json::from_str::<Value>(stdout).ok();
    if let Some(windows) = doc.as_ref().and_then(parse_cli_json) {
        return Ok(Some(windows));
    }
    let doc_says = |field: &str| doc.as_ref().and_then(|doc| doc[field].as_str()).is_some_and(agy_says_signed_out);
    if agy_says_signed_out(stderr)
        || doc_says("error")
        || doc_says("response")
        || (doc.is_none() && agy_says_signed_out(stdout))
    {
        return Ok(None);
    }
    if stdout.trim().is_empty() && success {
        return Ok(None);
    }
    let doc_failed = doc.as_ref().is_some_and(|doc| {
        doc["error"].as_str().is_some_and(|error| !error.trim().is_empty())
            || doc["status"].as_str().is_some_and(|status| status.eq_ignore_ascii_case("ERROR"))
    });
    Err(if doc_failed || !success { Stage::Prompt } else { Stage::Parse })
}

/// Whether `agy` said the login has no usable token (agy 1.5.27: "Please sign in to view account usage.", or
/// Google's `invalid_grant` for a revoked one). Only phrases that name a missing or dead login: any other error is
/// a failed reading, reported as one.
fn agy_says_signed_out(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "please sign in",
        "not authenticated",
        "unauthenticated",
        "invalid_grant",
        "expired or revoked",
        "token has been expired",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

/// The `usage` command's `command.data.groups` (`*steps.JSONOutput`). `Some(vec![])`: the login has no quota
/// buckets, or all of them are disabled; `None`: the format changed.
fn parse_cli_json(doc: &Value) -> Option<Vec<Window>> {
    let command = &doc["command"];
    if command["name"].as_str() != Some("usage") {
        return None;
    }
    let data = command["data"].as_object()?;
    let groups = match data.get("groups") {
        Some(Value::Array(groups)) => groups,
        Some(Value::Null) => return Some(Vec::new()),
        None if says_no_limits(data) => return Some(Vec::new()),
        _ => return None,
    };
    let text = doc["response"].as_str().unwrap_or_default();
    let mut windows = Vec::new();
    let mut malformed = false;
    for group in groups {
        let name = group["name"].as_str().unwrap_or_default();
        match group.get("buckets") {
            Some(Value::Array(buckets)) => {
                for bucket in buckets {
                    match cli_window(text, name, bucket) {
                        Bucket::Window(window) => windows.push(window),
                        Bucket::Skipped => {}
                        Bucket::Malformed => malformed = true,
                    }
                }
            }
            Some(Value::Null) => {}
            _ => malformed = true,
        }
    }
    (!windows.is_empty() || !malformed).then_some(windows)
}

fn says_no_limits(data: &serde_json::Map<String, Value>) -> bool {
    data.get("description").and_then(Value::as_str).is_some_and(|text| {
        let lower = text.to_ascii_lowercase();
        lower.contains("not applicable") || lower.contains("no quota")
    })
}

enum Bucket {
    Window(Window),
    /// Disabled, or counted in amounts rather than a share.
    Skipped,
    Malformed,
}

fn cli_window(text: &str, group: &str, bucket: &Value) -> Bucket {
    if bucket["disabled"].as_bool() == Some(true) {
        return Bucket::Skipped;
    }
    let resets_at = bucket.get("reset_time").and_then(super::epoch_ms);
    let left = match bucket["remaining_fraction"].as_f64() {
        Some(left) => left,
        None if bucket["remaining_amount"].as_i64().is_some_and(|amount| amount > 0) => return Bucket::Skipped,
        // `printmode.bucketJSON` tags `remaining_fraction` with `omitempty`, so 0.0 remaining is omitted. With a
        // reset time that's the only reading; without one, the plain `response` text beside it must say 0%, so a
        // renamed field never reads as a used-up limit.
        None if resets_at.is_some() || used_up_in(text, group, bucket) => 0.0,
        None => return Bucket::Malformed,
    };
    let (id, label) = cli_bucket_names(group, bucket);
    Bucket::Window(Window::new(id, label, ((1.0 - left) * 100.0).clamp(0.0, 100.0), resets_at))
}

/// Whether the `response` text (`<group>\t<bucket name>\t<remaining>%\t<reset>` lines) says `bucket` has 0% left.
fn used_up_in(text: &str, group: &str, bucket: &Value) -> bool {
    let Some(name) = bucket["name"].as_str() else { return false };
    text.lines().any(|line| {
        let mut cols = line.split('\t');
        cols.next() == Some(group) && cols.next() == Some(name) && cols.next().map(str::trim) == Some("0%")
    })
}

fn cli_bucket_names(group_name: &str, bucket: &Value) -> (String, String) {
    let id = bucket["id"].as_str().unwrap_or_default();
    if !id.is_empty()
        && let Some(limit) = super::LIMITS.iter().find(|limit| limit.bucket == id)
    {
        return (limit.id.to_owned(), limit.label.to_owned());
    }
    let name = bucket.get("name").and_then(Value::as_str).unwrap_or_default();
    let window = bucket.get("window").and_then(Value::as_str).unwrap_or_default();
    let hint = if window.is_empty() { name } else { window };
    let hint_lower = hint.to_ascii_lowercase();
    let span = if hint_lower == "5h" || hint_lower.contains("five hour") || hint_lower.contains("five_hour") {
        "5h"
    } else if hint_lower == "7d" || hint_lower.contains("weekly") || hint_lower == "1w" {
        "7d"
    } else if !name.is_empty() {
        name.trim_end_matches(" Limit Remaining").trim_end_matches(" Limit")
    } else if !window.is_empty() {
        window
    } else {
        id
    };
    if let Some(limit) = super::LIMITS.iter().find(|limit| group_name.contains(limit.group) && span == limit.span) {
        return (limit.id.to_owned(), limit.label.to_owned());
    }
    if !group_name.is_empty() {
        let trimmed_group = group_name.trim_end_matches(" Models").trim_end_matches(" models");
        let label = if span.is_empty() { trimmed_group.to_owned() } else { format!("{trimmed_group} {span}") };
        return (crate::usage::slug(&label), label);
    }
    if !id.is_empty() {
        return (crate::usage::slug(id), id.to_owned());
    }
    ("quota".to_owned(), "Usage".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exhausted_limit_without_a_reset_time_is_used_up() {
        let doc = serde_json::json!({"response": "Claude and GPT models\tWeekly Limit Remaining\t0%\t\nClaude and GPT models\tFive Hour Limit Remaining\t100%\t\n", "command": {"name": "usage", "data": {"groups": [{
            "name": "Claude and GPT models",
            "buckets": [
                {"id": "3p-weekly", "name": "Weekly Limit Remaining", "window": "weekly"},
                {"id": "3p-5h", "name": "Five Hour Limit Remaining", "window": "5h", "remaining_fraction": 1}
            ]
        }]}}});
        let windows = parse_cli_json(&doc).expect("a reading");
        assert_eq!(windows.len(), 2, "the exhausted limit is kept");
        assert_eq!(windows[0].id, "claude_seven_day");
        assert!((windows[0].percent - 100.0).abs() < 1e-9);
        assert_eq!(windows[0].resets_at, None);
    }
    use serde_json::json;

    #[test]
    fn only_a_missing_or_dead_login_counts_as_signed_out() {
        assert!(agy_says_signed_out(
            "Error: Please sign in to view account usage. Launch the CLI without arguments to sign in."
        ));
        assert!(agy_says_signed_out(r#"oauth2: "invalid_grant" "Bad Request""#));
        assert!(!agy_says_signed_out("Signed in as someone@example.com, but the quota service is unavailable"));
        assert!(!agy_says_signed_out("You are logged in; failed to reach cloudcode-pa.googleapis.com"));
    }

    #[test]
    fn a_run_is_told_apart_by_its_output() {
        let reading =
            r#"{"status":"SUCCESS","response":"Please sign in","command":{"name":"usage","data":{"groups":[]}}}"#;
        assert_eq!(
            classify(reading, "warning: not authenticated for telemetry", true),
            Ok(Some(vec![])),
            "a full reading wins"
        );
        assert_eq!(classify("", "Error: Please sign in to view account usage.", false), Ok(None));
        assert_eq!(classify(r#"{"status":"ERROR","error":"Please sign in to view usage"}"#, "", true), Ok(None));
        assert_eq!(classify("", "", true), Ok(None));
        assert_eq!(classify("", "failed to reach cloudcode-pa.googleapis.com", false), Err(Stage::Prompt));
        assert_eq!(
            classify(r#"{"status":"ERROR","error":"quota service unavailable"}"#, "", false),
            Err(Stage::Prompt)
        );
        assert_eq!(classify(r#"{"status":"ERROR","error":"quota service unavailable"}"#, "", true), Err(Stage::Prompt));
        assert_eq!(classify("not json", "", false), Err(Stage::Prompt));
        assert_eq!(classify("not json", "", true), Err(Stage::Parse));
        assert_eq!(
            classify(r#"{"status":"SUCCESS","command":{"name":"usage","data":{}}}"#, "", true),
            Err(Stage::Parse)
        );
    }

    #[test]
    fn parses_agy_cli_usage_json_for_known_and_extra_buckets() {
        let doc = json!({
            "conversation_id": "",
            "status": "SUCCESS",
            "response": "rendered markdown",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [
                        {
                            "name": "Gemini Models",
                            "buckets": [
                                {
                                    "id": "gemini-weekly",
                                    "name": "Weekly Limit",
                                    "window": "7d",
                                    "remaining_fraction": 0.91,
                                    "reset_time": "2026-11-07T05:50:00Z"
                                },
                                {
                                    "id": "gemini-5h",
                                    "name": "Five Hour Limit",
                                    "window": "5h",
                                    "remaining_fraction": 1.0,
                                    "reset_time": "2026-11-05T21:08:00Z"
                                }
                            ]
                        },
                        {
                            "name": "Claude and GPT models",
                            "buckets": [
                                {
                                    "id": "3p-weekly",
                                    "name": "Weekly Limit",
                                    "window": "7d",
                                    "remaining_fraction": 0.42,
                                    "reset_time": "2026-11-06T05:21:00Z"
                                },
                                {
                                    "id": "3p-5h",
                                    "name": "Five Hour Limit",
                                    "window": "5h",
                                    "reset_time": "2026-11-05T21:08:00Z"
                                }
                            ]
                        },
                        {
                            "name": "Gemini 4 Argon",
                            "buckets": [
                                {
                                    "id": "gemini-argon-wtu-weekly",
                                    "name": "Gemini 4 Argon Weekly Limit",
                                    "window": "7d",
                                    "remaining_fraction": 0.0
                                }
                            ]
                        },
                        {
                            "name": "Flash Lite Models",
                            "buckets": [
                                {
                                    "id": "flash-lite-weekly",
                                    "name": "Weekly Limit",
                                    "window": "7d",
                                    "remaining_fraction": 0.25
                                },
                                {
                                    "id": "flash-lite-daily",
                                    "name": "Daily Limit",
                                    "disabled": true
                                }
                            ]
                        }
                    ]
                }
            }
        });
        let windows = parse_cli_json(&doc).unwrap();
        let names: Vec<_> = windows.iter().map(|w| (w.id.as_str(), w.label.as_str())).collect();
        assert_eq!(
            names,
            [
                ("seven_day", "Gemini 7d"),
                ("five_hour", "Gemini 5h"),
                ("claude_seven_day", "Claude 7d"),
                ("claude_five_hour", "Claude 5h"),
                ("argon", "Argon Weekly"),
                ("flash_lite_7d", "Flash Lite 7d"),
            ]
        );
        assert!((windows[0].percent - 9.0).abs() < 1e-9);
        assert_eq!(windows[0].resets_at, crate::usage::iso_ms("2026-11-07T05:50:00Z"));
        assert!((windows[1].percent - 0.0).abs() < 1e-9);
        assert!((windows[3].percent - 100.0).abs() < 1e-9, "omitted 0.0 with reset_time is 100% used");
        assert!((windows[4].percent - 100.0).abs() < 1e-9);
        assert!((windows[5].percent - 75.0).abs() < 1e-9);
    }

    #[test]
    fn cli_usage_json_distinguishes_empty_limits_from_changed_schema() {
        let empty = json!({"status": "SUCCESS", "command": {"name": "usage", "data": {"groups": []}}});
        assert_eq!(parse_cli_json(&empty), Some(vec![]));

        let all_disabled = json!({
            "command": {"name": "usage", "data": {"groups": [{"name": "Gemini", "buckets": [{"id": "g", "disabled": true}]}]}}
        });
        assert_eq!(parse_cli_json(&all_disabled), Some(vec![]));

        let changed_bucket = json!({
            "command": {"name": "usage", "data": {"groups": [{"name": "Gemini", "buckets": [{"id": "gemini-5h", "quota_left": 0.5}]}]}}
        });
        assert_eq!(parse_cli_json(&changed_bucket), None);
        assert_eq!(parse_cli_json(&json!({"status": "SUCCESS", "response": "changed"})), None);
    }

    #[test]
    fn only_the_usage_commands_documented_shape_is_a_reading() {
        let groups = json!({"groups": []});
        assert_eq!(parse_cli_json(&json!({"data": groups})), None);
        assert_eq!(parse_cli_json(&json!({"response": groups})), None);
        assert_eq!(parse_cli_json(&groups), None);
        assert_eq!(parse_cli_json(&json!({"command": {"name": "other", "data": groups}})), None);
    }
}
