//! What is said in a group of this computer's, for the user's other computers whose bots take part: their apps and those
//! bots read it here, and keep none of it ([`super::reading`]). Only what a chat shows goes, named as that computer knows
//! it, and only to a computer that let a bot in.

use super::{Caller, members, read};
use crate::chat::group::chats;
use crate::chat::team::conclusion::timeline;
use crate::chat::work::level;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Invited, RemoteMember};
use anyhow::{Result, anyhow};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The newest messages a computer gets that reads none yet, and the most at once.
const NEWEST: i64 = 60;
const MOST: i64 = 200;
/// How long [`follow`] waits for news before it answers anyway: under the 30 s a call has.
const LONGEST: Duration = Duration::from_secs(20);
/// Changes come close together: one answer brings them.
const SETTLES: Duration = Duration::from_millis(200);
/// What goes of a message's data. The rest is this computer's: where files are, what a card is about.
const SAID: [&str; 7] = ["text", "final", "style", "reactions", "clientNonce", level::FIELD, level::CARRIED];
/// What makes an entry a card, an aside or a link into a chat here.
const CARDS: [&str; 6] = ["action", "decision", "connectionRequest", "conversation", "groupTask", "side"];
/// What goes of the group's row as it is here.
pub const ROW: [&str; 9] =
    ["description", "status", "activity", "startedAt", "unread", "dot", "lastMessage", "lastMine", "lastAt"];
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
        for member in group.remote_members.iter().filter(|m| is_of(m, caller) && m.state != Invited::Allowed) {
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
fn shared(hub: &Hub, caller: &Caller, id: &str) -> Option<BotConfig> {
    let group = chats::group(&hub.store, id)?;
    let theirs = group.remote_members.iter().any(|member| is_of(member, caller));
    theirs.then_some(group)
}

fn is_of(member: &RemoteMember, caller: &Caller) -> bool {
    member.key == caller.key && member.network == caller.network
}

fn changes(hub: &Hub, group: &BotConfig, caller: &Caller, rev: i64) -> Result<Value> {
    // Before the messages, so one that comes meanwhile comes again and none is missed.
    let now = hub.store.current_rev();
    // One it has from a database this computer no longer has says nothing.
    let rev = if rev > now { 0 } else { rev };
    let changed = if rev == 0 {
        hub.store.history(&group.id, i64::MAX, NEWEST)?
    } else {
        hub.store.changed_in(&group.id, rev, MOST)?
    };
    let messages: Vec<Value> = changed.iter().filter_map(|e| told(hub, group, caller, e)).collect();
    Ok(json!({"rev": now, "state": state(hub, group, caller), "messages": messages}))
}

/// How the group stands, as its row shows it.
fn state(hub: &Hub, group: &BotConfig, caller: &Caller) -> Value {
    let row = hub.bot_value(&group.id).unwrap_or_default();
    let mut state = json!({});
    for field in ROW {
        state[field] = row[field].clone();
    }
    let mut answering = row["answering"].clone();
    for side in answering.as_array_mut().into_iter().flatten() {
        if side["needsYou"] == true && side["computer"].is_null() {
            side["activity"] = Value::Null;
            side["waitsHere"] = true.into();
        }
        side["id"] = known_as(hub, group, caller, side["id"].as_str().unwrap_or_default()).into();
        for ours in ["bot", "app"] {
            side.as_object_mut().map(|side| side.remove(ours));
        }
    }
    state["answering"] = answering;
    let members = crate::chat::group::members(hub, group).into_iter().map(
        |side| json!({"id": known_as(hub, group, caller, &side.id), "name": side.name, "about": side.description}),
    );
    state["members"] = members.collect();
    state
}

/// What `caller` knows the side `id` by: `here:<its bot's id there>`, another computer's address, or the address name of a
/// bot of this computer with a bare `@`, which that one completes with what it calls this one.
fn known_as(hub: &Hub, group: &BotConfig, caller: &Caller, id: &str) -> String {
    match group.remote_members.iter().find(|member| member.id == id) {
        Some(member) if is_of(member, caller) => format!("{HERE}{}", member.bot),
        Some(member) => member.id.clone(),
        None => format!("{}@", hub.network.handle_of(id).as_deref().unwrap_or(id)),
    }
}

/// `e` as `caller` reads it: nothing of what is no message.
fn told(hub: &Hub, group: &BotConfig, caller: &Caller, e: &Entry) -> Option<Value> {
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
    let found = if let Some(terms) = &asked.terms {
        let of = |id: &String| hub.store.entry(id).filter(|e| e.bot_id == group.id).map(|e| e.seq);
        let from = asked.from.as_ref().map(|id| of(id).ok_or_else(|| anyhow!("no message {id} there"))).transpose()?;
        hub.store.search_messages(&[&group.id], terms, from, usize::try_from(limit)?)?
    } else {
        hub.store.history(&group.id, asked.before.unwrap_or(i64::MAX), limit)?
    };
    Ok(json!({"messages": found.iter().filter_map(|e| told(hub, &group, caller, e)).collect::<Vec<_>>()}))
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
