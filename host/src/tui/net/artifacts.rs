//! A bot's artifact (`docs/features/artifacts.md`): its HTML read from the host (`readArtifact`), then saved to
//! Downloads or opened in this computer's browser. Progress and the outcome come as `Msg::FileDownload`.

use super::Client;
use super::files::{Download, Partial, decode_chunk, downloads, place};
use crate::chat::artifacts::{Artifact, MAX_ARTIFACT};
use crate::chat::files::digest_hex;
use crate::tui::app::Msg;
use anyhow::{Result, anyhow, ensure};
use reqwest::StatusCode;
use serde_json::json;
use sha2::{Digest as _, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::{mpsc::UnboundedSender, oneshot};

pub(in crate::tui) const CONNECT_TO_OPEN: &str = "Connect to this computer to open the artifact";

/// Where an artifact's HTML goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArtifactTo {
    Downloads,
    Browser,
}

#[derive(Clone)]
pub struct ArtifactCopy {
    pub artifact: Artifact,
    identity: Option<(String, String)>,
    html: Arc<[u8]>,
    token_hash: [u8; 32],
}

impl ArtifactCopy {
    pub(in crate::tui) fn identity(&self) -> Option<(&str, &str)> {
        self.identity.as_ref().map(|(host, computer)| (host.as_str(), computer.as_str()))
    }
}

#[derive(Clone, Default)]
pub(in crate::tui) struct ExportPermit(Arc<AtomicBool>);

impl ExportPermit {
    pub(in crate::tui) fn revoke(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn check(&self) -> Result<()> {
        ensure!(!self.0.load(Ordering::Relaxed), "The artifact changed or the computer disconnected; try again");
        Ok(())
    }
}

pub(super) fn access_refused(status: StatusCode) -> bool {
    matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
}

impl Client {
    pub(in crate::tui) fn fetch_artifact(
        &self,
        bot: String,
        artifact: String,
        to: ArtifactTo,
        permit: ExportPermit,
        tx: UnboundedSender<Msg>,
    ) -> Download {
        let (client, updates) = (self.clone(), tx.clone());
        Download::spawn(tx, move |id| async move {
            let copy = read(&client, &bot, &artifact, &id, &updates).await?;
            let (accept, accepted) = oneshot::channel();
            updates
                .send(Msg::ArtifactRead { id: id.clone(), copy: Arc::clone(&copy), accept })
                .map_err(|_| anyhow!("The terminal has closed"))?;
            ensure!(accepted.await?, "The artifact changed or the computer disconnected; try again");
            deliver(&client, &copy, to, &id, permit).await
        })
    }

    pub(in crate::tui) fn export_cached_artifact(
        &self,
        copy: Arc<ArtifactCopy>,
        to: ArtifactTo,
        permit: ExportPermit,
        tx: UnboundedSender<Msg>,
    ) -> Download {
        let (client, updates) = (self.clone(), tx.clone());
        Download::spawn(tx, move |id| async move {
            if client.token().is_none_or(|token| token_hash(&token) != copy.token_hash) {
                let _ = updates.send(Msg::ArtifactAccessRefused);
                return Err(anyhow!(CONNECT_TO_OPEN));
            }
            let outcome = deliver(&client, &copy, to, &id, permit).await?;
            if let Some((host, computer)) = copy.identity() {
                let _ = updates.send(Msg::OfflineArtifactExported { host: host.into(), computer: computer.into() });
            }
            Ok(outcome)
        })
    }
}

async fn deliver(
    client: &Client,
    copy: &Arc<ArtifactCopy>,
    to: ArtifactTo,
    id: &str,
    permit: ExportPermit,
) -> Result<String> {
    let title = &copy.artifact.title;
    let name = file_name(title);
    let html = &copy.html;
    match to {
        ArtifactTo::Downloads => {
            let dir = artifact_downloads(client)?;
            let partial = Partial(dir.join(format!(".codync-{id}.partial")));
            let mut file = tokio::fs::OpenOptions::new().write(true).create_new(true).open(&partial.0).await?;
            file.write_all(html).await?;
            file.sync_all().await?;
            drop(file);
            permit.check()?;
            Ok(format!("Saved {}", place(&partial, &dir, &name).await?.display()))
        }
        ArtifactTo::Browser => {
            let (temp, open) = artifact_browser(client);
            let id = id.to_owned();
            let copy = Arc::clone(copy);
            let (path, opened) = tokio::task::spawn_blocking(move || -> Result<(PathBuf, bool)> {
                let path = stage_temp(&temp, &name, &id, &copy.html, || permit.check())?;
                let opened = open && crate::service::open(path.as_os_str());
                Ok((path, opened))
            })
            .await??;
            Ok(if opened {
                format!("Opened {title} in the browser")
            } else {
                format!("No browser to open it: saved {}", path.display())
            })
        }
    }
}

fn artifact_downloads(
    #[cfg_attr(not(test), expect(unused_variables, reason = "test destination"))] client: &Client,
) -> Result<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = &client.artifact_export_dir {
        return Ok(dir.clone());
    }
    downloads()
}

fn artifact_browser(
    #[cfg_attr(not(test), expect(unused_variables, reason = "test destination"))] client: &Client,
) -> (PathBuf, bool) {
    #[cfg(test)]
    if let Some(dir) = &client.artifact_export_dir {
        return (dir.join("browser"), false);
    }
    (std::env::temp_dir().join("codync-artifacts"), true)
}

/// The whole HTML, checked against the same computer, Host, revision and SHA-256 throughout the read.
async fn read(
    client: &Client,
    bot: &str,
    artifact: &str,
    id: &str,
    tx: &UnboundedSender<Msg>,
) -> Result<Arc<ArtifactCopy>> {
    let token = client.token().ok_or_else(|| anyhow!(super::NOT_INSTALLED))?;
    let mut html: Vec<u8> = Vec::new();
    let mut version = None;
    loop {
        let offset = html.len() as u64;
        let body = json!({"botId": bot, "artifactId": artifact, "offset": offset});
        let method = "readArtifact";
        let res = client
            .request(crate::http(), method, &token, &body)
            .send()
            .await
            .map_err(|e| anyhow!(client.post_error(&e)))?;
        if access_refused(res.status()) {
            let _ = tx.send(Msg::ArtifactAccessRefused);
        } else if res.status().is_client_error() {
            let _ = tx.send(Msg::ArtifactReadRefused(id.to_owned()));
        }
        let response = client.read_reply(method, token.clone(), res).await.map_err(|e| anyhow!(e))?;
        let size = response["size"].as_u64().ok_or_else(|| anyhow!("invalid artifact"))?;
        let meta: Artifact = serde_json::from_value(response["artifact"].clone())?;
        ensure!(
            size <= MAX_ARTIFACT && meta.size == size && meta.id == artifact && meta.sha256.len() == 64,
            "invalid artifact"
        );
        let identity = response["hostId"].as_str().zip(response["computerId"].as_str());
        let identity = identity.map(|(host, computer)| (host.to_owned(), computer.to_owned()));
        let (want, want_identity) = version.get_or_insert_with(|| (meta.clone(), identity.clone()));
        ensure!(*want == meta && *want_identity == identity, "the artifact changed while loading; try again");
        html.extend_from_slice(&decode_chunk(&response, size, offset)?);
        if html.len() as u64 == size {
            ensure!(digest_hex(&Sha256::digest(&html)) == meta.sha256, "artifact integrity check failed; try again");
            return Ok(Arc::new(ArtifactCopy {
                artifact: meta,
                identity,
                html: html.into(),
                token_hash: token_hash(&token),
            }));
        }
        let status = Ok(format!("Loading {}: {}/{size} bytes · f cancels", meta.title, html.len()));
        let _ = tx.send(Msg::FileDownload { id: id.to_owned(), status, done: false });
    }
}

fn token_hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// Blocking: writes `html` as `dir/name`, replacing the copy an earlier `o` left.
fn stage_temp(dir: &Path, name: &str, id: &str, html: &[u8], check: impl FnOnce() -> Result<()>) -> Result<PathBuf> {
    private_dir(dir)?;
    let partial = Partial(dir.join(format!(".{id}.partial")));
    std::fs::write(&partial.0, html)?;
    check()?;
    let path = dir.join(name);
    // A rename replaces whatever is there (even a link) instead of writing through it.
    std::fs::rename(&partial.0, &path)?;
    Ok(path)
}

/// Makes `dir`, which only its owner writes in. On Unix the temp folder may be shared: a link, or a
/// folder others may write in, is refused, so no one can swap the artifact before the browser reads it
/// (one only someone else may write in fails the write). The desktop app's copy (0755) is fine.
fn private_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        match std::fs::DirBuilder::new().mode(0o700).create(dir) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(error.into()),
            _ => {}
        }
        let meta = std::fs::symlink_metadata(dir)?;
        let writable_by_others = meta.permissions().mode() & 0o022;
        ensure!(meta.is_dir() && writable_by_others == 0, "{} isn't a private folder", dir.display());
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)?;
    Ok(())
}

/// `<title>.html` as a file name on every system: no path separators or characters Windows refuses,
/// no leading dot (a hidden file).
pub fn file_name(title: &str) -> String {
    const UNSAFE: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];
    let safe: String = title.chars().map(|c| if c.is_control() || UNSAFE.contains(&c) { ' ' } else { c }).collect();
    let safe = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    let safe = safe.trim_matches(|c: char| c == '.' || c == ' ');
    format!("{}.html", if safe.is_empty() { "Artifact" } else { safe })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_file_names_stay_one_plain_file() {
        assert_eq!(file_name("Weekly report"), "Weekly report.html");
        assert_eq!(file_name("Q3: revenue / costs"), "Q3 revenue costs.html");
        assert_eq!(file_name("../../etc/passwd"), "etc passwd.html");
        assert_eq!(file_name(".hidden."), "hidden.html");
        assert_eq!(file_name("a\nb\tc"), "a b c.html");
        assert_eq!(file_name(" ?* "), "Artifact.html");
        assert_eq!(file_name("報告：第一週"), "報告：第一週.html", "only ASCII separators are unsafe");
    }

    #[cfg(unix)]
    #[test]
    fn temp_copies_replace_the_last_one_where_only_the_owner_writes() {
        use std::os::unix::fs::PermissionsExt as _;
        let write_temp = |dir: &Path, name: &str, id: &str, html: &[u8]| stage_temp(dir, name, id, html, || Ok(()));
        let root = std::env::temp_dir().join(format!("codync-artifacts-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).expect("test folder");
        let dir = root.join("codync-artifacts");
        let first = write_temp(&dir, "A.html", "1", b"one").expect("first copy");
        assert_eq!(write_temp(&dir, "A.html", "2", b"two").expect("second copy"), first);
        assert_eq!(std::fs::read(&first).expect("copy"), b"two");
        assert_eq!(std::fs::read_dir(&dir).expect("folder").count(), 1, "no partial left behind");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        assert!(write_temp(&dir, "A.html", "3", b"three").is_ok(), "a folder others only read is fine");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).expect("chmod");
        assert!(write_temp(&dir, "A.html", "4", b"four").is_err(), "a folder others write in is refused");
        std::fs::remove_dir_all(&root).expect("cleanup");
    }
}
