//! The files of a group across computers. Whoever has one hands it out in pieces, to the one computer it is for: the
//! owner what is in its group, and a computer whose bots take part what the user or its bot is just sending there. Each
//! is asked for by what it is in the chat, never by a path.

use super::telling::{shared, told};
use super::{Caller, Op, There, row_of, rows, side_id};
use crate::chat::files::{self, CHUNK_SIZE, SharedFile, Snapshot};
use crate::chat::team::conversation;
use crate::chat::uploads;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, Store};
use anyhow::{Context, Result, anyhow, ensure};
use codync_network::CallError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use tokio::sync::Mutex;

/// The most files one message brings.
pub const MOST: usize = 50;

/// One at a time comes here, so none is written twice at once.
pub(super) static FETCHING: Mutex<()> = Mutex::const_new(());

/// A file of a message, as the chat names it.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Named {
    pub id: String,
    pub name: String,
    pub size: u64,
}

impl Named {
    /// Those of a message's `attachments` or `files`.
    pub fn of(files: &Value) -> Vec<Self> {
        let all = files.as_array().into_iter().flatten();
        all.filter_map(|file| Self::deserialize(file).ok()).collect()
    }

    /// Where it is under `root`, once all of it is.
    pub fn at(&self, root: &Path) -> Option<PathBuf> {
        let (path, meta) = uploads::resolve(root, &self.id).ok()?;
        (meta["size"] == self.size).then_some(path)
    }
}

/// Which file a call is for.
#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum Which<'a> {
    /// One the user sent.
    Upload(&'a str),
    /// One a bot shared in `message`.
    Shared { message: &'a str, file: &'a str },
}

/// A piece of a file that `caller` may have: `{size}` of all of it, and its bytes.
pub(super) async fn piece(hub: &Hub, caller: &Caller, args: &Value) -> Result<(Value, Vec<u8>)> {
    #[derive(Deserialize)]
    struct Asked<'a> {
        group: String,
        #[serde(borrow)]
        file: Which<'a>,
        offset: u64,
    }
    let asked = Asked::deserialize(args).context("this computer can't read that call")?;
    let gone = || anyhow!("no such file");
    let place = match shared(hub, caller, &asked.group) {
        Some(group) => in_group(hub, caller, &group, asked.file)?,
        None => {
            on_its_way(&hub.store, &row_of(&hub.store, &caller.owner(&asked.group))?.ok_or_else(gone)?, asked.file)?
        }
    };
    let (place, offset) = (place.ok_or_else(gone)?, asked.offset);
    let (data, size) = tokio::task::spawn_blocking(move || place.read(offset)).await??;
    Ok((json!({"size": size}), data))
}

/// Where a file is on this computer.
enum Place {
    Upload(PathBuf, String),
    Shared(PathBuf, SharedFile),
}

impl Place {
    fn read(&self, offset: u64) -> Result<(Vec<u8>, u64)> {
        match self {
            Self::Upload(root, id) => uploads::read(root, id, offset, CHUNK_SIZE),
            Self::Shared(root, meta) => Ok((files::read(root, meta, offset)?, meta.size)),
        }
    }
}

/// A file of this computer's `group`, in a message `caller` reads: none that waits in a message box here, or was taken
/// back.
fn in_group(hub: &Hub, caller: &Caller, group: &BotConfig, which: Which<'_>) -> Result<Option<Place>> {
    let reads = |entry: &Entry| told(hub, group, caller, entry).is_some_and(|told| told["gone"] != true);
    Ok(match which {
        Which::Upload(id) => {
            let named = hub.store.with_upload(&group.id, id)?;
            named.iter().any(reads).then(|| Place::Upload(uploads::root(group), id.to_owned()))
        }
        Which::Shared { message, file } => {
            let entry = hub.store.entry(message).filter(|entry| entry.bot_id == group.id && reads(entry));
            entry.and_then(|entry| Some(Place::Shared(root_of(&hub.store, &entry)?, file_of(&entry, file)?)))
        }
    })
}

/// One that the user or a bot here sends to the group of `row`, whose owner calls.
fn on_its_way(store: &Store, row: &BotConfig, which: Which<'_>) -> Result<Option<Place>> {
    let waits = store.unsent(&row.id)?;
    Ok(match which {
        Which::Upload(id) => {
            let sent = |entry: &Entry| Named::of(&entry.data["attachments"]).iter().any(|file| file.id == id);
            waits.iter().any(sent).then(|| Place::Upload(uploads::root(row), id.to_owned()))
        }
        Which::Shared { message, file } => {
            // It waits in the row as the bot shared it.
            let entry = waits.iter().find(|entry| entry.id == message);
            entry.and_then(|entry| Some(Place::Shared(root_of(store, entry)?, file_of(entry, file)?)))
        }
    })
}

/// The file `id` that a bot shared in `entry`.
fn file_of(entry: &Entry, id: &str) -> Option<SharedFile> {
    let meta = entry.data["files"].as_array()?.iter().find(|file| file["id"] == id)?;
    SharedFile::deserialize(meta).ok()
}

/// Where what a bot shared in `entry` is kept: with that bot, or with the group for a bot of another computer.
pub fn root_of(store: &Store, entry: &Entry) -> Option<PathBuf> {
    let author = entry.data["author"].as_str()?;
    if author.contains('@') {
        return Some(files::root(&entry.bot_id));
    }
    store.bot(author).ok().flatten().filter(|row| !row.deleted).map(|_| files::root(author))
}

/// A piece of the file from `offset`, from the computer `there` that has it, and the size of all of it.
pub async fn get<'a>(
    hub: &Hub,
    there: impl Into<There<'a>>,
    group: &str,
    which: Which<'_>,
    offset: u64,
) -> Result<(Vec<u8>, u64), CallError> {
    let args = json!({"group": group, "file": which, "offset": offset});
    let (answer, data) = super::call(hub, there.into(), Op::File, args).await?;
    let size = answer["size"].as_u64().ok_or_else(|| CallError::Failed("the answer has no size".to_owned()))?;
    Ok((data, size))
}

/// Brings `file` here, as an upload under `root`, unless it is there already.
pub(super) async fn fetch(
    hub: &Hub,
    there: There<'_>,
    group: &str,
    file: &Named,
    which: Which<'_>,
    root: &Path,
) -> Result<()> {
    let _one = FETCHING.lock().await;
    if file.at(root).is_some() {
        return Ok(());
    }
    ensure!(file.size <= uploads::MAX_FILE, "{} is too large", file.name);
    // What came of it before may be of another file with that id, or half of it.
    let (under, id) = (root.to_owned(), file.id.clone());
    let _ = tokio::task::spawn_blocking(move || uploads::remove(&under, &id)).await?;
    let mut offset = 0;
    loop {
        let (data, size) = get(hub, there, group, which, offset).await?;
        let end = offset + data.len() as u64;
        ensure!(size == file.size && (end == size || !data.is_empty()), "{} came damaged", file.name);
        let (root, id, name) = (root.to_owned(), file.id.clone(), file.name.clone());
        let write = move || uploads::append(&root, &id, &name, offset, &data, end == size);
        tokio::task::spawn_blocking(write).await??;
        if end == size {
            return Ok(());
        }
        offset = end;
    }
}

/// A file that came from another computer for a message of a group here, as an upload of the group's. It goes again
/// unless that message is there.
pub(super) struct Arrived {
    root: PathBuf,
    id: String,
    kept: bool,
}

impl Arrived {
    pub fn commit(&mut self) {
        self.kept = true;
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

impl Drop for Arrived {
    fn drop(&mut self) {
        if !self.kept
            && let Err(error) = uploads::remove(&self.root, &self.id)
            // Nothing of it came.
            && self.root.join(&self.id).exists()
        {
            tracing::warn!(error = format!("{error:#}"), "couldn't delete a file that came for a group");
        }
    }
}

/// Brings `file` from the computer `there` for a message of `group`, called `name`. Its id here is new: the one it has
/// there says nothing of what is here.
pub(super) async fn arrive(
    hub: &Hub,
    there: There<'_>,
    group: &BotConfig,
    file: &Named,
    which: Which<'_>,
    name: &str,
) -> Result<Arrived> {
    let own = Named { id: uuid::Uuid::new_v4().to_string(), name: name.to_owned(), size: file.size };
    let came = Arrived { root: uploads::root(group), id: own.id.clone(), kept: false };
    fetch(hub, there, &group.id, &own, which, &came.root).await?;
    Ok(came)
}

/// Brings the files a bot of the computer `there` shared in `message`, for `group` to keep, which has no bot here to keep
/// them with.
pub(super) async fn keep(
    hub: &Hub,
    there: There<'_>,
    group: &BotConfig,
    message: &str,
    sent: &[Named],
) -> Result<Vec<Snapshot>> {
    // On its way: what it is called may be no name of an upload.
    const COMES_AS: &str = "file";
    let mut kept = Vec::new();
    for file in sent {
        let (root, name) = (files::root(&group.id), files::name(&file.name)?);
        let which = Which::Shared { message, file: &file.id };
        let came = arrive(hub, there, group, file, which, COMES_AS).await?;
        let keeps = move || {
            let folder = came.root.join(came.id());
            files::snapshot(&root, &folder, COMES_AS, Some(&name), &AtomicBool::new(false), None)
        };
        kept.push(tokio::task::spawn_blocking(keeps).await??);
    }
    Ok(kept)
}

/// Where `bot` finds the files of the group with row `row`: in its own folder, so it may read them as it reads those sent
/// to its own chat.
pub fn for_bot(bot: &BotConfig, row: &str) -> PathBuf {
    uploads::root(bot).join(row)
}

/// `bot` is out of the group with row `row`: what it was given to read there goes.
pub fn forget(bot: &BotConfig, row: &str) {
    let folder = for_bot(bot, row);
    if let Err(error) = std::fs::remove_dir_all(folder)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't delete the files of a group elsewhere");
    }
}

/// The row whose group talks with a bot here on the page `page`.
pub fn row_on(store: &Store, page: &str) -> Option<BotConfig> {
    let page = conversation::get(store, page)?;
    let peer = page.conversation.as_ref()?.peer.as_ref()?;
    rows(store).ok()?.into_iter().find(|row| side_id(&row.id) == peer.id)
}
