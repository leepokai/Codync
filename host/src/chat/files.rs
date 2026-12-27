//! Immutable snapshots explicitly published by a bot, independent of its workspace.
use crate::chat::pixels::{self, Pixels};
use crate::chat::uploads::MAX_FILE;
use anyhow::{Context as _, Result, ensure};
use codync_sandbox::Policy;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub const CHUNK_SIZE: usize = 384 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SharedFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// A sound the chat plays in place (a voice note), as opposed to a file to download. Stamped once by the host so
    /// every client follows one rule; missing (an older host) means a plain file card.
    #[serde(default, rename = "playsInChat")]
    pub plays_in_chat: bool,
    /// How the apps show this file in place (`preview_of`); missing means it is only downloaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    /// A picture's `width` and `height` (`pixels`); missing from another file and from one an older host shared.
    #[serde(flatten)]
    pub pixels: Option<Pixels>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Preview {
    Pdf,
    /// Shown as its source, never run: HTML and SVG are text here.
    Text,
}

const PREVIEW_PDF_BYTES: u64 = 20 * 1024 * 1024;
const PREVIEW_TEXT_BYTES: u64 = 1024 * 1024;
const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "log", "csv", "tsv", "json", "jsonl", "yaml", "yml", "toml", "xml", "ini", "conf", "html",
    "htm", "svg", "css", "js", "mjs", "cjs", "ts", "tsx", "jsx", "swift", "kt", "kts", "java", "rs", "go", "py", "rb",
    "c", "h", "cpp", "hpp", "cc", "m", "mm", "cs", "php", "sh", "bash", "zsh", "ps1", "sql", "diff", "patch",
];

fn preview_of(name: &str, size: u64) -> Option<Preview> {
    let extension = name.rsplit_once('.')?.1.to_ascii_lowercase();
    if extension == "pdf" {
        (size <= PREVIEW_PDF_BYTES).then_some(Preview::Pdf)
    } else {
        (TEXT_EXTENSIONS.contains(&extension.as_str()) && size <= PREVIEW_TEXT_BYTES).then_some(Preview::Text)
    }
}

/// Stamps `preview` on a message's shared files as it is read, so files shared by an older host have it too.
pub fn stamp_previews(data: &mut serde_json::Value) {
    let Some(files) = data.get_mut("files").and_then(serde_json::Value::as_array_mut) else { return };
    for file in files {
        let preview = file["name"].as_str().zip(file["size"].as_u64()).and_then(|(name, size)| preview_of(name, size));
        if let (Some(preview), Some(file)) = (preview, file.as_object_mut()) {
            file.insert("preview".into(), serde_json::json!(preview));
        }
    }
}

/// The largest sound a chat fetches whole to play.
const PLAYABLE_BYTES: u64 = 20 * 1024 * 1024;

fn plays_in_chat(name: &str, size: u64) -> bool {
    let extension = name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase());
    matches!(extension.as_deref(), Some("mp3" | "m4a" | "wav" | "aac")) && size <= PLAYABLE_BYTES
}

/// Removes an unpublished snapshot on every failure, including a dropped actor.
pub struct Snapshot {
    pub meta: SharedFile,
    path: PathBuf,
    committed: bool,
}

impl Snapshot {
    pub fn commit(&mut self) {
        self.committed = true;
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

pub fn root(bot: &str) -> PathBuf {
    crate::service::data_dir().join("bots").join(bot).join("files")
}

fn path(root: &Path, id: &str) -> Result<PathBuf> {
    let id = uuid::Uuid::parse_str(id).context("invalid file id")?;
    Ok(root.join(id.to_string()))
}

/// Display names never control storage paths; hidden and extensionless files are valid.
pub fn name(value: &str) -> Result<String> {
    ensure!(!value.is_empty() && value.len() <= 200, "file name must be 1–200 bytes");
    ensure!(
        value != "." && value != ".." && !value.contains(['/', '\\', ':']) && !value.chars().any(char::is_control),
        "invalid file name"
    );
    Ok(value.to_owned())
}

pub(crate) fn open_regular(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    ensure!(std::fs::symlink_metadata(path)?.file_type().is_file(), "only regular files can be shared");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path).context("opening the file")?;
    ensure!(file.metadata()?.is_file(), "only regular files can be shared");
    Ok(file)
}

/// Blocking, bounded-memory copy of what `reader` (`sandbox::reader`) lets the agent read. Call on a blocking worker,
/// never the bot actor.
pub fn snapshot(
    root: &Path,
    cwd: &Path,
    source: &str,
    display: Option<&str>,
    cancelled: &AtomicBool,
    reader: Option<&Policy>,
) -> Result<Snapshot> {
    let original = cwd.join(source);
    let source = dunce::canonicalize(&original).context("finding the file")?;
    crate::sandbox::check_read(reader, &source)?;
    let display = match display {
        Some(value) => name(value)?,
        None => name(original.file_name().and_then(|v| v.to_str()).context("file name is not UTF-8; provide name")?)?,
    };
    let mut input = crate::opened::file(&source)?;
    let before = input.metadata()?;
    ensure!(before.len() <= MAX_FILE, "file exceeds 100 MiB");
    std::fs::create_dir_all(root).context("creating the shared file folder")?;
    let id = uuid::Uuid::new_v4().to_string();
    let final_path = path(root, &id)?;
    let partial = final_path.with_extension("partial");
    let mut owned = Snapshot {
        meta: SharedFile {
            id,
            name: display,
            size: 0,
            sha256: String::new(),
            plays_in_chat: false,
            preview: None,
            pixels: None,
        },
        path: partial.clone(),
        committed: false,
    };
    let mut output = OpenOptions::new().write(true).create_new(true).open(&partial)?;
    let (size, digest) = copy(&mut input, &mut output, cancelled)?;
    owned.meta.size = size;
    let after = input.metadata()?;
    ensure!(
        owned.meta.size == before.len() && after.len() == before.len() && after.modified()? == before.modified()?,
        "source file changed while sharing; retry"
    );
    output.sync_all()?;
    drop(output);
    ensure!(!cancelled.load(Ordering::Acquire), "file sharing cancelled");
    std::fs::rename(&partial, &final_path)?;
    owned.path = final_path;
    owned.meta.sha256 = digest;
    owned.meta.plays_in_chat = plays_in_chat(&owned.meta.name, owned.meta.size);
    owned.meta.preview = preview_of(&owned.meta.name, owned.meta.size);
    owned.meta.pixels = pixels::of(&owned.path);
    Ok(owned)
}

fn copy(
    input: &mut impl std::io::Read,
    output: &mut impl std::io::Write,
    cancelled: &AtomicBool,
) -> Result<(u64, String)> {
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut buffer = vec![0; CHUNK_SIZE];
    loop {
        ensure!(!cancelled.load(Ordering::Acquire), "file sharing cancelled");
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        size += count as u64;
        ensure!(size <= MAX_FILE, "file exceeds 100 MiB");
        output.write_all(&buffer[..count])?;
        hash.update(&buffer[..count]);
    }
    Ok((size, digest_hex(&hash.finalize())))
}

pub fn digest_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut value = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Formatting into a String cannot fail.
        let _ = write!(value, "{byte:02x}");
    }
    value
}

pub fn read(root: &Path, meta: &SharedFile, offset: u64) -> Result<Vec<u8>> {
    ensure!(meta.size <= MAX_FILE && offset <= meta.size, "invalid file offset or size");
    read_chunk(&path(root, &meta.id)?, meta.size, offset, "shared file is missing or damaged")
}

/// Up to `CHUNK_SIZE` bytes of the stored file `path` from `offset` (at most `size`); fails with `damaged` unless the
/// file is `size` bytes long.
pub(crate) fn read_chunk(path: &Path, size: u64, offset: u64, damaged: &str) -> Result<Vec<u8>> {
    let mut file = open_regular(path)?;
    ensure!(file.metadata()?.len() == size, "{damaged}");
    file.seek(SeekFrom::Start(offset))?;
    let mut data = vec![0; usize::try_from((size - offset).min(CHUNK_SIZE as u64))?];
    file.read_exact(&mut data)?;
    Ok(data)
}

#[cfg(test)]
mod tests;
