//! Launching Google Antigravity through its official `agy acp` server, with the
//! registry build (`antigravity-acp`: the `agy` CLI itself from 1.5.29, a `.par` before) kept as a fallback.

use super::Server;
use super::search_path::is_executable;
use crate::LockExt;
use crate::registry::{self, Cmd};
use crate::shell;
use semver::Version;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const MIN_VERSION: Version = Version::new(1, 5, 5);
/// `agentInfo.name` of `agy acp`; the registry build answers `antigravity-acp`.
pub(crate) const SERVER_NAME: &str = "Antigravity ACP Server";
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the sign-in check of a started `agy` may take before the launch goes on without it.
const AUTH_CHECK: Duration = Duration::from_secs(10);

/// Why Antigravity runs on the registry build instead of `agy acp` (an analytics category, never a message).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// No `agy` on the search path or in `~/.local/bin`.
    NotInstalled,
    /// `agy` is older than 1.5.5, which has no usable ACP server.
    TooOld,
    /// `agy --version` failed or printed no version.
    VersionCheckFailed,
    /// `agy --version` didn't answer in time.
    VersionCheckTimedOut,
    /// The login was signed in through the registry build, whose token `agy` can't read.
    SignedInWithRegistry,
    /// `agy acp` didn't start, or didn't answer `initialize` like the official server.
    LaunchFailed,
}

impl Fallback {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::TooOld => "too_old",
            Self::VersionCheckFailed => "version_check_failed",
            Self::VersionCheckTimedOut => "version_check_timed_out",
            Self::SignedInWithRegistry => "signed_in_with_registry",
            Self::LaunchFailed => "launch_failed",
        }
    }

    /// The category of an `agy acp` launch that failed with `error`.
    pub fn of_launch(error: &anyhow::Error) -> Self {
        if error.downcast_ref::<RegistrySignIn>().is_some() { Self::SignedInWithRegistry } else { Self::LaunchFailed }
    }
}

/// A login holds only the registry build's token, which `agy` can't read: the registry build serves it.
#[derive(Debug)]
pub(crate) struct RegistrySignIn;

impl std::fmt::Display for RegistrySignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "this login was signed in through the Antigravity registry build, which `agy` can't read: sign it in again",
        )
    }
}

impl std::error::Error for RegistrySignIn {}

struct CliCache {
    generation: u64,
    checked: Option<Result<Cli, Fallback>>,
}

static CHECKED_CLI: Mutex<CliCache> = Mutex::new(CliCache { generation: 0, checked: None });
type ObservedServer = (Server, Option<Fallback>);
type ObservedServerMap = HashMap<Option<String>, ObservedServer>;
static OBSERVED_SERVERS: LazyLock<Mutex<ObservedServerMap>> = LazyLock::new(Mutex::default);

fn profile_key(login_profile: Option<&str>) -> Option<String> {
    login_profile.map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Records which server actually started Antigravity for `login_profile`, so eligibility checks know when a login
/// fell back to the registry build (which lacks `--dangerously-skip-permissions`).
pub fn note_launch(login_profile: Option<&str>, report: Option<&super::LaunchReport>) {
    let Some(report) = report else { return };
    let Some(server) = report.server else { return };
    OBSERVED_SERVERS.locked().insert(profile_key(login_profile), (server, report.fallback));
}

/// The server last observed starting Antigravity for `login_profile`, if any.
pub fn observed_server(login_profile: Option<&str>) -> Option<(Server, Option<Fallback>)> {
    OBSERVED_SERVERS.locked().get(&profile_key(login_profile)).copied()
}

/// Drops any remembered server for `login_profile` (after sign-in or profile removal).
pub fn forget_server(login_profile: Option<&str>) {
    OBSERVED_SERVERS.locked().remove(&profile_key(login_profile));
}

/// Clears every remembered server outcome (when the CLI cache clears or test search path changes).
pub fn clear_observed_servers() {
    OBSERVED_SERVERS.locked().clear();
}

/// Clears the cached `agy` probe so the next lookup re-checks the search path.
pub fn clear_cache() {
    clear_cache_in(&CHECKED_CLI);
    clear_observed_servers();
}

fn clear_cache_in(cache: &Mutex<CliCache>) {
    let mut guard = cache.locked();
    guard.generation = guard.generation.wrapping_add(1);
    guard.checked = None;
}

/// A probe that started before a [`clear_cache`] (a new search path) doesn't fill the cache, nor does a version
/// check that failed or timed out (a busy computer at login): the next launch checks again.
fn probe_cached(
    cache: &Mutex<CliCache>,
    use_cache: bool,
    probe: impl FnOnce() -> Result<Cli, Fallback>,
) -> Result<Cli, Fallback> {
    let gen_before = {
        let guard = cache.locked();
        if use_cache && let Some(found) = guard.checked.as_ref() {
            return found.clone();
        }
        guard.generation
    };
    let found = probe();
    let lasting = !matches!(found, Err(Fallback::VersionCheckFailed | Fallback::VersionCheckTimedOut));
    if use_cache && lasting {
        let mut guard = cache.locked();
        if guard.generation == gen_before {
            guard.checked = Some(found.clone());
        }
    }
    found
}

/// A native `agy` binary that can serve ACP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cli {
    pub path: PathBuf,
    pub version: Version,
}

/// Finds `agy` on the search path (or in `~/.local/bin`) and checks its version, or says why there is none to use.
pub fn cli() -> Result<Cli, Fallback> {
    probe_cached(&CHECKED_CLI, !super::search_path::is_test_override(), find_cli)
}

/// Where `agy` is installed, whatever its version: an older one still counts as Antigravity being set up, and
/// runs on the registry build.
pub fn installed() -> Option<PathBuf> {
    super::search_path::which("agy").or_else(home_bin)
}

fn find_cli() -> Result<Cli, Fallback> {
    let mut seen = HashSet::new();
    let candidates = super::search_path::which("agy").into_iter().chain(home_bin());
    let mut why = Fallback::NotInstalled;
    for path in candidates {
        if !seen.insert(path.clone()) || !is_executable(&path) {
            continue;
        }
        match version(&path) {
            Ok(version) if version >= MIN_VERSION => return Ok(Cli { path, version }),
            Ok(_) => why = Fallback::TooOld,
            Err(e) => why = e,
        }
    }
    Err(why)
}

fn home_bin() -> Option<PathBuf> {
    if super::search_path::is_test_override() {
        return None;
    }
    let path = dirs::home_dir()?.join(".local/bin/agy");
    is_executable(&path).then_some(path)
}

fn version(path: &Path) -> Result<Version, Fallback> {
    version_with_deadline(path, VERSION_TIMEOUT)
}

fn version_with_deadline(path: &Path, timeout: Duration) -> Result<Version, Fallback> {
    let mut child = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            tracing::info!(error = format!("{e:#}"), "couldn't run `agy --version`");
            Fallback::VersionCheckFailed
        })?;
    let version = bounded_version(&mut child, timeout);
    // An `agy` that hangs on `--version` must not stay behind as a zombie or keep a client waiting.
    if matches!(child.try_wait(), Ok(None))
        && let Err(e) = child.kill()
    {
        tracing::warn!(error = format!("{e:#}"), "couldn't stop a hung `agy --version`");
    }
    if let Err(e) = child.wait() {
        tracing::warn!(error = format!("{e:#}"), "couldn't reap `agy --version`");
    }
    version
}

fn bounded_version(child: &mut Child, timeout: Duration) -> Result<Version, Fallback> {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return Err(Fallback::VersionCheckFailed),
            Ok(None) if Instant::now() >= deadline => return Err(Fallback::VersionCheckTimedOut),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let mut text = String::new();
    let read = child.stdout.take().map(|mut out| out.read_to_string(&mut text));
    if !matches!(read, Some(Ok(_))) {
        return Err(Fallback::VersionCheckFailed);
    }
    let found = text.split_whitespace().find(|part| part.starts_with(|c: char| c.is_ascii_digit()));
    found.and_then(|v| Version::parse(v).ok()).ok_or(Fallback::VersionCheckFailed)
}

/// Variables every Antigravity process gets, whatever login it runs on.
pub(super) fn apply_process_env(id: &str, env: &mut Vec<(String, String)>) {
    if id == "antigravity" && !env.iter().any(|(name, _)| name == "AGY_CLI_DISABLE_AUTO_UPDATE") {
        env.push(("AGY_CLI_DISABLE_AUTO_UPDATE".into(), "true".into()));
    }
}

/// The checked CLI, before its login is known: [`prepare`] makes it the ACP command.
pub fn command(cli: &Cli) -> Cmd {
    Cmd { program: shell::quote(&cli.path.to_string_lossy()), args: String::new() }
}

/// Whether a file-backed login profile holds only the registry build's token, which `agy` can't read.
/// Read-only: clears nothing on disk and spawns no process.
pub fn registry_only_profile(env: &[(String, String)]) -> bool {
    file_storage_slot(env).is_some_and(|slot| {
        !crate::accounts::antigravity_cli_signed_in(&slot) && crate::accounts::antigravity_registry_signed_in(&slot)
    })
}

/// Whether a file-backed login profile holds a token `agy` itself can read.
pub fn cli_signed_in_profile(env: &[(String, String)]) -> bool {
    file_storage_slot(env).is_some_and(|slot| crate::accounts::antigravity_cli_signed_in(&slot))
}

/// The launch of `server` on the login `env` holds: stale auth state cleared, and for `agy acp`
/// (the installed CLI, or a registry build that is the same CLI) its `--gemini-dir`. Fails, so the
/// registry build is tried next, when `agy` can't read the profile's login.
pub(super) fn prepare(server: Server, cmd: Cmd, env: &[(String, String)]) -> anyhow::Result<Cmd> {
    let home = gemini_home(env);
    if let Some(dir) = gemini_dir(env) {
        clear_stale_auth_state(&dir);
    }
    if server == Server::Registry
        && let Some(rest) = registry_cli_args(&cmd.args)
    {
        let acp = acp_command(&cmd.program, home.as_deref());
        return Ok(Cmd { program: acp.program, args: rest.to_owned() });
    }
    if server != Server::Cli {
        return Ok(cmd);
    }
    if registry_only_profile(env) {
        return Err(RegistrySignIn.into());
    }
    Ok(acp_command(&cmd.program, home.as_deref()))
}

/// The slot of a login profile, whose tokens are files (never the Keychain), so what is on disk is
/// all of its sign-in.
fn file_storage_slot(env: &[(String, String)]) -> Option<PathBuf> {
    let var = |name: &str| env.iter().find(|(set, _)| set == name).map(|(_, value)| value.trim());
    (var("AGY_CLI_FORCE_FILE_TOKEN_STORAGE") == Some("1"))
        .then(|| var("GEMINI_HOME").filter(|v| !v.is_empty()).map(PathBuf::from))
        .flatten()
}

/// The registry build's arguments after its `acp` subcommand, when it is the `agy` CLI itself
/// (1.5.29 on, `antigravity acp --process-per-session`), not the older `.par` server: it then
/// needs `agy acp`'s flags too, or it ignores a login profile's folder and keeps its state apart.
fn registry_cli_args(args: &str) -> Option<&str> {
    let args = args.trim_start();
    let rest = args.strip_prefix("acp")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// `agy acp` on `program`; `--app-data-dir antigravity-acp` keeps its ACP state apart from `antigravity-cli`'s.
///
/// The ACP prefix stays in `program`: ACP terminal sign-in methods rebuild their command from it plus their own
/// login arguments, and must run `agy acp …` rather than a bare `agy --login`.
fn acp_command(program: &str, gemini_home: Option<&str>) -> Cmd {
    let mut prefix = format!("{program} acp");
    if let Some(home) = gemini_home {
        prefix.push_str(" --gemini-dir ");
        prefix.push_str(&shell::quote(home));
    }
    prefix.push_str(" --app-data-dir antigravity-acp");
    Cmd { program: prefix, args: String::new() }
}

/// `GEMINI_HOME` as the agent gets it: its launch environment's, else the one it inherits.
/// `agy` reads only `--gemini-dir`, so this must reach it as that.
fn gemini_home(env: &[(String, String)]) -> Option<String> {
    let set = env.iter().find(|(name, _)| name == "GEMINI_HOME").map(|(_, value)| value.clone());
    set.or_else(|| std::env::var("GEMINI_HOME").ok())
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// The folder `agy` keeps its state in for the launch environment `env`: its `GEMINI_HOME`, else `~/.gemini`.
pub(crate) fn gemini_dir(env: &[(String, String)]) -> Option<PathBuf> {
    gemini_home(env).map(PathBuf::from).or_else(|| dirs::home_dir().map(|home| home.join(".gemini")))
}

/// Checks a started `agy acp`: the official server ([`ready`]), signed in where the login holds only the registry
/// build's token. `agy` keeps its default login in the Keychain, so only asking it tells: `session/list` answers
/// "Authentication required" when it isn't signed in. A login with no token at all stays on `agy`, to sign in there.
pub(crate) async fn check_started(acp: &crate::acp::Acp, init: &Value, env: &[(String, String)]) -> anyhow::Result<()> {
    anyhow::ensure!(ready(init), "the Antigravity ACP server isn't ready");
    let Some(home) = gemini_dir(env) else { return Ok(()) };
    if crate::accounts::antigravity_cli_signed_in(&home) || !crate::accounts::antigravity_registry_signed_in(&home) {
        return Ok(());
    }
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let listed = tokio::time::timeout(AUTH_CHECK, acp.request("session/list", serde_json::json!({"cwd": cwd}))).await;
    match listed {
        Ok(Err(e)) if crate::acp::needs_sign_in(&e) => Err(RegistrySignIn.into()),
        // Anything else is for the session itself to report.
        _ => Ok(()),
    }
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

/// Which server the registry build is (`agent_server_started`'s `registry_build`, an analytics category).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistryBuild {
    /// The `agy` CLI itself (1.5.29 on): started like `agy acp` ([`prepare`]).
    Cli,
    /// The older `.par` server, started with its own command.
    Par,
}

impl RegistryBuild {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Par => "par",
        }
    }

    fn of_args(args: &str) -> Self {
        if registry_cli_args(args).is_some() { Self::Cli } else { Self::Par }
    }
}

/// Which server the registry's current `antigravity-acp` build for this platform is, when it has one.
pub fn registry_build() -> Option<RegistryBuild> {
    let agent = registry::agent("antigravity-acp")?;
    registry::binary_args(&agent).map(|args| RegistryBuild::of_args(&args))
}

/// Installed version folders under `agents/antigravity-acp`, newest semver first.
fn installed_version_dirs(agents_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(agents_dir) else { return Vec::new() };
    let mut dirs: Vec<(Option<Version>, PathBuf)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|dir| dir.is_dir() && dir.join(".installed").is_file())
        .map(|dir| {
            let parsed = dir.file_name().and_then(|n| n.to_str()).and_then(|n| Version::parse(n).ok());
            (parsed, dir)
        })
        .collect();
    dirs.sort_by(|(va, pa), (vb, pb)| vb.cmp(va).then_with(|| pb.cmp(pa)));
    dirs.into_iter().map(|(_, dir)| dir).collect()
}

/// An installed CLI-based registry build (`1.5.29+`, `antigravity usage --json`) under `agents_dir` at or above
/// `min_version`: used for usage readings when global `agy` isn't installed or is older.
pub(crate) fn installed_registry_cli_in(agents_dir: &Path, min_version: &Version) -> Option<Cli> {
    let candidates: [&str; 3] = if cfg!(windows) {
        ["cli_windows_x64.exe", "cli_windows_arm64.exe", "antigravity.exe"]
    } else {
        ["antigravity", "agy", "cli"]
    };
    for dir in installed_version_dirs(agents_dir) {
        for name in candidates {
            let bin = dir.join(name);
            if is_executable(&bin)
                && let Ok(ver) = version(&bin)
                && ver >= *min_version
            {
                return Some(Cli { path: bin, version: ver });
            }
        }
    }
    None
}

/// A legacy `.par` registry server (`agy_acp_server.par` / `.exe`) still cached under `agents_dir`: used by usage
/// readings for accounts holding `acp_token.json` / `acp_business_token.json` after the registry moves to CLI builds.
pub(crate) fn installed_par_in(agents_dir: &Path) -> Option<Cmd> {
    let bin_name = if cfg!(windows) { "agy_acp_server.exe" } else { "agy_acp_server.par" };
    for dir in installed_version_dirs(agents_dir) {
        let bin = dir.join(bin_name);
        if is_executable(&bin) {
            return Some(Cmd { program: shell::quote(&bin.to_string_lossy()), args: String::new() });
        }
    }
    None
}

/// The registry build exists only for platforms with a downloadable binary.
/// An agent with no binary for this platform must not be offered as a build.
pub fn registry_build_available() -> bool {
    registry::agent("antigravity-acp").is_some_and(|agent| registry::launch_kind(&agent).is_some())
}

/// Removes a stale `gemini-api-key` auth override in `home` before starting the ACP server
/// (docs/upstream-agents/antigravity.md). Only the override file is touched: OAuth tokens and
/// account files stay intact.
fn clear_stale_auth_state(home: &Path) {
    for rel in ["antigravity-acp/cache/acp-auth-state.json", "antigravity-acp/acp-auth-state.json"] {
        let path = home.join(rel);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "couldn't read Antigravity's sign-in state");
                continue;
            }
        };
        let value: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "Antigravity's sign-in state isn't JSON; left as it is");
                continue;
            }
        };
        let stale = ["methodId", "authType", "type", "provider"]
            .iter()
            .any(|key| value.get(key).and_then(Value::as_str) == Some("gemini-api-key"));
        if stale && let Err(e) = std::fs::remove_file(&path) {
            tracing::warn!(error = format!("{e:#}"), "couldn't remove Antigravity's stale API key sign-in state");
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

    fn profile(slot: &str) -> Vec<(String, String)> {
        vec![("GEMINI_HOME".into(), slot.into()), ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE".into(), "1".into())]
    }

    fn agy(path: &str) -> Cmd {
        command(&Cli { path: PathBuf::from(path), version: MIN_VERSION })
    }

    #[test]
    fn the_command_points_at_the_profile_slot() {
        let cmd = prepare(Server::Cli, agy("/bin/agy"), &profile("/tmp/slot")).expect("agy");
        assert_eq!(cmd.program, "/bin/agy acp --gemini-dir /tmp/slot --app-data-dir antigravity-acp");
        assert_eq!(cmd.args, "");
        assert_eq!(acp_command("/bin/agy", None).program, "/bin/agy acp --app-data-dir antigravity-acp");
        let quoted_path = shell::quote("/path/with space/agy");
        let expected_path = if cfg!(windows) { "\"/path/with space/agy\"" } else { "'/path/with space/agy'" };
        assert_eq!(quoted_path, expected_path);
        let quoted = prepare(Server::Cli, agy("/path/with space/agy"), &profile("/tmp/other")).expect("agy");
        assert_eq!(
            quoted.program,
            format!("{expected_path} acp --gemini-dir /tmp/other --app-data-dir antigravity-acp")
        );
    }

    #[test]
    fn a_gemini_home_the_user_set_reaches_agy_too() {
        // Not a login profile: no file storage forced, only the user's own `GEMINI_HOME`.
        let env = [("GEMINI_HOME".to_owned(), "/tmp/mine".to_owned())];
        let cmd = prepare(Server::Cli, agy("/bin/agy"), &env).expect("agy");
        assert_eq!(cmd.program, "/bin/agy acp --gemini-dir /tmp/mine --app-data-dir antigravity-acp");
        let blank = [("GEMINI_HOME".to_owned(), "   ".to_owned())];
        assert_eq!(gemini_home(&blank), std::env::var("GEMINI_HOME").ok().filter(|v| !v.trim().is_empty()));
    }

    #[test]
    fn the_registry_build_and_a_custom_command_keep_their_own_command() {
        let par = Cmd { program: "/agents/antigravity-acp/agy_acp_server.par".into(), args: String::new() };
        for server in [Server::Registry, Server::Custom] {
            assert_eq!(prepare(server, par.clone(), &profile("/tmp/slot")).expect("kept"), par);
        }
    }

    #[test]
    fn a_registry_build_that_is_the_cli_runs_like_agy_acp() {
        let cli =
            Cmd { program: "/agents/antigravity-acp/antigravity".into(), args: "acp --process-per-session".into() };
        let cmd = prepare(Server::Registry, cli.clone(), &profile("/tmp/slot")).expect("registry cli");
        assert_eq!(
            cmd.program,
            "/agents/antigravity-acp/antigravity acp --gemini-dir /tmp/slot --app-data-dir antigravity-acp"
        );
        assert_eq!(cmd.args, "--process-per-session");
        assert_eq!(registry_cli_args("acp"), Some(""));
        assert_eq!(registry_cli_args("acpx --flag"), None);
        assert_eq!(RegistryBuild::of_args("acp --process-per-session"), RegistryBuild::Cli);
        assert_eq!(RegistryBuild::of_args(""), RegistryBuild::Par);
        assert_eq!(prepare(Server::Custom, cli.clone(), &profile("/tmp/slot")).expect("kept"), cli);
    }

    #[cfg(unix)]
    #[test]
    fn installed_registry_cli_and_par_are_discovered_by_version() {
        use std::os::unix::fs::PermissionsExt as _;

        let root = std::env::temp_dir().join(format!("codync-agy-versions-{}", uuid::Uuid::new_v4()));
        let (v_par, v_old_cli, v_new_cli) = (root.join("1.5.2"), root.join("1.5.20"), root.join("1.5.29"));
        for dir in [&v_par, &v_old_cli, &v_new_cli] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(".installed"), "").unwrap();
        }
        let par_bin = v_par.join("agy_acp_server.par");
        std::fs::write(&par_bin, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&par_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let old_cli = v_old_cli.join("antigravity");
        std::fs::write(&old_cli, "#!/bin/sh\necho '1.5.20'\n").unwrap();
        std::fs::set_permissions(&old_cli, std::fs::Permissions::from_mode(0o755)).unwrap();

        let new_cli = v_new_cli.join("antigravity");
        std::fs::write(&new_cli, "#!/bin/sh\necho '1.5.29'\n").unwrap();
        std::fs::set_permissions(&new_cli, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(
            installed_par_in(&root),
            Some(Cmd { program: shell::quote(&par_bin.to_string_lossy()), args: String::new() })
        );
        let found_cli = installed_registry_cli_in(&root, &Version::new(1, 5, 22)).expect("cli >= 1.5.22");
        assert_eq!((found_cli.path, found_cli.version), (new_cli, Version::new(1, 5, 29)));
        assert!(installed_registry_cli_in(&root, &Version::new(1, 6, 0)).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_profile_signed_in_through_the_registry_build_skips_agy() {
        let slot = std::env::temp_dir().join(format!("codync-agy-slot-{}", uuid::Uuid::new_v4()));
        let server = slot.join("antigravity-acp");
        std::fs::create_dir_all(&server).expect("slot");
        let env = profile(&slot.to_string_lossy());
        assert!(prepare(Server::Cli, agy("/bin/agy"), &env).is_ok(), "a fresh slot signs in through agy");
        std::fs::write(server.join("acp_token.json"), "{}").expect("registry token");
        let skipped = prepare(Server::Cli, agy("/bin/agy"), &env).expect_err("agy can't read the registry token");
        assert_eq!(Fallback::of_launch(&skipped), Fallback::SignedInWithRegistry);
        assert!(prepare(Server::Registry, agy("/bin/agy"), &env).is_ok(), "the registry build serves it");
        std::fs::write(server.join("antigravity-oauth-token"), "tok").expect("agy token");
        assert!(prepare(Server::Cli, agy("/bin/agy"), &env).is_ok(), "signed in through agy too");
        // The default login keeps agy's token in the Keychain: nothing on disk decides for it.
        let keychain = [("GEMINI_HOME".to_owned(), slot.to_string_lossy().into_owned())];
        std::fs::remove_file(server.join("antigravity-oauth-token")).expect("rm");
        assert!(prepare(Server::Cli, agy("/bin/agy"), &keychain).is_ok());
        std::fs::remove_dir_all(&slot).expect("cleanup");
    }

    #[test]
    fn acp_terminal_sign_in_keeps_the_acp_prefix() {
        let cmd = prepare(Server::Cli, agy("/bin/agy"), &profile("/tmp/slot")).expect("agy");
        let init = json!({"authMethods": [{"id": "login", "name": "Log in", "type": "terminal", "args": ["--login"]}]});
        let methods = crate::acp::auth::methods("antigravity", &init, &cmd.program);
        let crate::acp::auth::MethodKind::Terminal { command } = &methods[0].kind else {
            panic!("terminal sign-in lost");
        };
        assert_eq!(command, "/bin/agy acp --gemini-dir /tmp/slot --app-data-dir antigravity-acp --login");
    }

    #[cfg(unix)]
    #[test]
    fn a_version_check_that_never_answers_times_out_and_stops_the_child() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!("codync-agy-version-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let (path, pid) = (dir.join("agy"), dir.join("pid"));
        std::fs::write(&path, format!("#!/bin/sh\necho $$ > '{}'\nexec sleep 30\n", pid.display())).expect("mock");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let start = Instant::now();
        assert_eq!(version_with_deadline(&path, Duration::from_millis(300)), Err(Fallback::VersionCheckTimedOut));
        assert!(start.elapsed() < Duration::from_secs(3), "the check must not wait for the hung child");
        // No pid under load: the child was stopped before its first line ran.
        if let Ok(pid) = std::fs::read_to_string(&pid) {
            let alive = Command::new("kill").args(["-0", pid.trim()]).stderr(Stdio::null()).status().expect("kill");
            assert!(!alive.success(), "the hung `--version` child must be killed and reaped");
        }
        std::fs::write(&path, "#!/bin/sh\nexit 3\n").expect("mock");
        assert_eq!(version_with_deadline(&path, Duration::from_secs(2)), Err(Fallback::VersionCheckFailed));
        std::fs::write(&path, "#!/bin/sh\necho 'agy 1.5.16'\n").expect("mock");
        assert_eq!(version_with_deadline(&path, Duration::from_secs(2)), Ok(Version::new(1, 5, 16)));
        std::fs::remove_dir_all(&dir).expect("remove temp");
    }

    #[test]
    fn only_a_stale_api_key_override_is_removed() {
        let dir = std::env::temp_dir().join(format!("codync-agency-auth-{}", uuid::Uuid::new_v4()));
        let cache_path = dir.join("antigravity-acp/cache/acp-auth-state.json");
        std::fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
        std::fs::write(&cache_path, r#"{"methodId":"gemini-api-key"}"#).unwrap();
        clear_stale_auth_state(&dir);
        assert!(!cache_path.exists(), "agy 1.5.25 cache auth state with methodId=gemini-api-key must be cleared");
        std::fs::write(&cache_path, r#"{"methodId":"oauth-personal"}"#).unwrap();
        clear_stale_auth_state(&dir);
        assert!(cache_path.exists(), "a Google auth state is not an override to discard");
        let legacy_path = dir.join("antigravity-acp/acp-auth-state.json");
        std::fs::write(&legacy_path, r#"{"authType":"gemini-api-key"}"#).unwrap();
        clear_stale_auth_state(&dir);
        assert!(!legacy_path.exists());
        std::fs::write(&cache_path, r#"{"methodId":"gemini-api-key"}"#).unwrap();
        prepare(Server::Registry, agy("/bin/agy"), &profile(&dir.to_string_lossy())).expect("prepared");
        assert!(!cache_path.exists(), "every launch on the profile clears it");
        std::fs::remove_dir_all(dir).expect("cleanup");
    }

    #[test]
    fn cli_cache_clears_and_guards_against_stale_in_flight_probe() {
        let cache = Mutex::new(CliCache { generation: 0, checked: None });
        let found = Cli { path: PathBuf::from("/bin/agy"), version: MIN_VERSION };
        let mut calls = 0;
        assert_eq!(
            probe_cached(&cache, true, || {
                calls += 1;
                Err(Fallback::NotInstalled)
            }),
            Err(Fallback::NotInstalled)
        );
        assert_eq!(
            probe_cached(&cache, true, || {
                calls += 1;
                Ok(found.clone())
            }),
            Err(Fallback::NotInstalled),
            "a missing agy stays cached until cleared"
        );
        assert_eq!(calls, 1, "the cached answer avoids spawning again");

        clear_cache_in(&cache);
        assert_eq!(
            probe_cached(&cache, true, || {
                calls += 1;
                Ok(found.clone())
            }),
            Ok(found.clone())
        );
        assert_eq!(calls, 2);

        // A refresh while a probe is in flight bumps the generation, so the stale result is discarded.
        clear_cache_in(&cache);
        let stale = probe_cached(&cache, true, || {
            clear_cache_in(&cache);
            Err(Fallback::TooOld)
        });
        assert_eq!(stale, Err(Fallback::TooOld));
        let after_race = probe_cached(&cache, true, || {
            calls += 1;
            Ok(found.clone())
        });
        assert_eq!(after_race, Ok(found.clone()));
        assert_eq!(calls, 3, "the stale in-flight result did not poison the refreshed cache");

        // A failed or timed-out version check isn't kept: the next launch probes again.
        clear_cache_in(&cache);
        for failed in [Fallback::VersionCheckTimedOut, Fallback::VersionCheckFailed] {
            assert_eq!(probe_cached(&cache, true, || Err(failed)), Err(failed));
        }
        assert_eq!(probe_cached(&cache, true, || Ok(found.clone())), Ok(found));
    }

    #[test]
    fn profile_and_observed_server_helpers_track_registry_fallback() {
        let slot = std::env::temp_dir().join(format!("codync-agy-pred-{}", uuid::Uuid::new_v4()));
        let server = slot.join("antigravity-acp");
        std::fs::create_dir_all(&server).expect("slot");
        let env = profile(&slot.to_string_lossy());
        assert!(!registry_only_profile(&env));
        assert!(!cli_signed_in_profile(&env));

        std::fs::write(server.join("acp_token.json"), "{}").expect("registry token");
        assert!(registry_only_profile(&env));
        assert!(!cli_signed_in_profile(&env));

        std::fs::write(server.join("antigravity-oauth-token"), "tok").expect("agy token");
        assert!(!registry_only_profile(&env));
        assert!(cli_signed_in_profile(&env));

        // Without file-storage forcing, default/Keychain profiles are not marked registry-only from disk alone.
        let keychain = [("GEMINI_HOME".to_owned(), slot.to_string_lossy().into_owned())];
        std::fs::remove_file(server.join("antigravity-oauth-token")).expect("rm");
        assert!(!registry_only_profile(&keychain));

        clear_observed_servers();
        let reg = crate::backends::LaunchReport {
            server: Some(Server::Registry),
            fallback: Some(Fallback::SignedInWithRegistry),
        };
        note_launch(None, Some(&reg));
        assert_eq!(observed_server(None), Some((Server::Registry, Some(Fallback::SignedInWithRegistry))));
        assert_eq!(observed_server(Some("")), Some((Server::Registry, Some(Fallback::SignedInWithRegistry))));
        assert_eq!(observed_server(Some("pro-7")), None);
        forget_server(None);
        assert_eq!(observed_server(None), None);
        std::fs::remove_dir_all(&slot).expect("cleanup");
    }
}
