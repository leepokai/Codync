//! Antigravity's quota. A login `agy` signed in (a CLI token file in its folder, or the default login's OS keychain)
//! reads `agy usage --json`; a login only the registry build (`antigravity-acp`) signed in reads that build's
//! `/usage` report; and the default login falls back to the language server of a running Antigravity app. No login
//! goes to Google from here: each of these asks with its own login.

mod cli;
mod language_server;
mod report;
mod usage_home;

use semver::Version;
use serde_json::Value;
use std::path::{Path, PathBuf};

use super::reading::guarded_optional_for;
use super::{App, Window};
use crate::backends::antigravity::Cli;
use language_server::from_language_server;
use report::parse_report;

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
    // One reading of the default login at a time, whichever reader it ends on: a second refresh while `agy usage`
    // runs must not go on to the registry build or the app, which may hold another login, and land its numbers.
    // Held under the agent's own key, so the app's `busy("antigravity")` sees the whole reading.
    let _default_login = super::reading::Reading::start("antigravity")?;
    usage_home::sweep_once().await;
    let cli = usage_cli().await;
    if let Some(cli) = &cli {
        if let Some(slot) = default_slot.filter(|slot| crate::accounts::antigravity_cli_signed_in(slot)) {
            if let Some(windows) =
                guarded_optional_for(app, "antigravity:cli", "antigravity", cli::file_login_reading(cli, slot)).await
            {
                return Some(windows);
            }
        } else if cfg!(not(windows))
            && !explicit_gemini_home
            && let Some(windows) =
                guarded_optional_for(app, "antigravity:cli", "antigravity", cli::keychain_login_reading(cli)).await
        {
            return Some(windows);
        }
    }
    if !registry_build_here() {
        return from_language_server().await;
    }
    // With `agy usage` at hand only a login the registry build signed in still needs that build's `/usage`, so
    // installing `agy` doesn't take such a login's reading away: a token file only it reads, or on macOS its own
    // keychain entry, which no file shows.
    let ask_registry = if cli.is_some() {
        registry_signed_in(default_slot) || (cfg!(target_os = "macos") && !explicit_gemini_home)
    } else {
        signed_in_or_unknown(default_slot)
    };
    if ask_registry && let Some(windows) = legacy_registry_reading(app, "antigravity-acp").await {
        return Some(windows);
    }
    from_language_server().await
}

/// One login profile's quota: `agy usage --json` (or an installed 1.5.29+ registry CLI) for a CLI token, or a cached
/// `.par` registry server's `/usage` for a legacy token (`acp_token.json` / `acp_business_token.json`); never the
/// desktop app's language server, which answers for the default login only. The app passes the profile's folder
/// (its `GEMINI_HOME`), so this crate doesn't need to know where Codync keeps login profiles. A profile keeps its
/// tokens in files, so its folder tells which login it holds.
pub async fn collect_profile(app: &dyn App, profile: &str, slot: Option<&Path>) -> Option<Vec<Window>> {
    usage_home::sweep_once().await;
    let guard_key = super::profile_key("antigravity", profile);
    if let Some(slot) = slot.filter(|slot| crate::accounts::antigravity_cli_signed_in(slot))
        && let Some(cli) = usage_cli().await
    {
        return guarded_optional_for(app, &guard_key, "antigravity", cli::file_login_reading(&cli, slot)).await;
    }
    if !registry_build_here() || !registry_signed_in(slot) {
        return None;
    }
    legacy_registry_reading(app, &guard_key).await
}

/// `/usage` for a login stored by the legacy `.par` server (`acp_token.json` / `acp_business_token.json`).
///
/// Since 1.5.29 the `antigravity-acp` registry build is the `agy` CLI itself, which lacks `/usage` and cannot read
/// `.par` tokens. When `registry_build()` is CLI (or unknown), prefer any `.par` build still installed on disk; if
/// the current registry build is CLI and no `.par` exists on disk, return `None` cleanly rather than spawning `agy`
/// into `Stage::NoCommand`.
async fn legacy_registry_reading(app: &dyn App, guard_key: &str) -> Option<Vec<Window>> {
    use crate::backends::antigravity::{RegistryBuild, installed_par_in, registry_build};
    let agents_dir = agents_dir();
    let registry = registry_build();
    if registry != Some(RegistryBuild::Par)
        && let Some(par) = tokio::task::spawn_blocking(move || installed_par_in(&agents_dir)).await.ok().flatten()
    {
        return super::acp_read::command_reading_for_cmd(
            app,
            "antigravity-acp",
            guard_key,
            &par,
            "usage",
            parse_report,
        )
        .await;
    }
    if registry == Some(RegistryBuild::Cli) {
        return None;
    }
    super::acp_read::command_reading_for(app, "antigravity-acp", guard_key, "usage", parse_report).await
}

/// The `agy` (or installed 1.5.29+ registry CLI build) that has the `usage` command; none in the tests' disposable hosts.
async fn usage_cli() -> Option<Cli> {
    usage_cli_in(&agents_dir()).await
}

async fn usage_cli_in(agents_dir: &Path) -> Option<Cli> {
    if crate::backends::agent_checks_off() {
        return None;
    }
    if let Some(cli) = tokio::task::spawn_blocking(crate::backends::antigravity::cli)
        .await
        .ok()
        .and_then(Result::ok)
        .filter(|cli| cli.version >= USAGE_MIN)
    {
        return Some(cli);
    }
    let dir = agents_dir.to_path_buf();
    tokio::task::spawn_blocking(move || crate::backends::antigravity::installed_registry_cli_in(&dir, &USAGE_MIN))
        .await
        .ok()
        .flatten()
}

fn agents_dir() -> PathBuf {
    crate::setup::get().data_dir.join("agents/antigravity-acp")
}

fn registry_build_here() -> bool {
    agents_dir().is_dir()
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

/// A limit as both sources name it. Its row keeps the id and label named for the model whichever
/// source reads it.
struct Limit {
    /// The language server's `bucketId`.
    bucket: &'static str,
    /// Part of the ACP report's group name.
    group: &'static str,
    /// The ACP report's bucket, as `report::report_names` shortens it.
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

fn epoch_ms(v: &Value) -> Option<i64> {
    if let Some(text) = v.as_str() {
        return super::iso_ms(text);
    }
    let n = v.as_i64().or_else(|| v.as_f64().and_then(super::finite_i64))?;
    Some(if n > 100_000_000_000 { n } else { n.saturating_mul(1000) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::usage::Stage;

    /// A scratch folder, removed when dropped.
    pub(super) struct TempDir(PathBuf);

    impl TempDir {
        pub(super) fn new(prefix: &str) -> Self {
            let path = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("create the test directory");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for TempDir {
        type Target = Path;

        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    #[cfg(unix)]
    struct StubApp {
        starts: std::sync::atomic::AtomicUsize,
        started_commands: crate::Mutex<Vec<Option<String>>>,
        reports: crate::Mutex<Vec<(String, Result<(), Stage>)>>,
    }

    #[cfg(unix)]
    impl StubApp {
        fn new() -> Self {
            Self {
                starts: std::sync::atomic::AtomicUsize::new(0),
                started_commands: crate::Mutex::new(Vec::new()),
                reports: crate::Mutex::new(Vec::new()),
            }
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
            crate::LockExt::locked(&self.started_commands).push(None);
            Box::pin(async { Err(anyhow::anyhow!("acp server must not be started")) })
        }

        fn start_command<'a>(
            &'a self,
            _backend: &'a str,
            command: &'a crate::registry::Cmd,
            _extra: &'a [(&'a str, &'a str)],
        ) -> futures::future::BoxFuture<'a, anyhow::Result<super::super::Started>> {
            self.starts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            crate::LockExt::locked(&self.started_commands).push(Some(command.acp()));
            Box::pin(async { Err(anyhow::anyhow!("acp server command recorded")) })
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

    #[cfg(unix)]
    #[tokio::test]
    async fn an_agy_without_the_usage_command_is_never_asked_for_it() {
        use std::os::unix::fs::PermissionsExt;
        let bin_dir = TempDir::new("codync-agy-bin-old");
        let record_dir = TempDir::new("codync-agy-old-rec");
        let record = record_dir.join("asked.txt");
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"1.5.21\"; exit 0; fi\ntouch '{}'\nexit 2\n",
            record.display()
        );
        std::fs::write(bin_dir.join("agy"), script).unwrap();
        std::fs::set_permissions(bin_dir.join("agy"), std::fs::Permissions::from_mode(0o755)).unwrap();

        let slot = TempDir::new("codync-agy-old-slot");
        std::fs::create_dir_all(slot.join("antigravity-acp")).unwrap();
        std::fs::write(slot.join("antigravity-acp/antigravity-oauth-token"), "tok").unwrap();
        std::fs::write(slot.join("antigravity-acp/acp_token.json"), "{}").unwrap();
        std::fs::create_dir_all(crate::setup::get().data_dir.join("agents/antigravity-acp")).unwrap();

        let app = StubApp::new();
        {
            let _path = crate::backends::TestSearchPath::set(bin_dir.to_path_buf());
            let _ = collect_with_default_slot(&app, Some(&slot), true).await;
        }
        assert!(!record.exists(), "agy 1.5.21 has no `usage` command");
        assert_eq!(
            app.starts.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "the default login reads the registry build"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_profile_whose_token_cant_be_copied_reports_a_failed_start() {
        use std::os::unix::fs::PermissionsExt;
        let bin_dir = TempDir::new("codync-agy-bin-unreadable");
        write_mock_agy(&bin_dir, r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[]}}}"#, None);
        let slot = TempDir::new("codync-agy-unreadable-slot");
        let token = slot.join("antigravity-acp/antigravity-oauth-token");
        std::fs::create_dir_all(slot.join("antigravity-acp")).unwrap();
        std::fs::write(&token, "tok").unwrap();
        std::fs::set_permissions(&token, std::fs::Permissions::from_mode(0o000)).unwrap();

        let app = StubApp::new();
        {
            let _path = crate::backends::TestSearchPath::set(bin_dir.to_path_buf());
            assert_eq!(collect_profile(&app, "00000000-0000-0000-0000-0000000000a6", Some(&slot)).await, None);
        }
        let reports = crate::LockExt::locked(&app.reports);
        assert_eq!(reports.as_slice(), &[("antigravity".into(), Err(Stage::Start))]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_run_is_reported_not_taken_for_a_sign_out() {
        let bin_dir = TempDir::new("codync-agy-bin-failed");
        let slot = TempDir::new("codync-agy-failed-slot");
        std::fs::create_dir_all(slot.join("antigravity-acp")).unwrap();
        std::fs::write(slot.join("antigravity-acp/antigravity-oauth-token"), "tok").unwrap();

        let app = StubApp::new();
        {
            let _path = crate::backends::TestSearchPath::set(bin_dir.to_path_buf());
            for (stdout, stderr) in [
                ("", "failed to reach cloudcode-pa.googleapis.com"),
                (r#"{"status":"ERROR","error":"quota service unavailable"}"#, ""),
            ] {
                write_mock_agy_exit(&bin_dir, 1, stdout, stderr, None);
                assert_eq!(collect_profile(&app, "00000000-0000-0000-0000-0000000000a7", Some(&slot)).await, None);
            }
        }
        let reports = crate::LockExt::locked(&app.reports);
        assert_eq!(
            reports.as_slice(),
            &[("antigravity".into(), Err(Stage::Prompt)), ("antigravity".into(), Err(Stage::Prompt))]
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_second_default_reading_waits_for_the_first_instead_of_another_reader() {
        // The search-path lock keeps the other default-login tests from reading meanwhile.
        let _path = crate::backends::TestSearchPath::set(std::env::temp_dir());
        let _first = super::super::reading::Reading::start("antigravity").expect("nothing reads yet");
        let app = StubApp::new();
        assert_eq!(collect_with_default_slot(&app, None, true).await, None);
        assert_eq!(app.starts.load(std::sync::atomic::Ordering::SeqCst), 0, "no registry build was started");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn usage_cli_falls_back_to_installed_registry_cli_when_global_agy_is_missing_or_old() {
        use std::os::unix::fs::PermissionsExt;

        let empty_path = TempDir::new("codync-agy-empty-path");
        let old_path = TempDir::new("codync-agy-old-path");
        let old_agy = old_path.join("agy");
        std::fs::write(&old_agy, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"1.5.16\"; fi\n").unwrap();
        std::fs::set_permissions(&old_agy, std::fs::Permissions::from_mode(0o755)).unwrap();

        let agents = TempDir::new("codync-agy-registry-agents");
        let v_dir = agents.join("1.5.29");
        std::fs::create_dir_all(&v_dir).unwrap();
        std::fs::write(v_dir.join(".installed"), "").unwrap();
        let reg_bin = v_dir.join("antigravity");
        std::fs::write(&reg_bin, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"1.5.29\"; fi\n").unwrap();
        std::fs::set_permissions(&reg_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        {
            let _path = crate::backends::TestSearchPath::set(empty_path.to_path_buf());
            let found = usage_cli_in(&agents).await.expect("installed 1.5.29 registry CLI");
            assert_eq!((found.path.clone(), found.version.clone()), (reg_bin.clone(), Version::new(1, 5, 29)));
        }
        {
            let _path = crate::backends::TestSearchPath::set(old_path.to_path_buf());
            let found = usage_cli_in(&agents).await.expect("fallback past old agy");
            assert_eq!((found.path, found.version), (reg_bin, Version::new(1, 5, 29)));
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn legacy_token_profiles_prefer_cached_par_when_registry_moved_to_cli_and_skip_bare_cli() {
        use std::os::unix::fs::PermissionsExt;

        let empty_bin = TempDir::new("codync-agy-no-global");
        let _path = crate::backends::TestSearchPath::set(empty_bin.to_path_buf());
        crate::registry::set_cache(Some(serde_json::json!({
            "agents": [{
                "id": "antigravity-acp",
                "version": "1.5.29",
                "distribution": {
                    "binary": {
                        "darwin-aarch64": {"cmd": "./antigravity", "args": ["acp", "--process-per-session"]},
                        "darwin-x86_64": {"cmd": "./antigravity", "args": ["acp", "--process-per-session"]},
                        "linux-x86_64": {"cmd": "./antigravity", "args": ["acp", "--process-per-session"]},
                        "linux-aarch64": {"cmd": "./antigravity", "args": ["acp", "--process-per-session"]},
                        "windows-x86_64": {"cmd": "./cli_windows_x64.exe", "args": ["acp", "--process-per-session"]},
                        "windows-aarch64": {"cmd": "./cli_windows_arm64.exe", "args": ["acp", "--process-per-session"]},
                    }
                }
            }]
        })));

        let slot_personal = TempDir::new("codync-agy-par-personal");
        std::fs::create_dir_all(slot_personal.join("antigravity-acp")).unwrap();
        std::fs::write(slot_personal.join("antigravity-acp/acp_token.json"), "{}").unwrap();
        let slot_business = TempDir::new("codync-agy-par-business");
        std::fs::create_dir_all(slot_business.join("antigravity-acp")).unwrap();
        std::fs::write(slot_business.join("antigravity-acp/acp_business_token.json"), "{}").unwrap();

        let agents_root = agents_dir();
        let par_dir = agents_root.join("9.9.0-test-par");
        let _ = std::fs::remove_dir_all(&par_dir);
        std::fs::create_dir_all(&par_dir).unwrap();
        std::fs::write(par_dir.join(".installed"), "").unwrap();

        // Without any cached `.par` while registry is CLI, don't start 1.5.29 CLI into Stage::NoCommand.
        let app_no_par = StubApp::new();
        assert_eq!(collect_profile(&app_no_par, "legacy-no-par", Some(&slot_personal)).await, None);
        assert_eq!(app_no_par.starts.load(std::sync::atomic::Ordering::SeqCst), 0);

        // With cached `.par` present, both `acp_token.json` and `acp_business_token.json` launch that `.par`.
        let par_bin = par_dir.join("agy_acp_server.par");
        std::fs::write(&par_bin, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&par_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let app_with_par = StubApp::new();
        let _ = collect_profile(&app_with_par, "legacy-personal", Some(&slot_personal)).await;
        let _ = collect_profile(&app_with_par, "legacy-business", Some(&slot_business)).await;
        let recorded = crate::LockExt::locked(&app_with_par.started_commands).clone();
        let _ = std::fs::remove_dir_all(&par_dir);
        crate::registry::set_cache(None);

        assert_eq!(app_with_par.starts.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert!(
            recorded.iter().all(|cmd| cmd.as_deref().is_some_and(|c| c.contains("agy_acp_server.par"))),
            "{recorded:?}"
        );
    }
}
