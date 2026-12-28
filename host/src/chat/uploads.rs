//! Files sent with a message. A client uploads each file in chunks (the channel caps a
//! message at 1 MiB), then names the uploads in `send`; the agent gets their paths.

use crate::agent::workspace;
use crate::opened;
use crate::service;
use crate::store::BotConfig;
use anyhow::{Context as _, Result, bail};
use cap_std::fs::{Dir, OpenOptions};
use serde_json::{Value, json};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Largest file accepted.
pub const MAX_FILE: u64 = 100 * 1024 * 1024;

/// Inside the bot's own folder, so reading an upload needs no extra approval.
/// A group (no workspace) keeps its members' shared files in its data folder.
pub fn root(cfg: &BotConfig) -> PathBuf {
    if workspace::is_managed(cfg) { Path::new(&cfg.cwd).join("uploads") } else { data_root(&cfg.id) }
}

/// Where the uploads of a bot without a folder of its own live (a thread, a group, a bot working elsewhere).
pub fn data_root(bot: &str) -> PathBuf {
    service::data_dir().join("bots").join(bot).join("uploads")
}

/// `uploads/<upload id>/`, the id checked so it can't leave the folder.
fn dir(root: &Path, upload: &str) -> Result<PathBuf> {
    uuid::Uuid::parse_str(upload).context("invalid upload id")?;
    Ok(root.join(upload.to_ascii_lowercase()))
}

/// [`dir`] held open, no link on the way: the folder is the bot's own, where it may put one. `make`: made where it is
/// missing.
fn held(root: &Path, upload: &str, make: bool) -> Result<Dir> {
    let dir = dir(root, upload)?;
    let home = root.parent().context("uploads have a folder")?;
    if make {
        std::fs::create_dir_all(home)?;
    }
    Ok(opened::inside(home, dir.strip_prefix(home)?, make)?)
}

/// The file's own name only: no folders, no hidden or empty names.
fn clean_name(name: &str) -> Result<String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    if name.is_empty() || name.starts_with('.') || name.len() > 200 {
        bail!("invalid file name");
    }
    Ok(name.to_owned())
}

/// Appends one chunk at `offset`. A repeated chunk (a retry) is accepted as is.
/// Returns the attachment once `done`.
pub fn append(root: &Path, upload: &str, name: &str, offset: u64, data: &[u8], done: bool) -> Result<Option<Value>> {
    let file_name = clean_name(name)?;
    let dir = held(root, upload, true).context("creating the upload folder")?;
    let len = dir.symlink_metadata(&file_name).map_or(0, |m| m.len());
    let end = offset + data.len() as u64;
    if end > MAX_FILE {
        bail!("{name} is larger than {} MB.", MAX_FILE / 1024 / 1024);
    }
    if offset == len {
        let mut file = opened::plain(&dir, Path::new(&file_name), OpenOptions::new().create(true).append(true))
            .context("opening the upload")?;
        file.write_all(data).context("writing the upload")?;
    } else if end != len {
        bail!("upload out of order: at {len}, got {offset}");
    }
    Ok(done.then(|| json!({"id": upload, "name": file_name, "size": end})))
}

/// A finished upload: its path and chat metadata.
pub fn resolve(root: &Path, upload: &str) -> Result<(PathBuf, Value)> {
    let dir = dir(root, upload)?;
    let file = std::fs::read_dir(&dir)
        .context("unknown upload")?
        .filter_map(Result::ok)
        .find(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .context("empty upload")?;
    let size = file.metadata().map_or(0, |m| m.len());
    let name = file.file_name().to_string_lossy().into_owned();
    Ok((file.path(), json!({"id": upload, "name": name, "size": size})))
}

/// The chat metadata of each of a message's uploads (`resolve`), a picture's with its `width` and `height`: each must be
/// there.
pub fn resolve_all(root: &Path, uploads: &[impl AsRef<str>]) -> Result<Vec<Value>> {
    let resolved = |upload: &str| {
        let (path, mut meta) = resolve(root, upload)?;
        if let Some(size) = crate::chat::pixels::of(&path) {
            meta["width"] = size.width.into();
            meta["height"] = size.height.into();
        }
        Ok(meta)
    };
    uploads.iter().map(|upload| resolved(upload.as_ref())).collect()
}

/// Where a sent attachment (`{id, name}` chat metadata) lives, without touching the disk.
pub fn path_of(root: &Path, meta: &Value) -> Option<PathBuf> {
    let name = clean_name(meta["name"].as_str()?).ok()?;
    Some(dir(root, meta["id"].as_str()?).ok()?.join(name))
}

/// Up to `len` bytes of a finished upload from `offset`, and its full size.
pub fn read(root: &Path, upload: &str, offset: u64, len: usize) -> Result<(Vec<u8>, u64)> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let (path, _) = resolve(root, upload)?;
    let mut file = std::fs::File::open(&path).context("opening the upload")?;
    let size = file.metadata().context("reading the upload")?.len();
    file.seek(SeekFrom::Start(offset)).context("reading the upload")?;
    let mut data = Vec::with_capacity(len);
    file.take(len as u64).read_to_end(&mut data).context("reading the upload")?;
    Ok((data, size))
}

/// Copies a sent attachment (`{id, name}` chat metadata) from one root to another, as the same upload there.
pub fn copy(from: &Path, to: &Path, meta: &Value) -> Result<()> {
    let (Some(source), Some(target)) = (path_of(from, meta), path_of(to, meta)) else { bail!("invalid upload") };
    // A thread working in its bot's own folder has the bot's uploads.
    if source != target {
        let id = meta["id"].as_str().context("an upload has an id")?;
        let name = Path::new(source.file_name().context("an upload has a name")?);
        let mut file = opened::plain(&held(from, id, false)?, name, OpenOptions::new().read(true))
            .context("opening the upload")?;
        let to = held(to, id, true).context("creating the upload folder")?;
        // Copied before: again.
        let _ = to.remove_file(name);
        let mut made = opened::plain(&to, name, OpenOptions::new().write(true).create_new(true))?;
        std::io::copy(&mut file, &mut made).context("copying the upload")?;
    }
    Ok(())
}

/// Deletes an upload and its folder.
pub fn remove(root: &Path, upload: &str) -> Result<()> {
    std::fs::remove_dir_all(dir(root, upload)?).context("deleting the upload")
}

/// What the agent reads after the message text: an `<attachments>` with the files' paths.
pub fn files(paths: &[PathBuf]) -> crate::prompt::Element {
    let list: Vec<String> = paths.iter().map(|p| format!("- {}", p.display())).collect();
    crate::prompt::Element::new(crate::prompt::Tag::Attachments)
        .ours("Attached files — read them from these paths:")
        .data(&list.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removing_an_upload_stays_inside_the_folder() {
        let root = std::env::temp_dir().join(format!("codync-uploads-{}", uuid::Uuid::new_v4()));
        let upload = uuid::Uuid::new_v4().to_string();
        append(&root, &upload, "a.txt", 0, b"hi", true).expect("upload");
        assert!(remove(&root, "../other").is_err());
        remove(&root, &upload).expect("remove");
        assert!(resolve(&root, &upload).is_err());
        std::fs::remove_dir_all(&root).expect("clean up");
    }

    #[test]
    fn a_copied_upload_is_the_same_file_and_may_be_copied_again() {
        let base = std::env::temp_dir().join(format!("codync-uploads-{}", uuid::Uuid::new_v4()));
        let (from, to) = (base.join("bot/uploads"), base.join("thread/uploads"));
        let id = uuid::Uuid::new_v4().to_string();
        let meta = append(&from, &id, "a.txt", 0, b"hi", true).expect("upload").expect("done");
        for _ in 0..2 {
            copy(&from, &to, &meta).expect("copied");
            assert_eq!(read(&to, &id, 0, 100).expect("read"), (b"hi".to_vec(), 2));
        }
        std::fs::remove_dir_all(&base).expect("clean up");
    }

    #[cfg(unix)]
    #[test]
    fn an_upload_that_is_a_link_is_neither_copied_nor_added_to() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("codync-uploads-{}", uuid::Uuid::new_v4()));
        let (from, to, other) = (base.join("bot/uploads"), base.join("thread/uploads"), base.join("other"));
        std::fs::create_dir_all(&other).expect("a folder");
        std::fs::write(other.join("a.txt"), "other").expect("a file");
        let ids = [(); 3].map(|()| uuid::Uuid::new_v4().to_string());
        let sent = |id: &str| append(&from, id, "a.txt", 0, b"hi", true).expect("upload").expect("done");
        let metas = [&ids[0], &ids[1], &ids[2]].map(|id| sent(id));
        // The file, its folder, and where it is copied to.
        std::fs::remove_file(from.join(&ids[0]).join("a.txt")).expect("removed");
        symlink(other.join("a.txt"), from.join(&ids[0]).join("a.txt")).expect("linked");
        std::fs::remove_dir_all(from.join(&ids[1])).expect("removed");
        symlink(&other, from.join(&ids[1])).expect("linked");
        std::fs::create_dir_all(&to).expect("a folder");
        symlink(&other, to.join(&ids[2])).expect("linked");
        for meta in &metas {
            assert!(copy(&from, &to, meta).is_err(), "{meta}");
        }
        for id in &ids[..2] {
            assert!(append(&from, id, "a.txt", 5, b"more", true).is_err(), "added through a link");
        }
        assert_eq!(std::fs::read_to_string(other.join("a.txt")).expect("read"), "other");
        assert!(!to.join(&ids[0]).join("a.txt").exists() && !to.join(&ids[1]).join("a.txt").exists());
        std::fs::remove_dir_all(&base).expect("clean up");
    }

    #[test]
    fn names_stay_inside_the_folder() {
        assert_eq!(clean_name("../../etc/passwd").expect("last component"), "passwd");
        assert_eq!(clean_name("C:\\x\\photo.jpg").expect("last component"), "photo.jpg");
        assert!(clean_name("..").is_err());
        assert!(clean_name(".ssh").is_err());
        assert!(clean_name("dir/").is_err());
    }

    #[test]
    fn a_sent_picture_carries_its_size_and_another_file_none() {
        let root = std::env::temp_dir().join(format!("codync-uploads-{}", uuid::Uuid::new_v4()));
        let (picture, note) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(40, 30).write_to(&mut png, image::ImageFormat::Png).expect("encoded");
        append(&root, &picture, "a.png", 0, png.get_ref(), true).expect("upload");
        append(&root, &note, "a.txt", 0, b"hi", true).expect("upload");
        let sent = resolve_all(&root, &[&picture, &note]).expect("resolved");
        assert_eq!((&sent[0]["width"], &sent[0]["height"]), (&json!(40), &json!(30)));
        assert_eq!(sent[1], json!({"id": note, "name": "a.txt", "size": 2}));
        std::fs::remove_dir_all(&root).expect("clean up");
    }

    #[test]
    fn chunks_append_and_retries_are_idempotent() {
        let root = std::env::temp_dir().join(format!("codync-uploads-{}", uuid::Uuid::new_v4()));
        let root = root.as_path();
        let id = uuid::Uuid::new_v4().to_string();
        assert!(dir(root, "../x").is_err());
        assert!(append(root, &id, "a.txt", 0, b"hello ", false).expect("first").is_none());
        assert!(append(root, &id, "a.txt", 0, b"hello ", false).is_ok(), "retry of the first chunk");
        assert!(append(root, &id, "a.txt", 3, b"xx", false).is_err(), "out of order");
        let done = append(root, &id, "a.txt", 6, b"world", true).expect("last").expect("done");
        assert_eq!(done["size"], 11);
        let (path, meta) = resolve(root, &id).expect("resolve");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "hello world");
        assert_eq!(meta["name"], "a.txt");
        assert_eq!(read(root, &id, 6, 100).expect("read"), (b"world".to_vec(), 11));
        assert!(path.starts_with(root));
        assert_eq!(path_of(root, &done), Some(path));
        let _ = std::fs::remove_dir_all(root);
    }
}
