//! What is said in a group of this computer's, for the user's other computers whose bots take part: their apps and those
//! bots read it here, and keep none of it ([`super::reading`]). Only what a chat shows goes, named as that computer knows
//! it, and only to a computer that let a bot in.

use super::{Caller, members, read};
use crate::chat::group::chats;
use crate::chat::team::conclusion::timeline;
use crate::chat::work::level;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Invited, LastMessage, message_text};
use anyhow::{Result, anyhow};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The newest messages a computer gets that reads none yet, and the most at once.
const NEWEST: i64 = 60;
pub const MOST: i64 = 200;
/// How long [`follow`] waits for news before it answers anyway: under the 30 s a call has.
const LONGEST: Duration = Duration::from_secs(20);
/// Changes come close together: one answer brings them.
const SETTLES: Duration = Duration::from_millis(200);
/// What goes of a message's data. A file goes by its id and name, and is asked for by those
/// ([`super::files`]). The rest is this computer's: where files are, what a card is about.
const SAID: [&str; 11] = [
    "fromComputer",
    "text",
    "attachments",
    "files",
    "voiceNote",
    "final",
    "style",
    "reactions",
    "clientNonce",
    level::FIELD,
    level::CARRIED,
];
/// What makes an entry a card, an aside or a link into a chat here.
const CARDS: [&str; 6] = ["action", "decision", "connectionRequest", "conversation", "groupTask", "side"];
/// What goes of the group's row as it is here.
const AS_IT_IS: [&str; 5] = ["description", "status", "startedAt", "unread", "dot"];
/// What the reader's row of the group takes from here: [`AS_IT_IS`], and what [`state`] says in its own words.
pub const ROW: [&str; 9] =
    ["description", "status", "startedAt", "unread", "dot", "activity", "lastMessage", "lastMine", "lastAt"];
/// What a bot of the computer that reads is named by, before its id there.
pub const HERE: &str = "here:";

/// Whether an entry of `kind` is a message or a line of the group's.
pub fn is_said(kind: &str) -> bool {
    [EntryKind::User, EntryKind::Agent, EntryKind::Notice].iter().any(|said| said.as_str() == kind)
}

/// What a computer reads that has `rev` and `seen` already.
#[derive(Deserialize)]
struct Since {
    group: String,
    #[serde(default)]
    rev: i64,
    #[serde(default)]
    seen: Value,
}

/// `{rev, state, messages}`: what changed after `rev`, and how the group stands. `{gone: true}` for a group that
/// computer has no bot in any more.
pub async fn follow(hub: &Arc<Hub>, caller: &Caller, args: &Value) -> Result<Value> {
    let since: Since = read(args)?;
    let until = Instant::now() + LONGEST;
    let mut events = hub.events.subscribe();
    if let Some(group) = shared(hub, caller, &since.group) {
        // It reads only a group it let a bot into: that one takes part from now on.
        for member in group.remote_members.iter().filter(|m| members::is_of(m, caller) && m.state != Invited::Allowed) {
            let (hub, group, member) = (hub.clone(), group.id.clone(), member.id.clone());
            tokio::spawn(async move { members::invited(&hub, &group, &member).await });
        }
    }
    loop {
        // Read again each time: the user may take its bot out meanwhile.
        let Some(group) = shared(hub, caller, &since.group) else { return Ok(json!({"gone": true})) };
        let now = changes(hub, &group, caller, since.rev)?;
        let has_news = now["state"] != since.seen || now["messages"].as_array().is_some_and(|new| !new.is_empty());
        let left = until.saturating_duration_since(Instant::now());
        if has_news || left.is_zero() {
            return Ok(now);
        }
        let of_group = async {
            // One that fell behind looks again too.
            while let Ok(event) = events.recv().await {
                if event["bot"]["id"] == group.id.as_str() || event["entry"]["botId"] == group.id.as_str() {
                    break;
                }
            }
        };
        if tokio::time::timeout(left, of_group).await.is_ok() {
            tokio::time::sleep(SETTLES).await;
        }
    }
}

/// Group `id` of this computer's, while `caller` has a bot in it: also one this computer has yet to hear was let in there.
pub(super) fn shared(hub: &Hub, caller: &Caller, id: &str) -> Option<BotConfig> {
    let group = chats::group(&hub.store, id)?;
    let theirs = group.remote_members.iter().any(|member| members::is_of(member, caller));
    theirs.then_some(group)
}

fn changes(hub: &Hub, group: &BotConfig, caller: &Caller, rev: i64) -> Result<Value> {
    // Before the messages, so one that comes meanwhile comes again and none is missed.
    let now = hub.store.current_rev();
    // One it has from a database this computer no longer has says nothing.
    let rev = if rev > now { 0 } else { rev };
    let messages = if rev == 0 {
        before(hub, group, caller, i64::MAX, NEWEST)?
    } else {
        let changed = hub.store.changed_in(&group.id, rev, MOST)?;
        changed.iter().filter_map(|e| told(hub, group, caller, e)).collect()
    };
    Ok(json!({"rev": now, "state": state(hub, group, caller)?, "messages": messages}))
}

/// How the group stands, as its row shows it, without what only this computer may show: what a bot does here names files
/// and commands, and what a card asks, so of the bots at work only their names go.
fn state(hub: &Hub, group: &BotConfig, caller: &Caller) -> Result<Value> {
    let row = hub.bot_value(&group.id).unwrap_or_default();
    let mut state = json!({});
    for field in AS_IT_IS {
        state[field] = row[field].clone();
    }
    state["activity"] = hub.who_works(group).into();
    let last = last(hub, group, caller)?;
    state["lastMine"] = last.as_ref().is_some_and(|last| last.author.is_none()).into();
    state["lastAt"] = last.as_ref().map_or(group.created_at, |last| last.at).into();
    state["lastMessage"] = last.map(|last| hub.preview(group, &last)).into();
    let mut answering = row["answering"].clone();
    for side in answering.as_array_mut().into_iter().flatten() {
        // One of another computer that waits says only where.
        let waits = side["needsYou"] == true;
        if !waits || side["computer"].is_null() {
            side["activity"] = Value::Null;
            side["waitsHere"] = waits.into();
        }
        side["id"] = known_as(hub, group, caller, side["id"].as_str().unwrap_or_default()).into();
        for ours in ["bot", "app"] {
            side.as_object_mut().map(|side| side.remove(ours));
        }
    }
    state["answering"] = answering;
    let members = crate::chat::group::members(hub, group).into_iter().map(|side| {
        json!({"id": known_as(hub, group, caller, &side.id), "name": side.name, "about": side.description,
            "avatarColor": side.avatar_color, "avatarShape": side.avatar_shape})
    });
    state["members"] = members.collect();
    Ok(state)
}

/// The newest message `caller` reads there.
fn last(hub: &Hub, group: &BotConfig, caller: &Caller) -> Result<Option<LastMessage>> {
    let read = |from| hub.store.search_messages(&[&group.id], &[], Some(from), 1);
    let newest = newest(hub, group, caller, 1, i64::MAX, read)?;
    let entry = newest.first().and_then(|told| hub.store.entry(told["id"].as_str()?));
    Ok(entry.map(|e| LastMessage {
        text: message_text(&e.data),
        at: e.updated_at,
        author: (e.kind != EntryKind::User.as_str()).then(|| e.data["author"].as_str().unwrap_or(&group.id).to_owned()),
    }))
}

/// What `caller` knows the side `id` by: `here:<its bot's id there>`, another computer's address, or the address name of a
/// bot of this computer with a bare `@`, which that one completes with what it calls this one.
fn known_as(hub: &Hub, group: &BotConfig, caller: &Caller, id: &str) -> String {
    match group.remote_members.iter().find(|member| member.id == id) {
        Some(member) if members::is_of(member, caller) => format!("{HERE}{}", member.bot),
        Some(member) => member.id.clone(),
        None => format!("{}@", hub.network.handle_of(id).as_deref().unwrap_or(id)),
    }
}

/// `e` as `caller` reads it: nothing of what is no message.
pub(super) fn told(hub: &Hub, group: &BotConfig, caller: &Caller, e: &Entry) -> Option<Value> {
    if e.data["removed"] == true && e.data["replaced"] != true {
        return Some(json!({"id": e.id, "gone": true}));
    }
    let mut shown = timeline::wire(&hub.store, e);
    let (kind, data) = (shown["kind"].as_str()?.to_owned(), shown["data"].take());
    if !is_said(&kind) || !data["text"].is_string() || CARDS.iter().any(|card| !data[card].is_null()) {
        return None;
    }
    let named = |id: &Value| id.as_str().map(|id| known_as(hub, group, caller, id));
    let mut said = json!({"author": named(&data["author"])});
    for field in SAID {
        if !data[field].is_null() {
            said[field] = data[field].clone();
        }
    }
    if let Some(quoted) = data["replyTo"].as_object() {
        // `user`, or the bot that said it.
        let by = quoted.get("author").filter(|by| *by != "user");
        said["replyTo"] = json!({"id": quoted.get("id"), "text": quoted.get("text"),
            "author": by.and_then(named).unwrap_or_else(|| "user".to_owned())});
    }
    if let Some(all) = data["botReactions"].as_array() {
        said["botReactions"] = all.iter().map(|r| json!({"bot": named(&r["bot"]), "emoji": r["emoji"]})).collect();
    }
    Some(json!({"id": e.id, "seq": e.seq, "kind": kind, "turn": e.turn, "data": said, "createdAt": e.created_at,
        "updatedAt": e.updated_at}))
}

/// The newest `limit` messages as `caller` reads them, newest first, of those `read` gives from a place back, a page at a
/// time: what is no message takes no place of one, so fewer are all there are.
fn newest(
    hub: &Hub,
    group: &BotConfig,
    caller: &Caller,
    limit: usize,
    mut from: i64,
    read: impl Fn(i64) -> Result<Vec<Entry>>,
) -> Result<Vec<Value>> {
    let mut found = Vec::new();
    while found.len() < limit {
        let page = read(from)?;
        let Some(oldest) = page.last() else { break };
        from = oldest.seq - 1;
        found.extend(page.iter().filter_map(|e| told(hub, group, caller, e)).take(limit - found.len()));
    }
    Ok(found)
}

/// The newest `limit` messages before place `before`, oldest first.
fn before(hub: &Hub, group: &BotConfig, caller: &Caller, before: i64, limit: i64) -> Result<Vec<Value>> {
    let read = |from: i64| {
        let mut page = hub.store.history(&group.id, from.saturating_add(1), limit)?;
        page.reverse();
        Ok(page)
    };
    let mut found = newest(hub, group, caller, usize::try_from(limit)?, before.saturating_sub(1), read)?;
    found.reverse();
    Ok(found)
}

/// What a computer looks up of what was said.
#[derive(Deserialize)]
struct Lookup {
    group: String,
    /// Only messages before this place, where an app reads on.
    before: Option<i64>,
    /// From this message back, where a bot does.
    from: Option<String>,
    /// Words that must all be there; a bot's search, which finds messages alone.
    terms: Option<Vec<String>>,
    limit: i64,
}

/// `{messages}`: older ones, or those a bot there searches for.
pub fn history(hub: &Hub, caller: &Caller, args: &Value) -> Result<Value> {
    let asked: Lookup = read(args)?;
    let group = shared(hub, caller, &asked.group).ok_or_else(|| anyhow!("no such group here"))?;
    let limit = asked.limit.clamp(1, MOST);
    let messages = if let Some(terms) = &asked.terms {
        let of = |id: &String| hub.store.entry(id).filter(|e| e.bot_id == group.id).map(|e| e.seq);
        let from = asked.from.as_ref().map(|id| of(id).ok_or_else(|| anyhow!("no message {id} there"))).transpose()?;
        let limit = usize::try_from(limit)?;
        let read = |from| hub.store.search_messages(&[&group.id], terms, Some(from), limit);
        newest(hub, &group, caller, limit, from.unwrap_or(i64::MAX), read)?
    } else {
        before(hub, &group, caller, asked.before.unwrap_or(i64::MAX), limit)?
    };
    Ok(json!({"messages": messages}))
}

/// The user read the group on that computer.
pub fn seen(hub: &Hub, caller: &Caller, args: &Value) -> Result<Value> {
    #[derive(Deserialize)]
    struct Named {
        group: String,
    }
    let named: Named = read(args)?;
    let group = shared(hub, caller, &named.group).ok_or_else(|| anyhow!("no such group here"))?;
    hub.mark_read(&group.id)?;
    Ok(super::done())
}
