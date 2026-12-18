//! The official ACP agent registry (<https://agentclientprotocol.com/registry>):
//! ~40 coding agents with a known-good way to launch each over ACP — an npx or
//! uvx package, or a per-platform binary archive we download on first use.
//!
//! Registry JSON is untrusted input: ids, versions and commands become paths on
//! disk, so they're checked before use.

use crate::LockExt;
use crate::shell;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

const URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
/// Upstream updates hourly; once a day is plenty for picking agents.
const REFRESH_EVERY: Duration = Duration::from_hours(24);

/// The wait after the first failed download when there is no saved copy: without one, the agents that need a registry
/// build can't be installed. It doubles with every failure, up to [`RETRY_AT_MOST`].
const RETRY_AFTER: Duration = Duration::from_secs(5);
const RETRY_AT_MOST: Duration = Duration::from_mins(10);

static CACHE: Mutex<Option<Value>> = Mutex::new(None);

/// One download (binary or npx cache) at a time, so an uninstall can't race an install side by side.
static INSTALLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// How long a list of agents waits for the first download, well inside a client's 20 s for its `hello`.
// ponytail: a first download slower than this leaves the agents that need it out of lists already sent, until the
// client asks again; an event carrying the new list would cover it.
const FIRST_DOWNLOAD_WAIT: Duration = Duration::from_secs(5);
/// The first download runs, with no saved copy to answer from meanwhile.
static FIRST_DOWNLOAD: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::Sender::new(false));

/// How this machine would launch a registry agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Launch {
    /// A per-platform archive, downloaded once into `~/.codync/agents`.
    Download,
    Npx,
    Uvx,
}

fn cache_file() -> PathBuf {
    super::setup::get().data_dir.join("registry.json")
}

/// Registry agents (from memory, else the on-disk copy).
pub fn agents() -> Vec<Value> {
    let mut cache = CACHE.locked();
    if cache.is_none() {
        *cache = std::fs::read_to_string(cache_file()).ok().and_then(|s| serde_json::from_str(&s).ok());
    }
    cache.as_ref().and_then(|v| v["agents"].as_array().cloned()).unwrap_or_default()
}

pub fn agent(id: &str) -> Option<Value> {
    agents().into_iter().find(|a| a["id"] == id)
}

/// Replaces the registry for a test, which serializes on `TestSearchPath` and puts `None` back.
#[cfg(test)]
pub(crate) fn set_cache(registry: Option<Value>) {
    *CACHE.locked() = registry;
}

/// For a test: what [`refresh_loop`] notes as its first download starts and ends (its caller is Unix only).
#[cfg(all(test, unix))]
pub(crate) fn set_first_download(running: bool) {
    FIRST_DOWNLOAD.send_replace(running);
}

/// Waits for the first download when one runs, so a new host's first lists hold what the registry adds.
pub(crate) async fn first_download() {
    let mut running = FIRST_DOWNLOAD.subscribe();
    if tokio::time::timeout(FIRST_DOWNLOAD_WAIT, running.wait_for(|running| !running)).await.is_err() {
        tracing::warn!("the first ACP registry download is slow; listing the agents without it");
    }
}

/// What became of a first download that failed, with no saved copy to answer from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FirstDownload {
    /// The first try failed; more follow.
    Failed(DownloadError),
    /// A later try, the `attempts`th, got it `waited` after the first began.
    Recovered { attempts: u32, waited: Duration },
}

/// Why a registry download failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadError {
    Timeout,
    Connect,
    Status,
    Other,
}

impl DownloadError {
    fn of(error: &anyhow::Error) -> Self {
        match error.downcast_ref::<reqwest::Error>() {
            Some(e) if e.is_timeout() => Self::Timeout,
            Some(e) if e.is_connect() => Self::Connect,
            Some(e) if e.is_status() => Self::Status,
            _ => Self::Other,
        }
    }
}

/// Keeps the registry fresh, and tells `report` about a first download that failed. The first download counts as
/// running from this call on, not from the first poll, until a saved copy turns out to make waiting for it needless.
pub fn refresh_loop(report: impl Fn(FirstDownload) + Send) -> impl Future<Output = ()> + Send {
    FIRST_DOWNLOAD.send_replace(true);
    keep_fresh(fetch, report)
}

async fn keep_fresh<D: Future<Output = Result<Value>> + Send>(
    download: impl Fn() -> D + Send,
    report: impl Fn(FirstDownload) + Send,
) {
    let mut has_copy = match tokio::task::spawn_blocking(agents).await {
        Ok(saved) => !saved.is_empty(),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read the saved ACP registry");
            false
        }
    };
    if has_copy {
        FIRST_DOWNLOAD.send_replace(false);
    }
    let began = Instant::now();
    let mut failures = 0;
    loop {
        let wait = match download().await {
            Ok(v) => {
                if let Err(error) = tokio::fs::write(cache_file(), v.to_string()).await {
                    tracing::warn!(error = format!("{error:#}"), "couldn't cache the ACP registry");
                }
                *CACHE.locked() = Some(v);
                if !has_copy && failures > 0 {
                    report(FirstDownload::Recovered { attempts: failures + 1, waited: began.elapsed() });
                }
                has_copy = true;
                REFRESH_EVERY
            }
            Err(error) if has_copy => {
                tracing::info!(error = format!("{error:#}"), "ACP registry refresh failed; using the cached copy");
                REFRESH_EVERY
            }
            Err(error) => {
                if failures == 0 {
                    report(FirstDownload::Failed(DownloadError::of(&error)));
                }
                failures += 1;
                let wait = retry_after(failures);
                tracing::warn!(
                    error = format!("{error:#}"),
                    retry_secs = wait.as_secs(),
                    "ACP registry download failed, with no saved copy"
                );
                wait
            }
        };
        FIRST_DOWNLOAD.send_replace(false);
        tokio::time::sleep(wait).await;
    }
}

/// How long to wait after the `failures`th failed download in a row.
fn retry_after(failures: u32) -> Duration {
    RETRY_AFTER.saturating_mul(2u32.saturating_pow(failures.saturating_sub(1))).min(RETRY_AT_MOST)
}

async fn fetch() -> Result<Value> {
    let v: Value = (super::setup::get().http)()
        .get(URL)
        .timeout(Duration::from_secs(20))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if !v["agents"].is_array() {
        bail!("unexpected registry format");
    }
    Ok(v)
}

pub fn platform() -> Option<&'static str> {
    Some(match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "darwin-aarch64",
        ("macos", "x86_64") => "darwin-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        ("linux", "x86_64") => "linux-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        ("windows", "x86_64") => "windows-x86_64",
        _ => return None,
    })
}

/// This machine's build in a registry `distribution`.
fn binary(distribution: &Value) -> Option<&Value> {
    binary_for(distribution, platform()?)
}

/// Windows on ARM falls back to the x64 build, which Windows 11 runs through Prism.
fn binary_for<'a>(distribution: &'a Value, platform: &str) -> Option<&'a Value> {
    let prism = (platform == "windows-aarch64").then_some("windows-x86_64");
    std::iter::once(platform).chain(prism).map(|p| &distribution["binary"][p]).find(|target| target.is_object())
}

pub fn launch_kind(agent: &Value) -> Option<Launch> {
    let d = &agent["distribution"];
    let on_path = crate::backends::on_path;
    if binary(d).is_some() {
        return Some(Launch::Download);
    }
    if d["npx"].is_object() && on_path("npx") {
        return Some(Launch::Npx);
    }
    if d["uvx"].is_object() && on_path("uvx") {
        return Some(Launch::Uvx);
    }
    None
}

/// The agent runs through `npx` here (no build of its own for this platform).
pub fn needs_node(agent: &Value) -> bool {
    let d = &agent["distribution"];
    d["npx"].is_object() && binary(d).is_none()
}

/// The arguments this machine's downloadable build of `agent` starts with, when it has one.
pub fn binary_args(agent: &Value) -> Option<String> {
    binary(&agent["distribution"]).map(args_of)
}

fn args_of(v: &Value) -> String {
    v["args"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).map(shell::quote).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

/// `KEY=value ` pairs from a registry `env` object.
pub fn env_prefix(env: &Value) -> String {
    shell::env_prefix(env.as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?))))
}

/// One path component made only of `[A-Za-z0-9._-]` and not `.`/`..`.
fn safe_component(s: &str) -> Option<&str> {
    let ok = !s.is_empty()
        && s != "."
        && s != ".."
        && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    ok.then_some(s)
}

/// A relative path that stays inside its base directory (no `..`, no root).
fn contained(rel: &str) -> Option<&Path> {
    let p = Path::new(rel);
    p.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)).then_some(p)
}

/// How to run a registry agent: `program` alone (what ACP `terminal` sign-in
/// methods add their own args to) and `args` for its ACP mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: String,
}

impl Cmd {
    /// The shell command that starts it over ACP stdio.
    pub fn acp(&self) -> String {
        if self.args.is_empty() { self.program.clone() } else { format!("{} {}", self.program, self.args) }
    }
}

/// One way to start an agent. A registry build is resolved only when it's tried: that can mean a
/// download, which an installed CLI that starts never needs.
pub enum Candidate {
    /// Runs as it is: an installed CLI's own ACP mode, or a bot's own command.
    Ready(Cmd),
    /// A registry agent, downloaded first if needed.
    Build(Value),
}

impl Candidate {
    /// `progress` receives short status lines ("Downloading Cursor…").
    pub async fn resolve(self, progress: impl Fn(&str)) -> Result<Cmd> {
        match self {
            Self::Ready(cmd) => Ok(cmd),
            Self::Build(agent) => command(&agent, progress).await,
        }
    }

    /// Starting it downloads nothing first. A build that can't be told ([`downloaded`]: every uvx one) counts as not
    /// here; one this computer can't run at all downloads nothing, and [`resolve`](Self::resolve) says what it needs.
    pub async fn on_computer(&self) -> bool {
        match self {
            Self::Ready(_) => true,
            Self::Build(agent) => launch_kind(agent).is_none() || downloaded(agent).await == Some(true),
        }
    }
}

/// Downloads the agent first if needed.
/// `progress` receives short status lines ("Downloading Cursor…").
pub async fn command(agent: &Value, progress: impl Fn(&str)) -> Result<Cmd> {
    let name = agent["name"].as_str().unwrap_or("agent");
    let d = &agent["distribution"];
    match launch_kind(agent) {
        Some(Launch::Download) => {
            let target = binary(d).ok_or_else(|| anyhow!("no download for this platform"))?;
            let cmd =
                target["cmd"].as_str().and_then(contained).ok_or_else(|| anyhow!("registry entry has a bad cmd"))?;
            let dir = install_binary(agent, target, cmd, &progress).await?;
            Ok(Cmd {
                program: format!("{}{}", env_prefix(&target["env"]), shell::quote(&dir.join(cmd).to_string_lossy())),
                args: args_of(target),
            })
        }
        Some(Launch::Npx) => {
            prepare_npx(d["npx"]["package"].as_str().unwrap_or_default(), name, &progress).await?;
            Ok(npx_cmd(&d["npx"]))
        }
        Some(Launch::Uvx) => Ok(Cmd {
            program: format!(
                "{}uvx {}",
                env_prefix(&d["uvx"]["env"]),
                shell::quote(d["uvx"]["package"].as_str().unwrap_or_default())
            ),
            args: args_of(&d["uvx"]),
        }),
        None if needs_node(agent) => bail!("{name} needs Node.js on this computer: add it in Extensions"),
        None => bail!("{name} has no build for this computer (needs uv)"),
    }
}

fn npx_cmd(npx: &Value) -> Cmd {
    Cmd {
        program: format!(
            "{}npx -y {}",
            env_prefix(&npx["env"]),
            shell::quote(npx["package"].as_str().unwrap_or_default())
        ),
        args: args_of(npx),
    }
}

/// npx installs a package into `<npm cache>/_npx/<hash>` and writes its `package.json` last.
/// An install cut short (the first Codex download takes minutes, longer than the ACP handshake
/// may) leaves the packages without their bin links, and npx then fails with "command not
/// found" on every later run. So the download happens here, without the handshake's timeout,
/// and a half-finished one is started over.
async fn prepare_npx(package: &str, name: &str, progress: &impl Fn(&str)) -> Result<()> {
    let _one_at_a_time = INSTALLING.lock().await;
    let dir = npm_cache().await?.join("_npx").join(npx_hash(package));
    if tokio::fs::try_exists(dir.join("package.json")).await.unwrap_or(false) {
        return Ok(());
    }
    let _ = tokio::fs::remove_dir_all(&dir).await;
    progress(&format!("Downloading {name}…"));
    let install = tokio::process::Command::new(shell::program("npm"))
        // `exit 0`, not `true`: on Windows npm runs `-c` in cmd.exe, which has no `true`.
        .args(["exec", "--yes", "--package", package, "-c", "exit 0"])
        // Away from any project, so npx doesn't settle for a local node_modules.
        .current_dir(&super::setup::get().data_dir)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let failure = match tokio::time::timeout(Duration::from_mins(20), install).await {
        // The marker names it as Codync's download: an entry already in the cache (the user's own npx run)
        // has none, and an uninstall never removes it.
        Ok(Ok(out)) if out.status.success() => {
            let _ = tokio::fs::write(dir.join(".codync"), "").await;
            return Ok(());
        }
        Ok(Ok(out)) => npm_error(&String::from_utf8_lossy(&out.stderr)).to_owned(),
        Ok(Err(e)) => format!("{e}"),
        Err(_) => "timed out".to_owned(),
    };
    let _ = tokio::fs::remove_dir_all(&dir).await;
    bail!("couldn't download {name} with npm: {failure}")
}

/// The line of npm's stderr that says what went wrong: its own `npm notice` lines (a newer npm
/// is out) come after the error.
fn npm_error(stderr: &str) -> &str {
    stderr.lines().map(str::trim).rfind(|l| !l.is_empty() && !l.starts_with("npm notice")).unwrap_or_default()
}

/// `npm config get cache`, asked once.
async fn npm_cache() -> Result<&'static Path> {
    static DIR: tokio::sync::OnceCell<PathBuf> = tokio::sync::OnceCell::const_new();
    let dir = DIR
        .get_or_try_init(|| async {
            let out = tokio::process::Command::new(shell::program("npm"))
                .args(["config", "get", "cache"])
                .stdin(std::process::Stdio::null())
                .output()
                .await
                .context("running npm")?;
            let dir = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !out.status.success() || dir.is_empty() {
                bail!("npm didn't report its cache directory");
            }
            Ok(PathBuf::from(dir))
        })
        .await?;
    Ok(dir)
}

/// Codync already has `agent`'s registry build on this computer: its unpacked archive, or its npx package in npm's
/// cache. `None`: it isn't known (a uvx build, whose cache isn't read, or no npm to ask where its cache is).
pub(crate) async fn downloaded(agent: &Value) -> Option<bool> {
    match launch_kind(agent)? {
        // Its installer's own completion mark: a download cut short leaves the folder without it.
        Launch::Download => Some(binary_dir(agent).is_ok_and(|dir| dir.join(".installed").is_file())),
        Launch::Npx => {
            let package = agent["distribution"]["npx"]["package"].as_str()?;
            let cache = npm_cache().await.ok()?;
            Some(cache.join("_npx").join(npx_hash(package)).join("package.json").is_file())
        }
        Launch::Uvx => None,
    }
}

/// `agent` has a downloaded binary build fully installed (any version's `.installed` marker is there), checked
/// without asking npm anything, for the agent list.
pub fn download_installed(agent: &Value) -> bool {
    if launch_kind(agent) != Some(Launch::Download) {
        return false;
    }
    let Some(id) = agent["id"].as_str().and_then(safe_component) else { return false };
    let dir = super::setup::get().data_dir.join("agents").join(id);
    std::fs::read_dir(&dir).is_ok_and(|entries| entries.flatten().any(|e| e.path().join(".installed").is_file()))
}

/// Removes every downloaded binary build of `agent` (all versions under `~/.codync/agents/<id>`): whether
/// anything was removed. Takes the install lock, so it can't delete a folder an install is writing.
pub async fn remove_download(agent: &Value) -> Result<bool> {
    if launch_kind(agent) != Some(Launch::Download) {
        return Ok(false);
    }
    let id = agent["id"].as_str().and_then(safe_component).ok_or_else(|| anyhow!("registry entry has a bad id"))?;
    let dir = super::setup::get().data_dir.join("agents").join(id);
    let _one_at_a_time = INSTALLING.lock().await;
    let installed =
        std::fs::read_dir(&dir).is_ok_and(|entries| entries.flatten().any(|e| e.path().join(".installed").is_file()));
    if !installed {
        return Ok(false);
    }
    let dir2 = dir.clone();
    tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&dir2)).await??;
    STARTED_FROM.locked().retain(|p| !p.starts_with(&dir));
    Ok(true)
}

/// npm's cache directory without asking npm (asking would run a process on whatever thread builds the agent
/// list): the `NPM_CONFIG_CACHE` override, then a `cache=` in the user `.npmrc`, else npm's default
/// (`~/.npm`, `%APPDATA%\npm-cache` on Windows). A project-local `.npmrc` cache is missed here;
/// [`npm_cache`] still finds the real one when a run actually needs it.
fn npm_cache_sync() -> Option<&'static Path> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        if let Some(cache) = std::env::var_os("NPM_CONFIG_CACHE").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(cache));
        }
        let home = std::env::var_os("HOME").filter(|v| !v.is_empty()).map(PathBuf::from);
        if let Some(home) = &home
            && let Ok(rc) = std::fs::read_to_string(home.join(".npmrc"))
            && let Some(cache) = rc.lines().filter_map(|line| line.trim().strip_prefix("cache=")).next_back()
        {
            let cache = cache.trim().trim_matches('"');
            let path = if let Some(rest) = cache.strip_prefix("~/") { home.join(rest) } else { PathBuf::from(cache) };
            if !cache.is_empty() {
                return Some(path);
            }
        }
        if cfg!(windows) {
            return std::env::var_os("APPDATA").filter(|v| !v.is_empty()).map(|v| PathBuf::from(v).join("npm-cache"));
        }
        home.map(|h| h.join(".npm"))
    })
    .as_deref()
}

/// Codync has `agent`'s npx package in npm's cache as its own download (the `.codync` marker [`prepare_npx`]
/// leaves), checked without awaiting, for the agent list. An entry that was already in the cache -- the user's
/// own npx run -- has no marker, so an uninstall never removes it.
pub fn npx_cached(agent: &Value) -> bool {
    if launch_kind(agent) != Some(Launch::Npx) {
        return false;
    }
    let Some(package) = agent["distribution"]["npx"]["package"].as_str() else { return false };
    npm_cache_sync().is_some_and(|cache| {
        cache.join("_npx").join(npx_hash(package)).join("package.json").is_file()
            && cache.join("_npx").join(npx_hash(package)).join(".codync").is_file()
    })
}

/// Removes `agent`'s npx package from npm's cache (only its own per-package folder, which npm recreates on
/// the next run): whether anything was removed.
pub async fn remove_npx(agent: &Value) -> Result<bool> {
    if launch_kind(agent) != Some(Launch::Npx) {
        return Ok(false);
    }
    let package = agent["distribution"]["npx"]["package"].as_str().unwrap_or_default();
    let dir = npm_cache().await?.join("_npx").join(npx_hash(package));
    if !dir.join("package.json").is_file() {
        return Ok(false);
    }
    let _one_at_a_time = INSTALLING.lock().await;
    if !dir.join("package.json").is_file() {
        return Ok(false);
    }
    tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&dir)).await??;
    Ok(true)
}

/// npx's cache key for one package spec (libnpmexec: the first 16 hex digits of its SHA-512).
fn npx_hash(package: &str) -> String {
    use std::fmt::Write as _;
    sha2::Sha512::digest(package.as_bytes())[..8].iter().fold(String::with_capacity(16), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes).iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// `~/.codync/agents/<id>/<version>`, where a binary distribution is unpacked.
fn binary_dir(agent: &Value) -> Result<PathBuf> {
    let id = agent["id"].as_str().and_then(safe_component).ok_or_else(|| anyhow!("registry entry has a bad id"))?;
    let version = agent["version"].as_str().and_then(safe_component).unwrap_or("latest");
    Ok(super::setup::get().data_dir.join("agents").join(id).join(version))
}

/// Downloads + extracts a binary distribution into [`binary_dir`].
async fn install_binary(agent: &Value, target: &Value, cmd: &Path, progress: &impl Fn(&str)) -> Result<PathBuf> {
    // A sign-in check and a usage reading can start the same agent at once: installing side by side,
    // each would delete the other's files.
    // ponytail: one lock for every agent's install, as npx has. Per agent if one big download holding up another hurts.
    let dir = binary_dir(agent)?;
    // Before the `.installed` check: a removal running now either sees this folder or has already taken `.installed`.
    STARTED_FROM.locked().insert(dir.clone());
    let installed = async || tokio::fs::try_exists(dir.join(".installed")).await.unwrap_or(false);
    if installed().await {
        return Ok(dir);
    }
    let _one_at_a_time = INSTALLING.lock().await;
    if installed().await {
        return Ok(dir);
    }
    let id = agent["id"].as_str().unwrap_or("agent");
    let url = target["archive"].as_str().ok_or_else(|| anyhow!("registry entry has no archive"))?;
    if !url.starts_with("https://") {
        bail!("refusing a non-HTTPS download for {id}");
    }
    progress(&format!("Downloading {}…", agent["name"].as_str().unwrap_or(id)));
    let file_name = asset_name(url);
    let bytes =
        download(url, Duration::from_mins(10)).await.with_context(|| format!("downloading {file_name} for {id}"))?;
    if let Some(want) = target["sha256"].as_str()
        && !sha256_hex(&bytes).eq_ignore_ascii_case(want)
    {
        bail!("download checksum mismatch for {id}");
    }
    progress("Installing…");
    let (dir2, file_name, cmd) = (dir.clone(), file_name.to_owned(), cmd.to_owned());
    tokio::task::spawn_blocking(move || -> Result<()> {
        let _ = std::fs::remove_dir_all(&dir2);
        std::fs::create_dir_all(&dir2)?;
        let archive = dir2.join(file_name);
        std::fs::write(&archive, &bytes)?;
        extract(&archive, &dir2, &cmd)?;
        std::fs::write(dir2.join(".installed"), "")?;
        remove_other_versions(&dir2);
        Ok(())
    })
    .await?
    .with_context(|| format!("installing {id}"))?;
    Ok(dir)
}

/// The file name at the end of `url`, without its query.
fn asset_name(url: &str) -> &str {
    url.rsplit('/').next().and_then(|f| f.split('?').next()).and_then(safe_component).unwrap_or("download")
}

/// GETs `url` whole. Errors leave the URL out: a release asset redirects to a signed, temporary URL, and the error is
/// shown in the chat (#783).
async fn download(url: &str, timeout: Duration) -> Result<Vec<u8>> {
    async { (super::setup::get().http)().get(url).timeout(timeout).send().await?.error_for_status()?.bytes().await }
        .await
        .map(Vec::from)
        .map_err(|e: reqwest::Error| e.without_url().into())
}

/// The builds this host run has started agents from. One may still run, and an adapter can open each new session with
/// a CLI shipped beside it (#500), so its folder stays until the host restarts and a later update removes it.
// ponytail: grows by one build per update while the host runs; count live processes per folder if disk use hurts.
static STARTED_FROM: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Registry builds update often; keep only the version just installed, and the ones agents may still run from.
fn remove_other_versions(installed: &Path) {
    let Some(parent) = installed.parent() else { return };
    let Ok(entries) = std::fs::read_dir(parent) else { return };
    let started = STARTED_FROM.locked();
    for e in entries.flatten() {
        let p = e.path();
        if p != installed && p.is_dir() && !started.contains(&p) {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}

/// Blocking: unpacks `archive` into `dir` and makes `cmd` executable.
pub(crate) fn extract(archive: &Path, dir: &Path, cmd: &Path) -> Result<()> {
    let name = archive.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    // Windows' bsdtar (`tar.exe`) reads zips too; it has no `unzip`.
    let status = if archive.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) && cfg!(unix) {
        std::process::Command::new("unzip").arg("-q").arg("-o").arg(archive).arg("-d").arg(dir).status()
    } else if [".zip", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2", ".tar.xz", ".tar"].iter().any(|e| name.ends_with(e)) {
        // Both GNU tar and bsdtar refuse `..` members by default.
        std::process::Command::new("tar").arg("-xf").arg(archive).arg("-C").arg(dir).status()
    } else {
        // Raw binary: it *is* the command.
        let exe = dir.join(cmd);
        if let Some(parent) = exe.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(archive, &exe)?;
        #[cfg(unix)]
        chmod_x(&exe)?;
        return Ok(());
    }
    .context("running the extractor")?;
    if !status.success() {
        bail!("couldn't extract {}", archive.display());
    }
    let _ = std::fs::remove_file(archive);
    #[cfg(unix)]
    if dir.join(cmd).exists() {
        chmod_x(&dir.join(cmd))?;
    }
    Ok(())
}

#[cfg(unix)]
fn chmod_x(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mut p = std::fs::metadata(path)?.permissions();
    p.set_mode(p.mode() | 0o755);
    std::fs::set_permissions(path, p)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Runs the refresh loop for `time` of a paused clock, from `saved`, with downloads that fail `failing` times and
    /// then answer one agent. Answers when each download began, what was reported, and the agents known at the end.
    async fn refresh_for(
        time: Duration,
        saved: Option<Value>,
        failing: usize,
    ) -> (Vec<Duration>, Vec<FirstDownload>, Vec<Value>) {
        let _cache = crate::backends::TestSearchPath::set(std::env::temp_dir());
        std::fs::create_dir_all(&crate::setup::get().data_dir).expect("the data folder");
        let _ = std::fs::remove_file(cache_file());
        set_cache(saved);
        tokio::time::pause();
        let (began, tries, reports) = (Instant::now(), Mutex::new(Vec::new()), Mutex::new(Vec::new()));
        let download = || {
            let mut tries = tries.locked();
            tries.push(began.elapsed());
            let fails = tries.len() <= failing;
            async move {
                if fails {
                    bail!("no network")
                }
                Ok(json!({"agents": [{"id": "fetched"}]}))
            }
        };
        let refresh = keep_fresh(download, |report| reports.locked().push(report));
        assert!(tokio::time::timeout(time, refresh).await.is_err(), "the loop never ends");
        let known = agents();
        let _ = std::fs::remove_file(cache_file());
        set_cache(None);
        (tries.into_inner().expect("tries"), reports.into_inner().expect("reports"), known)
    }

    /// A new host whose first download failed kept every agent that needs a registry build from being installed for a
    /// day, when the next download was due.
    #[tokio::test]
    async fn a_failed_first_download_is_tried_again_soon() {
        let (tries, reports, known) = refresh_for(Duration::from_mins(1), None, 2).await;
        assert_eq!(known, [json!({"id": "fetched"})], "tried at {tries:?}");
        assert_eq!(tries.len(), 3, "once it has the registry, the next download is a day away: {tries:?}");
        assert!(
            matches!(
                reports[..],
                [FirstDownload::Failed(DownloadError::Other), FirstDownload::Recovered { attempts: 3, .. }]
            ),
            "{reports:?}"
        );
    }

    #[tokio::test]
    async fn without_a_network_the_tries_spread_out_to_one_every_ten_minutes() {
        let (tries, reports, _) = refresh_for(REFRESH_EVERY, None, usize::MAX).await;
        let waits: Vec<_> = tries.windows(2).map(|pair| pair[1].saturating_sub(pair[0]).as_secs()).collect();
        assert_eq!(waits[..9], [5, 10, 20, 40, 80, 160, 320, 600, 600]);
        assert!(waits[9..].iter().all(|wait| *wait == 600), "{waits:?}");
        assert!(tries.len() <= 160, "{} downloads in a day", tries.len());
        assert_eq!(reports, [FirstDownload::Failed(DownloadError::Other)], "reported once, not at every try");
    }

    #[tokio::test]
    async fn with_a_saved_copy_a_failed_refresh_waits_for_the_next_day() {
        let saved = json!({"agents": [{"id": "saved"}]});
        let (tries, reports, known) =
            refresh_for(REFRESH_EVERY.saturating_sub(Duration::from_secs(1)), Some(saved), 1).await;
        assert_eq!((tries.len(), reports.len()), (1, 0));
        assert_eq!(known, [json!({"id": "saved"})]);
    }

    #[test]
    fn npx_command_is_quoted() {
        let npx = json!({"package": "@s/x@1.0.0", "args": ["--acp", "a b"], "env": {"K": "v", "BAD;rm": "x"}});
        let expected =
            if cfg!(windows) { "K=v npx -y @s/x@1.0.0 --acp \"a b\"" } else { "env K=v npx -y @s/x@1.0.0 --acp 'a b'" };
        assert_eq!(npx_cmd(&npx).acp(), expected);
    }

    #[test]
    fn npm_errors_skip_its_update_notice() {
        let stderr = "'true' is not recognized as an internal or external command\n\
                      npm notice New major version of npm available! 10.9.2 -> 11.6.2\n\
                      npm notice To update run: npm install -g npm@11.6.2\n";
        assert_eq!(npm_error(stderr), "'true' is not recognized as an internal or external command");
        assert_eq!(npm_error(""), "");
    }

    #[test]
    fn npx_hash_matches_npm() {
        // ~/.npm/_npx/317ff93dc6c5b519 after `npx -y @agentclientprotocol/codex-acp@2.0.0`.
        assert_eq!(npx_hash("@agentclientprotocol/codex-acp@2.0.0"), "317ff93dc6c5b519");
    }

    #[test]
    fn keeps_only_the_installed_version() {
        let root = std::env::temp_dir().join(format!("codync-ver-{}", uuid::Uuid::new_v4()));
        for v in ["1.0.0", "1.1.0"] {
            std::fs::create_dir_all(root.join(v)).unwrap();
        }
        remove_other_versions(&root.join("1.1.0"));
        assert!(!root.join("1.0.0").exists());
        assert!(root.join("1.1.0").exists());
    }

    /// #500: an adapter (then Claude's) opened each new session with the CLI beside it. Another start that installed the
    /// next build removed the folder a running bot's agent came from, and every new session of that bot (each
    /// routine run) failed with "The Claude CLI is missing" until the host restarted.
    #[tokio::test]
    async fn an_update_keeps_the_build_a_running_agent_came_from() {
        let id = format!("test-{}", uuid::Uuid::new_v4());
        let root = crate::setup::get().data_dir.join("agents").join(&id);
        let (old, new) = (root.join("0.107.1"), root.join("0.107.2"));
        for dir in [&old, &new] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(".installed"), "").unwrap();
            std::fs::write(dir.join("claude"), "").unwrap();
        }
        // Already installed, so this returns at once, the way a bot's start does.
        let started =
            install_binary(&json!({"id": id, "version": "0.107.1"}), &json!({}), Path::new("claude"), &|_| {})
                .await
                .unwrap();
        remove_other_versions(&new);
        let kept = old.join("claude").exists();
        STARTED_FROM.locked().remove(&started);
        let _ = std::fs::remove_dir_all(&root);
        assert!(kept, "the running agent's next session needs the claude beside it");
    }

    /// A download cut short (the host stopped while it unpacked) leaves the build's folder without `.installed`: it
    /// isn't downloaded, so reading the agent's models doesn't start it, nor its download again.
    #[tokio::test]
    async fn a_download_cut_short_is_not_downloaded() {
        let id = format!("test-{}", uuid::Uuid::new_v4());
        let agent = json!({"id": id, "version": "1.0.0", "distribution": {"binary": {platform().unwrap(): {"archive": "x", "cmd": "./x"}}}});
        let dir = crate::setup::get().data_dir.join("agents").join(&id).join("1.0.0");
        std::fs::create_dir_all(&dir).unwrap();
        let cut_short = downloaded(&agent).await;
        std::fs::write(dir.join(".installed"), "").unwrap();
        let finished = downloaded(&agent).await;
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        assert_eq!((cut_short, finished), (Some(false), Some(true)));
    }

    #[cfg(unix)]
    #[test]
    fn raw_binary_extract_marks_executable() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("codync-reg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let archive = dir.join("tool-darwin");
        let contents = b"#!/bin/sh\necho hi\n";
        std::fs::write(&archive, contents).unwrap();
        extract(&archive, &dir, Path::new("./bin/tool")).unwrap();
        let executable = dir.join("bin/tool");
        assert_eq!(std::fs::read(&executable).unwrap(), contents);
        assert_eq!(std::fs::metadata(&executable).unwrap().permissions().mode() & 0o111, 0o111);
        assert!(!archive.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn windows_on_arm_falls_back_to_the_x64_binary() {
        let x64 = json!({"binary": {"windows-x86_64": {"cmd": "./x64.exe"}}});
        assert_eq!(binary_for(&x64, "windows-aarch64"), Some(&x64["binary"]["windows-x86_64"]));
        assert_eq!(binary_for(&x64, "linux-aarch64"), None);
        let both = json!({"binary": {"windows-x86_64": {"cmd": "./x64.exe"}, "windows-aarch64": {"cmd": "./arm.exe"}}});
        assert_eq!(binary_for(&both, "windows-aarch64"), Some(&both["binary"]["windows-aarch64"]));
    }

    #[test]
    fn registry_paths_cannot_escape_the_agents_dir() {
        assert_eq!(safe_component("cursor"), Some("cursor"));
        assert_eq!(safe_component("1.0.3-beta"), Some("1.0.3-beta"));
        for bad in ["", ".", "..", "a/b", "../x", "x y"] {
            assert_eq!(safe_component(bad), None, "{bad:?}");
        }
        assert!(contained("./dist-package/cursor-agent").is_some());
        assert!(contained("../../bin/sh").is_none());
        assert!(contained("/bin/sh").is_none());
    }

    /// #783: an agent download that breaks off (here: a body shorter than its `Content-Length`) is shown in the chat
    /// as "Couldn't start the agent: {e:#}". GitHub release assets redirect to a signed, temporary URL; the error
    /// must name the asset, not that URL with its query (signature, JWT).
    #[tokio::test]
    async fn a_broken_download_does_not_show_the_signed_url() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut request = [0u8; 4096];
            let _ = socket.read(&mut request).await;
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nshort").await;
        });
        let url = format!("http://127.0.0.1:{port}/claude-agent-acp-darwin-arm64.zip?sig=SECRET&jwt=eyJTOKEN");
        let error = download(&url, Duration::from_secs(10))
            .await
            .with_context(|| format!("downloading {} for claude-acp", asset_name(&url)))
            .expect_err("the body breaks off");
        let shown = format!("{error:#}");
        assert!(shown.contains("downloading claude-agent-acp-darwin-arm64.zip for claude-acp"), "{shown}");
        assert!(!shown.contains("SECRET") && !shown.contains("eyJTOKEN"), "the chat shows the signed URL: {shown}");
    }
}
