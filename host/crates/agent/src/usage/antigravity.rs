//! Antigravity's quota. A login `agy` signed in (a CLI token file in its folder, or the default login's OS keychain)
//! reads `agy usage --json`; a login only the registry build (`antigravity-acp`) signed in reads that build's
//! `/usage` report; and the default login falls back to the language server of a running Antigravity app. No login
//! goes to Google from here: each of these asks with its own login.

use semver::Version;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::reading::Stage;
use super::{App, Window};
use crate::backends::antigravity::Cli;

const BODY: &str =
    r#"{"metadata":{"ideName":"antigravity","extensionName":"antigravity","ideVersion":"unknown","locale":"en"}}"#;
const CLI_TOKEN_FILES: [&str; 2] = ["antigravity-oauth-token", "jetski-cli-oauth-token"];
const CLI_USAGE_TIMEOUT: Duration = Duration::from_secs(20);
/// The first `agy` with the `usage` command.
const USAGE_MIN: Version = Version::new(1, 5, 22);

/// The default login's quota. `gemini_home` is the `GEMINI_HOME` saved for the agent, if any.
pub async fn collect(app: &dyn App, gemini_home: Option<&Path>) -> Option<Vec<Window>> {
    let (slot, explicit_gemini_home) = resolve_default_slot(gemini_home);
    collect_with_default_slot(app, slot.as_deref(), explicit_gemini_home).await
}

async fn collect_with_default_slot(
    app: &dyn App,
    default_slot: Option<&Path>,
    explicit_gemini_home: bool,
) -> Option<Vec<Window>> {
    let cli = usage_cli().await;
    if let Some(cli) = &cli {
        if let Some(slot) = default_slot.filter(|slot| crate::accounts::antigravity_cli_signed_in(slot)) {
            if let Some(windows) =
                super::reading::guarded_optional_for(app, "antigravity", "antigravity", cli_reading(cli, slot)).await
            {
                return Some(windows);
            }
        } else if cfg!(not(windows))
            && !explicit_gemini_home
            && let Some(windows) =
                super::reading::guarded_optional_for(app, "antigravity", "antigravity", cli_reading_keychain(cli)).await
        {
            return Some(windows);
        }
    }
    if !registry_build_here() {
        return from_language_server().await;
    }
    // With `agy usage` at hand only a login the registry build signed in still needs that build's `/usage`, so
    // installing `agy` doesn't take such a login's reading away.
    let ask_registry =
        if cli.is_some() { registry_signed_in(default_slot) } else { signed_in_or_unknown(default_slot) };
    if ask_registry
        && let Some(windows) = super::acp_read::command_reading(app, "antigravity-acp", "usage", parse_report).await
    {
        return Some(windows);
    }
    from_language_server().await
}

/// One login profile's quota: `agy usage --json` for a CLI token, or the registry build's `/usage` for a login it
/// signed in; never the desktop app's language server, which answers for the default login only. The app passes the
/// profile's folder (its `GEMINI_HOME`), so this crate doesn't need to know where Codync keeps login profiles. A
/// profile keeps its tokens in files, so its folder tells which login it holds.
pub async fn collect_profile(app: &dyn App, profile: &str, slot: Option<&Path>) -> Option<Vec<Window>> {
    let guard_key = format!("antigravity:{profile}");
    if let Some(slot) = slot.filter(|slot| crate::accounts::antigravity_cli_signed_in(slot))
        && let Some(cli) = usage_cli().await
    {
        return super::reading::guarded_optional_for(app, &guard_key, "antigravity", cli_reading(&cli, slot)).await;
    }
    if !registry_build_here() || !registry_signed_in(slot) {
        return None;
    }
    super::acp_read::command_reading_for(app, "antigravity-acp", &guard_key, "usage", parse_report).await
}

/// The `agy` that has the `usage` command; none in the tests' disposable hosts.
async fn usage_cli() -> Option<Cli> {
    if crate::backends::agent_checks_off() {
        return None;
    }
    let cli = tokio::task::spawn_blocking(crate::backends::antigravity::cli).await.ok()?.ok()?;
    (cli.version >= USAGE_MIN).then_some(cli)
}

fn registry_build_here() -> bool {
    crate::setup::get().data_dir.join("agents/antigravity-acp").is_dir()
}

fn resolve_default_slot(saved_gemini_home: Option<&Path>) -> (Option<PathBuf>, bool) {
    if let Some(home) = saved_gemini_home.filter(|home| !home.as_os_str().is_empty()) {
        return (Some(home.to_path_buf()), true);
    }
    if let Some(home) = std::env::var_os("GEMINI_HOME").filter(|home| !home.is_empty()) {
        return (Some(PathBuf::from(home)), true);
    }
    (dirs::home_dir().map(|home| home.join(".gemini")), false)
}

/// Whether the slot holds a token only the registry build reads.
fn registry_signed_in(slot: Option<&Path>) -> bool {
    slot.is_some_and(crate::accounts::antigravity_registry_signed_in)
}

/// Windows has no command `BROWSER` could name to keep the signed-out adapter from opening a browser, so its
/// reading needs a login the registry build reads (off macOS kept only in files).
fn signed_in_or_unknown(slot: Option<&Path>) -> bool {
    cfg!(not(windows)) || registry_signed_in(slot)
}

/// The `### Quota Limits` part of the ACP server's `/usage` report. `None`: it has no numbers this
/// time, or its format changed. A plan with no limits at all is an empty reading.
fn parse_report(text: &str) -> Option<Vec<Window>> {
    let (_, limits) = text.split_once("### Quota Limits")?;
    let mut group = "";
    let mut windows = Vec::new();
    for line in limits.lines() {
        if let Some(name) = line.strip_prefix("- **").and_then(|rest| rest.strip_suffix("**")) {
            group = name;
        } else if let Some(window) = report_window(group, line) {
            windows.push(window);
        }
    }
    let none_to_report = ["Not applicable", "No quota limits"].iter().any(|text| limits.contains(text));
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

/// A limit as both sources name it. Its row keeps the id and label named for the model whichever
/// source reads it.
struct Limit {
    /// The language server's `bucketId`.
    bucket: &'static str,
    /// Part of the ACP report's group name.
    group: &'static str,
    /// The ACP report's bucket, as [`report_names`] shortens it.
    span: &'static str,
    id: &'static str,
    label: &'static str,
}

const LIMITS: [Limit; 5] = [
    Limit { bucket: "gemini-5h", group: "Gemini Models", span: "5h", id: "five_hour", label: "Gemini 5h" },
    Limit { bucket: "gemini-weekly", group: "Gemini Models", span: "7d", id: "seven_day", label: "Gemini 7d" },
    Limit { bucket: "3p-5h", group: "Claude and GPT models", span: "5h", id: "claude_five_hour", label: "Claude 5h" },
    Limit {
        bucket: "3p-weekly",
        group: "Claude and GPT models",
        span: "7d",
        id: "claude_seven_day",
        label: "Claude 7d",
    },
    Limit { bucket: "gemini-argon-wtu-weekly", group: "Argon", span: "7d", id: "argon", label: "Argon Weekly" },
];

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
    (super::slug(&label), label)
}

fn report_reset(text: &str) -> Option<i64> {
    let at = text.trim().strip_prefix("(resets ")?.strip_suffix(')')?;
    let parsed = chrono::NaiveDateTime::parse_from_str(at, "%b %d, %Y, %H:%M UTC").ok()?;
    Some(parsed.and_utc().timestamp_millis())
}

async fn from_language_server() -> Option<Vec<Window>> {
    let target = tokio::task::spawn_blocking(find_server).await.ok().flatten()?;
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()
        .ok()?;
    for port in &target.https {
        if let Some(windows) = ask(&client, &format!("https://127.0.0.1:{port}"), &target.csrf).await {
            return Some(windows);
        }
    }
    if let Some(port) = target.http
        && let Some(windows) = ask(&client, &format!("http://127.0.0.1:{port}"), &target.csrf).await
    {
        return Some(windows);
    }
    tracing::debug!("antigravity language server had no quota");
    None
}

struct Server {
    csrf: String,
    https: Vec<u16>,
    http: Option<u16>,
}

async fn ask(client: &reqwest::Client, base: &str, csrf: &str) -> Option<Vec<Window>> {
    for method in ["RetrieveUserQuotaSummary", "GetUserStatus"] {
        let url = format!("{base}/exa.language_server_pb.LanguageServerService/{method}");
        let response = client
            .post(&url)
            .header("X-Codeium-Csrf-Token", csrf)
            .header("Connect-Protocol-Version", "1")
            .header("Content-Type", "application/json")
            .body(BODY)
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            continue;
        }
        let body: Value = response.json().await.ok()?;
        let windows = parse(&body);
        if !windows.is_empty() {
            return Some(windows);
        }
    }
    None
}

fn find_server() -> Option<Server> {
    let processes = processes();
    let (pid, command) = processes.into_iter().find(|(_, command)| is_antigravity(command))?;
    let csrf = flag(&command, "--csrf_token")?;
    let https = listen_ports(pid);
    let http = flag(&command, "--extension_server_port").and_then(|p| p.parse().ok());
    Some(Server { csrf, https, http })
}

fn is_antigravity(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    let named = lower.contains("language_server") || lower.contains("agy");
    let ours = lower.contains("antigravity") || lower.contains("--app_data_dir");
    named && ours && command.contains("--csrf_token")
}

fn flag(command: &str, name: &str) -> Option<String> {
    let mut parts = command.split_whitespace();
    while let Some(part) = parts.next() {
        if let Some(value) = part.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')).filter(|s| !s.is_empty()) {
            return Some(value.to_owned());
        }
        if part == name {
            return parts.next().filter(|s| !s.is_empty()).map(str::to_owned);
        }
    }
    None
}

/// macOS `pgrep -a` includes ancestors and prints only pids. `-lf` prints the pid
/// and the full argument list. Linux `-a -f` is the command that does the same.
#[cfg(unix)]
fn processes() -> Vec<(u32, String)> {
    #[cfg(target_os = "macos")]
    let args: &[&str] = &["-lf", "language_server|agy"];
    #[cfg(not(target_os = "macos"))]
    let args: &[&str] = &["-a", "-f", "language_server|agy"];
    let Ok(out) = std::process::Command::new("pgrep").args(args).output() else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (pid, command) = line.split_once(' ')?;
            Some((pid.parse().ok()?, command.to_owned()))
        })
        .collect()
}

#[cfg(windows)]
fn processes() -> Vec<(u32, String)> {
    let Ok(out) = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -match 'antigravity' } | Select-Object ProcessId, CommandLine | ConvertTo-Json -Compress",
        ])
        .output()
    else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_slice::<Value>(&out.stdout) else { return Vec::new() };
    let rows = value.as_array().cloned().unwrap_or_else(|| vec![value]);
    rows.into_iter()
        .filter_map(|row| {
            let pid = u32::try_from(row["ProcessId"].as_i64()?).ok()?;
            Some((pid, row["CommandLine"].as_str()?.to_owned()))
        })
        .collect()
}

#[cfg(unix)]
fn listen_ports(pid: u32) -> Vec<u16> {
    let out = std::process::Command::new("lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-a", "-p", &pid.to_string()])
        .output()
        .ok();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    ports_in(&text)
}

#[cfg(windows)]
fn listen_ports(pid: u32) -> Vec<u16> {
    let out = std::process::Command::new("netstat").args(["-ano", "-p", "tcp"]).output().ok();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let pid_text = pid.to_string();
    text.lines()
        .filter(|line| line.contains("LISTENING") && line.split_whitespace().next_back() == Some(pid_text.as_str()))
        .filter_map(|line| line.split(':').nth(1)?.split_whitespace().next()?.parse().ok())
        .collect()
}

#[cfg(unix)]
fn ports_in(text: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    // Keep the IPv6 brackets, so `[::1]:port` stays one address instead of a stray port 1.
    for token in text.split(|c: char| !c.is_ascii_digit() && c != ':' && c != '[' && c != ']') {
        let Some(port) = token.rsplit(':').next().filter(|s| !s.is_empty()) else { continue };
        if token.contains(':')
            && let Ok(port) = port.parse()
            && !ports.contains(&port)
        {
            ports.push(port);
        }
    }
    ports
}

fn parse(body: &Value) -> Vec<Window> {
    let groups = body["response"]["groups"].as_array().or_else(|| body["groups"].as_array());
    if let Some(groups) = groups {
        let windows = summary(groups);
        if !windows.is_empty() {
            return windows;
        }
    }
    models(body)
}

fn summary(groups: &[Value]) -> Vec<Window> {
    let mut by_id: std::collections::HashMap<&str, &Value> = std::collections::HashMap::new();
    for group in groups {
        if let Some(buckets) = group["buckets"].as_array() {
            for bucket in buckets {
                if let Some(id) = bucket["bucketId"].as_str() {
                    by_id.entry(id).or_insert(bucket);
                }
            }
        }
    }
    LIMITS
        .iter()
        .filter_map(|limit| {
            let item = by_id.get(limit.bucket)?;
            let left = item["remainingFraction"].as_f64()?;
            let used = ((1.0 - left) * 100.0).clamp(0.0, 100.0);
            Some(Window::new(limit.id, limit.label, used, epoch_ms(&item["resetTime"])))
        })
        .collect()
}

fn models(body: &Value) -> Vec<Window> {
    let configs = body["userStatus"]["cascadeModelConfigData"]["clientModelConfigs"]
        .as_array()
        .or_else(|| body["clientModelConfigs"].as_array());
    let Some(configs) = configs else { return Vec::new() };
    configs
        .iter()
        .filter_map(|item| {
            let label = item["label"].as_str().filter(|s| !s.is_empty())?;
            let left = item["quotaInfo"]["remainingFraction"].as_f64()?;
            Some(Window::new(
                super::slug(label),
                label,
                ((1.0 - left) * 100.0).clamp(0.0, 100.0),
                epoch_ms(&item["quotaInfo"]["resetTime"]),
            ))
        })
        .collect()
}

fn epoch_ms(v: &Value) -> Option<i64> {
    if let Some(text) = v.as_str() {
        return super::iso_ms(text);
    }
    let n = v.as_i64().or_else(|| v.as_f64().and_then(super::finite_i64))?;
    Some(if n > 100_000_000_000 { n } else { n.saturating_mul(1000) })
}

/// Isolated `HOME` holding only the target slot's `agy` file tokens in `.gemini/antigravity-cli`. `agy usage` has
/// no `--gemini-dir`, and with only `GEMINI_HOME` set it still reads the OS keychain's default login (agy 1.5.27),
/// so a profile would get the default login's numbers. The copies live in the host's own data folder (private,
/// unlike the shared temp folder) and are removed when the reading ends; a host killed meanwhile leaves them for
/// the next start's first reading to sweep.
struct UsageHome {
    root: PathBuf,
}

impl Drop for UsageHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl UsageHome {
    fn from_slot(slot: &Path) -> Option<Self> {
        let home = Self { root: new_usage_dir(&crate::setup::get().data_dir.join("agy-usage"))? };
        let gemini_dir = home.root.join(".gemini");
        let cli_dir = gemini_dir.join("antigravity-cli");
        create_private_dir(&gemini_dir).ok()?;
        create_private_dir(&cli_dir).ok()?;

        let src_dir = slot.join("antigravity-acp");
        let mut copied = 0usize;
        for file in CLI_TOKEN_FILES {
            let src = src_dir.join(file);
            if !src.is_file() {
                continue;
            }
            if copy_private_file(&src, &cli_dir.join(file)).is_ok() {
                copied += 1;
            }
        }
        (copied > 0).then_some(home)
    }
}

/// A new private folder under `base`. This process's first one sweeps `base` first: copies an earlier host left
/// when it was killed during a reading.
fn new_usage_dir(base: &Path) -> Option<PathBuf> {
    static SWEPT: std::sync::Once = std::sync::Once::new();
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    SWEPT.call_once(|| {
        if let Err(e) = std::fs::remove_dir_all(base)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(error = format!("{e:#}"), "couldn't sweep earlier Antigravity usage folders");
        }
    });
    // The data folder itself may not exist yet; creating `base` below reports that.
    if let Some(parent) = base.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Err(e) = create_private_dir(base)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        tracing::debug!(error = format!("{e:#}"), "couldn't make the Antigravity usage folder");
        return None;
    }
    (0..16).find_map(|_| {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let candidate = base.join(format!("{}-{n}", std::process::id()));
        create_private_dir(&candidate).is_ok().then_some(candidate)
    })
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new().mode(0o700).create(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(path)
    }
}

fn copy_private_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut input = std::fs::File::open(src)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut output = opts.open(dst)?;
    std::io::copy(&mut input, &mut output)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dst, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

async fn cli_reading(cli: &Cli, slot: &Path) -> Result<Option<Vec<Window>>, Stage> {
    let slot = slot.to_path_buf();
    let Some(usage_home) = tokio::task::spawn_blocking(move || UsageHome::from_slot(&slot)).await.ok().flatten() else {
        return Ok(None);
    };

    let mut cmd = tokio::process::Command::new(&cli.path);
    cmd.args(["usage", "--json"])
        .current_dir(&usage_home.root)
        .env("HOME", &usage_home.root)
        .env("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1")
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .env("BROWSER", "true")
        .env_remove("GEMINI_HOME")
        .env_remove("GEMINI_API_KEY")
        .env_remove("GOOGLE_API_KEY")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.env("USERPROFILE", &usage_home.root);

    run_cli_usage(cmd, Some(usage_home)).await
}

/// Non-Windows default account reading when tokens live in the OS keychain rather than files:
/// preserves real `HOME` so `agy` can reach the login keychain while still disabling auto-update,
/// browser popups, and env overrides.
async fn cli_reading_keychain(cli: &Cli) -> Result<Option<Vec<Window>>, Stage> {
    let mut cmd = tokio::process::Command::new(&cli.path);
    cmd.args(["usage", "--json"])
        .env("AGY_CLI_DISABLE_AUTO_UPDATE", "true")
        .env("BROWSER", "true")
        .env_remove("AGY_CLI_FORCE_FILE_TOKEN_STORAGE")
        .env_remove("GEMINI_HOME")
        .env_remove("GEMINI_API_KEY")
        .env_remove("GOOGLE_API_KEY")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(home) = dirs::home_dir() {
        cmd.current_dir(home);
    }

    run_cli_usage(cmd, None).await
}

async fn run_cli_usage(
    mut cmd: tokio::process::Command,
    cleanup: Option<UsageHome>,
) -> Result<Option<Vec<Window>>, Stage> {
    let child = cmd.spawn().map_err(|error| {
        tracing::debug!(error = format!("{error:#}"), "failed to spawn agy usage");
        Stage::Start
    })?;
    let output = tokio::time::timeout(CLI_USAGE_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| Stage::Timeout)?
        .map_err(|error| {
        tracing::debug!(error = format!("{error:#}"), "agy usage wait failed");
        Stage::Prompt
    })?;
    drop(cleanup);

    let stdout = crate::shell::strip_ansi(&String::from_utf8_lossy(&output.stdout));
    let stderr = crate::shell::strip_ansi(&String::from_utf8_lossy(&output.stderr));
    if stdout.trim().is_empty() {
        if says_signed_out(&stderr) {
            return Ok(None);
        }
        return if output.status.success() { Ok(None) } else { Err(Stage::Prompt) };
    }

    let Ok(doc) = serde_json::from_str::<Value>(&stdout) else {
        if says_signed_out(&stdout) || says_signed_out(&stderr) {
            return Ok(None);
        }
        return Err(if output.status.success() { Stage::Parse } else { Stage::Prompt });
    };

    if doc["error"].as_str().is_some_and(says_signed_out)
        || doc["response"].as_str().is_some_and(says_signed_out)
        || says_signed_out(&stderr)
    {
        return Ok(None);
    }

    if let Some(windows) = parse_cli_json(&doc) {
        return Ok(Some(windows));
    }

    let has_error = doc["error"].as_str().is_some_and(|s| !s.trim().is_empty())
        || doc["status"].as_str().is_some_and(|s| s.eq_ignore_ascii_case("ERROR"));
    if has_error || !output.status.success() {
        return Err(Stage::Prompt);
    }
    Err(Stage::Parse)
}

/// Whether `agy` said the login has no usable token (agy 1.5.27: "Please sign in to view account usage.", or
/// Google's `invalid_grant` for a revoked one). Only phrases that name a missing or dead login: any other error is
/// a failed reading, reported as one.
fn says_signed_out(text: &str) -> bool {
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

/// Parses `agy usage --json` (`*steps.JSONOutput` wrapping `command.data.groups`, or direct `data`/`groups`).
/// Returns `Some(vec![])` when the account has no quota buckets or all buckets are disabled, and `None` when
/// the payload schema no longer matches.
fn parse_cli_json(doc: &Value) -> Option<Vec<Window>> {
    let data = if let Some(command) = doc.get("command").and_then(Value::as_object) {
        if let Some(name) = command.get("name").and_then(Value::as_str)
            && name != "usage"
        {
            return None;
        }
        command.get("data").filter(|v| v.is_object())?
    } else if let Some(data) = doc.get("data").filter(|v| v.is_object()) {
        data
    } else if let Some(response) = doc.get("response").filter(|v| v.is_object()) {
        response
    } else if doc.get("groups").is_some() {
        doc
    } else {
        return None;
    };

    let description_no_limits = data.get("description").and_then(Value::as_str).is_some_and(|text| {
        let lower = text.to_ascii_lowercase();
        lower.contains("not applicable") || lower.contains("no quota")
    });

    let groups = match data.get("groups") {
        Some(Value::Array(groups)) => groups.as_slice(),
        Some(Value::Null) => return Some(Vec::new()),
        None if description_no_limits => return Some(Vec::new()),
        _ => return None,
    };

    let mut windows = Vec::new();
    let mut saw_missing_fraction = false;
    for group in groups {
        let group_name = group.get("name").and_then(Value::as_str).unwrap_or_default();
        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            if group.get("buckets").is_some_and(Value::is_null) {
                continue;
            }
            saw_missing_fraction = true;
            continue;
        };
        for bucket in buckets {
            if bucket.get("disabled").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            let reset_val = bucket.get("reset_time").or_else(|| bucket.get("resetTime"));
            let resets_at = reset_val.and_then(epoch_ms);
            let left = if let Some(left) =
                bucket.get("remaining_fraction").or_else(|| bucket.get("remainingFraction")).and_then(Value::as_f64)
            {
                left
            } else if bucket
                .get("remaining_amount")
                .or_else(|| bucket.get("remainingAmount"))
                .and_then(Value::as_i64)
                .is_some_and(|amount| amount > 0)
            {
                continue;
            } else if resets_at.is_some() {
                // `printmode.bucketJSON` tags `remaining_fraction` with `omitempty`, so 0.0 remaining can be omitted.
                0.0
            } else {
                saw_missing_fraction = true;
                continue;
            };
            let (id, label) = cli_bucket_names(group_name, bucket);
            let used = ((1.0 - left) * 100.0).clamp(0.0, 100.0);
            windows.push(Window::new(id, label, used, resets_at));
        }
    }

    (!windows.is_empty() || !saw_missing_fraction).then_some(windows)
}

fn cli_bucket_names(group_name: &str, bucket: &Value) -> (String, String) {
    let id = bucket.get("id").or_else(|| bucket.get("bucketId")).and_then(Value::as_str).unwrap_or_default();
    if !id.is_empty()
        && let Some(limit) = LIMITS.iter().find(|limit| limit.bucket == id)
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
    if let Some(limit) = LIMITS.iter().find(|limit| group_name.contains(limit.group) && span == limit.span) {
        return (limit.id.to_owned(), limit.label.to_owned());
    }
    if !group_name.is_empty() {
        let trimmed_group = group_name.trim_end_matches(" Models").trim_end_matches(" models");
        let label = if span.is_empty() { trimmed_group.to_owned() } else { format!("{trimmed_group} {span}") };
        return (super::slug(&label), label);
    }
    if !id.is_empty() {
        return (super::slug(id), id.to_owned());
    }
    ("quota".to_owned(), "Quota".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(test)]
    struct TempDir(PathBuf);

    #[cfg(test)]
    impl TempDir {
        fn new(prefix: &str) -> Self {
            let path = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("create the test directory");
            Self(path)
        }
    }

    #[cfg(test)]
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(test)]
    impl std::ops::Deref for TempDir {
        type Target = Path;

        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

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
        assert_eq!(w[0].resets_at, super::super::iso_ms("2026-11-07T05:50:00Z"));
        assert_eq!(w[3].resets_at, None, "no reset was reported");
    }

    #[test]
    fn only_a_missing_or_dead_login_counts_as_signed_out() {
        assert!(says_signed_out(
            "Error: Please sign in to view account usage. Launch the CLI without arguments to sign in."
        ));
        assert!(says_signed_out(r#"oauth2: "invalid_grant" "Bad Request""#));
        assert!(!says_signed_out("Signed in as someone@example.com, but the quota service is unavailable"));
        assert!(!says_signed_out("You are logged in; failed to reach cloudcode-pa.googleapis.com"));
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

    #[test]
    fn a_summary_is_the_share_used() {
        let body = json!({"response":{"groups":[{"buckets":[
            {"bucketId":"gemini-5h","remainingFraction":0.2,"resetTime":"2026-10-25T12:00:00Z"},
            {"bucketId":"3p-weekly","remainingFraction":0.5}
        ]}]}});
        let w = parse(&body);
        // Named for its model, like the Claude rows: clients show a bare "5-hour" as Claude's "Session".
        assert_eq!(w[0].label, "Gemini 5h");
        assert!((w[0].percent - 80.0).abs() < 1e-9);
        assert!(w[0].resets_at.is_some());
        assert_eq!(w[1].label, "Claude 7d");
        assert!((w[1].percent - 50.0).abs() < 1e-9);
    }

    #[test]
    fn the_csrf_flag_and_an_unrelated_process_are_told_apart() {
        let line =
            "/Applications/Antigravity.app/language_server_macos --csrf_token secret --extension_server_port 1234";
        assert!(is_antigravity(line));
        assert_eq!(flag(line, "--csrf_token").as_deref(), Some("secret"));
        assert_eq!(flag(line, "--extension_server_port").as_deref(), Some("1234"));
        assert!(!is_antigravity("agy --help"));
    }

    #[cfg(unix)]
    #[test]
    fn a_listen_line_keeps_the_port_once() {
        let text = "codync-host 123 user 10u IPv4 TCP 127.0.0.1:19223 (LISTEN)\n\
                    codync-host 123 user 11u IPv6 TCP [::1]:19223 (LISTEN)\n\
                    codync-host 123 user 12u IPv4 TCP *:43122 (LISTEN)\n";
        assert_eq!(ports_in(text), vec![19223, 43122]);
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
        assert_eq!(windows[0].resets_at, super::super::iso_ms("2026-11-07T05:50:00Z"));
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
    fn usage_home_isolates_cli_tokens_with_private_permissions_and_cleans_up() {
        let slot = TempDir::new("codync-agy-slot");
        let acp_dir = slot.join("antigravity-acp");
        std::fs::create_dir_all(&acp_dir).unwrap();
        std::fs::write(acp_dir.join("antigravity-oauth-token"), "oauth-secret-a").unwrap();
        std::fs::write(acp_dir.join("jetski-cli-oauth-token"), "jetski-secret-b").unwrap();
        std::fs::write(acp_dir.join("acp_token.json"), "{}").unwrap();

        let home = UsageHome::from_slot(&slot).expect("usage home created");
        let root = home.root.clone();
        let cli_dir = root.join(".gemini/antigravity-cli");
        assert_eq!(std::fs::read_to_string(cli_dir.join("antigravity-oauth-token")).unwrap(), "oauth-secret-a");
        assert_eq!(std::fs::read_to_string(cli_dir.join("jetski-cli-oauth-token")).unwrap(), "jetski-secret-b");
        assert!(!cli_dir.join("acp_token.json").exists(), "legacy .par file is not copied");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = std::fs::metadata(&cli_dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            for file in CLI_TOKEN_FILES {
                let mode = std::fs::metadata(cli_dir.join(file)).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600);
            }
        }

        drop(home);
        assert!(!root.exists(), "temp UsageHome must be removed on Drop");

        let legacy_only = TempDir::new("codync-agy-legacy-slot");
        std::fs::create_dir_all(legacy_only.join("antigravity-acp")).unwrap();
        std::fs::write(legacy_only.join("antigravity-acp/acp_token.json"), "{}").unwrap();
        assert!(UsageHome::from_slot(&legacy_only).is_none());
    }

    #[cfg(unix)]
    struct StubApp {
        starts: std::sync::atomic::AtomicUsize,
        reports: crate::Mutex<Vec<(String, Result<(), Stage>)>>,
    }

    #[cfg(unix)]
    impl StubApp {
        fn new() -> Self {
            Self { starts: std::sync::atomic::AtomicUsize::new(0), reports: crate::Mutex::new(Vec::new()) }
        }
    }

    #[cfg(unix)]
    impl App for StubApp {
        fn start<'a>(
            &'a self,
            _backend: &'a str,
            _extra: &'a [(&'a str, &'a str)],
        ) -> futures::future::BoxFuture<'a, anyhow::Result<super::super::Started>> {
            self.starts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { Err(anyhow::anyhow!("acp server must not be started")) })
        }

        fn kept_session(&self, _backend: &str) -> Option<String> {
            None
        }

        fn keep_session(&self, _backend: &str, _id: &str) -> anyhow::Result<()> {
            Ok(())
        }

        fn report(&self, agent: &str, check: Result<(), Stage>) {
            crate::LockExt::locked(&self.reports).push((agent.to_owned(), check));
        }
    }

    #[cfg(unix)]
    fn write_mock_agy(dir: &Path, usage_body: &str, record_file: Option<&Path>) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("agy");
        let record_cmd = record_file.map_or_else(String::new, |p| {
            format!(
                r#"printf '%s\n%s\n%s\n%s\n%s\n%s\n%s\n' "$HOME" "$AGY_CLI_FORCE_FILE_TOKEN_STORAGE" "$AGY_CLI_DISABLE_AUTO_UPDATE" "$BROWSER" "${{GEMINI_HOME:-unset}}" "${{GEMINI_API_KEY:-unset}}" "$(cat "$HOME/.gemini/antigravity-cli/antigravity-oauth-token" 2>/dev/null)" > '{}'
"#,
                p.display()
            )
        });
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "1.5.25"; exit 0; fi
if [ "$1" = "usage" ] && [ "$2" = "--json" ]; then
{record_cmd}cat <<'EOF'
{usage_body}
EOF
exit 0
fi
exit 2
"#,
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn resolve_default_slot_prefers_saved_gemini_home_and_tracks_explicitness() {
        let custom = Path::new("/tmp/custom-gemini-home");
        assert_eq!(resolve_default_slot(Some(custom)), (Some(custom.to_path_buf()), true));
        assert_eq!(
            resolve_default_slot(Some(Path::new(""))).1,
            std::env::var_os("GEMINI_HOME").is_some_and(|v| !v.is_empty())
        );
        let (fallback, explicit) = resolve_default_slot(None);
        if let Some(env_home) = std::env::var_os("GEMINI_HOME").filter(|v| !v.is_empty()) {
            assert_eq!(fallback, Some(PathBuf::from(env_home)));
            assert!(explicit);
        } else {
            assert_eq!(fallback, dirs::home_dir().map(|home| home.join(".gemini")));
            assert!(!explicit);
        }
    }

    #[cfg(unix)]
    fn write_mock_agy_exit(
        dir: &Path,
        exit_code: i32,
        stdout_body: &str,
        stderr_body: &str,
        record_file: Option<&Path>,
    ) {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("agy");
        let record_cmd = record_file.map_or_else(String::new, |p| {
            format!(
                r#"printf '%s\n%s\n%s\n%s\n%s\n%s\n%s\n' "$HOME" "${{AGY_CLI_FORCE_FILE_TOKEN_STORAGE:-unset}}" "$AGY_CLI_DISABLE_AUTO_UPDATE" "$BROWSER" "${{GEMINI_HOME:-unset}}" "${{GEMINI_API_KEY:-unset}}" "${{GOOGLE_API_KEY:-unset}}" > '{}'
"#,
                p.display()
            )
        });
        let stdout_cmd =
            if stdout_body.is_empty() { String::new() } else { format!("cat <<'EOF_OUT'\n{stdout_body}\nEOF_OUT\n") };
        let stderr_cmd = if stderr_body.is_empty() {
            String::new()
        } else {
            format!("cat <<'EOF_ERR' >&2\n{stderr_body}\nEOF_ERR\n")
        };
        let script = format!(
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "1.5.25"; exit 0; fi
if [ "$1" = "usage" ] && [ "$2" = "--json" ]; then
{record_cmd}{stdout_cmd}{stderr_cmd}exit {exit_code}
fi
exit 2
"#,
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn collect_and_profile_use_agy_usage_json_with_isolated_home_and_skip_acp() {
        let bin_dir = TempDir::new("codync-agy-bin");
        let record_dir = TempDir::new("codync-agy-rec");
        let record = record_dir.join("env.txt");
        let body = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","remaining_fraction":0.8,"reset_time":"2026-11-05T21:08:00Z"}]}]}}}"#;
        write_mock_agy(&bin_dir, body, Some(&record));

        let default_slot = TempDir::new("codync-agy-def-slot");
        std::fs::create_dir_all(default_slot.join("antigravity-acp")).unwrap();
        std::fs::write(default_slot.join("antigravity-acp/antigravity-oauth-token"), "tok-default").unwrap();

        let profile_id = "00000000-0000-0000-0000-0000000000a1";
        let p_slot = TempDir::new("codync-agy-profile-slot");
        std::fs::create_dir_all(p_slot.join("antigravity-acp")).unwrap();
        std::fs::write(p_slot.join("antigravity-acp/antigravity-oauth-token"), "tok-profile").unwrap();

        let app = StubApp::new();
        let (default_windows, default_rec, profile_windows, profile_rec) = {
            let _path = crate::backends::TestSearchPath::set(bin_dir.to_path_buf());
            let dw = collect_with_default_slot(&app, Some(&default_slot), true).await.expect("default usage");
            let drec = std::fs::read_to_string(&record).unwrap();
            let pw = collect_profile(&app, profile_id, Some(&p_slot)).await.expect("profile usage");
            let prec = std::fs::read_to_string(&record).unwrap();
            (dw, drec, pw, prec)
        };
        let _ = std::fs::remove_dir_all(&*p_slot);

        assert_eq!(app.starts.load(std::sync::atomic::Ordering::SeqCst), 0, "never spawns agy acp");
        assert_eq!(default_windows[0].id, "five_hour");
        assert!((default_windows[0].percent - 20.0).abs() < 1e-9);
        assert_eq!(profile_windows[0].id, "five_hour");

        let d_lines: Vec<_> = default_rec.lines().collect();
        assert_eq!(d_lines[1], "1");
        assert_eq!(d_lines[2], "true");
        assert_eq!(d_lines[3], "true");
        assert_eq!(d_lines[4], "unset");
        assert_eq!(d_lines[5], "unset");
        assert_eq!(d_lines[6], "tok-default");
        assert!(!Path::new(d_lines[0]).exists(), "isolated HOME cleaned up after default run");

        let p_lines: Vec<_> = profile_rec.lines().collect();
        assert_eq!(p_lines[6], "tok-profile");
        assert!(!Path::new(p_lines[0]).exists(), "isolated HOME cleaned up after profile run");

        let reports = crate::LockExt::locked(&app.reports);
        assert_eq!(reports.as_slice(), &[("antigravity".into(), Ok(())), ("antigravity".into(), Ok(()))]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn non_windows_default_without_token_files_uses_keychain_and_explicit_gemini_home_skips_keychain() {
        let bin_dir = TempDir::new("codync-agy-keychain-bin");
        let record_dir = TempDir::new("codync-agy-keychain-rec");
        let record = record_dir.join("env.txt");
        let body = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-5h","remaining_fraction":0.75,"reset_time":"2026-11-05T21:08:00Z"}]}]}}}"#;
        write_mock_agy_exit(&bin_dir, 0, body, "", Some(&record));

        let empty_slot = TempDir::new("codync-agy-empty-slot");
        let app = StubApp::new();
        let (keychain_windows, recorded) = {
            let _path = crate::backends::TestSearchPath::set(bin_dir.to_path_buf());
            let kw = collect_with_default_slot(&app, Some(&empty_slot), false)
                .await
                .expect("non-Windows default slot without token files falls back to keychain");
            let rec = std::fs::read_to_string(&record).unwrap();
            let _ = std::fs::remove_file(&record);
            let _ = collect_with_default_slot(&app, Some(&empty_slot), true).await;
            (kw, rec)
        };

        assert_eq!(keychain_windows[0].id, "five_hour");
        assert!((keychain_windows[0].percent - 25.0).abs() < 1e-9);
        assert_eq!(app.starts.load(std::sync::atomic::Ordering::SeqCst), 0, "never spawns agy acp");
        assert!(!record.exists(), "explicit GEMINI_HOME without file tokens must not read OS keychain");

        let lines: Vec<_> = recorded.lines().collect();
        let real_home = std::env::var("HOME").unwrap();
        assert_eq!(lines[0], real_home, "keychain branch must keep real HOME");
        assert_eq!(lines[1], "unset", "keychain branch must remove AGY_CLI_FORCE_FILE_TOKEN_STORAGE");
        assert_eq!(lines[2], "true");
        assert_eq!(lines[3], "true");
        assert_eq!(lines[4], "unset");
        assert_eq!(lines[5], "unset");
        assert_eq!(lines[6], "unset");

        let reports = crate::LockExt::locked(&app.reports);
        assert!(reports.iter().all(|(_, outcome)| outcome.is_ok()));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cli_installed_with_legacy_token_keeps_the_acp_reader_for_default_and_profile() {
        let bin_dir = TempDir::new("codync-agy-bin-legacy");
        write_mock_agy(&bin_dir, r#"{"status":"ERROR","error":"Please sign in to view usage"}"#, None);

        let legacy_slot = TempDir::new("codync-agy-legacy");
        std::fs::create_dir_all(legacy_slot.join("antigravity-acp")).unwrap();
        std::fs::write(legacy_slot.join("antigravity-acp/acp_token.json"), "{}").unwrap();

        let legacy_profile = "00000000-0000-0000-0000-0000000000a2";
        let p_slot = TempDir::new("codync-agy-legacy-profile-slot");
        std::fs::create_dir_all(p_slot.join("antigravity-acp")).unwrap();
        std::fs::write(p_slot.join("antigravity-acp/acp_token.json"), "{}").unwrap();
        // The registry build is downloaded: only it reads an older token.
        std::fs::create_dir_all(crate::setup::get().data_dir.join("agents/antigravity-acp")).unwrap();

        let app = StubApp::new();
        {
            let _path = crate::backends::TestSearchPath::set(bin_dir.to_path_buf());
            let _ = collect_with_default_slot(&app, Some(&legacy_slot), true).await;
            let _ = collect_profile(&app, legacy_profile, Some(&p_slot)).await;
        }
        let _ = std::fs::remove_dir_all(&*p_slot);

        assert_eq!(
            app.starts.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "an older token keeps the ACP reader for the default login and for a profile"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn signed_out_or_revoked_profile_stays_silent() {
        let bin_dir = TempDir::new("codync-agy-bin-signed-out");
        write_mock_agy(&bin_dir, r#"{"status":"ERROR","error":"Please sign in to view usage"}"#, None);

        let signed_out_profile = "00000000-0000-0000-0000-0000000000a5";
        let p_slot = TempDir::new("codync-agy-signed-out-profile-slot");
        std::fs::create_dir_all(p_slot.join("antigravity-acp")).unwrap();
        std::fs::write(p_slot.join("antigravity-acp/antigravity-oauth-token"), "expired").unwrap();

        let app = StubApp::new();
        {
            let _path = crate::backends::TestSearchPath::set(bin_dir.to_path_buf());
            assert_eq!(collect_profile(&app, signed_out_profile, Some(&p_slot)).await, None);

            for stderr_msg in [
                r#"Error: Eligibility check failed: Post "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist": oauth2: "invalid_grant" "Bad Request""#,
                "OAuth session expired or revoked",
                "Token has been expired or revoked.",
            ] {
                write_mock_agy_exit(&bin_dir, 1, "", stderr_msg, None);
                assert_eq!(collect_profile(&app, signed_out_profile, Some(&p_slot)).await, None);
            }
        }
        let _ = std::fs::remove_dir_all(&*p_slot);

        assert_eq!(app.starts.load(std::sync::atomic::Ordering::SeqCst), 0, "never spawns agy acp");
        let reports = crate::LockExt::locked(&app.reports);
        assert!(
            reports.iter().all(|(_, outcome)| outcome.is_ok()),
            "signed-out, invalid_grant and revoked must not report failure: {reports:?}"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn changed_cli_json_schema_reports_parse_stage() {
        let bin_dir = TempDir::new("codync-agy-bin-parse");
        write_mock_agy(&bin_dir, r#"{"status":"SUCCESS","command":{"name":"usage","data":{"unexpected":true}}}"#, None);

        let profile_id = "00000000-0000-0000-0000-0000000000a3";
        let p_slot = TempDir::new("codync-agy-profile-slot");
        std::fs::create_dir_all(p_slot.join("antigravity-acp")).unwrap();
        std::fs::write(p_slot.join("antigravity-acp/jetski-cli-oauth-token"), "tok").unwrap();

        let app = StubApp::new();
        {
            let _path = crate::backends::TestSearchPath::set(bin_dir.to_path_buf());
            assert_eq!(collect_profile(&app, profile_id, Some(&p_slot)).await, None);
        }
        let _ = std::fs::remove_dir_all(&*p_slot);

        let reports = crate::LockExt::locked(&app.reports);
        assert_eq!(reports.as_slice(), &[("antigravity".into(), Err(Stage::Parse))]);
    }
}
