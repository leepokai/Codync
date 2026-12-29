//! What is written here for another computer's group: by the user in an app, or by a bot of this computer from its own
//! chat. It goes to the owner, which has the group ([`super::posting`]). While that one is away it waits in the group's
//! row, in order, where the user can take it back. Each has an id, so one whose answer got lost adds nothing twice.

use super::files::{self, Named};
use super::{Op, ask, reading};
use crate::LockExt;
use crate::agent::bot::{RecallAsk, RecallRefused, Recalled};
use crate::analytics::{self, GroupPost, Recall};
use crate::chat::replies;
use crate::chat::uploads;
use crate::chat::work::level;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, GroupOwner, Lane};
use anyhow::{Result, anyhow, ensure};
use codync_network::{Access, CallError};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Mutex as Line;

/// How long the user waits for the owner before their message waits instead.
const SOON: Duration = Duration::from_secs(5);
/// The longest message, in bytes: a call holds little more.
const MAX_TEXT: usize = 100_000;
/// The field of a message that has yet to reach the computer it names, and where it stands once that one refused it.
pub const WAITS_FOR: &str = "waitsFor";
pub const AFTER: &str = "after";

/// What is on its way to the groups of other computers.
#[derive(Default)]
pub struct Posts {
    /// By the group's row.
    lines: Mutex<HashMap<String, Arc<Lines>>>,
    /// Those a call carries now, which can't be taken back.
    going: Mutex<HashSet<String>>,
}

/// One at a time for each group, so they come in order.
#[derive(Default)]
struct Lines {
    /// Those being written, each until the owner has it or it waits.
    written: Line<()>,
    /// Those a call carries. Who writes one never waits for all that goes here: theirs waits behind it.
    carried: Line<()>,
}

impl Posts {
    fn lines(&self, row: &str) -> Arc<Lines> {
        self.lines.locked().entry(row.to_owned()).or_default().clone()
    }
}

/// How a message went.
pub enum Sent {
    /// The owner has it: the message as the group's row shows it.
    There(Entry),
    /// It waits for the owner.
    Waits(Entry),
}

/// The user's message for the group `row`: `data` as a message of a chat here is kept.
pub async fn send(hub: &Arc<Hub>, row: &BotConfig, data: Value) -> Result<Entry> {
    let text = data["text"].as_str().unwrap_or_default();
    // Commands are for the computer that has the group, which takes none from another.
    ensure!(crate::chat::side::parse(text).is_none(), "/side works on the computer that has the group");
    match write(hub, row, EntryKind::User, data).await? {
        Sent::There(entry) | Sent::Waits(entry) => Ok(entry),
    }
}

/// What `bot`, a member here, says in the group `row` from elsewhere, held to `held`.
pub async fn says(hub: &Arc<Hub>, row: &BotConfig, bot: &str, text: &str, held: Access) -> Result<Sent> {
    write(hub, row, EntryKind::Agent, of_bot(bot, text, held, &uuid::Uuid::new_v4().to_string())).await
}

/// `bot` ended a turn of the group `row` after its owner stopped waiting for it: the group hears `text` now, its answer or
/// why it has none (`failed`).
pub fn late(hub: &Hub, row: &str, bot: &str, id: &str, text: &str, held: Access, failed: bool) {
    let Some(hub) = hub.me() else { return };
    let Some((row, owner)) = reading::row(&hub, row) else { return };
    let mut data = of_bot(bot, text, held, id);
    (data["late"], data["failed"]) = (true.into(), failed.into());
    match wait(&hub, &row, &owner, EntryKind::Agent, data) {
        Ok(_) => deliver(&hub, &row.id),
        Err(error) => crate::analytics::errors::host_error!(&hub, "couldn't keep a late answer", error: &error),
    }
}

fn of_bot(bot: &str, text: &str, held: Access, id: &str) -> Value {
    let mut data = json!({"text": text, "final": true, "author": bot, "clientNonce": id});
    if held.is_ceiling() {
        level::stamp(&mut data, held);
    }
    data
}

/// Hands `data` to the owner now, or keeps it until that one can be reached.
async fn write(hub: &Arc<Hub>, row: &BotConfig, kind: EntryKind, mut data: Value) -> Result<Sent> {
    let owner = row.owned_by.as_ref().ok_or_else(|| anyhow!("that group is this computer's own"))?;
    let length = data["text"].as_str().unwrap_or_default().len();
    ensure!(length <= MAX_TEXT, "a message to another computer's group is at most {MAX_TEXT} bytes");
    let lines = hub.group_posts.lines(&row.id);
    let _mine = lines.written.lock().await;
    match data["clientNonce"].as_str().filter(|id| !id.is_empty()) {
        // Sent again while the first was on its way.
        Some(id) if let Some(first) = hub.store.find_by_nonce(&row.id, id) => return Ok(Sent::Waits(first)),
        Some(_) => {}
        None => data["clientNonce"] = uuid::Uuid::new_v4().to_string().into(),
    }
    // Behind what waits. Files are fetched from here, which takes a while.
    if files_in(&data).is_empty()
        && let Ok(_carries) = lines.carried.try_lock()
        && reading::is_here(hub, &row.id)
        && hub.store.unsent(&row.id)?.is_empty()
    {
        match tokio::time::timeout(SOON, post(hub, row, owner, kind, &data, None)).await {
            Ok(Ok(there)) => {
                analytics::group_remote_post(hub, kind, GroupPost::Delivered);
                return Ok(Sent::There(there));
            }
            Ok(Err(CallError::Away(_) | CallError::Lost(_))) | Err(_) => {}
            Ok(Err(refused)) => {
                analytics::group_remote_post(hub, kind, GroupPost::Refused);
                return Err(anyhow!("{refused}"));
            }
        }
    }
    let waits = wait(hub, row, owner, kind, data)?;
    analytics::group_remote_post(hub, kind, GroupPost::Queued);
    if reading::is_here(hub, &row.id) {
        deliver(hub, &row.id);
    }
    Ok(Sent::Waits(waits))
}

/// Keeps `data` in the group's row until its owner has it.
fn wait(hub: &Hub, row: &BotConfig, owner: &GroupOwner, kind: EntryKind, mut data: Value) -> Result<Entry> {
    (data["status"], data[WAITS_FOR]) = ("queued".into(), owner.computer.as_str().into());
    let turn = hub.store.max_turn(&row.id) + 1;
    let entry = hub.add_entry(&Lane::main(&row.id), kind, turn, &data);
    let entry = entry.ok_or_else(|| anyhow!("couldn't save the message"))?;
    hub.emit_bot(&row.id);
    Ok(entry)
}

/// Hands on what waits in the group's row, oldest first, until its owner is away again.
pub fn deliver(hub: &Arc<Hub>, row: &str) {
    let (hub, row) = (hub.clone(), row.to_owned());
    tokio::spawn(async move {
        let lines = hub.group_posts.lines(&row);
        let _carries = lines.carried.lock().await;
        if let Err(error) = hand_on(&hub, &row).await {
            tracing::warn!(error = format!("{error:#}"), "couldn't hand on what waits for a group elsewhere");
        }
    });
}

async fn hand_on(hub: &Hub, id: &str) -> Result<()> {
    for waiting in hub.store.unsent(id)? {
        let Some((row, owner)) = reading::row(hub, id) else { return Ok(()) };
        {
            let mut going = hub.group_posts.going.locked();
            // Taken back meanwhile.
            if !waits(hub, &waiting) {
                continue;
            }
            going.insert(waiting.id.clone());
        }
        let kind = kind_of(&waiting);
        let went = post(hub, &row, &owner, kind, &waiting.data, Some(&waiting.id)).await;
        let outcome = match went {
            // The next time its owner answers ([`reading`]).
            Err(CallError::Away(_) | CallError::Lost(_)) => None,
            Err(refused) => {
                let mut data = waiting.data.clone();
                (data["status"], data["error"]) = ("failed".into(), refused.to_string().into());
                data[AFTER] = reading::newest(hub, id).into();
                hub.set_entry(&waiting.id, &data);
                Some(GroupPost::Refused)
            }
            Ok(_) => {
                take_out(hub, &waiting, false);
                Some(GroupPost::Delivered)
            }
        };
        hub.group_posts.going.locked().remove(&waiting.id);
        let Some(outcome) = outcome else { return Ok(()) };
        analytics::group_remote_post(hub, kind, outcome);
        hub.emit_bot(id);
    }
    Ok(())
}

/// Whose words `entry` is, a message that waits: the user's or a bot's.
fn kind_of(entry: &Entry) -> EntryKind {
    if entry.kind == EntryKind::User.as_str() { EntryKind::User } else { EntryKind::Agent }
}

/// Whether `entry` waits still.
fn waits(hub: &Hub, entry: &Entry) -> bool {
    hub.store.entry(&entry.id).is_some_and(|now| now.data["status"] == "queued" && now.data["removed"] != true)
}

/// `entry` isn't the row's any more, nor are the user's files in it, unless they come back `to_edit`.
fn take_out(hub: &Hub, entry: &Entry, to_edit: bool) {
    let mut data = entry.data.clone();
    (data["status"], data["removed"]) = ("cancelled".into(), true.into());
    if to_edit {
        // When its files may go, unless a message sent again names them (`agent::bot::recall::sweep`).
        data["recalled"] = crate::store::now_ms().into();
    }
    hub.set_entry(&entry.id, &data);
    if to_edit {
        return;
    }
    let root = uploads::data_root(&entry.bot_id);
    for file in Named::of(&entry.data["attachments"]) {
        if let Err(error) = uploads::remove(&root, &file.id) {
            tracing::warn!(error = format!("{error:#}"), "couldn't delete a file that went to a group elsewhere");
        }
    }
}

/// The files of the message `data`: the user's, or a bot's.
fn files_in(data: &Value) -> Vec<Named> {
    let mut all = Named::of(&data["attachments"]);
    all.extend(Named::of(&data["files"]));
    all
}

/// The bot of the chat `turn` shared a file in `entry` on a page of its here. Where that page is with a group of another
/// computer, the file is for that group, as one shared in a group here is.
pub fn shares(hub: &Arc<Hub>, turn: &str, entry: &Entry) {
    let Some(row) = files::row_on(&hub.store, &entry.bot_id) else { return };
    let (Some(owner), Some(bot)) = (&row.owned_by, entry.data["author"].as_str()) else { return };
    let held = crate::chat::team::conversation::carries(hub, turn).strictest();
    let mut data = of_bot(bot, entry.data["text"].as_str().unwrap_or_default(), held, &entry.id);
    (data["files"], data["voiceNote"]) = (entry.data["files"].clone(), entry.data["voiceNote"].clone());
    match wait(hub, &row, owner, EntryKind::Agent, data) {
        Ok(_) => deliver(hub, &row.id),
        Err(error) => crate::analytics::errors::host_error!(hub, "couldn't share a file with a group", error: &error),
    }
}

/// Whether a file `bot` shared with the group `row` is still on its way there: its answer comes after it.
pub fn is_sharing(hub: &Hub, row: &str, bot: &str) -> bool {
    let waits = hub.store.unsent(row).unwrap_or_default();
    waits.iter().any(|entry| entry.data["author"] == bot && entry.data["files"].is_array())
}

/// Gives the owner of `row` the message `data`, which waits here as `waits`, and shows what became of it there.
async fn post(
    hub: &Hub,
    row: &BotConfig,
    owner: &GroupOwner,
    kind: EntryKind,
    data: &Value,
    waits: Option<&str>,
) -> Result<Entry, CallError> {
    let quoted = &data["replyTo"];
    let args = json!({
        "group": owner.group,
        "id": data["clientNonce"],
        "bot": if kind == EntryKind::User { &Value::Null } else { &data["author"] },
        "text": data["text"],
        "pasted": data["pasted"],
        "quote": quoted["id"].as_str().and_then(|id| reading::theirs(&row.id, id)),
        "part": if quoted["part"] == true { &quoted["text"] } else { &Value::Null },
        "level": level::of(data),
        "late": data["late"] == true,
        "failed": data["failed"] == true,
        "files": files_in(data),
        "waits": waits,
        "voice": data["voiceNote"] == true,
    });
    let answer = ask(hub, owner, Op::Post, args).await?;
    reading::has(hub, row, owner, &answer["message"]).ok_or_else(|| CallError::Failed(UNREADABLE.to_owned()))
}

const UNREADABLE: &str = "this computer can't read the answer: update Codync on both";

/// The quote of message `id` of the group `row`, or of the words `part` of it, as a message here keeps it.
pub async fn quote(hub: &Hub, row: &BotConfig, id: &str, part: Option<&str>) -> Result<Value> {
    let said = reading::message(hub, row, id).await?;
    let by = if said.kind == EntryKind::User.as_str() { "user" } else { said.data["author"].as_str().unwrap_or("") };
    let part = part.map(str::trim).filter(|part| !part.is_empty());
    let mut quote = replies::quote_of(id, by, said.data["text"].as_str().unwrap_or_default());
    if let Some(part) = part {
        (quote["text"], quote["part"]) = (replies::part_of(part).into(), true.into());
    }
    Ok(quote)
}

/// The user takes back message `id` of the group `row`, which waits or was refused; `recalled`: into their message box.
pub fn take_back(hub: &Hub, row: &str, id: &str, recalled: Option<RecallAsk>) -> Result<Recalled, RecallRefused> {
    let took = take(hub, row, id, recalled.is_some());
    match (&took, recalled) {
        (Ok(taken), Some(ask)) => {
            let files = taken.data["attachments"].as_array().map_or(0, Vec::len);
            analytics::queued_message_recalled(hub, Recall::Recalled, files, false, ask);
        }
        (Ok(taken), None) => {
            analytics::group_remote_post(hub, kind_of(taken), GroupPost::Deleted);
        }
        (Err(refused), Some(ask)) => analytics::queued_message_recalled(hub, Recall::from(*refused), 0, false, ask),
        (Err(_), None) => {}
    }
    took.map(|taken| Recalled::merged([&taken.data]))
}

/// Takes it out, a bot's too unless it is `to_edit`.
fn take(hub: &Hub, row: &str, id: &str, to_edit: bool) -> Result<Entry, RecallRefused> {
    let going = hub.group_posts.going.locked();
    let entry = hub.store.entry(id).filter(|entry| entry.bot_id == row && entry.data["removed"] != true);
    let entry = entry.filter(|entry| !to_edit || entry.kind == EntryKind::User.as_str());
    let entry = entry.ok_or(RecallRefused::Gone)?;
    if going.contains(id) {
        return Err(RecallRefused::Sending);
    }
    if !matches!(entry.data["status"].as_str(), Some("queued" | "failed")) {
        return Err(RecallRefused::Gone);
    }
    take_out(hub, &entry, to_edit);
    drop(going);
    hub.emit_bot(row);
    Ok(entry)
}

/// What the user does in the group beside writing.
pub enum Act<'a> {
    Stop,
    React {
        message: &'a str,
        emoji: &'a str,
    },
    /// The group, or a bot of its, is gone from this computer.
    Left,
}

/// Does `act` in the group `row`, where its owner has it: nothing of this waits for one that is away. The message it
/// changed.
pub async fn act(hub: &Hub, row: &BotConfig, act: Act<'_>) -> Result<Option<Entry>> {
    let owner = row.owned_by.as_ref().ok_or_else(|| anyhow!("that group is this computer's own"))?;
    let mut args = match act {
        Act::Stop => json!({"act": "stop"}),
        Act::Left => json!({"act": "left"}),
        Act::React { message, emoji } => {
            let id = reading::theirs(&row.id, message).ok_or_else(|| anyhow!("only chat messages take reactions"))?;
            json!({"act": "react", "message": id, "emoji": emoji})
        }
    };
    args["group"] = owner.group.as_str().into();
    let answer = ask(hub, owner, Op::Act, args).await.map_err(|error| anyhow!("{error}"))?;
    Ok(reading::has(hub, row, owner, &answer["message"]))
}

/// The group `row`, or one of the bots here in it, is gone from this computer: its owner looks who is left.
pub fn left(hub: &Hub, row: &BotConfig) {
    let (Some(hub), true) = (hub.me(), row.owned_by.is_some()) else { return };
    let row = row.clone();
    tokio::spawn(async move {
        if let Err(error) = act(&hub, &row, Act::Left).await {
            tracing::info!(error = format!("{error:#}"), "couldn't tell a group's computer that a bot left it");
        }
    });
}
