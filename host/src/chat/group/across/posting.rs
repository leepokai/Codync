//! What another of the user's computers writes in a group of this one, and does there: the user in its apps, and its bots
//! that take part ([`super::writing`]). It is held to what this computer's rules let that one do, and never counts as
//! typed here: it runs no command and answers no card that waits here, which that computer doesn't show either.

use super::files::{self, Arrived, Named, Which};
use super::telling::{shared, told};
use super::{AGENT, Caller, done, members, read};
use crate::LockExt;
use crate::access::stricter;
use crate::agent::bot::NoticeStyle;
use crate::analytics::{self, GroupTurned};
use crate::chat::files::{SharedFile, Snapshot};
use crate::chat::rounds;
use crate::chat::team::conversation;
use crate::chat::uploads;
use crate::hub::Hub;
use crate::remote_work::requests::visible;
use crate::store::rounds::Levels;
use crate::store::{BotConfig, Entry, EntryKind, Invited, Lane, PeerRule, RemoteMember};
use anyhow::{Context, Result, anyhow, ensure};
use codync_agent::acp;
use codync_network::Access;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The longest id of a message, which the computer it was written on makes.
const MAX_ID: usize = 128;
/// The most of another computer's words on why its bot failed that the group shows.
const WHY_BYTES: usize = 500;

/// One message at a time, so one that is sent again finds the first.
static WRITING: Mutex<()> = Mutex::new(());

#[derive(Deserialize)]
struct Posted {
    group: String,
    /// The same for a message that is sent again.
    id: String,
    /// The bot there that wrote it, by its id there. None: the user.
    bot: Option<String>,
    text: String,
    /// What the user pasted of it, and the message it quotes, or the words of that one.
    pasted: Option<Vec<String>>,
    quote: Option<String>,
    part: Option<String>,
    /// What the bot had read holds it to this.
    level: Access,
    /// It is what came of a turn this computer no longer waited for, or why nothing did (`failed`).
    #[serde(default)]
    late: bool,
    #[serde(default)]
    failed: bool,
    /// Its files, which that computer has, in the message it knows as `waits`.
    #[serde(default)]
    files: Vec<Named>,
    waits: Option<String>,
    #[serde(default)]
    voice: bool,
}

/// What a message brought, now here. It goes again unless that message is in the group.
#[derive(Default)]
struct Came {
    attachments: Vec<Value>,
    uploads: Vec<Arrived>,
    files: Vec<Snapshot>,
}

impl Came {
    fn commit(&mut self) {
        self.uploads.iter_mut().for_each(Arrived::commit);
        self.files.iter_mut().for_each(Snapshot::commit);
    }
}

/// Whose words a message is, where they may write in the group.
enum Writer<'a> {
    /// The user, held to this.
    User(Access),
    Bot(&'a RemoteMember),
}

/// Puts the message in the group: `{message}`, as that computer reads it.
pub async fn post(hub: &Arc<Hub>, caller: &Caller, args: &Value) -> Result<Value> {
    let posted: Posted = read(args)?;
    ensure!((1..=MAX_ID).contains(&posted.id.len()), "a message has an id");
    ensure!(!posted.text.trim().is_empty() || !posted.files.is_empty(), "empty message");
    let group = written_in(hub, caller, &posted)?;
    let mut came = Came::default();
    if hub.store.with_nonce(&group.id, &posted.id)?.is_none() {
        // Nothing is fetched for one that is refused.
        writer(hub, caller, &group, &posted)?;
        came = brings(hub, caller, &group, &posted).await?;
    }
    // Read again: the user may have changed meanwhile who takes part.
    let group = written_in(hub, caller, &posted)?;
    let _one = WRITING.locked();
    let entry = if let Some(entry) = hub.store.with_nonce(&group.id, &posted.id)? {
        entry
    } else {
        let written = match writer(hub, caller, &group, &posted)? {
            Writer::User(held) => of_user(hub, caller, &group, &posted, &came, held),
            Writer::Bot(member) => of_bot(hub, &group, member, &posted, &came),
        };
        // Also where something failed once it was there.
        if !matches!(hub.store.with_nonce(&group.id, &posted.id), Ok(None)) {
            came.commit();
        }
        written?
    };
    Ok(json!({"message": told(hub, &group, caller, &entry)}))
}

/// The group `posted` is for, where a bot of `caller`'s computer takes part.
fn written_in(hub: &Hub, caller: &Caller, posted: &Posted) -> Result<BotConfig> {
    let group = shared(hub, caller, &posted.group).ok_or_else(|| anyhow!("no such group here"))?;
    let takes_part = members::of(&group, caller).any(|member| member.state == Invited::Allowed);
    ensure!(takes_part, "no bot of {} takes part in that group yet", caller.computer);
    Ok(group)
}

/// Who wrote `posted`, refused where they may not write in `group`.
fn writer<'a>(hub: &Hub, caller: &'a Caller, group: &'a BotConfig, posted: &Posted) -> Result<Writer<'a>> {
    let Some(bot) = &posted.bot else { return Ok(Writer::User(lets(hub, caller, group)?)) };
    let member = members::of(group, caller).find(|member| member.state == Invited::Allowed && member.bot == *bot);
    member.map(Writer::Bot).ok_or_else(|| anyhow!("that bot takes no part in the group"))
}

/// Fetches the files of the message from `caller`'s computer.
async fn brings(hub: &Hub, caller: &Caller, group: &BotConfig, posted: &Posted) -> Result<Came> {
    let mut came = Came::default();
    if posted.files.is_empty() {
        return Ok(came);
    }
    ensure!(posted.files.len() <= files::MOST, "a message brings at most {} files", files::MOST);
    if posted.bot.is_some() {
        let message = posted.waits.as_ref().context("a bot's files are in a message of its")?;
        came.files = files::keep(hub, caller.into(), group, message, &posted.files).await?;
        return Ok(came);
    }
    for file in &posted.files {
        let which = Which::Upload(&file.id);
        came.uploads.push(files::arrive(hub, caller.into(), group, file, which, &file.name).await?);
    }
    let ids: Vec<&str> = came.uploads.iter().map(Arrived::id).collect();
    came.attachments = uploads::resolve_all(&uploads::root(group), &ids)?;
    Ok(came)
}

/// The user wrote on `caller`'s computer: the group answers it as one written here.
fn of_user(
    hub: &Arc<Hub>,
    caller: &Caller,
    group: &BotConfig,
    posted: &Posted,
    came: &Came,
    held: Access,
) -> Result<Entry> {
    let mut data = json!({"text": posted.text, "clientNonce": posted.id, "attachments": came.attachments, "status": "sent",
        "fromComputer": caller.computer});
    let pasted = posted.pasted.iter().flatten().filter(|pasted| posted.text.contains(*pasted));
    let pasted: Vec<&String> = pasted.collect();
    if !pasted.is_empty() {
        data["pasted"] = json!(pasted);
    }
    if let Some(quote) = &posted.quote {
        data["replyTo"] = crate::chat::replies::quote(&hub.store, &group.id, quote, posted.part.as_deref())?;
    }
    let entry = rounds::user_says(hub, group, &data, Some(&Levels::of_others(held)))?;
    hub.mark_read(&group.id)?;
    crate::chat::messages::hand_on(hub, group, &entry)?;
    Ok(entry)
}

/// What this computer's rules let `caller`'s do with the bots here in `group`, which read what is written there: the
/// strictest, and Ask by one that closes the way.
fn lets(hub: &Hub, caller: &Caller, group: &BotConfig) -> Result<Access> {
    let rule = PeerRule::Computer {
        network: caller.network.clone(),
        computer: caller.computer.clone(),
        agent: AGENT.to_owned(),
        cloud: None,
    };
    let levels: Vec<_> = group.members.iter().map(|bot| conversation::lets(hub, &rule, bot)).collect();
    ensure!(
        levels.is_empty() || levels.iter().any(|level| level.sends()),
        "the access rules of the computer that has the group don't let {} write to its bots",
        caller.computer
    );
    Ok(levels.into_iter().map(crate::access::Level::ceiling).fold(Access::Allow, stricter))
}

/// `member` wrote it, or ended a turn late.
fn of_bot(hub: &Hub, group: &BotConfig, member: &RemoteMember, posted: &Posted, came: &Came) -> Result<Entry> {
    if posted.late {
        analytics::group_remote_turn(hub, GroupTurned::Late);
    }
    if posted.failed {
        let why = acp::truncate(&visible(&posted.text), WHY_BYTES);
        // interface-text-ok: the line of a turn that failed, with that computer's reason
        let text = format!("{} couldn't answer here: {why}", member.name);
        let data = json!({"text": text, "style": NoticeStyle::Error, "clientNonce": posted.id});
        let line = hub.add_entry(&Lane::main(&group.id), EntryKind::Notice, hub.store.max_turn(&group.id), &data);
        return line.ok_or_else(|| anyhow!("couldn't save the message"));
    }
    // Denied is no level words can have.
    let levels = Levels::of_others(posted.level.min(Access::Ask));
    let files: Vec<SharedFile> = came.files.iter().map(|file| file.meta.clone()).collect();
    let post = rounds::Post {
        page: &group.id,
        from: &member.id,
        text: &posted.text,
        signed: None,
        home: None,
        levels: &levels,
        nonce: Some(&posted.id),
        files: &files,
        voice: posted.voice,
    };
    rounds::post(hub, &post)?;
    hub.store.with_nonce(&group.id, &posted.id)?.ok_or_else(|| anyhow!("couldn't save the message"))
}

#[derive(Deserialize)]
struct Acted {
    group: String,
    #[serde(flatten)]
    act: Act,
}

#[derive(Deserialize)]
#[serde(tag = "act", rename_all = "camelCase")]
enum Act {
    Stop,
    React {
        message: String,
        emoji: String,
    },
    /// The group, or a bot of that computer's, is gone there.
    Left,
}

/// Does what the user did in the group there: `{message}` where that changed one.
pub fn act(hub: &Arc<Hub>, caller: &Caller, args: &Value) -> Result<Value> {
    let acted: Acted = read(args)?;
    let group = shared(hub, caller, &acted.group).ok_or_else(|| anyhow!("no such group here"))?;
    match acted.act {
        Act::Stop => rounds::stop(hub, &group.id),
        Act::React { message, emoji } => {
            let entry = hub.store.entry(&message).filter(|entry| entry.bot_id == group.id);
            // Only what that computer reads: nothing of what it doesn't.
            let entry = entry.filter(|entry| told(hub, &group, caller, entry).is_some());
            let entry = entry.ok_or_else(|| anyhow!("unknown message"))?;
            let entry = hub.react(&entry.id, &emoji)?;
            return Ok(json!({"message": told(hub, &group, caller, &entry)}));
        }
        Act::Left => {
            for member in members::of(&group, caller) {
                let (hub, group, member) = (hub.clone(), group.id.clone(), member.id.clone());
                tokio::spawn(async move { members::invited(&hub, &group, &member).await });
            }
        }
    }
    Ok(done())
}
