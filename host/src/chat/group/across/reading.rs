//! Another computer's group as this one shows it: its owner has what is said there, and tells it for as long as a bot of
//! this computer takes part ([`super::telling`]). It is kept in memory alone, and only while the owner can be reached.

use super::telling::{HERE, MOST, ROW, is_said};
use super::writing::WAITS_FOR;
use super::{Op, ask, remove, rows};
use crate::LockExt;
use crate::analytics::{self, GroupRead};
use crate::chat::team::conclusion::timeline;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, Face, GroupOwner};
use anyhow::{Context, Result, anyhow};
use codync_network::CallError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often an owner that is away is tried, and one that refuses (an older Codync, another account).
const AGAIN: Duration = Duration::from_secs(10);
const REFUSED: Duration = Duration::from_mins(5);
/// The newest messages kept for an app that comes back.
const KEPT: usize = 200;
/// Room between two of the owner's messages for what this computer puts between them: its own bots' turns.
const PLACES: i64 = 1 << 20;

/// The groups of other computers, by their row here.
#[derive(Default)]
pub struct Groups(Mutex<HashMap<String, Group>>);

#[derive(Default)]
struct Group {
    reach: Reach,
    rev: i64,
    /// How it stands, as its owner said.
    state: Value,
    messages: BTreeMap<i64, Entry>,
}

/// Whether this computer reads the group now.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Reach {
    #[default]
    Connecting,
    Here,
    /// Its owner doesn't answer.
    Away,
    /// It answers no: it runs an older Codync, or is in another account.
    Refused,
}

/// Reads every group of another computer from now on.
pub fn restore(hub: &Arc<Hub>) {
    match rows(&hub.store) {
        Ok(rows) => rows.iter().for_each(|row| start(hub, &row.id)),
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't look for the groups of other computers"),
    }
}

/// Reads the group with row `id`, for as long as it is there.
pub fn start(hub: &Arc<Hub>, id: &str) {
    if hub.groups_elsewhere.0.locked().contains_key(id) {
        return;
    }
    hub.groups_elsewhere.0.locked().insert(id.to_owned(), Group::default());
    let (hub, id) = (hub.clone(), id.to_owned());
    tokio::spawn(async move {
        while let Some(wait) = follow(&hub, &id).await {
            tokio::time::sleep(wait).await;
        }
        hub.groups_elsewhere.0.locked().remove(&id);
    });
}

/// The group with row `id`, whose owner has it.
pub fn row(hub: &Hub, id: &str) -> Option<(BotConfig, GroupOwner)> {
    let row = hub.store.bot(id).ok().flatten().filter(|row| !row.deleted)?.config;
    let owner = row.owned_by.clone()?;
    Some((row, owner))
}

/// Asks once for what is new, and how long to wait before the next time. None: the group is gone.
async fn follow(hub: &Arc<Hub>, id: &str) -> Option<Duration> {
    let (cfg, owner) = row(hub, id)?;
    let (rev, seen) = {
        let all = hub.groups_elsewhere.0.locked();
        all.get(id).map(|group| (group.rev, group.state.clone()))?
    };
    let answer = ask(hub, &owner, Op::Follow, json!({"group": owner.group, "rev": rev, "seen": seen})).await;
    // It may have gone meanwhile.
    row(hub, id)?;
    match answer.map(|answer| (answer["gone"] == true, News::deserialize(&answer))) {
        Ok((true, _)) => {
            remove(hub, id);
            None
        }
        Ok((false, Ok(news))) => {
            takes(hub, &cfg, &owner, news);
            Some(Duration::ZERO)
        }
        Ok((false, Err(error))) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read a group of another computer");
            loses(hub, id, Reach::Refused);
            Some(REFUSED)
        }
        Err(CallError::Away(_) | CallError::Lost(_)) => {
            loses(hub, id, Reach::Away);
            Some(AGAIN)
        }
        Err(error) => {
            tracing::info!(error = format!("{error:#}"), "a group of another computer can't be read");
            loses(hub, id, Reach::Refused);
            Some(REFUSED)
        }
    }
}

/// What the owner answers.
#[derive(Deserialize)]
struct News {
    rev: i64,
    state: Value,
    messages: Vec<Told>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Told {
    Said(Box<Said>),
    /// Taken back since.
    Gone {
        id: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Said {
    id: String,
    seq: i64,
    kind: String,
    turn: i64,
    data: Value,
    created_at: i64,
    updated_at: i64,
}

/// What the ids of `row`'s messages go by here, so an app that has the group on its owner too never takes one for the
/// other.
fn local(row: &str, id: &str) -> String {
    format!("{id}@{row}")
}

/// What the owner calls message `id` of `row`.
pub fn theirs<'a>(row: &str, id: &'a str) -> Option<&'a str> {
    id.strip_suffix(row)?.strip_suffix('@')
}

/// `id`, as the owner names a side of `row`: a bot of this computer in the group by its id here, another by its address.
fn side(row: &BotConfig, owner: &GroupOwner, id: &str) -> String {
    match (id.strip_prefix(HERE), id.strip_suffix('@')) {
        (Some(bot), _) if row.members.iter().any(|m| m == bot) => bot.to_owned(),
        (_, Some(bot)) => format!("{bot}@{}", owner.computer),
        _ => id.to_owned(),
    }
}

impl Said {
    /// It as `row` shows it at `rev`, where it is a message or a line of the group's.
    fn here(self, row: &BotConfig, owner: &GroupOwner, rev: i64) -> Option<Entry> {
        if !is_said(&self.kind) {
            return None;
        }
        let mut data = self.data;
        let names = |by: &mut Value| {
            if let Some(id) = by.as_str().filter(|id| *id != "user") {
                *by = side(row, owner, id).into();
            }
        };
        names(&mut data["author"]);
        if let Some(quoted) = data.get_mut("replyTo").filter(|quoted| quoted.is_object()) {
            names(&mut quoted["author"]);
            quoted["id"] = local(&row.id, quoted["id"].as_str().unwrap_or_default()).into();
        }
        for reaction in data["botReactions"].as_array_mut().into_iter().flatten() {
            names(&mut reaction["bot"]);
        }
        Some(Entry {
            id: local(&row.id, &self.id),
            seq: self.seq.saturating_mul(PLACES),
            bot_id: row.id.clone(),
            rev,
            kind: self.kind,
            turn: self.turn,
            data,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Below everything the owner has: where a message goes that has yet to reach it. The apps count places in doubles, which
/// hold this one.
pub const LAST: i64 = 1 << 32;

/// Where this computer's own entry `seq` in such a group goes: right after the owner's message `after`.
pub const fn place(after: i64, seq: i64) -> i64 {
    after.saturating_mul(PLACES).saturating_add(1 + seq % (PLACES - 1))
}

/// Keeps `news` of `row` and shows the apps what changed.
fn takes(hub: &Arc<Hub>, row: &BotConfig, owner: &GroupOwner, news: News) {
    let moved = {
        let _g = hub.emit_lock.locked();
        let mut all = hub.groups_elsewhere.0.locked();
        let Some(group) = all.get_mut(&row.id) else { return };
        for told in news.messages {
            // Each change its own, as of a chat here: an app reads on from the last it has.
            let Ok(rev) = hub.store.take_rev() else { return };
            let entry = match told {
                Told::Said(said) => match said.here(row, owner, rev) {
                    Some(entry) => entry,
                    None => continue,
                },
                Told::Gone { id } => {
                    let id = local(&row.id, &id);
                    let Some(mut gone) = group.messages.values().find(|e| e.id == id).cloned() else { continue };
                    (gone.rev, gone.data["removed"]) = (rev, true.into());
                    gone
                }
            };
            let _ = hub.events.send(json!({"type": "entry", "rev": rev, "entry": entry}));
            group.messages.insert(entry.seq, entry);
        }
        while group.messages.len() > KEPT {
            group.messages.pop_first();
        }
        group.rev = news.rev;
        let is_back = group.reach != Reach::Here;
        let moved = is_back || group.state != news.state;
        if is_back {
            analytics::group_remote_read(hub, GroupRead::Ok);
        }
        (group.reach, group.state) = (Reach::Here, news.state);
        moved
    };
    if moved {
        hub.emit_bot(&row.id);
    }
    // Its owner is there: what waits for it goes.
    match hub.store.unsent(&row.id) {
        Ok(waits) if waits.is_empty() => {}
        Ok(_) => super::writing::deliver(hub, &row.id),
        Err(error) => tracing::warn!(error = format!("{error:#}"), "couldn't read what waits for a group elsewhere"),
    }
}

/// Keeps the message `told` that the owner of `row` answered with, and shows it. None: the answer has none.
pub fn has(hub: &Hub, row: &BotConfig, owner: &GroupOwner, told: &Value) -> Option<Entry> {
    let said = Said::deserialize(told).ok()?;
    let _g = hub.emit_lock.locked();
    let mut all = hub.groups_elsewhere.0.locked();
    let entry = said.here(row, owner, hub.store.take_rev().ok()?)?;
    if let Some(group) = all.get_mut(&row.id).filter(|group| group.reach == Reach::Here) {
        let _ = hub.events.send(json!({"type": "entry", "rev": entry.rev, "entry": entry}));
        group.messages.insert(entry.seq, entry.clone());
    }
    Some(entry)
}

/// Whether the owner of the group with row `id` answers now.
pub fn is_here(hub: &Hub, id: &str) -> bool {
    hub.groups_elsewhere.0.locked().get(id).is_some_and(|group| group.reach == Reach::Here)
}

/// Whether the owner of the group with row `id` didn't answer a moment ago: asking it again would only take time.
fn is_away(hub: &Hub, id: &str) -> bool {
    hub.groups_elsewhere.0.locked().get(id).is_some_and(|group| group.reach == Reach::Away)
}

/// The place of the owner's newest message in the group with row `id`.
pub fn newest(hub: &Hub, id: &str) -> i64 {
    let all = hub.groups_elsewhere.0.locked();
    all.get(id).and_then(|group| group.messages.last_key_value()).map_or(0, |(seq, _)| seq / PLACES)
}

/// Message `id` of the group `row`, asked for where it isn't kept here.
pub async fn message(hub: &Hub, row: &BotConfig, id: &str) -> Result<Entry> {
    let kept = {
        let all = hub.groups_elsewhere.0.locked();
        all.get(&row.id).and_then(|group| group.messages.values().find(|e| e.id == id).cloned())
    };
    match kept {
        Some(entry) => Ok(entry),
        None => search(hub, row, &[], Some(id), 1).await?.pop().context("unknown message"),
    }
}

/// The group with row `id` can't be read now: nothing of it stays here.
fn loses(hub: &Hub, id: &str, reach: Reach) {
    let moved = {
        let mut all = hub.groups_elsewhere.0.locked();
        let Some(group) = all.get_mut(id) else { return };
        let moved = group.reach != reach;
        *group = Group { reach, ..Group::default() };
        moved
    };
    if moved {
        let read = if reach == Reach::Away { GroupRead::OwnerAway } else { GroupRead::Failed };
        analytics::group_remote_read(hub, read);
        hub.emit_bot(id);
    }
}

/// The row `id` is gone: so is what was read of its group, also while a call to its owner still waits.
pub fn forget(hub: &Hub, id: &str) {
    hub.groups_elsewhere.0.locked().remove(id);
}

/// The messages after `since`, for an app that comes back.
pub fn since(hub: &Hub, since: i64) -> Vec<Entry> {
    let all = hub.groups_elsewhere.0.locked();
    let messages = all.values().flat_map(|group| group.messages.values());
    messages.filter(|e| e.rev > since).cloned().collect()
}

/// Whether place `seq` in the group with row `id` is before the oldest message kept: a new app, which reads on from the
/// first entry it has, gets it with that page.
pub fn is_older(hub: &Hub, id: &str, seq: i64) -> bool {
    let all = hub.groups_elsewhere.0.locked();
    let oldest = all.get(id).and_then(|group| group.messages.keys().next());
    oldest.is_some_and(|oldest| seq < *oldest)
}

/// Puts how `cfg`, a group of another computer, stands into its row `v`.
// interface-text-ok: a line the apps translate, and the user's names
pub fn show(hub: &Hub, cfg: &BotConfig, v: &mut Value) {
    let Some(owner) = &cfg.owned_by else { return };
    let (reach, state) = {
        let all = hub.groups_elsewhere.0.locked();
        all.get(&cfg.id).map(|group| (group.reach, group.state.clone())).unwrap_or_default()
    };
    v["ownedBy"] = json!({"computer": owner.computer, "reach": reach, "group": owner.group});
    for field in ROW {
        if !state[field].is_null() {
            v[field] = state[field].clone();
        }
    }
    let mut answering = state["answering"].clone();
    for one in answering.as_array_mut().into_iter().flatten() {
        if one["waitsHere"] == true {
            one["activity"] = format!("Waiting for your approval on {}", owner.computer).into();
        }
        one["id"] = side(cfg, owner, one["id"].as_str().unwrap_or_default()).into();
    }
    v["answering"] = if answering.is_array() { answering } else { json!([]) };
    let others = state["members"].as_array().into_iter().flatten().filter_map(|member| {
        let id = side(cfg, owner, member["id"].as_str()?);
        let (_, computer) = id.rsplit_once('@')?;
        let Face { avatar_color, avatar_shape } = Face::deserialize(member).unwrap_or_default().or(Face::of(&id));
        Some(json!({"id": id, "name": member["name"], "about": member["about"], "avatarColor": avatar_color,
            "avatarShape": avatar_shape, "computer": computer, "state": "allowed"}))
    });
    v["remoteMembers"] = others.collect();
}

/// The entries of `cfg`, a group of another computer, before place `before`: the owner's messages, and this computer's
/// own between them. While that one can't be read, what waits for it, and what it refused, is all there is.
pub async fn history(hub: &Hub, cfg: &BotConfig, before: i64, limit: i64) -> Result<Vec<Value>> {
    let owner = cfg.owned_by.as_ref().context("that group is this computer's own")?;
    let limit = limit.min(MOST);
    let is_newest = before > place(LAST, 0);
    if is_newest && is_away(hub, &cfg.id) {
        return undelivered(hub, &cfg.id);
    }
    // The first of the owner's places that is not before it.
    let at = before.checked_add(PLACES - 1).map(|before| before / PLACES);
    let messages = match look(hub, cfg, owner, json!({"before": at, "limit": limit})).await {
        Ok(messages) => messages,
        Err(_) if is_newest => return undelivered(hub, &cfg.id),
        Err(error) => return Err(error),
    };
    // Fewer than asked for: the group begins there, and this computer's first lines with it.
    let is_full = i64::try_from(messages.len())? >= limit;
    let from = messages.first().filter(|_| is_full).map_or(0, |e| e.seq);
    let own = hub.store.standing_after(&cfg.id, from / PLACES, before / PLACES, LAST)?;
    let own = own.iter().map(|e| timeline::wire(&hub.store, e));
    let own = own.filter(|e| e["seq"].as_i64().is_some_and(|seq| seq < before && seq >= from));
    let mut all: Vec<Value> = messages.iter().map(|e| json!(e)).chain(own).collect();
    all.sort_by_key(|e| e["seq"].as_i64());
    Ok(all)
}

/// What was written here for the group with row `id` and its owner doesn't have.
fn undelivered(hub: &Hub, id: &str) -> Result<Vec<Value>> {
    let own = hub.store.standing_after(id, 0, LAST, LAST)?;
    let undelivered = own.iter().filter(|e| e.data[WAITS_FOR].is_string());
    Ok(undelivered.map(|e| timeline::wire(&hub.store, e)).collect())
}

/// The owner's messages of `cfg` that `what` asks for ([`super::telling::history`]).
async fn look(hub: &Hub, cfg: &BotConfig, owner: &GroupOwner, mut what: Value) -> Result<Vec<Entry>> {
    what["group"] = owner.group.clone().into();
    let answer = ask(hub, owner, Op::History, what).await.map_err(|error| anyhow!("{error}"))?;
    let messages: Vec<Told> = Vec::deserialize(&answer["messages"]).context("couldn't read the answer")?;
    let shown = messages.into_iter().filter_map(|told| match told {
        Told::Said(said) => said.here(cfg, owner, 0),
        Told::Gone { .. } => None,
    });
    Ok(shown.collect())
}

/// The messages of `cfg` with all of `terms`, from message `from` back, newest first: a bot's search.
pub async fn search(
    hub: &Hub,
    cfg: &BotConfig,
    terms: &[String],
    from: Option<&str>,
    limit: usize,
) -> Result<Vec<Entry>> {
    let owner = cfg.owned_by.as_ref().context("that group is this computer's own")?;
    let from = from.map(|id| theirs(&cfg.id, id).ok_or_else(|| anyhow!("no message {id} there"))).transpose()?;
    look(hub, cfg, owner, json!({"terms": terms, "from": from, "limit": limit})).await
}

/// The user read the group with row `id` here: so they did on its owner, where that is kept.
pub fn seen(hub: &Arc<Hub>, id: &str) {
    let Some((_, owner)) = row(hub, id) else { return };
    let hub = hub.clone();
    tokio::spawn(async move {
        if let Err(error) = ask(&hub, &owner, Op::Seen, json!({"group": owner.group})).await {
            tracing::info!(error = format!("{error:#}"), "couldn't tell a group's computer that it was read");
        }
    });
}
