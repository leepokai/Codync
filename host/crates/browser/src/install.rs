//! The browser's two downloads, pinned by version and SHA-256 (`pins.json`): agent-browser, and Chrome for Testing.

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pins {
    agent_browser: String,
    chrome: String,
    platforms: std::collections::BTreeMap<String, Platform>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Platform {
    agent_browser: Asset,
    chrome: Asset,
    /// Chrome's program inside its archive.
    executable: PathBuf,
}

#[derive(Deserialize)]
struct Asset {
    url: String,
    size: u64,
    sha256: String,
}

static PINS: LazyLock<Pins> =
    LazyLock::new(|| serde_json::from_str(include_str!("pins.json")).expect("pins.json is checked by a test"));

/// The pins of this computer's platform; Windows on ARM runs the x64 build.
fn platform() -> Option<&'static Platform> {
    let arch = if cfg!(windows) { "x86_64" } else { std::env::consts::ARCH };
    PINS.platforms.get(&format!("{}-{arch}", std::env::consts::OS))
}

/// Whether there is a browser for this computer.
pub fn supported() -> bool {
    platform().is_some()
}

/// The programs of an installed browser.
#[derive(Clone, Debug)]
pub struct Installed {
    pub agent_browser: PathBuf,
    pub chrome: PathBuf,
}

/// Why the browser couldn't be installed or started, for the apps to word and analytics to count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Failure {
    /// No build for this computer.
    Unsupported,
    Download,
    Checksum,
    DiskFull,
    Unpack,
    /// Linux: system libraries Chrome needs are missing.
    MissingLibraries,
    /// Chrome's own sandbox can't run here (Linux without user namespaces, or the host runs as root).
    NoSandbox,
    /// It started and ended at once, or never answered.
    WontStart,
}

impl Failure {
    /// The failure an error carries ([`fail`]).
    pub fn of(error: &anyhow::Error) -> Option<Self> {
        error.downcast_ref::<Failed>().map(|f| f.0)
    }

    /// For the agent and the log; the apps word it themselves.
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Unsupported => "There's no browser for this kind of computer.",
            Self::Download => "The browser couldn't be downloaded. Check this computer's connection.",
            Self::Checksum => "The downloaded browser isn't the one Codync expects, so it was deleted.",
            Self::DiskFull => "This computer's disk is full. The browser needs about 1 GB.",
            Self::Unpack => "The browser couldn't be unpacked.",
            Self::MissingLibraries => {
                "Chrome needs system libraries this computer doesn't have. Codync's guide lists them."
            }
            Self::NoSandbox => {
                "Chrome's own protection can't run on this computer. Codync's guide says how to allow it."
            }
            Self::WontStart => "The browser didn't start.",
        }
    }
}

#[derive(Debug)]
struct Failed(Failure);

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.sentence())
    }
}

impl std::error::Error for Failed {}

/// `error` as `failure`.
pub(crate) fn fail(failure: Failure, error: impl Into<anyhow::Error>) -> anyhow::Error {
    error.into().context(Failed(failure))
}

/// An error of writing to the disk: a full one says so.
fn disk(error: std::io::Error, otherwise: Failure) -> anyhow::Error {
    let full = matches!(error.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded);
    fail(if full { Failure::DiskFull } else { otherwise }, error)
}

const DONE: &str = ".installed";

/// Where this version is installed under `root`.
fn folder(root: &Path) -> PathBuf {
    root.join(format!("{}-{}", PINS.agent_browser, PINS.chrome))
}

fn programs(folder: &Path, platform: &Platform) -> Installed {
    let agent_browser = folder.join(if cfg!(windows) { "agent-browser.exe" } else { "agent-browser" });
    Installed { agent_browser, chrome: folder.join(&platform.executable) }
}

/// The browser under `root`, when this version is there.
pub fn installed(root: &Path) -> Option<Installed> {
    let (folder, platform) = (folder(root), platform()?);
    folder.join(DONE).is_file().then(|| programs(&folder, platform))
}

/// Downloads the browser into `root` unless it is there. `progress` gets how much of the downloads has arrived, in
/// percent.
pub async fn install(root: &Path, http: &reqwest::Client, progress: impl Fn(u8)) -> Result<Installed> {
    static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE_AT_A_TIME.lock().await;
    if let Some(installed) = installed(root) {
        return Ok(installed);
    }
    let platform = platform().ok_or(Failed(Failure::Unsupported))?;
    let stage = root.join(format!(".staging-{}", uuid::Uuid::new_v4()));
    tokio::fs::create_dir_all(&stage).await.map_err(|e| disk(e, Failure::Unpack))?;
    #[cfg(windows)]
    if let Err(e) = open_to_sandbox(&stage).await {
        tracing::warn!("browser: Chrome's sandbox may not reach its own program: {e:#}");
    }
    let placed = match fill(&stage, platform, http, &progress).await {
        Ok(()) => place(&stage, &folder(root)).await,
        failed => failed,
    };
    let _ = tokio::fs::remove_dir_all(&stage).await;
    placed?;
    Ok(programs(&folder(root), platform))
}

/// Lets the sandbox Chrome keeps its network process in read what is put into `folder`, as Chrome's own installer does.
/// Without it that process ends at every start, and a page being opened then is dropped (`net::ERR_ABORTED`).
#[cfg(windows)]
async fn open_to_sandbox(folder: &Path) -> Result<()> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // "All restricted application packages", by number: its name is translated.
    const READ_AND_RUN: &str = "*S-1-15-2-2:(OI)(CI)(RX)";
    let system = std::env::var_os("SystemRoot").context("no SystemRoot")?;
    let granted = tokio::process::Command::new(Path::new(&system).join("System32").join("icacls.exe"))
        .arg(folder)
        .args(["/grant", READ_AND_RUN])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .await?;
    ensure!(granted.status.success(), "icacls ended with {}", granted.status);
    Ok(())
}

async fn fill(stage: &Path, platform: &'static Platform, http: &reqwest::Client, progress: &impl Fn(u8)) -> Result<()> {
    let total = platform.agent_browser.size + platform.chrome.size;
    let percent = |done: u64| progress(u8::try_from(done * 100 / total.max(1)).unwrap_or(100).min(100));
    let program = programs(stage, platform).agent_browser;
    download(&platform.agent_browser, &program, http, &percent).await?;
    let archive = stage.join("chrome.zip");
    let before = platform.agent_browser.size;
    download(&platform.chrome, &archive, http, &|done| percent(before + done)).await?;
    let stage = stage.to_owned();
    tokio::task::spawn_blocking(move || unpack(&stage, &archive, platform)).await?
}

/// GETs `asset` into `to`, no longer than it should be, and checks what arrived. Errors leave the address out: a
/// release's redirects to a signed one.
async fn download(asset: &Asset, to: &Path, http: &reqwest::Client, progress: &impl Fn(u64)) -> Result<()> {
    let lost = |e: reqwest::Error| fail(Failure::Download, e.without_url());
    let mut response = http
        .get(&asset.url)
        .timeout(Duration::from_mins(30))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(lost)?;
    let mut file = tokio::fs::File::create(to).await.map_err(|e| disk(e, Failure::Unpack))?;
    let (mut hash, mut done) = (Sha256::new(), 0u64);
    while let Some(chunk) = response.chunk().await.map_err(lost)? {
        done += chunk.len() as u64;
        if done > asset.size {
            return Err(Failed(Failure::Checksum).into());
        }
        hash.update(&chunk);
        file.write_all(&chunk).await.map_err(|e| disk(e, Failure::Unpack))?;
        progress(done);
    }
    file.flush().await.map_err(|e| disk(e, Failure::Unpack))?;
    let same = hex(&hash.finalize()) == asset.sha256;
    if same { Ok(()) } else { Err(Failed(Failure::Checksum).into()) }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Blocking: Chrome out of its archive (its links too: a Mac app is full of them), and both programs runnable.
fn unpack(stage: &Path, archive: &Path, platform: &Platform) -> Result<()> {
    let unpacked = || -> Result<()> {
        zip::ZipArchive::new(std::fs::File::open(archive)?)?.extract(stage)?;
        std::fs::remove_file(archive)?;
        let programs = programs(stage, platform);
        ensure!(programs.chrome.is_file(), "the archive has no {}", platform.executable.display());
        #[cfg(unix)]
        for program in [&programs.agent_browser, &programs.chrome] {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::write(stage.join(DONE), "")?;
        Ok(())
    };
    unpacked().map_err(unpack_failed)
}

fn unpack_failed(error: anyhow::Error) -> anyhow::Error {
    // The archive's own error holds the disk's: most of what is written is written while unpacking.
    match error.downcast::<zip::result::ZipError>().map(std::io::Error::from).or_else(anyhow::Error::downcast) {
        Ok(e) => disk(e, Failure::Unpack),
        Err(e) => fail(Failure::Unpack, e),
    }
}

async fn place(stage: &Path, folder: &Path) -> Result<()> {
    // One cut short has no `DONE`.
    let _ = tokio::fs::remove_dir_all(folder).await;
    tokio::fs::rename(stage, folder).await.map_err(|e| disk(e, Failure::Unpack))
}

/// Blocking: deletes the versions under `root` that aren't this one, and what an install cut short left. Only while no
/// browser runs and none is being installed.
pub fn remove_others(root: &Path) -> Result<()> {
    let keep = folder(root);
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).context("reading the browser's folder"),
    };
    for path in entries.flatten().map(|e| e.path()).filter(|p| *p != keep) {
        // A file too: the system leaves its own in a folder someone looked into.
        let deleted = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        deleted.with_context(|| format!("deleting {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
