//! The file ops another computer's bot runs here, inside its granted folders (`paths`): read, write, edit, glob,
//! grep, and the pieces of a copy (`list`, `get`, `put`). Each takes the op's arguments and answers a result, with a
//! file's or an image's bytes as the call's data. Blocking file work runs off the async workers.

use super::paths::{self, Inside, Refusal};
use super::grants::Grant;
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use serde_json::{Value, json};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Lines a read gives by default.
const READ_LINES: usize = 2000;
/// The most of a file one read looks at.
const READ_MAX: u64 = 256 * 1024;
/// The longest line a read shows whole.
const LINE_MAX: usize = 2000;
/// The largest file `write` takes.
pub const WRITE_MAX: usize = 1024 * 1024;
/// The longest side of an image a read sends back.
const IMAGE_SIDE: u32 = 1568;
/// Paths a glob or a listing gives at most.
const FOUND_MAX: usize = 1000;
/// What a grep answers at most.
const GREP_MAX: usize = 100 * 1024;
/// The most of a file one `get` sends, and one `put` takes (base64 within a call's arguments).
pub const PIECE: usize = 160 * 1024;
/// Files a copy moves at most.
const COPY_FILES: usize = 20_000;

/// A failed op: refused by the grant (counted apart), or failed doing it.
#[derive(Debug)]
pub enum OpError {
    Refused(Refusal, String),
    Failed(anyhow::Error),
}

impl From<anyhow::Error> for OpError {
    fn from(e: anyhow::Error) -> Self {
        Self::Failed(e)
    }
}

impl From<(Refusal, String)> for OpError {
    fn from((refusal, why): (Refusal, String)) -> Self {
        Self::Refused(refusal, why)
    }
}

/// What a file op answers: its result, and bytes that travel as the call's data (an image, a piece of a file).
pub struct Answer {
    pub result: Value,
    pub data: Vec<u8>,
    /// The path or pattern it worked on, for the activity list.
    pub target: String,
}

fn text(args: &Value, key: &str) -> Result<String> {
    args[key].as_str().map(str::to_owned).with_context(|| format!("`{key}` is required"))
}

fn place(grant: &Grant, args: &Value, key: &str) -> Result<Inside, OpError> {
    let given = text(args, key)?;
    Ok(paths::inside(grant, paths::plain(&given)?)?)
}

/// `read {path, offset?, limit?}`: a text file's lines numbered, an image as image data, a folder's entries, or
/// what a binary file is.
pub fn read(grant: &Grant, args: &Value) -> Result<Answer, OpError> {
    let at = place(grant, args, "path")?;
    let target = at.path.to_string_lossy().into_owned();
    let meta = std::fs::metadata(&at.path).with_context(|| format!("no file {target}"))?;
    if meta.is_dir() {
        return Ok(Answer { result: json!({"kind": "folder", "entries": entries(&at)?}), data: Vec::new(), target });
    }
    if let Some(mime) = image_type(&at.path) {
        let data = scaled_image(&at.path).unwrap_or_else(|_| std::fs::read(&at.path).unwrap_or_default());
        let mime = if data.starts_with(b"\x89PNG") { "image/png" } else { mime };
        return Ok(Answer { result: json!({"kind": "image", "mime": mime, "size": meta.len()}), data, target });
    }
    let mut head = Vec::new();
    std::fs::File::open(&at.path)?.take(READ_MAX).read_to_end(&mut head)?;
    if head.iter().take(8192).any(|&b| b == 0) {
        return Ok(Answer { result: json!({"kind": "binary", "size": meta.len()}), data: Vec::new(), target });
    }
    let content = String::from_utf8_lossy(&head);
    let offset = args["offset"].as_u64().map_or(1, |o| usize::try_from(o).unwrap_or(1)).max(1);
    let limit = args["limit"].as_u64().map_or(READ_LINES, |l| usize::try_from(l).unwrap_or(READ_LINES));
    let lines: Vec<String> = content
        .lines()
        .enumerate()
        .skip(offset - 1)
        .take(limit)
        .map(|(i, line)| {
            let line: String = line.chars().take(LINE_MAX).collect();
            format!("{:>6}\t{line}", i + 1)
        })
        .collect();
    let total = content.lines().count();
    let cut = meta.len() > READ_MAX;
    let result = json!({"kind": "text", "lines": lines.join("\n"), "from": offset, "shown": lines.len(),
        "total": total, "cutAtBytes": cut.then_some(READ_MAX)});
    Ok(Answer { result, data: Vec::new(), target })
}

fn entries(at: &Inside) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&at.path)?.flatten().take(FOUND_MAX) {
        if !paths::still_inside(&at.folder, &entry.path()) {
            continue;
        }
        let dir = entry.file_type().is_ok_and(|t| t.is_dir());
        out.push(json!({"name": entry.file_name().to_string_lossy(), "folder": dir}));
    }
    Ok(out)
}

fn image_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// An image no larger than [`IMAGE_SIDE`] on its longest side, as PNG; the file as it is when it already fits.
fn scaled_image(path: &Path) -> Result<Vec<u8>> {
    let bytes = std::fs::read(path)?;
    let image = image::load_from_memory(&bytes)?;
    if image.width().max(image.height()) <= IMAGE_SIDE {
        return Ok(bytes);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image.thumbnail(IMAGE_SIDE, IMAGE_SIDE).write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

/// `write {path, content}`: the whole file, written to a temporary file beside it and renamed over it.
pub fn write(grant: &Grant, args: &Value) -> Result<Answer, OpError> {
    let at = place(grant, args, "path")?;
    let content = text(args, "content")?;
    if content.len() > WRITE_MAX {
        return Err(anyhow!("a write takes at most {WRITE_MAX} bytes; use remote_copy for larger files").into());
    }
    replace(&at.path, content.as_bytes())?;
    let target = at.path.to_string_lossy().into_owned();
    Ok(Answer { result: json!({"written": content.len()}), data: Vec::new(), target })
}

fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("a file needs a folder")?;
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".{}.codync-{}", file_name(path), uuid::Uuid::new_v4().simple()));
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })?;
    Ok(())
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `edit {path, old, new, replaceAll?}`: replaces the one match of `old` (or every one), refusing an ambiguous one.
pub fn edit(grant: &Grant, args: &Value) -> Result<Answer, OpError> {
    let at = place(grant, args, "path")?;
    let (old, new) = (text(args, "old")?, text(args, "new")?);
    if old.is_empty() || old == new {
        return Err(anyhow!("`old` must be nonempty and differ from `new`").into());
    }
    let target = at.path.to_string_lossy().into_owned();
    let content = std::fs::read_to_string(&at.path).with_context(|| format!("no text file {target}"))?;
    let count = content.matches(&old).count();
    let all = args["replaceAll"] == true;
    let changed = match count {
        0 => return Err(anyhow!("`old` isn't in {target}").into()),
        1 => content.replacen(&old, &new, 1),
        n if all => {
            let _ = n;
            content.replace(&old, &new)
        }
        n => return Err(anyhow!("`old` is in {target} {n} times: add context, or pass replaceAll").into()),
    };
    replace(&at.path, changed.as_bytes())?;
    Ok(Answer { result: json!({"replaced": if all { count } else { 1 }}), data: Vec::new(), target })
}

/// The files under `root` (`.gitignore` respected, links not followed) still inside `folder`.
fn walk(folder: &Path, root: &Path, glob: Option<&str>) -> Result<impl Iterator<Item = PathBuf>> {
    let mut builder = ignore::WalkBuilder::new(root);
    builder.follow_links(false).hidden(false).git_ignore(true).require_git(false);
    if let Some(glob) = glob {
        let mut over = ignore::overrides::OverrideBuilder::new(root);
        over.add(glob).with_context(|| format!("`{glob}` isn't a glob"))?;
        builder.overrides(over.build()?);
    }
    let folder = folder.to_path_buf();
    Ok(builder
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .map(ignore::DirEntry::into_path)
        .filter(move |p| paths::still_inside(&folder, p)))
}

/// `glob {pattern, path}`: matching files, newest first.
pub fn glob(grant: &Grant, args: &Value) -> Result<Answer, OpError> {
    let at = place(grant, args, "path")?;
    let pattern = text(args, "pattern")?;
    let mut found: Vec<(SystemTime, PathBuf)> = walk(&at.folder, &at.path, Some(&pattern))?
        .take(FOUND_MAX * 10)
        .map(|p| (std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), p))
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let more = found.len() > FOUND_MAX;
    let paths: Vec<String> = found.into_iter().take(FOUND_MAX).map(|(_, p)| p.to_string_lossy().into_owned()).collect();
    let target = format!("{} {pattern}", at.path.display());
    Ok(Answer { result: json!({"paths": paths, "more": more}), data: Vec::new(), target })
}

/// `grep {pattern, path, glob?, context?, mode?: content|files|count, ignoreCase?}`: a regex search, ripgrep-style.
pub fn grep(grant: &Grant, args: &Value) -> Result<Answer, OpError> {
    let at = place(grant, args, "path")?;
    let pattern = text(args, "pattern")?;
    let regex = regex::RegexBuilder::new(&pattern)
        .case_insensitive(args["ignoreCase"] == true)
        .build()
        .with_context(|| format!("`{pattern}` isn't a regex"))?;
    let mode = args["mode"].as_str().unwrap_or("files");
    let context = args["context"].as_u64().map_or(0, |c| usize::try_from(c.min(20)).unwrap_or(0));
    let files: Box<dyn Iterator<Item = PathBuf>> = if at.path.is_file() {
        Box::new(std::iter::once(at.path.clone()))
    } else {
        Box::new(walk(&at.folder, &at.path, args["glob"].as_str())?)
    };
    let mut out = String::new();
    let mut full = false;
    for file in files {
        if out.len() > GREP_MAX {
            full = true;
            break;
        }
        let Ok(content) = std::fs::read_to_string(&file) else { continue };
        let lines: Vec<&str> = content.lines().collect();
        let hits: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| regex.is_match(l)).map(|(i, _)| i).collect();
        if hits.is_empty() {
            continue;
        }
        let name = file.to_string_lossy();
        match mode {
            "count" => out.push_str(&format!("{name}:{}\n", hits.len())),
            "content" => {
                for &hit in &hits {
                    let from = hit.saturating_sub(context);
                    let to = (hit + context).min(lines.len().saturating_sub(1));
                    for (i, line) in lines.iter().enumerate().take(to + 1).skip(from) {
                        let line: String = line.chars().take(LINE_MAX).collect();
                        out.push_str(&format!("{name}:{}:{line}\n", i + 1));
                    }
                }
            }
            _ => out.push_str(&format!("{name}\n")),
        }
    }
    let target = format!("{} {pattern}", at.path.display());
    Ok(Answer { result: json!({"found": out, "more": full}), data: Vec::new(), target })
}

/// `browse {path?}`: the folders in a granted folder, to pick one; with no path, the granted folders themselves.
pub fn browse(grant: &Grant, args: &Value) -> Result<Answer, OpError> {
    let Some(path) = args["path"].as_str().filter(|p| !p.trim().is_empty()) else {
        return Ok(Answer { result: json!({"folders": grant.folders}), data: Vec::new(), target: String::new() });
    };
    let at = paths::inside(grant, paths::plain(path)?)?;
    let folders: Vec<String> = entries(&at)?
        .into_iter()
        .filter(|e| e["folder"] == true)
        .filter_map(|e| e["name"].as_str().map(|n| at.path.join(n).to_string_lossy().into_owned()))
        .collect();
    Ok(Answer { result: json!({"folders": folders}), data: Vec::new(), target: at.path.to_string_lossy().into_owned() })
}

/// `list {path}`: every file under a folder (or the file itself), with sizes, relative to it, for a copy.
pub fn list(grant: &Grant, args: &Value) -> Result<Answer, OpError> {
    let at = place(grant, args, "path")?;
    let target = at.path.to_string_lossy().into_owned();
    if at.path.is_file() {
        let size = std::fs::metadata(&at.path)?.len();
        return Ok(Answer { result: json!({"folder": false, "files": [{"path": "", "size": size}]}), data: Vec::new(), target });
    }
    let mut files = Vec::new();
    for path in walk(&at.folder, &at.path, None)? {
        if files.len() >= COPY_FILES {
            return Err(anyhow!("more than {COPY_FILES} files under {target}: copy a smaller folder").into());
        }
        let rel = path.strip_prefix(&at.path).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        files.push(json!({"path": rel, "size": std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0)}));
    }
    Ok(Answer { result: json!({"folder": true, "files": files}), data: Vec::new(), target })
}

/// `get {path, offset}`: up to [`PIECE`] bytes of a file from `offset`, as data.
pub fn get(grant: &Grant, args: &Value) -> Result<Answer, OpError> {
    let at = place(grant, args, "path")?;
    let offset = args["offset"].as_u64().unwrap_or(0);
    let mut file = std::fs::File::open(&at.path)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(offset))?;
    let mut data = Vec::new();
    file.take(PIECE as u64).read_to_end(&mut data)?;
    Ok(Answer { result: json!({"size": size}), data, target: at.path.to_string_lossy().into_owned() })
}

/// `put {path, offset, data, last}`: writes a piece (base64) of a file being copied here, into a temporary file
/// beside it that the last piece renames over it.
pub fn put(grant: &Grant, args: &Value) -> Result<Answer, OpError> {
    let at = place(grant, args, "path")?;
    let data = base64::engine::general_purpose::STANDARD.decode(text(args, "data")?).context("`data` is base64")?;
    if data.len() > PIECE {
        return Err(anyhow!("a piece is at most {PIECE} bytes").into());
    }
    let offset = args["offset"].as_u64().unwrap_or(0);
    let dir = at.path.parent().context("a file needs a folder")?;
    std::fs::create_dir_all(dir)?;
    let partial = dir.join(format!(".{}.codync-copy", file_name(&at.path)));
    let mut file = std::fs::OpenOptions::new().create(true).write(true).truncate(offset == 0).open(&partial)?;
    if file.metadata()?.len() != offset {
        bail_failed(&partial, "a piece came out of order; copy again")?;
    }
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(&data)?;
    if args["last"] == true {
        drop(file);
        std::fs::rename(&partial, &at.path)?;
    }
    Ok(Answer { result: json!({"at": offset + data.len() as u64}), data: Vec::new(), target: at.path.to_string_lossy().into_owned() })
}

fn bail_failed(partial: &Path, why: &str) -> Result<()> {
    let _ = std::fs::remove_file(partial);
    bail!("{why}")
}

#[cfg(test)]
mod tests;
