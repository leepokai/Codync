//! Standalone host updates. App bundles and package managers retain ownership
//! of their binaries; a host the desktop app bundles hands an update request to
//! the app. A signed manifest is required before executing new code.
mod install;
pub use install::Method;
pub(crate) mod release;
#[cfg(test)]
mod tests;

use crate::{LockExt as _, hub::Hub, service};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

#[derive(Deserialize, Serialize)]
struct Config {
    /// On unless the owner turned it off; only a host that can update itself does.
    #[serde(default = "on")]
    automatic: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { automatic: on() }
    }
}

const fn on() -> bool {
    true
}

/// A release build of a standalone binary that the installed service runs: the hosts that
/// update themselves (app bundles and Homebrew own their binaries).
fn require_self_updating(executable: &Path) -> Result<()> {
    crate::environment::Environment::current().require_release_updates()?;
    install::require_standalone(executable)?;
    ensure!(
        service::installed(),
        "background updates require an installed host service; run `codync-host update` in a terminal"
    );
    service::require_executable(executable)
}

/// When the desktop app that bundles this host last polled `/health` (ms; 0: never).
static APP_POLLED: AtomicI64 = AtomicI64::new(0);

/// The app polls every 5 s: quiet for longer, it isn't open to carry out a request.
const APP_POLL_TTL_MS: i64 = 15_000;

/// When an update was last asked of that app (ms; 0: never). Its main process sees it in
/// `/health` and runs its own updater.
static APP_REQUESTED: AtomicI64 = AtomicI64::new(0);

/// How long a request waits for the app: one it never saw doesn't update the app days later.
const APP_REQUEST_TTL_MS: i64 = 10 * 60 * 1000;

/// `at` (ms; 0: never) when it was less than `ttl` ms before `now`.
fn recent(at: i64, now: i64, ttl: i64) -> Option<i64> {
    (at > 0 && now - at < ttl).then_some(at)
}

/// The desktop app polled `/health`: it's open to carry out an update request.
pub fn note_app_poll() {
    APP_POLLED.store(crate::store::now_ms(), Ordering::Release);
}

/// Who carries out `installHostUpdate` on this computer.
enum Route {
    /// The desktop app that bundles this host, through `/health`.
    App,
    /// The independent updater (`spawn_worker`).
    Worker,
}

/// How `installHostUpdate` updates this computer, or why it can't: both what `hello.canUpdate`
/// promises and what the call does. Homebrew and development builds update through their owners.
fn route(executable: &Path) -> Result<Route> {
    if install::method(executable) != Method::AppBundle {
        require_self_updating(executable)?;
        release::platform()?;
        return Ok(Route::Worker);
    }
    crate::environment::Environment::current().require_release_updates()?;
    ensure!(
        recent(APP_POLLED.load(Ordering::Acquire), crate::store::now_ms(), APP_POLL_TTL_MS).is_some(),
        "Codync isn't open on this computer. Open it, then try again."
    );
    Ok(Route::App)
}

/// The latest release a lookup found, whatever installed this host (`latest_version`).
static LATEST: Mutex<Option<String>> = Mutex::new(None);

fn note_latest(version: &str) {
    *LATEST.locked() = Some(version.to_owned());
}

/// The latest release for this platform (`hello.latestVersion`), so a phone can say whether this computer is
/// current and offer the update. None until a lookup succeeds and on development builds; also on a host
/// Homebrew owns, which `brew` updates.
pub fn latest_version() -> Option<String> {
    let homebrew = service::current_exe().is_ok_and(|exe| install::method(&exe) == Method::Homebrew);
    LATEST.locked().clone().filter(|_| !homebrew)
}

/// Looks up the latest release at start and every 6 hours, for `latest_version`; a failed lookup (offline
/// at login, GitHub unreachable) is tried again sooner, from a minute up to every 30 minutes. Release builds
/// on platforms with releases only: a development host never offers one.
pub async fn release_watch() {
    if crate::environment::Environment::current() != crate::environment::Environment::Main
        || release::platform().is_err()
    {
        return;
    }
    let mut retry = Duration::from_mins(1);
    loop {
        let wait = match release::latest().await {
            Ok(release) => {
                note_latest(&release.version);
                retry = Duration::from_mins(1);
                Duration::from_hours(6)
            }
            Err(error) => {
                tracing::debug!(error = format!("{error:#}"), "latest release lookup failed");
                let wait = retry;
                retry = (retry * 5).min(Duration::from_mins(30));
                wait
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// Whether `installHostUpdate` can update this computer (`hello.canUpdate`).
pub fn installable() -> bool {
    service::current_exe().is_ok_and(|executable| route(&executable).is_ok())
}

/// Installs the latest release now (`installHostUpdate`).
pub fn request_install(port: u16, force: bool) -> Result<()> {
    match route(&service::current_exe()?)? {
        Route::App => {
            APP_REQUESTED.store(crate::store::now_ms(), Ordering::Release);
            Ok(())
        }
        Route::Worker => spawn_worker(port, force, None, Trigger::Device),
    }
}

/// The update asked of the app that bundles this host and not yet expired (when, in ms).
pub fn app_requested() -> Option<i64> {
    recent(APP_REQUESTED.load(Ordering::Acquire), crate::store::now_ms(), APP_REQUEST_TTL_MS)
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct State {
    phase: String,
    available_version: Option<String>,
    checked_at: Option<i64>,
    error: Option<String>,
    /// What started the update this state is about (`host_update_finished`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    trigger: Option<Trigger>,
    /// Completed attempts waiting for the running host, independent of later checks and retries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pending: Vec<(Trigger, Option<Stage>)>,
}

impl State {
    fn finish(&mut self, stage: Option<Stage>) {
        if let Some(trigger) = self.trigger.take() {
            self.pending.push((trigger, stage));
        }
    }
}

/// What started an update (`host_update_finished`'s `trigger`; `--trigger` of the worker it schedules).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// The daily check of a standalone host (`automatic_loop`).
    Automatic,
    /// The cloud: a cloud computer's update order, or a release below its emergency floor.
    Cloud,
    /// A paired device's `installHostUpdate`.
    Device,
    /// `codync-host update` at a terminal.
    #[default]
    Cli,
}

/// Where a failed update stopped (`host_update_finished`'s `stage`). Each is an `anyhow` context on the error, read
/// back with `Stage::of`; the error's message never leaves the computer.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// This install can't update itself (an app bundle, Homebrew, no installed service, an unsupported platform).
    NotAllowed,
    /// The release's signed manifest couldn't be found, read or verified.
    Lookup,
    /// A bot was working on something a restart would cut off.
    Busy,
    Download,
    /// The archive's executable couldn't be unpacked, or didn't run as the release's version.
    Unpack,
    /// The running host didn't stop; nothing was replaced.
    Stop,
    /// The new host didn't come up healthy; the previous one was restored.
    Start,
    /// Restoring the previous host failed too.
    Rollback,
    /// The independent updater couldn't be started.
    Launch,
    Other,
}

impl Stage {
    fn of(error: &anyhow::Error) -> Self {
        error.downcast_ref::<Self>().copied().unwrap_or(Self::Other)
    }
}

impl std::fmt::Display for Stage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotAllowed => "this host can't update itself",
            Self::Lookup => "looking up the release",
            Self::Busy => "waiting for the bots' work",
            Self::Download => "downloading the release",
            Self::Unpack => "unpacking the release",
            Self::Stop => "stopping the running host",
            Self::Start => "starting the new host",
            Self::Rollback => "restoring the previous host",
            Self::Launch => "starting the updater",
            Self::Other => "updating the host",
        })
    }
}

/// A worker holds the update lock through restart. Drain its results on the next idle poll.
fn take_finished() -> Result<Vec<(Trigger, Option<Stage>)>> {
    let _lock = lock()?;
    let mut state: State = read("update-state.json")?;
    let pending = std::mem::take(&mut state.pending);
    if !pending.is_empty() {
        write("update-state.json", &state)?;
    }
    Ok(pending)
}

/// How this host was installed and whether it updates itself (`host_started`'s `install` and `auto_update`).
pub fn install_report(managed: bool) -> (Method, bool) {
    let Ok(executable) = service::current_exe() else { return (Method::Standalone, false) };
    let automatic = !managed
        && read::<Config>("update-config.json").is_ok_and(|c| c.automatic)
        && require_self_updating(&executable).is_ok();
    (install::method(&executable), automatic)
}

fn read<T: serde::de::DeserializeOwned + Default>(name: &str) -> Result<T> {
    match std::fs::read(service::data_dir().join(name)) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(error) => Err(error.into()),
    }
}

fn write(name: &str, value: &impl Serialize) -> Result<()> {
    let path = service::data_dir().join(name);
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(service::data_dir())?;
    std::fs::write(&temporary, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(temporary, path)?;
    Ok(())
}

fn lock() -> Result<std::fs::File> {
    std::fs::create_dir_all(service::data_dir())?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(service::data_dir().join("update.lock"))?;
    fs2::FileExt::try_lock_exclusive(&file).context("another host update is already running")?;
    Ok(file)
}

pub fn status() -> Result<Value> {
    let executable = service::current_exe()?;
    status_at(&executable)
}

fn status_at(executable: &Path) -> Result<Value> {
    let state: State = read("update-state.json")?;
    let config: Config = read("update-config.json")?;
    Ok(json!({
        "currentVersion": env!("CARGO_PKG_VERSION"), "method": install::method(executable),
        "automatic": config.automatic && require_self_updating(executable).is_ok(), "state": state,
    }))
}

pub fn set_automatic(enabled: bool) -> Result<Value> {
    let executable = service::current_exe()?;
    if enabled {
        crate::environment::Environment::current().require_release_updates()?;
        install::require_standalone(&executable)?;
        ensure!(service::installed(), "install the background host service before enabling automatic updates");
        service::require_executable(&executable)?;
    }
    write("update-config.json", &Config { automatic: enabled })?;
    status()
}

pub async fn check() -> Result<Value> {
    check_for(None).await
}

/// A check; `trigger`: one that installs what it finds, so a failed lookup is that update's failure.
async fn check_for(trigger: Option<Trigger>) -> Result<Value> {
    crate::environment::Environment::current().require_release_updates()?;
    let _lock = lock()?;
    let mut state: State = read("update-state.json")?;
    ensure!(!awaiting_worker(&state), "a host update is starting");
    state.checked_at = Some(crate::store::now_ms());
    state.trigger = trigger;
    match release::latest().await {
        Ok(release) => {
            note_latest(&release.version);
            let available = (semver::Version::parse(&release.version)?
                > semver::Version::parse(env!("CARGO_PKG_VERSION"))?)
            .then_some(release.version);
            state.phase = if available.is_some() { "available" } else { "upToDate" }.into();
            state.available_version = available;
            state.error = None;
        }
        Err(error) => {
            state.phase = "failed".into();
            state.error = Some(format!("{error:#}"));
            state.finish(Some(Stage::Lookup));
            write("update-state.json", &state)?;
            return Err(error);
        }
    }
    write("update-state.json", &state)?;
    status()
}

/// Installs the latest release, or release `wanted` when given (never one older than the running host).
pub async fn apply(port: u16, force: bool, worker: bool, wanted: Option<&str>) -> Result<Value> {
    crate::environment::Environment::current().require_release_updates()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let _lock = loop {
        match lock() {
            Ok(lock) => break lock,
            Err(_) if worker && tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(error) => return Err(error),
        }
    };
    let target = service::current_exe()?;
    install::require_standalone(&target).context(Stage::NotAllowed)?;
    // A worker carries on the update its host scheduled; anything else was started here.
    let previous: State = read("update-state.json")?;
    let trigger = if worker { previous.trigger.unwrap_or_default() } else { Trigger::Cli };
    let mut state = State {
        phase: "checking".into(),
        checked_at: Some(crate::store::now_ms()),
        trigger: Some(trigger),
        pending: previous.pending,
        ..State::default()
    };
    write("update-state.json", &state)?;
    let result = async {
        let release = match wanted {
            Some(version) => release::tagged(&semver::Version::parse(version)?).await,
            None => release::latest().await,
        }
        .context(Stage::Lookup)?;
        if semver::Version::parse(&release.version)? <= semver::Version::parse(env!("CARGO_PKG_VERSION"))? {
            state.phase = "upToDate".into();
            return Ok(());
        }
        state.available_version = Some(release.version.clone());
        state.phase = "installing".into();
        write("update-state.json", &state)?;
        install::apply(&release, &target, port, force).await?;
        state.phase = "complete".into();
        Ok::<_, anyhow::Error>(())
    }
    .await;
    if let Err(error) = &result {
        state.phase = "failed".into();
        state.error = Some(format!("{error:#}"));
        state.finish(Some(Stage::of(error)));
    } else if state.phase == "complete" {
        state.finish(None);
    }
    write("update-state.json", &state)?;
    result?;
    // On Linux /proc/self/exe refers to the unlinked old inode after replacement.
    // Reuse the path captured before installing rather than resolving it again.
    let mut status = status_at(&target)?;
    if state.phase == "complete" {
        status["currentVersion"] = json!(state.available_version);
    }
    Ok(status)
}

/// The updater must live outside the daemon's job/cgroup. Otherwise stopping
/// the host would also kill the process responsible for starting its replacement.
pub fn spawn_worker(port: u16, force: bool, target: Option<&str>, trigger: Trigger) -> Result<()> {
    crate::environment::Environment::current().require_release_updates()?;
    let _lock = lock()?;
    let previous: State = read("update-state.json")?;
    ensure!(!awaiting_worker(&previous), "a host update is already starting");
    let mut state = State {
        phase: "scheduled".into(),
        checked_at: Some(crate::store::now_ms()),
        error: None,
        trigger: Some(trigger),
        ..previous
    };
    let started = (|| {
        let executable = service::current_exe()?;
        require_self_updating(&executable).context(Stage::NotAllowed)?;
        let mut args = vec!["update".to_owned(), "--worker".to_owned(), "--port".to_owned(), port.to_string()];
        if force {
            args.push("--force".to_owned());
        }
        if let Some(version) = target {
            args.extend(["--target".to_owned(), version.to_owned()]);
        }
        write("update-state.json", &state)?;
        spawn_job(&executable, &args).context(Stage::Launch)
    })();
    if let Err(error) = &started {
        state.phase = "failed".into();
        state.error = Some(format!("{error:#}"));
        state.finish(Some(Stage::of(error)));
        write("update-state.json", &state)?;
    }
    started
}

/// Whether an update is starting or installing now: its worker holds the lock, or was just scheduled.
pub fn running() -> bool {
    let guard = lock();
    lock_contended(&guard) || read::<State>("update-state.json").is_ok_and(|state| awaiting_worker(&state))
}

// An inaccessible file prevents a worker from starting. Only contention indicates a live worker.
fn lock_contended(result: &Result<std::fs::File>) -> bool {
    result.as_ref().is_err_and(|error| {
        error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.raw_os_error() == fs2::lock_contended_error().raw_os_error())
    })
}

fn awaiting_worker(state: &State) -> bool {
    state.phase == "scheduled" && state.checked_at.is_some_and(|at| crate::store::now_ms().saturating_sub(at) < 60_000)
}

fn spawn_job(executable: &Path, args: &[String]) -> Result<()> {
    if !cfg!(target_os = "linux") {
        // submit jobs do not restart on exit. Remove only a completed old job;
        // an active worker holds update.lock, acquired by our caller above.
        let _ = std::process::Command::new("launchctl").args(["remove", "com.pokai.codync.update"]).output();
    }
    let output = job_command(executable, args).output().context("launching the independent host updater")?;
    ensure!(output.status.success(), "could not launch updater: {}", String::from_utf8_lossy(&output.stderr).trim());
    Ok(())
}

/// The worker runs under the user manager or launchd, not the host's service, so it gets the service's data folder and
/// release channel from here.
fn job_command(executable: &Path, args: &[String]) -> std::process::Command {
    let env = [
        format!("CODYNC_HOME={}", service::data_dir().display()),
        format!("CODYNC_RELEASES_URL={}", release::releases()),
    ];
    let mut command;
    if cfg!(target_os = "linux") {
        command = std::process::Command::new("systemd-run");
        command
            .args(["--user", "--collect", "--unit=codync-host-update", "--property=Type=exec"])
            .args(env.iter().map(|e| format!("--setenv={e}")))
            .arg("--")
            .arg(executable)
            .args(args);
    } else {
        command = std::process::Command::new("launchctl");
        command
            .args(["submit", "-l", "com.pokai.codync.update", "-o"])
            .arg(service::data_dir().join("update.log"))
            .arg("-e")
            .arg(service::data_dir().join("update.log"))
            .args(["--", "/usr/bin/env"])
            .args(env)
            .arg(executable)
            .args(args);
    }
    command
}

/// Checks for a release now and installs it in the background (the cloud refused this version).
pub fn update_soon(port: u16) {
    if crate::environment::Environment::current() == crate::environment::Environment::Main {
        tokio::spawn(install_available(port, Trigger::Cloud));
    }
}

/// Installs a newer release, if there is one, through the independent updater.
async fn install_available(port: u16, trigger: Trigger) {
    match check_for(Some(trigger)).await {
        Ok(status) if status["state"]["availableVersion"].is_string() => {
            match tokio::task::spawn_blocking(move || spawn_worker(port, false, None, trigger)).await {
                Ok(Ok(())) => {}
                result => tracing::warn!(?result, "could not start the host update"),
            }
        }
        Ok(_) => {}
        Err(error) => tracing::warn!(error = format!("{error:#}"), "host update check failed"),
    }
}

pub async fn automatic_loop(hub: Arc<Hub>) {
    if crate::environment::Environment::current() != crate::environment::Environment::Main {
        return;
    }
    let mut last_check = None;
    loop {
        tokio::time::sleep(Duration::from_mins(1)).await;
        match tokio::task::spawn_blocking(take_finished).await {
            Ok(Ok(results)) => {
                for (trigger, stage) in results {
                    crate::analytics::host_update_finished(&hub, trigger, stage);
                }
            }
            Ok(Err(error)) => tracing::debug!(error = format!("{error:#}"), "update outcomes unavailable"),
            Err(error) => tracing::warn!(error = format!("{error:#}"), "update outcome task failed"),
        }
        let enabled = read::<Config>("update-config.json").is_ok_and(|c| c.automatic);
        // A cloud computer's updates come from the cloud (`remote::managed`).
        if !enabled || hub.cut_off().is_some() || crate::remote::managed::is_managed(&hub.store) {
            continue;
        }
        if last_check.is_some_and(|at: tokio::time::Instant| at.elapsed() < Duration::from_hours(24)) {
            continue;
        }
        last_check = Some(tokio::time::Instant::now());
        if !service::current_exe().is_ok_and(|exe| require_self_updating(&exe).is_ok()) {
            continue;
        }
        install_available(hub.port, Trigger::Automatic).await;
    }
}
