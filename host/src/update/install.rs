use super::{Stage, release};
use crate::local_api::{self, Unreached};
use crate::service;
use anyhow::{Context, Result, bail, ensure};
use std::{future::Future, path::Path, time::Duration};

#[derive(Clone, Copy, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Method {
    Standalone,
    AppBundle,
    Homebrew,
    Development,
}

pub fn method(executable: &Path) -> Method {
    let path = executable.to_string_lossy();
    // The desktop app's macOS bundle, or its Windows `resources` folder.
    if path.contains(".app/Contents/") || (cfg!(windows) && path.contains("\\resources\\")) {
        Method::AppBundle
    } else if path.contains("/Cellar/") || path.contains("/linuxbrew/") {
        Method::Homebrew
    } else if path.contains("/target/debug/") || path.contains("/target/release/") || cfg!(debug_assertions) {
        Method::Development
    } else {
        Method::Standalone
    }
}

pub fn require_standalone(executable: &Path) -> Result<()> {
    match method(executable) {
        Method::Standalone => Ok(()),
        Method::AppBundle => bail!("This host belongs to the Codync app. Update the app in Settings > Updates."),
        Method::Homebrew => bail!(
            "This host belongs to Homebrew. Run `brew upgrade leepokai/codync/codync-host`, then `codync-host install`."
        ),
        Method::Development => bail!("this is a development build; rebuild it instead of replacing it with a release"),
    }
}

/// What the host on `port` says of itself, once it has started; an error when another user's program has the port.
pub async fn health(port: u16) -> Result<Option<serde_json::Value>> {
    match local_api::health(port).await {
        Ok((true, health)) if health["starting"] != true => Ok(Some(health)),
        Err(taken @ Unreached::NotYours(_)) => Err(taken.into()),
        _ => Ok(None),
    }
}

/// How long the updater waits for a moment when a restart cuts nothing off: a turn only just starting, or a stop or a
/// message its agent hasn't taken yet, ties an agent to its host for seconds (`agent::shim::Tie`).
const SETTLES: Duration = Duration::from_mins(1);

/// Waits, as long as `limit`, until the host on `port` says a restart would cut nothing off (`/health`'s `busy`).
pub async fn settled(port: u16, limit: Duration) -> Result<()> {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        let current = health(port).await?.context("cannot confirm that an update would interrupt nothing")?;
        if current["busy"] == false {
            return Ok(());
        }
        ensure!(
            tokio::time::Instant::now() < deadline,
            "an update would interrupt a bot's work; retry once it's done, or use --force"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// How long the updater waits for a new host that says nothing, or runs as something else.
const SILENT: Duration = Duration::from_secs(30);
/// How long it waits for one that says it is starting: a large database takes minutes to bring up to date on a slow
/// disk, and starting over with the old host only does it all again at the next try.
const STARTING: Duration = Duration::from_mins(20);

/// Waits until the host on `port` runs as `version`, with the binary and on the computer it should.
async fn verify_running(port: u16, version: &str, hash: &str, identity: Option<&str>) -> Result<()> {
    runs(port, (version, hash, identity), SILENT, STARTING).await
}

/// [`verify_running`], waiting `silent` and `starting` at most. Only the first process that says it is starting is waited for
/// longer than `silent`: the service starts a host that ends on the way again and again, and each one says so.
pub(super) async fn runs(
    port: u16,
    (version, hash, identity): (&str, &str, Option<&str>),
    silent: Duration,
    starting: Duration,
) -> Result<()> {
    let limit = tokio::time::Instant::now() + starting;
    let mut deadline = tokio::time::Instant::now() + silent;
    let mut first = None;
    loop {
        let answer = local_api::health(port).await;
        if let Some((_, health)) = answer.as_ref().ok().filter(|(_, health)| health["starting"] == true) {
            if first.get_or_insert_with(|| health["process"].clone()) == &health["process"] {
                deadline = limit.min(tokio::time::Instant::now() + silent);
            }
        } else if let Ok((true, health)) = &answer
            && health["version"] == version
            && health["binaryHash"] == hash
            && identity.is_none_or(|id| health["computerId"] == id)
        {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            let why = answer.err().map(|why| format!(": {why}")).unwrap_or_default();
            bail!("the updated host did not become healthy in time{why}");
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The backup lives beside the executable, so replacement and rollback use
/// atomic rename on the same filesystem. It is retained if rollback fails.
pub async fn replace<Stop, Stopped, Verify, Verified, Restore, Restored>(
    target: &Path,
    candidate: &Path,
    stop: Stop,
    verify: Verify,
    restore: Restore,
) -> Result<()>
where
    Stop: FnOnce() -> Stopped,
    Stopped: Future<Output = Result<()>>,
    Verify: FnOnce() -> Verified,
    Verified: Future<Output = Result<()>>,
    Restore: FnOnce() -> Restored,
    Restored: Future<Output = Result<()>>,
{
    let backup = target.with_file_name(format!(".codync-host-backup-{}", uuid::Uuid::new_v4()));
    std::fs::hard_link(target, &backup).context("creating the rollback copy")?;
    if let Err(error) = stop().await {
        let _ = std::fs::remove_file(&backup);
        return Err(error.context("old host could not be stopped; executable was not replaced").context(Stage::Stop));
    }
    let update = async {
        std::fs::rename(candidate, target).context("replacing the host executable")?;
        verify().await
    }
    .await;
    if let Err(error) = update {
        // Renaming a live executable is safe on Unix; processes retain their
        // original inode. restore() then stops the failed service and restarts it.
        std::fs::rename(&backup, target)
            .with_context(|| format!("update failed ({error:#}); restore the saved binary at {}", backup.display()))
            .context(Stage::Rollback)?;
        restore()
            .await
            .with_context(|| format!("update failed ({error:#}); restored the old binary but could not restart it"))
            .context(Stage::Rollback)?;
        return Err(anyhow::anyhow!("update failed; restored the previous host: {error:#}").context(Stage::Start));
    }
    std::fs::remove_file(backup)?;
    Ok(())
}

pub async fn apply(release: &release::Release, target: &Path, port: u16, force: bool) -> Result<()> {
    require_standalone(target)?;
    let managed = service::installed();
    if managed {
        service::require_executable(target)?;
    }
    let old_health = match health(port).await {
        // Only the executable is replaced, maybe one that several users run: whose host has the port is no matter.
        Err(_) if !managed => None,
        health => health?,
    };
    if !force && old_health.is_some() {
        settled(port, SETTLES).await.context(Stage::Busy)?;
    }
    if !managed {
        drop(service::lock_host().context("stop the manually started host before updating its executable")?);
    }
    let bytes = release::archive(release).await.context(Stage::Download)?;
    let stage = target.with_file_name(format!(".codync-host-update-{}", uuid::Uuid::new_v4()));
    let helpers: Vec<Helper> = HELPERS.iter().map(|name| Helper::new(target, name)).collect();
    let result = async {
        let mut shipped = vec![];
        async {
            release::extract(&bytes, &release.platform, &stage)?;
            for helper in &helpers {
                if release::extract_file(&bytes, &release.platform, helper.name, &helper.stage)? {
                    shipped.push(helper);
                }
            }
            let output = tokio::process::Command::new(&stage).arg("--version").kill_on_drop(true).output();
            let output = tokio::time::timeout(Duration::from_secs(10), output).await??;
            ensure!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).trim() == format!("codync-host {}", release.version),
                "downloaded executable reported the wrong version"
            );
            Ok::<_, anyhow::Error>(())
        }
        .await
        .context(Stage::Unpack)?;
        let old_hash = release::sha256(&std::fs::read(target)?);
        let new_hash = release::sha256(&std::fs::read(&stage)?);
        let identity = old_health.as_ref().and_then(|h| h["computerId"].as_str());
        // Recheck immediately before stopping; downloads can take minutes.
        if !force && managed {
            settled(port, SETTLES).await.context(Stage::Busy)?;
        }
        replace(
            target,
            &stage,
            || async {
                if managed {
                    tokio::task::spawn_blocking(service::stop).await??;
                }
                // Swapped while the host is stopped, so the new host never starts an old helper.
                // A failed swap keeps the old helper rather than leaving the host stopped.
                for helper in &shipped {
                    if let Err(error) = helper.swap() {
                        tracing::warn!(helper = helper.name, error = format!("{error:#}"), "helper not updated");
                    }
                }
                Ok(())
            },
            || async {
                if managed {
                    tokio::task::spawn_blocking(service::start).await??;
                    verify_running(port, &release.version, &new_hash, identity).await?;
                }
                Ok(())
            },
            || async {
                for helper in &helpers {
                    helper.restore();
                }
                if managed {
                    tokio::task::spawn_blocking(service::stop).await??;
                    tokio::task::spawn_blocking(service::start).await??;
                    verify_running(port, env!("CARGO_PKG_VERSION"), &old_hash, identity).await?;
                }
                Ok(())
            },
        )
        .await
    }
    .await;
    let _ = std::fs::remove_file(stage);
    for helper in &helpers {
        helper.finish();
    }
    result
}

/// Linux helpers in the host's archive: the Remote screen helper and the computer-use driver.
/// The host starts them from beside itself, so an update replaces them there too.
const HELPERS: &[&str] = &["codync-screen", "cua-driver"];

/// Swaps a helper beside the host for the staged one, keeping a copy to roll back to.
struct Helper {
    name: &'static str,
    path: std::path::PathBuf,
    stage: std::path::PathBuf,
    backup: std::path::PathBuf,
    swapped: std::sync::atomic::AtomicBool,
}

impl Helper {
    fn new(target: &Path, name: &'static str) -> Self {
        let id = uuid::Uuid::new_v4();
        Self {
            name,
            path: target.with_file_name(name),
            stage: target.with_file_name(format!(".{name}-update-{id}")),
            backup: target.with_file_name(format!(".{name}-backup-{id}")),
            swapped: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn swap(&self) -> Result<()> {
        if self.path.exists() {
            std::fs::hard_link(&self.path, &self.backup).with_context(|| format!("saving {}", self.name))?;
        }
        std::fs::rename(&self.stage, &self.path).with_context(|| format!("replacing {}", self.name))?;
        self.swapped.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    /// Puts the previous helper back (or removes a new one that had none before).
    fn restore(&self) {
        if !self.swapped.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if self.backup.exists() {
            let _ = std::fs::rename(&self.backup, &self.path);
        } else {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn finish(&self) {
        let _ = std::fs::remove_file(&self.stage);
        let _ = std::fs::remove_file(&self.backup);
    }
}
