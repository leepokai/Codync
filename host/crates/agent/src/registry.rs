//! The official ACP agent registry (<https://agentclientprotocol.com/registry>):
//! ~40 coding agents with a known-good way to launch each over ACP — an npm or
//! Python package, or a per-platform binary archive, each installed once, on first
//! use, into its build folder and started from there.
//!
//! Registry JSON is untrusted input: ids, versions and commands become paths on
//! disk, so they're checked before use.

mod npm;
#[cfg(test)]
mod real;
mod uv;

pub use uv::fast_agent_entry_missing;

use crate::LockExt;
use crate::shell;
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock};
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
    /// An npm package (the registry's `npx` distribution), installed once with npm into `~/.codync/agents`.
    Npx,
    /// A Python package (the registry's `uvx` distribution), installed once with `uv tool install` into
    /// `~/.codync/agents`.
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
    if d["npx"].is_object() && on_path("npm") {
        return Some(Launch::Npx);
    }
    if d["uvx"].is_object() && on_path("uv") {
        return Some(Launch::Uvx);
    }
    None
}

/// The agent runs on Node here: an npm package, with no build of its own for this platform.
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

    /// Starting it downloads nothing first: a build counts once [`downloaded`]; one this computer can't run at all
    /// downloads nothing, and [`resolve`](Self::resolve) says what it needs.
    pub async fn on_computer(&self) -> bool {
        match self {
            Self::Ready(_) => true,
            // The e2e sandbox runs none: none is here ([`crate::real_agents`]).
            Self::Build(_) if crate::real_agents::refused() => false,
            Self::Build(agent) => launch_kind(agent).is_none() || downloaded(agent).await == Some(true),
        }
    }
}

/// Downloads the agent first if needed.
/// `progress` receives short status lines ("Downloading Cursor…").
pub async fn command(agent: &Value, progress: impl Fn(&str)) -> Result<Cmd> {
    if crate::real_agents::refused() {
        return Err(crate::real_agents::refuse(agent["id"].as_str().unwrap_or("agent"), "registry build").await);
    }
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
            let npx = &d["npx"];
            let spec = npx["package"]
                .as_str()
                .and_then(npm::Spec::parse)
                .ok_or_else(|| anyhow!("registry entry has a bad npm package"))?;
            let install = async || {
                install_build(agent, Launch::Npx, spec.spec, async |dir| {
                    progress(&format!("Downloading {name}…"));
                    npm::install(dir, spec).await
                })
                .await
            };
            let dir = install().await?;
            if let Some(bin) = npm::bin(&dir, spec).await {
                return Ok(installed_cmd(npx, &bin));
            }
            // Installed once but its launcher is gone since (a cleaned-up folder): installed again, as `npx -y` would.
            let _ = tokio::fs::remove_file(dir.join(".installed")).await;
            let dir = install().await?;
            let bin = npm::bin(&dir, spec).await.ok_or_else(|| anyhow!("{name} has no command to run"))?;
            Ok(installed_cmd(npx, &bin))
        }
        Some(Launch::Uvx) => {
            let uvx = &d["uvx"];
            let spec = uvx["package"]
                .as_str()
                .and_then(uv::Spec::parse)
                .ok_or_else(|| anyhow!("registry entry has a bad Python package"))?;
            let mark = uvx["package"].as_str().unwrap_or_default();
            let install = async || {
                install_build(agent, Launch::Uvx, mark, async |dir| {
                    progress(&format!("Downloading {name}…"));
                    uv::install(dir, spec).await
                })
                .await
            };
            let dir = install().await?;
            if let Some(bin) = uv::bin(&dir, spec).await {
                return Ok(spec.command(uvx, &bin));
            }
            // As an npm build's: the command it lost is installed again, as `uvx` would.
            let _ = tokio::fs::remove_file(dir.join(".installed")).await;
            let dir = install().await?;
            let bin = uv::bin(&dir, spec).await.ok_or_else(|| anyhow!("{name} has no command to run"))?;
            Ok(spec.command(uvx, &bin))
        }
        None if needs_node(agent) => bail!("{name} needs Node.js on this computer: add it in Extensions"),
        None => bail!("{name} has no build for this computer (needs uv)"),
    }
}

/// Starts the command `bin` of an installed npm or Python build, as its registry `distribution` entry says.
fn installed_cmd(entry: &Value, bin: &Path) -> Cmd {
    Cmd {
        program: format!("{}{}", env_prefix(&entry["env"]), shell::quote(&bin.to_string_lossy())),
        args: args_of(entry),
    }
}

/// Codync already has `agent`'s registry build on this computer: its archive unpacked, or its npm or Python package
/// installed. `None`: this computer can't run it.
pub(crate) async fn downloaded(agent: &Value) -> Option<bool> {
    let kind = launch_kind(agent)?;
    let mark = match kind {
        Launch::Download => "",
        Launch::Npx => agent["distribution"]["npx"]["package"].as_str()?,
        Launch::Uvx => agent["distribution"]["uvx"]["package"].as_str()?,
    };
    let dir = build_dir(agent).ok()?;
    if !installed(&dir, mark).await {
        return Some(false);
    }
    // A partial cleanup can leave the marker behind. Starting a package without its launcher reinstalls it.
    Some(match kind {
        Launch::Download => true,
        Launch::Npx => npm::bin(&dir, npm::Spec::parse(mark)?).await.is_some(),
        Launch::Uvx => uv::bin(&dir, uv::Spec::parse(mark)?).await.is_some(),
    })
}

/// Whether Codync has a binary build installed for this agent, at any cached version.
pub fn download_installed(agent: &Value) -> bool {
    if launch_kind(agent) != Some(Launch::Download) {
        return false;
    }
    let Some(id) = agent["id"].as_str().and_then(safe_component) else { return false };
    let dir = super::setup::get().data_dir.join("agents").join(id);
    std::fs::read_dir(dir).is_ok_and(|entries| entries.flatten().any(|entry| entry.path().join(".installed").is_file()))
}

/// Removes every installed version of a binary distribution, waiting for in-flight installs first.
pub async fn remove_download(agent: &Value) -> Result<bool> {
    if launch_kind(agent) != Some(Launch::Download) {
        return Ok(false);
    }
    let Some(id) = agent["id"].as_str().and_then(safe_component) else { bail!("registry entry has a bad id") };
    let dir = super::setup::get().data_dir.join("agents").join(id);
    let _one_at_a_time = install_lock(Launch::Download).lock().await;
    let installed = std::fs::read_dir(&dir)
        .is_ok_and(|entries| entries.flatten().any(|entry| entry.path().join(".installed").is_file()));
    if !installed {
        return Ok(false);
    }
    let remove = dir.clone();
    tokio::task::spawn_blocking(move || std::fs::remove_dir_all(remove)).await??;
    STARTED_FROM.locked().retain(|path| !path.starts_with(&dir));
    Ok(true)
}

/// Whether the installed npx package was put here by Codync's isolated registry install.
pub fn npx_cached(agent: &Value) -> bool {
    if launch_kind(agent) != Some(Launch::Npx) {
        return false;
    }
    let Some(package) = agent["distribution"]["npx"]["package"].as_str() else { return false };
    build_dir(agent).is_ok_and(|dir| std::fs::read_to_string(dir.join(".installed")).is_ok_and(|mark| mark == package))
}

/// Removes the installed npx build, if present.
pub async fn remove_npx(agent: &Value) -> Result<bool> {
    if launch_kind(agent) != Some(Launch::Npx) {
        return Ok(false);
    }
    let Some(package) = agent["distribution"]["npx"]["package"].as_str() else { return Ok(false) };
    let dir = build_dir(agent)?;
    let _one_at_a_time = install_lock(Launch::Npx).lock().await;
    if !std::fs::read_to_string(dir.join(".installed")).is_ok_and(|mark| mark == package) {
        return Ok(false);
    }
    let remove = dir.clone();
    tokio::task::spawn_blocking(move || std::fs::remove_dir_all(remove)).await??;
    STARTED_FROM.locked().retain(|path| !path.starts_with(&dir));
    Ok(true)
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes).iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// `~/.codync/agents/<id>/<version>`, where an archive is unpacked or an npm package installed.
fn build_dir(agent: &Value) -> Result<PathBuf> {
    let id = agent["id"].as_str().and_then(safe_component).ok_or_else(|| anyhow!("registry entry has a bad id"))?;
    let version = agent["version"].as_str().and_then(safe_component).unwrap_or("latest");
    Ok(super::setup::get().data_dir.join("agents").join(id).join(version))
}

/// Why installing a registry build failed: analytics' `error`, never the error's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallError {
    /// The entry names no archive, or one that isn't HTTPS.
    BadEntry,
    Download,
    Checksum,
    /// The archive didn't unpack, or its files couldn't be written.
    Unpack,
    /// npm couldn't be run.
    NpmMissing,
    /// `npm install` failed.
    Npm,
    /// uv couldn't be run.
    UvMissing,
    /// `uv tool install` failed.
    Uv,
    Timeout,
    /// The package installed has no command npx or uvx would run.
    NoBin,
    /// The build folder couldn't be emptied or marked.
    Folder,
}

/// One install of a registry build, for analytics' `agent_build_installed`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The registry id (`pi-acp`).
    pub agent: String,
    pub kind: Launch,
    /// How long it took, or why it failed.
    pub outcome: Result<Duration, InstallError>,
}

static REPORT: OnceLock<Box<dyn Fn(Installed) + Send + Sync>> = OnceLock::new();

/// Tells `report` of every install of a registry build this process makes (the first call wins).
pub fn report_installs(report: impl Fn(Installed) + Send + Sync + 'static) {
    let _ = REPORT.set(Box::new(report));
}

/// An install that failed, and why.
struct Failed {
    why: InstallError,
    error: anyhow::Error,
}

impl Failed {
    fn new(why: InstallError, error: anyhow::Error) -> Self {
        Self { why, error }
    }
}

trait Why<T> {
    fn why(self, why: InstallError) -> std::result::Result<T, Failed>;
}

impl<T, E: Into<anyhow::Error>> Why<T> for std::result::Result<T, E> {
    fn why(self, why: InstallError) -> std::result::Result<T, Failed> {
        self.map_err(|e| Failed::new(why, e.into()))
    }
}

/// The build in `dir` finished installing: its `.installed` holds `mark` (an npm or Python build's package; empty for
/// an archive). An install cut short has none, and a registry entry whose package changed under the same version another.
async fn installed(dir: &Path, mark: &str) -> bool {
    tokio::fs::read_to_string(dir.join(".installed")).await.is_ok_and(|m| m == mark)
}

/// Runs `command` (`npm install`, `uv tool install`, named `what`) in `dir` to its end, 20 minutes at most: the first
/// Codex download took minutes. `error_line` picks what went wrong from its stderr; `why` is (it couldn't be run, it
/// failed).
async fn run_installer(
    mut command: tokio::process::Command,
    dir: &Path,
    what: &str,
    error_line: fn(&str) -> &str,
    why: (InstallError, InstallError),
) -> std::result::Result<(), Failed> {
    let run = command.current_dir(dir).stdin(std::process::Stdio::null()).kill_on_drop(true).output();
    match tokio::time::timeout(Duration::from_mins(20), run).await {
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => {
            let error = error_line(&String::from_utf8_lossy(&out.stderr)).to_owned();
            Err(Failed::new(why.1, anyhow!("{what} failed: {error}")))
        }
        Ok(Err(error)) => Err(Failed::new(why.0, anyhow::Error::new(error).context(format!("running {what}")))),
        Err(_) => Err(Failed::new(InstallError::Timeout, anyhow!("{what} timed out"))),
    }
}

/// The installs of one kind, one at a time: a sign-in check and a usage reading can start the same agent at once, and
/// installing side by side, each would delete the other's files.
// ponytail: one lock for every agent of a kind. Per agent if one big download holding up another hurts.
fn install_lock(kind: Launch) -> &'static tokio::sync::Mutex<()> {
    static ARCHIVES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static NPM: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static UV: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    match kind {
        Launch::Download => &ARCHIVES,
        Launch::Npx => &NPM,
        Launch::Uvx => &UV,
    }
}

/// Installs `agent`'s build into [`build_dir`] unless it is there: `fill` puts it into the emptied folder, which is then
/// marked `.installed` with `mark`, and the other versions of that build are removed.
async fn install_build(
    agent: &Value,
    kind: Launch,
    mark: &str,
    fill: impl AsyncFnOnce(&Path) -> std::result::Result<(), Failed>,
) -> Result<PathBuf> {
    let dir = build_dir(agent)?;
    // Before the `.installed` check: a removal running now either sees this folder or has already taken `.installed`.
    STARTED_FROM.locked().insert(dir.clone());
    if installed(&dir, mark).await {
        return Ok(dir);
    }
    let _one_at_a_time = install_lock(kind).lock().await;
    if installed(&dir, mark).await {
        return Ok(dir);
    }
    let began = Instant::now();
    let filled = async {
        let _ = tokio::fs::remove_dir_all(&dir).await;
        tokio::fs::create_dir_all(&dir).await.why(InstallError::Folder)?;
        fill(&dir).await?;
        tokio::fs::write(dir.join(".installed"), mark).await.why(InstallError::Folder)?;
        let done = dir.clone();
        tokio::task::spawn_blocking(move || remove_other_versions(&done)).await.why(InstallError::Folder)
    }
    .await;
    let id = agent["id"].as_str().unwrap_or("agent");
    if let Some(report) = REPORT.get() {
        let outcome = filled.as_ref().map(|()| began.elapsed()).map_err(|f| f.why);
        report(Installed { agent: id.to_owned(), kind, outcome });
    }
    filled.map_err(|f| f.error.context(format!("installing {id}")))?;
    Ok(dir)
}

/// Downloads + extracts a binary distribution into [`build_dir`].
async fn install_binary(agent: &Value, target: &Value, cmd: &Path, progress: &impl Fn(&str)) -> Result<PathBuf> {
    let id = agent["id"].as_str().unwrap_or("agent");
    install_build(agent, Launch::Download, "", async |dir| {
        let url = target["archive"]
            .as_str()
            .ok_or_else(|| anyhow!("registry entry has no archive"))
            .why(InstallError::BadEntry)?;
        if !url.starts_with("https://") {
            return Err(Failed::new(InstallError::BadEntry, anyhow!("refusing a non-HTTPS download for {id}")));
        }
        progress(&format!("Downloading {}…", agent["name"].as_str().unwrap_or(id)));
        let file_name = asset_name(url);
        let bytes = download(url, Duration::from_mins(10))
            .await
            .with_context(|| format!("downloading {file_name} for {id}"))
            .why(InstallError::Download)?;
        if let Some(want) = target["sha256"].as_str()
            && !sha256_hex(&bytes).eq_ignore_ascii_case(want)
        {
            return Err(Failed::new(InstallError::Checksum, anyhow!("download checksum mismatch for {id}")));
        }
        progress("Installing…");
        let (archive, dir, cmd) = (dir.join(file_name), dir.to_owned(), cmd.to_owned());
        tokio::task::spawn_blocking(move || -> Result<()> {
            std::fs::write(&archive, &bytes)?;
            extract(&archive, &dir, &cmd)
        })
        .await
        .why(InstallError::Unpack)?
        .why(InstallError::Unpack)
    })
    .await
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
    fn an_npm_build_starts_its_launcher_quoted() {
        let npx = json!({"package": "@s/x@1.0.0", "args": ["--acp", "a b"], "env": {"K": "v", "BAD;rm": "x"}});
        let (bin, expected) = if cfg!(windows) {
            (
                r"C:\Users\A B\agents\x\1.0.0\node_modules\.bin\x.cmd",
                r#"K=v "C:\Users\A B\agents\x\1.0.0\node_modules\.bin\x.cmd" --acp "a b""#,
            )
        } else {
            (
                "/home/a b/agents/x/1.0.0/node_modules/.bin/x",
                "env K=v '/home/a b/agents/x/1.0.0/node_modules/.bin/x' --acp 'a b'",
            )
        };
        assert_eq!(installed_cmd(&npx, Path::new(bin)).acp(), expected);
    }

    /// A stand-in `npm` on the search path: `install --prefix <dir> … -- <spec>` lays out `<spec>`'s package with one
    /// command, `pi-acp`, and counts its runs in `runs`; with `fail` beside it, it fails as npm does offline.
    #[cfg(unix)]
    fn stand_in_npm(dir: &Path) {
        use std::os::unix::fs::PermissionsExt as _;
        let script = r#"#!/bin/sh
here=$(dirname "$0")
echo run >> "$here/runs"
if [ -e "$here/fail" ]; then echo "npm error code ENOTFOUND" >&2; exit 1; fi
prefix=$3
mkdir -p "$prefix/node_modules/pi-acp" "$prefix/node_modules/.bin"
echo '{"name": "pi-acp", "bin": {"pi-acp": "dist/index.js"}}' > "$prefix/node_modules/pi-acp/package.json"
printf '#!/bin/sh\necho pi-acp\n' > "$prefix/node_modules/.bin/pi-acp"
"#;
        std::fs::write(dir.join("npm"), script).unwrap();
        std::fs::set_permissions(dir.join("npm"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// #762: an npm build ran as `npx -y <package>`, which asked the npm registry on every start (about 2 s, and no
    /// start without it). It is installed once into its build folder and started from there; an install cut short, one
    /// that lost its launcher, or a package the registry changed under the same version, is installed again.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_npm_build_is_installed_once_and_started_from_its_folder() {
        static REPORTED: Mutex<Vec<Installed>> = Mutex::new(Vec::new());
        let tools = std::env::temp_dir().join(format!("codync-npm-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tools).unwrap();
        stand_in_npm(&tools);
        let _path = crate::backends::TestSearchPath::set(tools.clone());
        let id = format!("test-{}", uuid::Uuid::new_v4());
        let agent = |package: &str| json!({"id": id, "name": "Pi", "version": "0.0.36", "distribution": {"npx": {"package": package}}});
        let runs = || std::fs::read_to_string(tools.join("runs")).unwrap_or_default().lines().count();
        let dir = crate::setup::get().data_dir.join("agents").join(&id).join("0.0.36");
        report_installs(|installed| REPORTED.locked().push(installed));

        let before = downloaded(&agent("pi-acp@0.0.36")).await;
        let first = command(&agent("pi-acp@0.0.36"), |_| {}).await.unwrap();
        let again = command(&agent("pi-acp@0.0.36"), |_| {}).await.unwrap();
        let after = (downloaded(&agent("pi-acp@0.0.36")).await, runs());
        std::fs::remove_file(dir.join(".installed")).unwrap();
        command(&agent("pi-acp@0.0.36"), |_| {}).await.unwrap();
        let cut_short = runs();
        command(&agent("pi-acp@0.0.37"), |_| {}).await.unwrap();
        let changed = (runs(), std::fs::read_to_string(dir.join(".installed")).unwrap());
        std::fs::remove_file(dir.join("node_modules/.bin/pi-acp")).unwrap();
        let missing = Candidate::Build(agent("pi-acp@0.0.37")).on_computer().await;
        let repaired = command(&agent("pi-acp@0.0.37"), |_| {}).await.map(|_| runs()).map_err(|e| format!("{e:#}"));
        std::fs::write(tools.join("fail"), "").unwrap();
        let offline = command(&agent("pi-acp@0.0.38"), |_| {}).await.map_err(|e| format!("{e:#}"));

        STARTED_FROM.locked().retain(|p| !p.starts_with(dir.parent().unwrap()));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        let _ = std::fs::remove_dir_all(&tools);
        let launcher = dir.join("node_modules/.bin/pi-acp");
        assert_eq!(before, Some(false));
        assert_eq!(first, Cmd { program: shell::quote(&launcher.to_string_lossy()), args: String::new() });
        assert_eq!(again, first, "started from the same folder");
        assert_eq!(after, (Some(true), 1), "npm ran once");
        assert_eq!(cut_short, 2, "an install without its mark is made again");
        assert_eq!(changed, (3, "pi-acp@0.0.37".to_owned()), "a changed package is installed again");
        assert!(!missing, "an automatic check must not reinstall a missing npm launcher");
        assert_eq!(repaired, Ok(4), "an install that lost its launcher is installed again");
        let offline = offline.expect_err("npm failed");
        assert!(offline.contains("npm install failed: npm error code ENOTFOUND"), "{offline}");
        let reported: Vec<_> =
            REPORTED.locked().iter().filter(|i| i.agent == id).map(|i| (i.kind, i.outcome.map(drop))).collect();
        let made = (Launch::Npx, Ok(()));
        assert_eq!(
            reported,
            [made, made, made, made, (Launch::Npx, Err(InstallError::Npm))],
            "each install is reported once"
        );
    }

    #[tokio::test]
    async fn cached_fast_agent_runs_the_implementation_even_with_a_broken_console_script() {
        let id = format!("test-{}", uuid::Uuid::new_v4());
        let spec = "fast-agent-acp==0.10.66";
        let entry = json!({"package": spec, "args": ["-x"], "env": {"FAST_AGENT_MODEL": "codexplan"}});
        let agent = json!({"id": id, "version": "0.10.66", "distribution": {"uvx": entry}});
        let dir = build_dir(&agent).unwrap();
        let bin = dir.join("bin");
        let python = dir.join("tool").join("fast-agent-acp").join(if cfg!(windows) {
            "Scripts/python.exe"
        } else {
            "bin/python"
        });
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, "").unwrap();
        std::fs::write(dir.join(".installed"), spec).unwrap();
        std::fs::write(bin.join(if cfg!(windows) { "fast-agent-acp.exe" } else { "fast-agent-acp" }), "broken")
            .unwrap();
        let uv = bin.join(if cfg!(windows) { "uv.exe" } else { "uv" });
        std::fs::write(&uv, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(uv, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let _path = crate::backends::TestSearchPath::set(bin);
        let cmd = command(&agent, |_| panic!("a cached build must stay offline")).await.unwrap();
        let ready = downloaded(&agent).await;
        std::fs::remove_file(&python).unwrap();
        let missing = downloaded(&agent).await;
        STARTED_FROM.locked().remove(&dir);
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
        let interpreter = shell::quote(&python.to_string_lossy());
        let entry_point = shell::quote("from fast_agent.cli.commands.acp import main; main()");
        assert_eq!(cmd.program, format!("{}{interpreter} -I -c {entry_point}", env_prefix(&entry["env"])));
        assert_eq!(cmd.args, "-x");
        assert_eq!((ready, missing), (Some(true), Some(false)));
    }

    /// A Python build ran as `uvx <package>`, resolved again on every start, and never counted as on this computer. It
    /// is installed once with `uv tool install` (its environment and commands in its build folder) and started from
    /// there with the registry's args and env.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_python_build_is_installed_once_and_started_from_its_folder() {
        use std::os::unix::fs::PermissionsExt as _;
        let tools = std::env::temp_dir().join(format!("codync-uv-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tools).unwrap();
        let script = r#"#!/bin/sh
here=$(dirname "$0")
echo "$*" >> "$here/runs"
mkdir -p "$UV_TOOL_DIR/fast-agent-acp" "$UV_TOOL_BIN_DIR"
printf '#!/bin/sh\n' > "$UV_TOOL_BIN_DIR/fast-agent-acp"
chmod +x "$UV_TOOL_BIN_DIR/fast-agent-acp"
"#;
        std::fs::write(tools.join("uv"), script).unwrap();
        std::fs::set_permissions(tools.join("uv"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let _path = crate::backends::TestSearchPath::set(tools.clone());
        let id = format!("test-{}", uuid::Uuid::new_v4());
        let uvx =
            json!({"package": "fast-agent-acp==0.10.67", "args": ["-x"], "env": {"FAST_AGENT_MODEL": "codexplan"}});
        let agent = json!({"id": id, "name": "fast-agent", "version": "0.10.67", "distribution": {"uvx": uvx}});
        let dir = crate::setup::get().data_dir.join("agents").join(&id).join("0.10.67");

        let before = downloaded(&agent).await;
        let first = command(&agent, |_| {}).await.unwrap();
        let again = command(&agent, |_| {}).await.unwrap();
        let after = downloaded(&agent).await;
        std::fs::remove_file(dir.join("bin/fast-agent-acp")).unwrap();
        let missing = Candidate::Build(agent.clone()).on_computer().await;
        let repaired = command(&agent, |_| {}).await.map_err(|e| format!("{e:#}"));
        let runs = std::fs::read_to_string(tools.join("runs")).unwrap_or_default();

        STARTED_FROM.locked().retain(|p| !p.starts_with(dir.parent().unwrap()));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        let _ = std::fs::remove_dir_all(&tools);
        assert_eq!((before, after), (Some(false), Some(true)));
        let install = "tool install --compile-bytecode -- fast-agent-acp==0.10.67\n";
        assert_eq!(runs, install.repeat(2), "uv ran once, and again for the command it lost");
        let bin = shell::quote(&dir.join("bin/fast-agent-acp").to_string_lossy());
        assert_eq!(first, Cmd { program: format!("env FAST_AGENT_MODEL=codexplan {bin}"), args: "-x".to_owned() });
        assert_eq!(again, first);
        assert!(!missing, "an automatic check must not reinstall a missing uv command");
        assert_eq!(repaired, Ok(first));
    }

    #[test]
    fn a_bad_npm_package_is_never_installed() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let tools = std::env::temp_dir().join(format!("codync-npm-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::write(tools.join(if cfg!(windows) { "npm.cmd" } else { "npm" }), "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(tools.join("npm"), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let _path = crate::backends::TestSearchPath::set(tools.clone());
        let agent = json!({"id": "bad-npm", "version": "1", "distribution": {"npx": {"package": "--prefix=/etc"}}});
        let error = runtime.block_on(command(&agent, |_| {})).map_err(|e| e.to_string());
        let _ = std::fs::remove_dir_all(&tools);
        assert_eq!(error, Err("registry entry has a bad npm package".to_owned()));
        assert!(!crate::setup::get().data_dir.join("agents/bad-npm").exists());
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
