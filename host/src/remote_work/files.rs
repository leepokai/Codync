//! The file ops another computer's bot runs here, inside its granted folders (`paths`): read, write, edit, glob,
//! grep, browse, and the pieces of a copy (`list`, `get`, `put`). Each takes the op's arguments and answers a result,
//! with an image's or a file's bytes as the call's data. They do blocking file work: callers run them off the async
//! workers.

use super::grants::Grant;
use super::paths::{self, Inside, Private, Refusal};
use crate::opened;
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use cap_std::fs::{Dir, OpenOptions};
use codync_sandbox::Policy;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read as _, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// Lines a read gives by default.
const READ_LINES: usize = 2000;
/// The most text one read answers.
const READ_MAX: usize = 256 * 1024;
/// The longest line a read shows whole.
const LINE_MAX: usize = 2000;
/// The largest file `write` takes.
pub const WRITE_MAX: usize = 1024 * 1024;
/// The longest side of an image a read sends back, and the largest image file it opens.
const IMAGE_SIDE: u32 = 1568;
const IMAGE_MAX: u64 = 32 * 1024 * 1024;
/// Paths a glob or a listing gives at most.
const FOUND_MAX: usize = 1000;
/// What a grep answers at most, and the largest file it reads.
const GREP_MAX: usize = 100 * 1024;
const GREP_FILE_MAX: u64 = 8 * 1024 * 1024;
/// The most of a file one `put` takes (base64 inside a call's arguments).
pub const PIECE: usize = 160 * 1024;
/// The largest file a copy moves, and how many files at most.
pub const COPY_MAX: u64 = 2 * 1024 * 1024 * 1024;
const COPY_FILES: usize = 20_000;
/// How many of the entries a copy left out it names.
const LEFT_OUT_NAMED: usize = 20;
/// What a copy writes into before its last piece renames it over the file.
const PARTIAL: &str = "codync-copy";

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

impl From<std::io::Error> for OpError {
    fn from(e: std::io::Error) -> Self {
        Self::Failed(e.into())
    }
}

impl From<(Refusal, String)> for OpError {
    fn from((refusal, why): (Refusal, String)) -> Self {
        Self::Refused(refusal, why)
    }
}

/// Bytes that travel as the call's data.
#[derive(Debug, PartialEq, Eq)]
pub enum Data {
    None,
    Bytes(Vec<u8>),
    /// A whole file, read as it is sent.
    File(PathBuf),
}

/// What a file op answers: its result, its data, and the path or pattern it worked on (the activity list's).
#[derive(Debug)]
pub struct Answer {
    pub result: Value,
    pub data: Data,
    pub target: String,
}

impl Answer {
    pub(super) fn of(result: Value, target: impl Into<String>) -> Self {
        Self { result, data: Data::None, target: target.into() }
    }
}

/// What an op checks its paths against: the caller's grant and this computer's private places.
pub struct Fence<'a> {
    pub grant: &'a Grant,
    pub private: Private,
    /// The sandbox of the bot of this computer the op is for (`copy`), none for another computer's.
    pub held: Option<Arc<Policy>>,
}

impl<'a> Fence<'a> {
    pub fn new(grant: &'a Grant) -> Self {
        Self { grant, private: Private::here(), held: None }
    }

    pub(super) fn place(&self, args: &Value, key: &str) -> Result<Inside, OpError> {
        let given = text(args, key)?;
        let at = paths::inside(self.grant, &self.private, paths::plain(&given)?)?;
        // The real path, which is the one opened ([`opened`]).
        crate::sandbox::check_read(self.held.as_deref(), &at.path).map_err(|why| sandboxed(&why))?;
        Ok(at)
    }

    /// A place `args[key]` names that this op is about to change.
    fn place_to_change(&self, args: &Value, key: &str) -> Result<Inside, OpError> {
        let at = self.place(args, key)?;
        paths::changeable(&at)?;
        crate::sandbox::check_write(self.held.as_deref(), &at.path).map_err(|why| sandboxed(&why))?;
        Ok(at)
    }

    pub(super) fn keeps(&self, folder: &Path, found: &Path) -> bool {
        paths::still_inside(self.grant, folder, &self.private, found)
    }

    /// Whether `found` is, or leads to, one of this computer's private places.
    fn hides(&self, found: &Path) -> bool {
        self.private.holds(&paths::real(found), &self.grant.made)
    }
}

fn sandboxed(why: &anyhow::Error) -> OpError {
    OpError::Refused(Refusal::Sandbox, format!("{why:#}"))
}

fn text(args: &Value, key: &str) -> Result<String> {
    args[key].as_str().map(str::to_owned).with_context(|| format!("`{key}` is required"))
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `read {path, offset?, limit?}`: a text file's lines numbered, an image as image data, a folder's entries, or
/// what a binary file is.
pub fn read(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    let at = fence.place(args, "path")?;
    let target = shown(&at.path);
    let meta = std::fs::metadata(&at.path).with_context(|| format!("no file {target}"))?;
    if meta.is_dir() {
        return Ok(Answer::of(json!({"kind": "folder", "entries": entries(fence, &at)?}), target));
    }
    if let Some(mime) = image_type(&at.path) {
        if meta.len() > IMAGE_MAX {
            return Ok(Answer::of(
                json!({"kind": "image", "mime": mime, "size": meta.len(), "tooLarge": true}),
                target,
            ));
        }
        let (data, mime) = scaled_image(&at.path, mime)?;
        let result = json!({"kind": "image", "mime": mime, "size": meta.len()});
        return Ok(Answer { result, data: Data::Bytes(data), target });
    }
    let mut file = BufReader::new(opened::file(&at.path)?);
    if file.fill_buf()?.iter().take(8192).any(|&b| b == 0) {
        return Ok(Answer::of(json!({"kind": "binary", "size": meta.len()}), target));
    }
    let offset = args["offset"].as_u64().and_then(|o| usize::try_from(o).ok()).unwrap_or(1).max(1);
    let limit = args["limit"].as_u64().and_then(|l| usize::try_from(l).ok()).unwrap_or(READ_LINES);
    let (lines, more) = numbered(file, offset, limit)?;
    let shown_lines = lines.lines().count();
    let result = json!({"kind": "text", "lines": lines, "from": offset, "shown": shown_lines, "more": more});
    Ok(Answer::of(result, target))
}

/// Lines `offset..offset + limit` of `file`, numbered, within [`READ_MAX`]; and whether more follow.
fn numbered(mut file: impl BufRead, offset: usize, limit: usize) -> Result<(String, bool)> {
    let (mut out, mut line, mut number) = (String::new(), Vec::new(), 0);
    loop {
        if !bounded_line(&mut file, &mut line, LINE_MAX * 4)? {
            return Ok((out, false));
        }
        number += 1;
        if number < offset {
            continue;
        }
        if number >= offset + limit || out.len() > READ_MAX {
            return Ok((out, true));
        }
        let text = String::from_utf8_lossy(&line);
        let text: String = text.trim_end_matches(['\n', '\r']).chars().take(LINE_MAX).collect();
        let _ = writeln!(out, "{number:>6}\t{text}");
    }
}

/// Reads one line of `file` into `line`, keeping at most `keep` bytes of it and skipping the rest, so a file with no
/// line breaks is never held whole; false at the end of the file.
fn bounded_line(file: &mut impl BufRead, line: &mut Vec<u8>, keep: usize) -> std::io::Result<bool> {
    line.clear();
    let mut read_any = false;
    loop {
        let buf = file.fill_buf()?;
        if buf.is_empty() {
            return Ok(read_any);
        }
        read_any = true;
        let (piece, ended) = buf.iter().position(|&b| b == b'\n').map_or((buf.len(), false), |i| (i + 1, true));
        let room = keep.saturating_sub(line.len());
        line.extend_from_slice(&buf[..piece.min(room)]);
        file.consume(piece);
        if ended {
            return Ok(true);
        }
    }
}

fn entries(fence: &Fence, at: &Inside) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&at.path)?.flatten().take(FOUND_MAX) {
        if !fence.keeps(&at.folder, &entry.path()) {
            continue;
        }
        let folder = entry.file_type().is_ok_and(|t| t.is_dir());
        out.push(json!({"name": entry.file_name().to_string_lossy(), "folder": folder}));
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

/// An image no larger than [`IMAGE_SIDE`] on its longest side (scaled down as PNG), with its type.
fn scaled_image(path: &Path, mime: &'static str) -> Result<(Vec<u8>, &'static str)> {
    let mut bytes = Vec::new();
    opened::file(path)?.take(IMAGE_MAX).read_to_end(&mut bytes)?;
    let Ok(image) = image::load_from_memory(&bytes) else {
        // A type the host can't decode (a GIF): sent as it is.
        return Ok((bytes, mime));
    };
    if image.width().max(image.height()) <= IMAGE_SIDE {
        return Ok((bytes, mime));
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image.thumbnail(IMAGE_SIDE, IMAGE_SIDE).write_to(&mut out, image::ImageFormat::Png)?;
    Ok((out.into_inner(), "image/png"))
}

/// `write {path, content}`: the whole file, written beside it and renamed over it.
pub fn write(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    let at = fence.place_to_change(args, "path")?;
    let content = text(args, "content")?;
    if content.len() > WRITE_MAX {
        return Err(anyhow!("a write takes at most {WRITE_MAX} bytes; use remote_copy for larger files").into());
    }
    replace(&at.path, content.as_bytes())?;
    Ok(Answer::of(json!({"written": content.len()}), shown(&at.path)))
}

/// Writes `bytes` over `path` at once (a temporary file renamed over it), keeping its permissions.
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = opened::folder(path.parent().context("a file needs a folder")?)?;
    let name = file_name(path);
    let temp = format!(".{name}.codync-{}", uuid::Uuid::new_v4().simple());
    let written = dir.write(&temp, bytes).map_err(anyhow::Error::from).and_then(|()| put_over(&dir, &temp, &name));
    if written.is_err() {
        let _ = dir.remove_file(&temp);
    }
    written
}

/// Renames the finished file `temp` over `name` in `dir`, with the permissions of the file it replaces (never those of
/// what a link there leads to).
fn put_over(dir: &Dir, temp: &str, name: &str) -> Result<()> {
    if let Ok(meta) = dir.symlink_metadata(name)
        && meta.is_file()
    {
        dir.set_permissions(temp, meta.permissions())?;
    }
    Ok(dir.rename(temp, dir, name)?)
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `edit {path, old, new, replaceAll?}`: replaces the one match of `old` (or every one), refusing an ambiguous one.
pub fn edit(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    let at = fence.place_to_change(args, "path")?;
    let (old, new) = (text(args, "old")?, text(args, "new")?);
    if old.is_empty() || old == new {
        return Err(anyhow!("`old` must be nonempty and differ from `new`").into());
    }
    let target = shown(&at.path);
    let content = opened::file(&at.path).and_then(|f| Ok(std::io::read_to_string(f)?));
    let content = content.with_context(|| format!("no text file {target}"))?;
    let all = args["replaceAll"] == true;
    let changed = match content.matches(&old).count() {
        0 => return Err(anyhow!("`old` isn't in {target}").into()),
        1 => (content.replacen(&old, &new, 1), 1),
        n if all => (content.replace(&old, &new), n),
        n => return Err(anyhow!("`old` is in {target} {n} times: add context, or pass replaceAll").into()),
    };
    replace(&at.path, changed.0.as_bytes())?;
    Ok(Answer::of(json!({"replaced": changed.1}), target))
}

/// What is under `root`, whatever fence holds it: `.gitignore` respected, `.git` and links not followed.
fn walker(root: &Path, glob: Option<&str>) -> Result<ignore::Walk> {
    let mut builder = ignore::WalkBuilder::new(root);
    builder.follow_links(false).hidden(false).git_ignore(true).require_git(false);
    builder.filter_entry(|e| e.file_name() != ".git");
    if let Some(glob) = glob {
        let mut over = ignore::overrides::OverrideBuilder::new(root);
        over.add(glob).with_context(|| format!("`{glob}` isn't a glob"))?;
        builder.overrides(over.build()?);
    }
    Ok(builder.build())
}

/// The files under `root` still inside `folder`, for a search: what can't be read is passed over.
fn walk<'f>(
    fence: &'f Fence,
    folder: &'f Path,
    root: &Path,
    glob: Option<&str>,
) -> Result<impl Iterator<Item = PathBuf> + 'f> {
    Ok(walker(root, glob)?
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .map(ignore::DirEntry::into_path)
        .filter(move |p| fence.keeps(folder, p)))
}

/// `glob {pattern, path}`: matching files, newest first.
pub fn glob(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    let at = fence.place(args, "path")?;
    let pattern = text(args, "pattern")?;
    let mut found: Vec<(SystemTime, PathBuf)> = walk(fence, &at.folder, &at.path, Some(&pattern))?
        .take(FOUND_MAX * 10)
        .map(|p| (std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), p))
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    let more = found.len() > FOUND_MAX;
    let paths: Vec<String> = found.into_iter().take(FOUND_MAX).map(|(_, p)| shown(&p)).collect();
    Ok(Answer::of(json!({"paths": paths, "more": more}), format!("{} {pattern}", at.path.display())))
}

/// How a grep answers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GrepMode {
    Files,
    Content,
    Count,
}

impl GrepMode {
    fn of(args: &Value) -> Result<Self> {
        match args["mode"].as_str().unwrap_or("files") {
            "files" => Ok(Self::Files),
            "content" => Ok(Self::Content),
            "count" => Ok(Self::Count),
            other => bail!("`mode` is files, content or count, not {other}"),
        }
    }
}

/// `grep {pattern, path, glob?, context?, mode?: files|content|count, ignoreCase?}`: a regex search, ripgrep-style.
pub fn grep(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    let at = fence.place(args, "path")?;
    let pattern = text(args, "pattern")?;
    let regex = regex::RegexBuilder::new(&pattern)
        .case_insensitive(args["ignoreCase"] == true)
        .build()
        .with_context(|| format!("`{pattern}` isn't a regex"))?;
    let mode = GrepMode::of(args)?;
    let context = args["context"].as_u64().and_then(|c| usize::try_from(c.min(20)).ok()).unwrap_or(0);
    let files: Box<dyn Iterator<Item = PathBuf>> = if at.path.is_file() {
        Box::new(std::iter::once(at.path.clone()))
    } else {
        Box::new(walk(fence, &at.folder, &at.path, args["glob"].as_str())?)
    };
    let (mut out, mut more) = (String::new(), false);
    for file in files {
        if out.len() > GREP_MAX {
            more = true;
            break;
        }
        if std::fs::metadata(&file).map_or(true, |m| m.len() > GREP_FILE_MAX) {
            continue;
        }
        let real = paths::real(&file);
        if !real.starts_with(&at.folder) || !fence.keeps(&at.folder, &real) {
            continue;
        }
        let Ok(content) = opened::file(&real).and_then(|f| Ok(std::io::read_to_string(f)?)) else { continue };
        let lines: Vec<&str> = content.lines().collect();
        let hits: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| regex.is_match(l)).map(|(i, _)| i).collect();
        if hits.is_empty() {
            continue;
        }
        let name = file.to_string_lossy();
        match mode {
            GrepMode::Files => {
                let _ = writeln!(out, "{name}");
            }
            GrepMode::Count => {
                let _ = writeln!(out, "{name}:{}", hits.len());
            }
            GrepMode::Content => {
                if !add_matches(&mut out, &name, &lines, &hits, context) {
                    more = true;
                    break;
                }
            }
        }
    }
    Ok(Answer::of(json!({"found": out, "more": more}), format!("{} {pattern}", at.path.display())))
}

/// Adds the lines at `hits`, with `context` lines around each, to `out`; false once [`GREP_MAX`] left some out.
fn add_matches(out: &mut String, name: &str, lines: &[&str], hits: &[usize], context: usize) -> bool {
    let mut next = 0;
    for &hit in hits {
        let from = hit.saturating_sub(context).max(next);
        next = (hit + context + 1).min(lines.len());
        for (i, line) in lines.iter().enumerate().take(next).skip(from) {
            if out.len() > GREP_MAX {
                return false;
            }
            let line: String = line.chars().take(LINE_MAX).collect();
            let _ = writeln!(out, "{name}:{}:{line}", i + 1);
        }
    }
    true
}

/// `browse {path?}`: the folders in a granted folder, to pick one; with no path, the granted folders themselves.
pub fn browse(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    if args["path"].as_str().is_none_or(|p| p.trim().is_empty()) {
        return Ok(Answer::of(json!({"folders": fence.grant.folders}), ""));
    }
    let at = fence.place(args, "path")?;
    let folders: Vec<String> = entries(fence, &at)?
        .into_iter()
        .filter(|e| e["folder"] == true)
        .filter_map(|e| e["name"].as_str().map(|n| shown(&at.path.join(n))))
        .collect();
    Ok(Answer::of(json!({"folders": folders}), shown(&at.path)))
}

/// `path` relative to `root`, with `/` on every OS.
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

/// What a copy of `root` leaves out, though the fence lets it be read: git-ignored entries, `.git` and links, which are
/// those in the folders it has `seen` that it didn't come by.
fn left_out(fence: &Fence, folder: &Path, root: &Path, seen: &HashSet<PathBuf>) -> Result<Vec<String>> {
    let mut left = Vec::new();
    for dir in seen.iter().filter(|p| p.is_dir()) {
        for entry in std::fs::read_dir(dir).with_context(|| format!("can't read {}", shown(dir)))? {
            let entry = entry?;
            let path = entry.path();
            // A link out of the folder is named too (nothing behind it was read), but not one to a private place.
            let named = if entry.file_type()?.is_symlink() { !fence.hides(&path) } else { fence.keeps(folder, &path) };
            if named && !seen.contains(&path) {
                left.push(relative(root, &path));
            }
        }
    }
    left.sort();
    Ok(left)
}

/// `list {path}`: every file under a folder (or the file itself) with its size, relative to it, for a copy, and how
/// many entries it leaves out, the first of them by name. What can't be read fails it, so a copy never passes for whole
/// when it isn't.
pub fn list(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    let at = fence.place(args, "path")?;
    let target = shown(&at.path);
    if at.path.is_file() {
        let size = std::fs::metadata(&at.path)?.len();
        return Ok(Answer::of(json!({"folder": false, "files": [{"path": "", "size": size}]}), target));
    }
    let (mut files, mut total, mut seen) = (Vec::new(), 0u64, HashSet::new());
    for entry in walker(&at.path, None)? {
        let entry = entry.with_context(|| format!("can't read all of {target}"))?;
        if entry.path_is_symlink() {
            continue;
        }
        let is_file = entry.file_type().is_some_and(|t| t.is_file());
        let path = entry.into_path();
        // A private folder isn't seen, so nothing in it is named either.
        if !fence.keeps(&at.folder, &path) {
            continue;
        }
        seen.insert(path.clone());
        if !is_file {
            continue;
        }
        let size = std::fs::metadata(&path).with_context(|| format!("can't read {}", shown(&path)))?.len();
        total += size;
        if files.len() >= COPY_FILES || total > COPY_MAX {
            return Err(anyhow!("{target} holds more than a copy moves (20,000 files, 2 GiB): copy less").into());
        }
        files.push(json!({"path": relative(&at.path, &path), "size": size}));
    }
    let mut left = left_out(fence, &at.folder, &at.path, &seen)?;
    let count = left.len();
    left.truncate(LEFT_OUT_NAMED);
    Ok(Answer::of(json!({"folder": true, "files": files, "leftOut": {"count": count, "first": left}}), target))
}

/// `get {path}`: a whole file as the call's data, for a copy.
pub fn get(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    let at = fence.place(args, "path")?;
    let size = std::fs::metadata(&at.path)?.len();
    if size > COPY_MAX {
        return Err(anyhow!("{} is larger than a copy moves (2 GiB)", at.path.display()).into());
    }
    let target = shown(&at.path);
    Ok(Answer { result: json!({"size": size}), data: Data::File(at.path), target })
}

/// `put {path, transfer, offset, data, last?, abort?}`: a piece (base64) of a file copied here, written beside it in
/// the copy's own partial file (`transfer`, its id, so two copies to one file never mix); the last piece renames it
/// over the file, `abort` drops it.
pub fn put(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    let at = fence.place_to_change(args, "path")?;
    let parent = at.path.parent().context("a file needs a folder")?;
    let transfer = uuid::Uuid::parse_str(&text(args, "transfer")?).context("`transfer` is the copy's id")?;
    // Named by the copy alone, so a long file name never makes it too long for the file system.
    let partial = format!(".{}.{PARTIAL}", transfer.simple());
    let target = shown(&at.path);
    if args["abort"] == true {
        if parent.is_dir() {
            let _ = opened::folder(parent)?.remove_file(&partial);
        }
        return Ok(Answer::of(json!({}), target));
    }
    let data = base64::engine::general_purpose::STANDARD.decode(text(args, "data")?).context("`data` is base64")?;
    if data.len() > PIECE {
        return Err(anyhow!("a piece is at most {PIECE} bytes").into());
    }
    let offset = args["offset"].as_u64().unwrap_or(0);
    let dir = opened::folder(parent)?;
    let mut file = if offset == 0 {
        // Never through a link left in its place: removed (not followed), then made new.
        let _ = dir.remove_file(&partial);
        dir.open_with(&partial, OpenOptions::new().write(true).create_new(true))?.into_std()
    } else {
        // Never through a link, only a plain file.
        let file = opened::plain(&dir, Path::new(&partial), OpenOptions::new().write(true))
            .context("the copy's first piece is missing")?;
        if file.metadata()?.len() != offset {
            let _ = dir.remove_file(&partial);
            return Err(anyhow!("a piece came out of order; copy again").into());
        }
        file
    };
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(&data)?;
    let at_now = offset + data.len() as u64;
    if at_now > COPY_MAX {
        let _ = dir.remove_file(&partial);
        return Err(anyhow!("a copy moves at most 2 GiB").into());
    }
    if args["last"] == true {
        drop(file);
        put_over(&dir, &partial, &file_name(&at.path))?;
    }
    Ok(Answer::of(json!({"at": at_now}), target))
}

#[cfg(test)]
mod tests;
