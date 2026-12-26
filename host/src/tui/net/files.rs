use super::Client;
use crate::chat::files::{CHUNK_SIZE, SharedFile};
use crate::chat::uploads::MAX_FILE;
use crate::tui::app::Msg;
use crate::tui::l10n::{fill, keys, tr};
use anyhow::{Result, anyhow, ensure};
use base64::Engine as _;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::AsyncWriteExt as _;
use tokio::sync::{Notify, mpsc::UnboundedSender};

/// What a download says when the file on the computer isn't the one it began with.
const CHANGED: &str = "The download was truncated or changed. Retry the download.";

pub struct Download {
    pub id: String,
    cancel: Arc<Notify>,
}
impl Drop for Download {
    fn drop(&mut self) {
        self.cancel.notify_one();
    }
}
impl Download {
    /// Runs `work` (handed this download's id) until it ends or the download is dropped; its outcome is the last
    /// `Msg::FileDownload`.
    pub(super) fn spawn<F>(tx: UnboundedSender<Msg>, work: impl FnOnce(String) -> F) -> Self
    where
        F: Future<Output = Result<String>> + Send + 'static,
    {
        let id = uuid::Uuid::new_v4().to_string();
        let cancel = Arc::new(Notify::new());
        let (work, task) = (work(id.clone()), Self { id: id.clone(), cancel: cancel.clone() });
        tokio::spawn(async move {
            let done = tokio::select! {
                () = cancel.notified() => return,
                result = work => result,
            };
            let _ = tx.send(Msg::FileDownload { id, status: done.map_err(|error| format!("{error:#}")), done: true });
        });
        task
    }
}
pub(super) struct Partial(pub(super) PathBuf);
impl Drop for Partial {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Client {
    pub fn download_file(&self, entry: String, file: SharedFile, tx: UnboundedSender<Msg>) -> Download {
        let (client, progress) = (self.clone(), tx.clone());
        Download::spawn(tx, move |id| async move {
            let path = save(&client, &entry, &file, &id, &progress).await?;
            Ok(saved(&path))
        })
    }
}

async fn save(client: &Client, entry: &str, meta: &SharedFile, id: &str, tx: &UnboundedSender<Msg>) -> Result<PathBuf> {
    crate::chat::files::name(&meta.name)?;
    ensure!(
        meta.size <= MAX_FILE && meta.sha256.len() == 64 && meta.sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        tr("Invalid file metadata.")
    );
    let dir = downloads()?;
    let partial = Partial(dir.join(format!(".codync-{id}.partial")));
    let mut file = tokio::fs::OpenOptions::new().write(true).create_new(true).open(&partial.0).await?;
    let mut offset = 0;
    let mut hash = Sha256::new();
    loop {
        let result = client.call("readFile", &json!({"entryId": entry, "fileId": meta.id, "offset": offset})).await;
        let response = result.map_err(|e| anyhow!(e))?;
        ensure!(response["size"].as_u64() == Some(meta.size), tr(CHANGED));
        let data = decode_chunk(&response, meta.size, offset)?;
        file.write_all(&data).await?;
        hash.update(&data);
        offset += data.len() as u64;
        let _ = tx.send(Msg::FileDownload {
            id: id.to_owned(),
            status: Ok(progress(&meta.name, offset, meta.size)),
            done: false,
        });
        if offset == meta.size {
            break;
        }
    }
    let digest: String = crate::chat::files::digest_hex(&hash.finalize());
    ensure!(digest == meta.sha256, tr("The file integrity check failed. Retry the download."));
    file.sync_all().await?;
    drop(file);
    place(&partial, &dir, &meta.name).await
}

/// One `readFile` or `readArtifact` chunk of a `size`-byte file: exactly the bytes from `offset` on.
pub(super) fn decode_chunk(response: &Value, size: u64, offset: u64) -> Result<Vec<u8>> {
    let invalid = || anyhow!(tr("The computer returned an invalid file chunk."));
    let encoded = response["data"].as_str().filter(|data| data.len() <= CHUNK_SIZE / 3 * 4).ok_or_else(invalid)?;
    let data = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    ensure!(data.len() as u64 == (size - offset).min(CHUNK_SIZE as u64), tr(CHANGED));
    Ok(data)
}

/// How far the download of `name` is, and the key that stops it.
pub(super) fn progress(name: &str, done: u64, size: u64) -> String {
    let percent = done.saturating_mul(100) / size.max(1);
    let downloading = fill(&tr("Downloading {name}…"), &[("name", name)]);
    format!("{downloading} {percent}% · {}", keys("f cancel"))
}

pub(super) fn saved(path: &std::path::Path) -> String {
    format!("{}: {}", tr("Saved"), path.display())
}

pub(super) fn downloads() -> Result<PathBuf> {
    dirs::download_dir().or_else(dirs::home_dir).ok_or_else(|| anyhow!(tr("Couldn't prepare the download.")))
}

/// Links a complete file in `dir` as `name` (or `name (2)`…), never replacing one created meanwhile.
pub(super) async fn place(partial: &Partial, dir: &std::path::Path, name: &str) -> Result<PathBuf> {
    for _ in 0..10_000 {
        let path = super::free_path(dir, name);
        match tokio::fs::hard_link(&partial.0, &path).await {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(anyhow!(tr("Couldn't save the file to Downloads.")))
}
