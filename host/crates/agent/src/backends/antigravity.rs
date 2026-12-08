//! Launching Google Antigravity through its official `agy acp` server, with the
//! registry build kept as a controlled fallback.

use super::search_path::is_executable;
use crate::LockExt;
use crate::registry::{self, Cmd};
use crate::shell;
use semver::Version;
use serde_json::Value;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MIN_VERSION: Version = Version::new(1, 5, 5);
const SERVER_NAME: &str = "Antigravity ACP Server";
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
enum CheckedCli {
    Found(Cli),
    Missing,
}

impl CheckedCli {
    fn into_option(self) -> Option<Cli> {
        match self {
            Self::Found(cli) => Some(cli),
            Self::Missing => None,
        }
    }
}

struct CliCache {
    generation: u64,
    checked: Option<CheckedCli>,
}

static CHECKED_CLI: Mutex<CliCache> = Mutex::new(CliCache { generation: 0, checked: None });

/// Clears the cached `agy` probe so the next lookup re-checks the search path.
pub fn clear_cache() {
    clear_cache_in(&CHECKED_CLI);
}

fn clear_cache_in(cache: &Mutex<CliCache>) {
    let mut guard = cache.locked();
    guard.generation = guard.generation.wrapping_add(1);
    guard.checked = None;
}

fn probe_cached(cache: &Mutex<CliCache>, use_cache: bool, probe: impl FnOnce() -> Option<Cli>) -> Option<Cli> {
    let gen_before = {
        let guard = cache.locked();
        if use_cache && let Some(found) = guard.checked.as_ref() {
            return found.clone().into_option();
        }
        guard.generation
    };
    let found = probe().map_or(CheckedCli::Missing, CheckedCli::Found);
    if use_cache && !super::search_path::is_test_override() {
        let mut guard = cache.locked();
        if guard.generation == gen_before {
            guard.checked = Some(found.clone());
        }
    }
    found.into_option()
}

#[cfg(test)]
type StartedHook = Box<dyn Fn() + Send + Sync>;

#[cfg(test)]
struct VersionHook {
    started: StartedHook,
}

#[cfg(test)]
static VERSION_HOOK: Mutex<Option<VersionHook>> = Mutex::new(None);

#[cfg(test)]
fn set_version_hook(hook: Option<VersionHook>) {
    *VERSION_HOOK.locked() = hook;
}

#[cfg(all(test, unix))]
fn version_child_killed() -> bool {
    VERSION_HOOK.locked().is_none()
}

/// A native `agy` binary that can serve ACP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cli {
    pub path: PathBuf,
    pub version: Version,
}

/// Finds `agy` on the search path and checks its version. A binary that can't
/// be run, or that is older than `1.5.5`, is not a usable ACP candidate.
pub fn cli() -> Option<Cli> {
    probe_cached(&CHECKED_CLI, !super::search_path::is_test_override(), find_cli)
}

/// [`cli`] without blocking an async worker: `agy --version` runs on a blocking
/// thread and is killed if it doesn't answer in time.
pub async fn cli_async() -> Option<Cli> {
    tokio::task::spawn_blocking(cli).await.ok().flatten()
}

fn find_cli() -> Option<Cli> {
    let mut seen = HashSet::new();
    let candidates = super::search_path::which("agy").into_iter().chain(home_bin());
    for path in candidates {
        if !seen.insert(path.clone()) || !is_executable(&path) {
            continue;
        }
        if let Some(version) = version(&path)
            && version >= MIN_VERSION
        {
            return Some(Cli { path, version });
        }
    }
    None
}

fn home_bin() -> Option<PathBuf> {
    if super::search_path::is_test_override() {
        return None;
    }
    let path = dirs::home_dir()?.join(".local/bin/agy");
    is_executable(&path).then_some(path)
}

fn version(path: &Path) -> Option<Version> {
    version_with_deadline(path, VERSION_TIMEOUT)
}

fn version_with_deadline(path: &Path, timeout: Duration) -> Option<Version> {
    let mut child = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    #[cfg(test)]
    if let Some(hook) = VERSION_HOOK.locked().as_ref() {
        (hook.started)();
    }
    let version = bounded_version(&mut child, timeout);
    // An `agy` that hangs on `--version` must not stay behind as a zombie or keep a client waiting.
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    #[cfg(test)]
    if child.try_wait().ok().flatten().is_some() {
        set_version_hook(None);
    }
    version
}

fn bounded_version(child: &mut Child, timeout: Duration) -> Option<Version> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait().ok().flatten() {
            if !status.success() {
                return None;
            }
            break;
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    let trimmed = text.split_whitespace().find(|part| part.starts_with(|c: char| c.is_ascii_digit()))?;
    Version::parse(trimmed).ok()
}

/// The ACP command for a checked CLI. `--app-data-dir antigravity-acp` is
/// always passed so `agy acp` keeps its ACP state separate from `antigravity-cli`,
/// and `--gemini-dir` repeats `GEMINI_HOME` when a login profile sets it.
///
/// The ACP prefix stays in `program`: ACP terminal sign-in methods rebuild their
/// command from it plus their own login arguments, and must run `agy acp …` rather
/// than a bare `agy --login`.
pub fn command(cli: &Cli, env: &[(String, String)]) -> Cmd {
    acp_command(&shell::quote(&cli.path.to_string_lossy()), env)
}

/// Puts the ACP prefix in `program` and leaves `args` for the server's stdio
/// transport. A registry `.par` fallback keeps its own command untouched.
pub fn command_for_env(cli_cmd: &Cmd, env: &[(String, String)]) -> Cmd {
    acp_command(base_program(&cli_cmd.program), env)
}

fn base_program(program: &str) -> &str {
    let trimmed = program.trim();
    let bytes = trimmed.as_bytes();
    let (mut in_single, mut in_double, mut escaped) = (false, false, false);
    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_single {
            if b == b'\'' {
                in_single = false;
            }
            continue;
        }
        if in_double {
            if b == b'\\' && !cfg!(windows) {
                escaped = true;
            } else if b == b'"' {
                in_double = false;
            }
            continue;
        }
        match b {
            b'\'' => in_single = true,
            b'"' => in_double = true,
            b'\\' if !cfg!(windows) => escaped = true,
            b' ' => {
                let rest = &trimmed[i..];
                if rest == " acp" || rest.starts_with(" acp ") {
                    return &trimmed[..i];
                }
            }
            _ => {}
        }
    }
    trimmed
}

fn acp_command(program: &str, env: &[(String, String)]) -> Cmd {
    let mut prefix = format!("{program} acp");
    if let Some(slot) = gemini_home(env) {
        prefix.push_str(" --gemini-dir ");
        prefix.push_str(&shell::quote(&slot));
    }
    prefix.push_str(" --app-data-dir antigravity-acp");
    Cmd { program: prefix, args: String::new() }
}

fn gemini_home(env: &[(String, String)]) -> Option<String> {
    let value = env.iter().find(|(name, _)| name == "GEMINI_HOME")?.1.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// Whether the server answered like the official Antigravity ACP server with
/// the session operations Codync needs. The real 1.5.25 handshake uses both
/// `loadSession` and `sessionCapabilities.load`; either may be present.
pub fn ready(init: &Value) -> bool {
    if init["agentInfo"]["name"].as_str() != Some(SERVER_NAME) || init["protocolVersion"].as_i64() != Some(1) {
        return false;
    }
    let caps = &init["agentCapabilities"];
    let loaded = caps["loadSession"].as_bool().unwrap_or(false) || caps["sessionCapabilities"]["load"].is_object();
    let resumed = caps["sessionCapabilities"]["resume"].is_object();
    let listed = caps["sessionCapabilities"]["list"].is_object();
    loaded && resumed && listed
}

/// The registry build exists only for platforms with a downloadable binary.
/// An agent with no binary for this platform must not be offered as a build.
pub fn registry_build_available() -> bool {
    registry::agent("antigravity-acp").is_some_and(|agent| registry::launch_kind(&agent).is_some())
}

/// Removes a stale `gemini-api-key` auth override before starting the ACP server.
/// Only the override file is touched: OAuth tokens and account files stay intact.
/// When `gemini_home` is unset (the default account), `~/.gemini` is checked.
pub fn clear_stale_auth_state(gemini_home: Option<&str>) {
    let home = match gemini_home.map(str::trim).filter(|value| !value.is_empty()) {
        Some(value) => PathBuf::from(value),
        None => match dirs::home_dir() {
            Some(home) => home.join(".gemini"),
            None => return,
        },
    };
    for rel in ["antigravity-acp/cache/acp-auth-state.json", "antigravity-acp/acp-auth-state.json"] {
        let path = home.join(rel);
        if let Ok(text) = std::fs::read_to_string(&path) {
            let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let stale = value.get("methodId").and_then(Value::as_str) == Some("gemini-api-key")
                || value.get("authType").and_then(Value::as_str) == Some("gemini-api-key")
                || value.get("type").and_then(Value::as_str) == Some("gemini-api-key")
                || value.get("provider").and_then(Value::as_str) == Some("gemini-api-key");
            if stale {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn init() -> Value {
        json!({
            "protocolVersion": 1,
            "agentCapabilities": {
                "loadSession": true,
                "load_session": true,
                "sessionCapabilities": {"resume": {}, "close": {}, "load": {}, "list": {}},
                "session_capabilities": {"resume": {}, "close": {}, "load": {}, "list": {}},
            },
            "agentInfo": {"name": "Antigravity ACP Server", "version": "1.5.25"},
        })
    }

    #[test]
    fn the_real_1_5_25_handshake_passes_the_gate() {
        assert!(ready(&init()));
    }

    #[test]
    fn wrong_identity_or_missing_capabilities_fail_closed() {
        let mut other = init();
        other["agentInfo"]["name"] = json!("Other ACP Server");
        assert!(!ready(&other));
        let mut old = init();
        old["protocolVersion"] = json!(0);
        assert!(!ready(&old));
        let mut partial = init();
        partial["agentCapabilities"]["sessionCapabilities"] = json!({"resume": {}});
        assert!(!ready(&partial));
    }

    #[test]
    fn the_command_points_at_the_profile_slot() {
        let cli = Cli { path: PathBuf::from("/bin/agy"), version: MIN_VERSION };
        let cmd = command(&cli, &[("GEMINI_HOME".into(), "/tmp/slot".into())]);
        assert_eq!(cmd.program, "/bin/agy acp --gemini-dir /tmp/slot --app-data-dir antigravity-acp");
        assert_eq!(cmd.args, "");
        assert_eq!(cmd.acp(), "/bin/agy acp --gemini-dir /tmp/slot --app-data-dir antigravity-acp");
        let default = command(&cli, &[]);
        assert_eq!(default.program, "/bin/agy acp --app-data-dir antigravity-acp");
        let empty = command(&cli, &[("GEMINI_HOME".into(), "   ".into())]);
        assert_eq!(empty.program, "/bin/agy acp --app-data-dir antigravity-acp");
        let cmd = Cli { path: PathBuf::from("/path/with space/agy"), version: MIN_VERSION };
        let quoted_path = shell::quote("/path/with space/agy");
        let expected_path = if cfg!(windows) { "\"/path/with space/agy\"" } else { "'/path/with space/agy'" };
        assert_eq!(quoted_path, expected_path);
        let quoted = command(&cmd, &[("GEMINI_HOME".into(), "/tmp/other".into())]);
        assert_eq!(
            quoted.program,
            format!("{expected_path} acp --gemini-dir /tmp/other --app-data-dir antigravity-acp")
        );
        let rewritten = command_for_env(
            &Cmd { program: expected_path.into(), args: String::new() },
            &[("GEMINI_HOME".into(), "/tmp/other".into())],
        );
        assert_eq!(
            rewritten.program,
            format!("{expected_path} acp --gemini-dir /tmp/other --app-data-dir antigravity-acp")
        );
    }

    #[test]
    fn acp_terminal_sign_in_keeps_the_acp_prefix() {
        let cli = Cli { path: PathBuf::from("/bin/agy"), version: MIN_VERSION };
        let cmd = command(&cli, &[("GEMINI_HOME".into(), "/tmp/slot".into())]);
        let init = json!({"authMethods": [{"id": "login", "name": "Log in", "type": "terminal", "args": ["--login"]}]});
        let methods = crate::acp::auth::methods("antigravity", &init, &cmd.program);
        let crate::acp::auth::MethodKind::Terminal { command } = &methods[0].kind else {
            panic!("terminal sign-in lost");
        };
        assert_eq!(command, "/bin/agy acp --gemini-dir /tmp/slot --app-data-dir antigravity-acp --login");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_version_check_that_never_answers_times_out_and_stops_the_child() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!("codync-agy-version-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("agy");
        std::fs::write(&path, "#!/bin/sh\nsleep 30\n").expect("write mock");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let start = Instant::now();
        let (tx, rx) = std::sync::mpsc::channel();
        let hook = VersionHook {
            started: Box::new(move || {
                let _ = tx.send(());
            }),
        };
        set_version_hook(Some(hook));
        assert_eq!(version_with_deadline(&path, Duration::from_millis(100)), None);
        assert!(start.elapsed() < Duration::from_secs(3), "the check must not wait for the hung child");
        rx.try_recv().expect("the mock was started");
        assert!(version_child_killed(), "the hung `--version` child must be killed");
        set_version_hook(None);
        std::fs::remove_dir_all(&dir).expect("remove temp");
    }

    #[test]
    fn only_a_stale_api_key_override_is_removed() {
        let dir = std::env::temp_dir().join(format!("codync-agency-auth-{}", uuid::Uuid::new_v4()));
        let cache_path = dir.join("antigravity-acp/cache/acp-auth-state.json");
        std::fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        std::fs::write(&cache_path, r#"{"methodId":"gemini-api-key"}"#).unwrap();
        clear_stale_auth_state(dir.to_str());
        assert!(!cache_path.exists(), "agy 1.5.25 cache auth state with methodId=gemini-api-key must be cleared");
        std::fs::write(&cache_path, r#"{"methodId":"oauth-personal"}"#).unwrap();
        clear_stale_auth_state(dir.to_str());
        assert!(cache_path.exists(), "a Google auth state is not an override to discard");
        let legacy_path = dir.join("antigravity-acp/acp-auth-state.json");
        std::fs::write(&legacy_path, r#"{"authType":"gemini-api-key"}"#).unwrap();
        clear_stale_auth_state(dir.to_str());
        assert!(!legacy_path.exists());
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn command_for_env_does_not_duplicate_acp_prefix_from_candidate_cmd() {
        let cli = Cli { path: PathBuf::from("/tmp/my acp dir/agy"), version: MIN_VERSION };
        let candidate_cmd = command(&cli, &[]);
        let quoted_path = shell::quote("/tmp/my acp dir/agy");
        assert_eq!(candidate_cmd.program, format!("{quoted_path} acp --app-data-dir antigravity-acp"));

        let default_env = command_for_env(&candidate_cmd, &[]);
        assert_eq!(default_env.program, format!("{quoted_path} acp --app-data-dir antigravity-acp"));
        assert_eq!(default_env.args, "");

        let slotted = command_for_env(&candidate_cmd, &[("GEMINI_HOME".into(), "/tmp/slot one".into())]);
        let quoted_slot = shell::quote("/tmp/slot one");
        assert_eq!(
            slotted.program,
            format!("{quoted_path} acp --gemini-dir {quoted_slot} --app-data-dir antigravity-acp")
        );
        assert_eq!(slotted.args, "");

        // Re-rewriting an already slotted command replaces --gemini-dir cleanly without stacking flags.
        let reslotted = command_for_env(&slotted, &[("GEMINI_HOME".into(), "/tmp/slot two".into())]);
        let quoted_slot_two = shell::quote("/tmp/slot two");
        assert_eq!(
            reslotted.program,
            format!("{quoted_path} acp --gemini-dir {quoted_slot_two} --app-data-dir antigravity-acp")
        );
    }

    #[test]
    fn cli_cache_clears_and_guards_against_stale_in_flight_probe() {
        let cache = Mutex::new(CliCache { generation: 0, checked: None });
        let mut calls = 0;
        assert_eq!(
            probe_cached(&cache, true, || {
                calls += 1;
                None
            }),
            None
        );
        assert_eq!(calls, 1);
        assert_eq!(
            probe_cached(&cache, true, || {
                calls += 1;
                Some(Cli { path: PathBuf::from("/bin/agy"), version: MIN_VERSION })
            }),
            None,
            "Missing stays cached until cleared"
        );
        assert_eq!(calls, 1, "cached Missing avoids spawning again");

        clear_cache_in(&cache);
        let expected = Cli { path: PathBuf::from("/bin/agy"), version: MIN_VERSION };
        let found = probe_cached(&cache, true, || {
            calls += 1;
            Some(expected.clone())
        });
        assert_eq!(found.as_ref(), Some(&expected));
        assert_eq!(calls, 2);
        assert_eq!(
            probe_cached(&cache, true, || {
                calls += 1;
                None
            }),
            Some(expected.clone()),
            "Found stays cached until cleared"
        );
        assert_eq!(calls, 2);

        // Concurrent refresh while a probe is in-flight bumps generation so the stale probe result is discarded.
        clear_cache_in(&cache);
        let stale = probe_cached(&cache, true, || {
            clear_cache_in(&cache);
            None
        });
        assert_eq!(stale, None);
        let after_race = probe_cached(&cache, true, || {
            calls += 1;
            Some(expected.clone())
        });
        assert_eq!(after_race, Some(expected));
        assert_eq!(calls, 3, "stale in-flight result did not poison the refreshed cache generation");
    }
}
