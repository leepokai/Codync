//! Shared Spaces: cross-machine group chats synchronized across participating computers over
//! `codync-network`.
//!
//! Each participating computer stores its own synced copy as a group `BotConfig` with
//! `shared_space: Some(SharedSpace { space_id, network, origin, editor, version })`.
//! - `origin` coordinates room turns so concurrent posts never race.
//! - Any participating computer (even across different users in the same `codync-network`) sees
//!   the same space, can post messages (forwarded to `origin` when not `origin`), receive
//!   replicated transcript entries (`user` / `agent` / `notice` — never permission cards),
//!   edit members/name/description, and stop active turns.
//! - Every computer enforces its own `codync-network` access rules (`allow` / `auto` / `ask` /
//!   `deny`) and keeps permission approval strictly on the computer where the bot runs.

use super::remote::HANDLE;
use crate::LockExt;
use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::network::{Recipient, Slot, Target, handles};
use crate::store::{BotConfig, BotKind, Entry, EntryKind, Lane, RemoteMember, SharedSpace};
use anyhow::{Result, anyhow, bail};
use codync_network::{Access, Address, Letter, Message, Sent};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// Metadata key carrying Shared Space sync envelopes over `codync-network`.
pub const META_KEY: &str = "codyncSpace";

const ID_PREFIX: &str = "space-";
const MAX_ROSTER: usize = 32;
const MAX_ENTRY_TEXT: usize = 256 * 1024;
const MAX_NAME_LEN: usize = 120;
const MAX_DESC_LEN: usize = 2000;
/// Letters held until their space exists, and unfinished multi-part bodies.
const MAX_HELD: usize = 32;
/// Bodies a letter may be split into. Entry text is at most 256 KiB and a body is 64 KiB, so a
/// real letter fits in a handful of parts. A larger count is refused before any buffer is allocated.
const MAX_PARTS: u64 = 8;

/// One piece of a split letter, with the access that piece arrived under.
#[derive(Clone)]
struct HeldPart {
    body: String,
    access: Access,
}

/// Parts of a letter, and entries that arrived before the space they belong to.
#[derive(Default)]
pub struct Pending {
    parts: HashMap<String, Vec<Option<HeldPart>>>,
    early: Vec<EarlyEntry>,
}

struct EarlyEntry {
    network: String,
    agent: String,
    computer: String,
    access: Access,
    payload: Value,
}

/// One letter waiting to leave for a peer computer.
struct LetterJob {
    node: Arc<codync_network::Node>,
    computer: String,
    agent: String,
    control: Value,
    body: String,
    kind: &'static str,
}

/// Letters for one peer computer leave on a single task, in the order they were queued, so a reply
/// cannot pass the message it answers.
#[derive(Default)]
pub struct Outbox {
    lanes: Mutex<HashMap<String, mpsc::UnboundedSender<LetterJob>>>,
}

/// `incoming` is newer than the saved `(version, editor)`. Equal versions keep the editor name
/// that sorts later, so two computers that both move version 1 to 2 converge on one roster.
pub(crate) fn outranks(version: u64, editor: &str, saved_version: u64, saved_editor: &str) -> bool {
    version > saved_version || (version == saved_version && editor_after(editor, saved_editor))
}

fn editor_after(incoming: &str, saved: &str) -> bool {
    match (incoming.is_empty(), saved.is_empty()) {
        (true, _) => false,
        (false, true) => true,
        _ => incoming.to_ascii_lowercase() > saved.to_ascii_lowercase(),
    }
}

/// Splits `text` into letter bodies. The wire allows [`codync_network::MAX_BODY`] bytes, and a
/// body has to be non-empty, so an empty message is one space the receiver drops.
pub(crate) fn text_chunks(text: &str) -> Vec<String> {
    let limit = codync_network::MAX_BODY;
    if text.is_empty() {
        return vec![" ".to_owned()];
    }
    let mut chunks = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut end = rest.len().min(limit);
        while end > 0 && !rest.is_char_boundary(end) {
            end -= 1;
        }
        if end == 0 {
            end = rest.chars().next().map_or(rest.len(), char::len_utf8);
        }
        let (head, tail) = rest.split_at(end);
        chunks.push(head.to_owned());
        rest = tail;
    }
    chunks
}

/// Deterministic local bot id for a Shared Space (`space-<space_id>`).
pub fn bot_id(space_id: &str) -> String {
    format!("{ID_PREFIX}{space_id}")
}

/// Validates a `spaceId` received from a peer or API caller.
pub fn valid_space_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Finds a Shared Space in this computer's store by its `space_id`.
pub fn find_by_space_id(hub: &Hub, space_id: &str) -> Option<BotConfig> {
    let direct = bot_id(space_id);
    if let Ok(Some(row)) = hub.store.bot(&direct)
        && !row.deleted
        && row.config.shared_space.as_ref().is_some_and(|s| s.space_id == space_id)
    {
        return Some(row.config);
    }
    hub.store
        .bots()
        .ok()?
        .into_iter()
        .filter(|r| !r.deleted && r.config.is_group())
        .map(|r| r.config)
        .find(|b| b.shared_space.as_ref().is_some_and(|s| s.space_id == space_id))
}

/// Resolves the `codync-network` slot for a Shared Space using its network key/name, its remote
/// members, or this computer's default network.
pub fn slot_for_space(hub: &Hub, network_hint: &str, remotes: &[RemoteMember]) -> Option<Slot> {
    let slots = hub.network.slots();
    if !network_hint.is_empty()
        && let Some(slot) = slots.iter().find(|s| {
            s.node.network_id().as_deref() == Some(network_hint)
                || s.name.eq_ignore_ascii_case(network_hint)
                || s.id == network_hint
        })
    {
        return Some(slot.clone());
    }
    for remote in remotes {
        if let Ok(Recipient::There(target)) = hub.network.recipient(&remote.address)
            && let Ok(slot) = hub.network.slot(Some(&target.network))
        {
            return Some(slot);
        }
    }
    slots.into_iter().find(|s| s.node.name().is_some())
}

/// Whether this computer is the coordinator (`origin`) for `cfg`. Non-shared local groups always
/// return `true`.
pub fn is_origin(hub: &Hub, cfg: &BotConfig) -> bool {
    let Some(space) = cfg.shared_space.as_ref() else {
        return true;
    };
    let Some(slot) = slot_for_space(hub, &space.network, &cfg.remote_members) else {
        return true;
    };
    slot.node.name().is_some_and(|me| me.eq_ignore_ascii_case(&space.origin))
}

/// Prepares a newly created group to become a Shared Space whenever it includes any remote member
/// or explicitly requests `shared_space`.
pub fn prepare_new(hub: &Hub, cfg: &mut BotConfig) -> Result<()> {
    if !cfg.is_group() || (cfg.remote_members.is_empty() && cfg.shared_space.is_none()) {
        return Ok(());
    }
    let hint = cfg.shared_space.as_ref().map_or("", |s| s.network.as_str());
    let slot = slot_for_space(hub, hint, &cfg.remote_members)
        .ok_or_else(|| anyhow!("join a network before creating a shared space"))?;
    let origin = slot.node.name().ok_or_else(|| anyhow!("this computer isn't ready in its network yet"))?;
    let space_id = cfg
        .shared_space
        .as_ref()
        .map(|s| s.space_id.trim().to_owned())
        .filter(|id| valid_space_id(id))
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    cfg.id = bot_id(&space_id);
    cfg.shared_space = Some(SharedSpace {
        space_id,
        network: slot.node.network_id().unwrap_or_else(|| slot.name.clone()),
        origin: origin.clone(),
        editor: origin,
        version: 1,
    });
    ensure_roster_size(cfg)?;
    Ok(())
}

/// Keeps or promotes `shared_space` metadata when updating a group, bumping `version`.
pub fn prepare_update(hub: &Hub, existing: &BotConfig, cfg: &mut BotConfig) -> Result<()> {
    if !cfg.is_group() {
        cfg.shared_space = None;
        return Ok(());
    }
    let Some(prev) = existing.shared_space.as_ref() else {
        if cfg.remote_members.is_empty() && cfg.shared_space.is_none() {
            return Ok(());
        }
        let hint = cfg.shared_space.as_ref().map_or("", |s| s.network.as_str());
        let slot = slot_for_space(hub, hint, &cfg.remote_members)
            .ok_or_else(|| anyhow!("join a network before adding bots from other computers"))?;
        let origin = slot.node.name().ok_or_else(|| anyhow!("this computer isn't ready in its network yet"))?;
        let space_id = existing
            .id
            .strip_prefix(ID_PREFIX)
            .filter(|id| valid_space_id(id))
            .map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
        cfg.shared_space = Some(SharedSpace {
            space_id,
            network: slot.node.network_id().unwrap_or_else(|| slot.name.clone()),
            origin: origin.clone(),
            editor: origin,
            version: 1,
        });
        ensure_roster_size(cfg)?;
        return Ok(());
    };
    let editor = slot_for_space(hub, &prev.network, &cfg.remote_members)
        .and_then(|slot| slot.node.name())
        .unwrap_or_else(|| prev.editor.clone());
    cfg.shared_space = Some(SharedSpace {
        space_id: prev.space_id.clone(),
        network: prev.network.clone(),
        origin: prev.origin.clone(),
        editor,
        version: prev.version.saturating_add(1),
    });
    ensure_roster_size(cfg)?;
    Ok(())
}

/// A shared space the sender saves has to fit the roster every receiver will accept.
fn ensure_roster_size(cfg: &BotConfig) -> Result<()> {
    if cfg.shared_space.is_some() && !roster_fits(cfg.members.len(), cfg.remote_members.len()) {
        bail!("a shared space can include at most {MAX_ROSTER} bots");
    }
    Ok(())
}

pub(crate) fn roster_fits(local: usize, remote: usize) -> bool {
    local.saturating_add(remote) <= MAX_ROSTER
}

/// Builds the full canonical roster (local + remote members as `RemoteMember`s) for a Shared Space.
pub fn canonical_roster(hub: &Hub, cfg: &BotConfig, slot: &Slot) -> Vec<RemoteMember> {
    let my_name = slot.node.name().unwrap_or_default();
    let mut roster = Vec::new();
    let mut seen = HashSet::new();

    for local_id in &cfg.members {
        let Ok(Some(row)) = hub.store.bot(local_id) else {
            continue;
        };
        if row.deleted {
            continue;
        }
        let handle = hub.network.handle_of(local_id).unwrap_or_else(|| handles::handle(&row.config.name));
        let address = format!("{handle}@{my_name}");
        let key = address.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        roster.push(RemoteMember {
            address,
            name: row.config.name,
            computer: my_name.clone(),
            avatar_color: row.config.avatar_color,
            avatar_shape: row.config.avatar_shape,
        });
    }

    for remote in &cfg.remote_members {
        let (handle, computer) = split_member_address(&remote.address, &remote.computer);
        let address = format!("{handle}@{computer}");
        let key = address.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        roster.push(RemoteMember {
            address,
            name: remote.name.clone(),
            computer,
            avatar_color: remote.avatar_color.clone(),
            avatar_shape: remote.avatar_shape.clone(),
        });
    }

    roster
}

/// Computers on `current` that were not on `previous`.
fn joining_computers(current: &[RemoteMember], previous: &[RemoteMember]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut joined = Vec::new();
    for member in current {
        if member.computer.is_empty() || previous.iter().any(|old| old.computer.eq_ignore_ascii_case(&member.computer))
        {
            continue;
        }
        if seen.insert(member.computer.to_ascii_lowercase()) {
            joined.push(member.computer.clone());
        }
    }
    joined
}

/// A computer hears a space for the first time only from its origin. Anyone else skips that peer;
/// the origin sends the definition.
fn sends_definition(origin_here: bool, joining: bool) -> bool {
    !joining || origin_here
}

/// The origin sends the transcript already in the room when a computer first joins.
fn sends_transcript(origin_here: bool, joining: bool, deleted: bool) -> bool {
    origin_here && joining && !deleted
}

/// Finished lines a peer should already have, oldest first.
fn shareable_history(hub: &Hub, bot_id: &str) -> Vec<Entry> {
    const PAGE: i64 = 200;
    let mut before = i64::MAX;
    let mut pages = Vec::new();
    loop {
        let Ok(page) = hub.store.history(bot_id, before, PAGE) else { break };
        let Some(oldest) = page.first() else { break };
        let oldest_seq = oldest.seq;
        let more = i64::try_from(page.len()).is_ok_and(|n| n == PAGE);
        pages.push(page);
        if !more {
            break;
        }
        before = oldest_seq;
    }
    pages.into_iter().rev().flatten().filter(shareable_line).collect()
}

fn shareable_line(entry: &Entry) -> bool {
    match entry.kind.as_str() {
        "user" | "notice" => true,
        "agent" => entry.data["final"] == true,
        _ => false,
    }
}

/// Broadcasts Shared Space metadata (create, edit, or delete) to every participating peer computer.
pub fn sync_to_peers(hub: &Arc<Hub>, cfg: &BotConfig, previous_remotes: &[RemoteMember], deleted: bool) {
    fanout(hub, cfg, previous_remotes, deleted, false);
}

/// The origin tells computers that were not in the space yet. Existing peers already applied the
/// editor's copy of this version.
fn introduce_computers(hub: &Arc<Hub>, cfg: &BotConfig, previous_remotes: &[RemoteMember]) {
    fanout(hub, cfg, previous_remotes, false, true);
}

fn fanout(hub: &Arc<Hub>, cfg: &BotConfig, previous_remotes: &[RemoteMember], deleted: bool, only_new: bool) {
    let Some(space) = cfg.shared_space.clone() else {
        return;
    };
    let Some(slot) = slot_for_space(hub, &space.network, &cfg.remote_members)
        .or_else(|| slot_for_space(hub, &space.network, previous_remotes))
    else {
        return;
    };
    let my_name = slot.node.name().unwrap_or_default();
    let origin_here = my_name.eq_ignore_ascii_case(&space.origin);
    let joined = joining_computers(&cfg.remote_members, previous_remotes);
    let roster = canonical_roster(hub, cfg, &slot);
    let peers = peer_targets(&slot, &my_name, &space.origin, &cfg.remote_members, previous_remotes);
    if peers.is_empty() {
        return;
    }
    let _ = hub.network.send_as(HANDLE);
    let control = json!({
        "kind": "sync",
        "spaceId": space.space_id,
        "network": space.network,
        "origin": space.origin,
        "editor": space.editor,
        "version": space.version,
        "deleted": deleted,
    });
    // Name, description and roster ride in the body. Meta is capped at 16 KiB, and a full roster
    // plus a long description does not fit there.
    let body = json!({"name": cfg.name, "description": cfg.description, "roster": roster}).to_string();
    let backfill = if origin_here && !deleted && peers.iter().any(|(computer, _)| is_joined(&joined, computer)) {
        shareable_history(hub, &cfg.id)
    } else {
        Vec::new()
    };
    for (computer, agent) in peers {
        let joining = is_joined(&joined, &computer);
        if only_new && !joining {
            continue;
        }
        if !sends_definition(origin_here, joining) {
            continue;
        }
        let mut jobs = vec![LetterJob {
            node: slot.node.clone(),
            computer: computer.clone(),
            agent: agent.clone(),
            control: control.clone(),
            body: body.clone(),
            kind: "sync",
        }];
        if sends_transcript(origin_here, joining, deleted) {
            for entry in &backfill {
                let (entry_control, text) = entry_wire(hub, &space.space_id, entry, &my_name);
                jobs.push(LetterJob {
                    node: slot.node.clone(),
                    computer: computer.clone(),
                    agent: agent.clone(),
                    control: entry_control,
                    body: text,
                    kind: "entry",
                });
            }
        }
        enqueue_many(hub, jobs);
    }
}

fn is_joined(joined: &[String], computer: &str) -> bool {
    joined.iter().any(|name| name.eq_ignore_ascii_case(computer))
}

/// The wire form of one finished line. `createdAt` is the origin's clock, so a peer stores that
/// time instead of the moment the letter arrived.
fn entry_wire(hub: &Hub, space_id: &str, entry: &Entry, my_name: &str) -> (Value, String) {
    let author = entry.data["author"].as_str().map(|raw| canonical_author(hub, my_name, raw));
    let sender_computer = if entry.kind == "user" {
        Some(
            entry.data["senderComputer"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map_or_else(|| my_name.to_owned(), str::to_owned),
        )
    } else {
        None
    };
    let text = entry.data["text"].as_str().unwrap_or_default();
    let control = json!({
        "kind": "entry",
        "spaceId": space_id,
        "entryId": entry.id,
        "entryKind": entry.kind,
        "author": author,
        "senderComputer": sender_computer,
        "senderAgent": entry.data["senderAgent"].as_str().filter(|s| !s.is_empty()),
        "replyTo": quote_for_wire(hub, my_name, entry.data.get("replyTo")),
        "level": entry.data.get("level").cloned().unwrap_or(Value::Null),
        "createdAt": entry.created_at,
        "emptyText": text.is_empty(),
    });
    (control, text.to_owned())
}

/// Broadcasts a finalized transcript entry (`user`, `agent`, or `notice`) from a Shared Space to
/// every participating peer computer (optionally skipping `skip_computer`).
pub fn broadcast_entry(hub: &Arc<Hub>, group: &BotConfig, entry: &Entry, skip_computer: Option<&str>) {
    let Some(space) = group.shared_space.as_ref() else {
        return;
    };
    if !matches!(entry.kind.as_str(), "user" | "agent" | "notice") {
        return;
    }
    if entry.kind == "agent" && entry.data["final"] != true {
        return;
    }
    let Some(slot) = slot_for_space(hub, &space.network, &group.remote_members) else {
        return;
    };
    let my_name = slot.node.name().unwrap_or_default();
    let peers = peer_targets(&slot, &my_name, &space.origin, &group.remote_members, &[]);
    if peers.is_empty() {
        return;
    }
    let _ = hub.network.send_as(HANDLE);
    let (control, text) = entry_wire(hub, &space.space_id, entry, &my_name);
    for (computer, agent) in peers {
        if skip_computer.is_some_and(|s| s.eq_ignore_ascii_case(&computer)) {
            continue;
        }
        spawn_space(hub, slot.node.clone(), computer, agent, control.clone(), text.clone(), "entry");
    }
}

/// Forwards a user message posted on a non-origin peer computer to the Shared Space's `origin`
/// coordinator so `origin` runs the room turn and replicates replies to every participant.
pub fn post_from_peer(hub: &Arc<Hub>, group: &BotConfig, entry: &Entry) {
    let Some(space) = group.shared_space.clone() else {
        return;
    };
    let Some(slot) = slot_for_space(hub, &space.network, &group.remote_members) else {
        offline_notice(hub, &group.id, &space.origin);
        return;
    };
    let my_name = slot.node.name().unwrap_or_default();
    let Some(anchor) = anchor_agent(&slot, &space.origin, &group.remote_members, &[]) else {
        offline_notice(hub, &group.id, &space.origin);
        return;
    };
    let _ = hub.network.send_as(HANDLE);
    let text = entry.data["text"].as_str().unwrap_or_default().to_owned();
    let control = json!({
        "kind": "post",
        "spaceId": space.space_id,
        "entryId": entry.id,
        "senderComputer": my_name,
        "senderAgent": HANDLE,
        "replyTo": quote_for_wire(hub, &my_name, entry.data.get("replyTo")),
        "emptyText": text.is_empty(),
    });
    let hub = hub.clone();
    let group_id = group.id.clone();
    let origin_name = space.origin;
    let node = slot.node.clone();
    tokio::spawn(async move {
        let outcome = send_parts(&node, &origin_name, &anchor, &control, &text).await;
        if outcome != "delivered" {
            offline_notice(&hub, &group_id, &origin_name);
        }
        capture(&hub, "post", "outbound", if outcome == "queued" { "offline" } else { outcome });
    });
}

/// Forwards a Stop press on a non-origin peer computer to the Shared Space's `origin` coordinator.
pub fn stop_from_peer(hub: &Hub, group: &BotConfig) {
    let Some(space) = group.shared_space.clone() else {
        return;
    };
    let Some(slot) = slot_for_space(hub, &space.network, &group.remote_members) else {
        return;
    };
    let Some(anchor) = anchor_agent(&slot, &space.origin, &group.remote_members, &[]) else {
        return;
    };
    let stop_id = uuid::Uuid::new_v4().to_string();
    let meta = json!({
        "sync": true,
        META_KEY: {
            "kind": "stop",
            "spaceId": space.space_id,
            "stopId": stop_id,
        }
    });
    let _ = hub.network.send_as(HANDLE);
    let origin = space.origin;
    tokio::spawn(async move {
        let mut letter =
            Letter::new(HANDLE, Address { agent: anchor, computer: origin.clone() }, "Stop shared space").meta(meta);
        letter.wake = false;
        if let Err(error) = slot.node.send(letter).await {
            tracing::warn!(
                origin = %origin,
                error = format!("{error:#}"),
                "shared space stop forward failed"
            );
        }
    });
}

/// Handles an inbound `codyncSpace` message from a peer computer in `codync-network`.
/// Returns `true` when `m` carried a `codyncSpace` envelope and was handled.
pub fn take(hub: &Arc<Hub>, network: &str, m: &Message) -> bool {
    let Some(payload) = m.meta.as_ref().and_then(|v| v.get(META_KEY).cloned()) else {
        return false;
    };
    let Some(payload) = assemble(hub, network, m, payload) else {
        return true;
    };
    if payload.is_null() {
        return true;
    }
    let kind = payload["kind"].as_str().unwrap_or_default();
    match kind {
        "sync" => handle_sync(hub, network, m, &payload),
        "entry" => handle_entry(hub, network, m, &payload, true),
        "post" => handle_post(hub, network, m, &payload),
        "stop" => handle_stop(hub, network, m, &payload),
        "activity" => handle_activity(hub, network, m, &payload),
        _ => {
            tracing::warn!(kind, from = %m.from, "ignored unknown shared space envelope");
            capture(hub, "unknown", "inbound", "ignored");
        }
    }
    true
}

/// Joins a multi-part body and, for a sync, copies name, description and roster out of it.
/// `None` while a later part is still missing. Parts from another network, sender or target
/// stay in their own buffer, and a part that arrived under a different access drops the letter.
fn assemble(hub: &Arc<Hub>, network: &str, m: &Message, mut payload: Value) -> Option<Value> {
    let parts = payload["parts"].as_u64().unwrap_or(1).max(1);
    let part = payload["part"].as_u64().unwrap_or(0);
    if !part_count_ok(parts) {
        capture(hub, payload["kind"].as_str().unwrap_or("unknown"), "inbound", "too_large");
        return Some(Value::Null);
    }
    let text = if parts == 1 {
        if payload["emptyText"] == true { String::new() } else { m.body.clone() }
    } else {
        let key = part_key(network, m, &payload);
        let count = usize::try_from(parts).unwrap_or(1);
        let mut pending = hub.space_pending.locked();
        if pending.parts.len() >= MAX_HELD && !pending.parts.contains_key(&key) {
            pending.parts.clear();
        }
        let stored = {
            let slots = pending.parts.entry(key.clone()).or_insert_with(|| vec![None; count]);
            if slots.len() != count {
                *slots = vec![None; count];
            }
            if slots.iter().flatten().any(|held| held.access != m.access) {
                Err(())
            } else {
                if let Some(slot) = usize::try_from(part).ok().and_then(|index| slots.get_mut(index)) {
                    *slot = Some(HeldPart { body: m.body.clone(), access: m.access });
                }
                if slots.iter().any(Option::is_none) {
                    Ok(None)
                } else {
                    Ok(Some(slots.iter().flatten().map(|held| held.body.clone()).collect::<Vec<_>>()))
                }
            }
        };
        match stored {
            Err(()) => {
                pending.parts.remove(&key);
                drop(pending);
                capture(hub, payload["kind"].as_str().unwrap_or("unknown"), "inbound", "mixed_access");
                return Some(Value::Null);
            }
            Ok(None) => return None,
            Ok(Some(pieces)) => {
                pending.parts.remove(&key);
                if payload["emptyText"] == true { String::new() } else { pieces.concat() }
            }
        }
    };
    if payload["kind"] == "sync" {
        if let Ok(doc) = serde_json::from_str::<Value>(&text) {
            for key in ["name", "description", "roster"] {
                if let Some(value) = doc.get(key) {
                    payload[key] = value.clone();
                }
            }
        }
    } else {
        payload["text"] = json!(text);
    }
    Some(payload)
}

/// Network, sender and target sit in the key. A peer who knows the message fields cannot plant
/// a replacement part into someone else's letter.
fn part_key(network: &str, m: &Message, payload: &Value) -> String {
    format!(
        "{network}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        m.from.computer,
        m.from.agent,
        m.to,
        payload["kind"].as_str().unwrap_or(""),
        payload["spaceId"].as_str().unwrap_or(""),
        payload["entryId"].as_str().or_else(|| payload["stopId"].as_str()).unwrap_or(""),
        payload["version"].as_u64().unwrap_or(0),
        payload["editor"].as_str().unwrap_or("")
    )
}

const DISSOLVED_PREFIX: &str = "space.dissolved.";

fn dissolved_key(space_id: &str) -> String {
    format!("{DISSOLVED_PREFIX}{space_id}")
}

/// The origin deleted this space. A later definition, even from the origin, does not bring it back.
pub(crate) fn mark_dissolved(hub: &Hub, space_id: &str) {
    if let Err(error) = hub.store.kv_set(&dissolved_key(space_id), "1") {
        tracing::warn!(error = format!("{error:#}"), "couldn't remember a dissolved shared space");
    }
}

fn space_dissolved(hub: &Hub, space_id: &str) -> bool {
    hub.store.kv_get(&dissolved_key(space_id)).is_some()
}

/// What an inbound definition does with a space this computer no longer lists.
enum Reopen {
    /// No deleted row. The definition creates the space.
    Fresh,
    /// This computer had left. The deleted row is gone, so the origin's definition can save it again.
    Purged,
    /// The origin deleted the space. It stays deleted.
    Dissolved,
    /// A deleted row exists, and this sender is not the origin that space was saved with.
    Rejected,
}

/// A local departure is not the origin deleting the space. Only that origin, on the network the
/// space was saved with, may invite the computer back. The same computer name on another network
/// does not.
fn reopen_left_space(
    hub: &Hub,
    space_id: &str,
    from_computer: &str,
    arrival_id: &str,
    arrival_name: &str,
    network_id: Option<&str>,
) -> Reopen {
    if space_dissolved(hub, space_id) {
        return Reopen::Dissolved;
    }
    let Some(row) = hub.store.bot(&bot_id(space_id)).ok().flatten().filter(|row| row.deleted) else {
        return Reopen::Fresh;
    };
    let Some(space) = row.config.shared_space.as_ref() else {
        return Reopen::Rejected;
    };
    if !network_keys_match(&space.network, arrival_id, arrival_name, network_id) {
        return Reopen::Rejected;
    }
    if space.origin.is_empty() || !from_computer.eq_ignore_ascii_case(&space.origin) {
        return Reopen::Rejected;
    }
    if hub.store.purge_bot(&bot_id(space_id)).is_err() {
        return Reopen::Rejected;
    }
    Reopen::Purged
}

/// `saved` is this arrival: its slot id, its name, or the network id. An empty saved network
/// matches nothing, so a row that lost its network cannot be reopened from whichever letter arrives.
fn network_keys_match(saved: &str, arrival_id: &str, arrival_name: &str, network_id: Option<&str>) -> bool {
    !saved.is_empty() && (saved == arrival_id || arrival_name.eq_ignore_ascii_case(saved) || network_id == Some(saved))
}

/// An existing space keeps the network it was saved with. A new one uses the network the letter
/// names, or this arrival when the letter names none. `offered` is ignored when `saved` is set,
/// so a participant cannot replace the room's network.
fn stored_network(saved: Option<&str>, offered: &str, arrival: &str) -> String {
    if let Some(saved) = saved.map(str::trim).filter(|network| !network.is_empty()) {
        return saved.to_owned();
    }
    let offered = offered.trim();
    if !offered.is_empty() {
        return offered.to_owned();
    }
    arrival.to_owned()
}

/// A post that rode the notice budget (`wake: false`, `sync: true`). Starting the room from it
/// would spend that higher budget on agent work.
fn post_on_notice_budget(m: &Message) -> bool {
    !m.wake && m.meta.as_ref().and_then(|meta| meta.get("sync")).and_then(Value::as_bool) == Some(true)
}

fn handle_sync(hub: &Arc<Hub>, network: &str, m: &Message, payload: &Value) {
    if m.access == Access::Deny {
        capture(hub, "sync", "inbound", "denied");
        return;
    }
    let Some(space_id) = payload["spaceId"].as_str().filter(|id| valid_space_id(id)) else {
        capture(hub, "sync", "inbound", "invalid");
        return;
    };
    let Some(origin) = payload["origin"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
        capture(hub, "sync", "inbound", "invalid");
        return;
    };
    let version = payload["version"].as_u64().unwrap_or(1);
    let deleted = payload["deleted"] == true;
    let Ok(slot) = hub.network.slot(Some(network)) else {
        capture(hub, "sync", "inbound", "no_slot");
        return;
    };
    let Some(my_name) = slot.node.name() else {
        capture(hub, "sync", "inbound", "no_name");
        return;
    };

    let existing = find_by_space_id(hub, space_id);
    let previous_remotes = existing.as_ref().map(|cfg| cfg.remote_members.clone()).unwrap_or_default();
    let editor = payload["editor"].as_str().unwrap_or("").trim().to_owned();
    if let Some(prev) = existing.as_ref()
        && let Some(saved) = prev.shared_space.as_ref()
    {
        if !on_this_network(&slot, &saved.network) {
            capture(hub, "sync", "inbound", "wrong_network");
            return;
        }
        if !is_participant_computer(prev, &m.from.computer) {
            capture(hub, "sync", "inbound", "unauthorized_peer");
            return;
        }
        if !origin.eq_ignore_ascii_case(&saved.origin) {
            capture(hub, "sync", "inbound", "unauthorized_peer");
            return;
        }
        if !outranks(version, &editor, saved.version, &saved.editor) {
            capture(hub, "sync", "inbound", "stale");
            return;
        }
    } else if existing.is_none() {
        if !m.from.computer.eq_ignore_ascii_case(origin) {
            capture(hub, "sync", "inbound", "unauthorized_peer");
            return;
        }
        let named = payload["network"].as_str().unwrap_or("");
        if !named.is_empty() && !on_this_network(&slot, named) {
            capture(hub, "sync", "inbound", "wrong_network");
            return;
        }
        // The origin deleting the space is permanent. A computer that only left can be invited again,
        // and only on the network that space was saved with.
        let network_id = slot.node.network_id();
        match reopen_left_space(hub, space_id, &m.from.computer, &slot.id, &slot.name, network_id.as_deref()) {
            Reopen::Dissolved => {
                capture(hub, "sync", "inbound", "dissolved");
                return;
            }
            Reopen::Rejected => {
                capture(hub, "sync", "inbound", "unauthorized_peer");
                return;
            }
            Reopen::Fresh | Reopen::Purged => {}
        }
    }

    if deleted {
        let Some(prev) = existing else {
            capture(hub, "sync", "inbound", "unauthorized_peer");
            return;
        };
        let from_origin = prev.shared_space.as_ref().is_some_and(|s| s.origin.eq_ignore_ascii_case(&m.from.computer));
        if !from_origin {
            capture(hub, "sync", "inbound", "unauthorized_peer");
            return;
        }
        super::stop(hub, &prev.id);
        for member in &prev.members {
            super::chats::forget(hub, &prev.id, member);
        }
        if hub.store.delete_bot(&prev.id).is_ok() {
            hub.emit_bot(&prev.id);
        }
        mark_dissolved(hub, space_id);
        capture(hub, "sync", "inbound", "deleted");
        return;
    }

    let raw_roster: Vec<RemoteMember> = serde_json::from_value(payload["roster"].clone()).unwrap_or_default();
    if raw_roster.is_empty() || raw_roster.len() > MAX_ROSTER {
        capture(hub, "sync", "inbound", "invalid_roster");
        return;
    }

    let (local_members, remote_members) = split_roster_for_local(hub, &slot, &my_name, &raw_roster);
    // Do not let an unsolicited sync create a space on a computer with zero offered local bots in it.
    if existing.is_none() && local_members.is_empty() {
        capture(hub, "sync", "inbound", "no_local_member");
        return;
    }
    if local_members.is_empty() && remote_members.is_empty() {
        capture(hub, "sync", "inbound", "empty");
        return;
    }

    let name = payload["name"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| "Shared space".into(), |s| s.chars().take(MAX_NAME_LEN).collect::<String>());
    let description = payload["description"]
        .as_str()
        .map(|s| s.trim().chars().take(MAX_DESC_LEN).collect::<String>())
        .unwrap_or_default();
    let offered = payload["network"].as_str().unwrap_or("");
    let arrival_network = slot.node.network_id().unwrap_or_else(|| slot.name.clone());

    let cfg = if let Some(mut prev) = existing {
        let removed: Vec<String> = prev.members.iter().filter(|id| !local_members.contains(id)).cloned().collect();
        prev.name = name;
        prev.description = description;
        prev.members = local_members;
        prev.remote_members = remote_members;
        // The letter was checked against the saved network. Its own `network` field is not
        // written: a participant must not move the room onto another network.
        let network =
            stored_network(prev.shared_space.as_ref().map(|space| space.network.as_str()), "", &arrival_network);
        prev.shared_space = Some(SharedSpace {
            space_id: space_id.to_owned(),
            network,
            origin: origin.to_owned(),
            editor: editor.clone(),
            version,
        });
        for gone in &removed {
            super::chats::forget(hub, &prev.id, gone);
        }
        prev
    } else {
        let id = bot_id(space_id);
        let mut cfg: BotConfig = match serde_json::from_value(json!({
            "id": id,
            "kind": BotKind::Group,
            "name": name,
            "description": description,
            "members": local_members,
            "remoteMembers": remote_members,
            "sharedSpace": {
                "spaceId": space_id,
                "network": stored_network(None, offered, &arrival_network),
                "origin": origin,
                "editor": editor,
                "version": version,
            },
        })) {
            Ok(cfg) => cfg,
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "couldn't construct synced shared space");
                capture(hub, "sync", "inbound", "failed");
                return;
            }
        };
        cfg.created_at = crate::store::now_ms();
        cfg
    };

    if let Err(error) = hub.store.save_bot(&cfg) {
        tracing::warn!(error = format!("{error:#}"), space = %space_id, "couldn't save synced shared space");
        capture(hub, "sync", "inbound", "failed");
        return;
    }
    hub.emit_bot(&cfg.id);
    // A peer added a computer this one did not have. Only the origin's letter is accepted there,
    // so this computer sends the definition and the transcript so far.
    if !m.from.computer.eq_ignore_ascii_case(&my_name)
        && is_origin(hub, &cfg)
        && !joining_computers(&cfg.remote_members, &previous_remotes).is_empty()
    {
        introduce_computers(hub, &cfg, &previous_remotes);
    }
    capture(hub, "sync", "inbound", "applied");
    flush_early(hub, space_id);
}

fn handle_entry(hub: &Arc<Hub>, network: &str, m: &Message, payload: &Value, buffer: bool) {
    if m.access == Access::Deny {
        capture(hub, "entry", "inbound", "denied");
        return;
    }
    let Some(space_id) = payload["spaceId"].as_str().filter(|id| valid_space_id(id)) else {
        return;
    };
    let Some(space) = find_by_space_id(hub, space_id) else {
        if buffer {
            hold_early(hub, network, m, payload);
        }
        capture(hub, "entry", "inbound", "unknown_space");
        return;
    };
    if !on_space_network(hub, network, &space) {
        capture(hub, "entry", "inbound", "wrong_network");
        return;
    }
    if !is_participant_computer(&space, &m.from.computer) {
        capture(hub, "entry", "inbound", "unauthorized_peer");
        return;
    }
    let Some(entry_id) = payload["entryId"].as_str().filter(|id| !id.is_empty() && id.len() <= 128) else {
        return;
    };
    // Strictly allow only passive transcript kinds — never permission or question cards from a peer.
    let kind = match payload["entryKind"].as_str().unwrap_or_default() {
        "user" => EntryKind::User,
        "agent" => EntryKind::Agent,
        "notice" => EntryKind::Notice,
        _ => {
            capture(hub, "entry", "inbound", "rejected_kind");
            return;
        }
    };
    let text = payload["text"].as_str().unwrap_or_default();
    if text.len() > MAX_ENTRY_TEXT {
        capture(hub, "entry", "inbound", "too_large");
        return;
    }
    let Ok(slot) = hub.network.slot(Some(network)) else {
        return;
    };
    let my_name = slot.node.name().unwrap_or_default();
    let mut data = json!({ "text": text });
    if kind == EntryKind::Agent {
        data["final"] = json!(true);
        if let Some(raw_author) = payload["author"].as_str().filter(|s| !s.is_empty()) {
            data["author"] = json!(localize_author(hub, &slot, &my_name, raw_author));
        }
    } else if kind == EntryKind::User {
        if let Some(sender) = payload["senderComputer"].as_str().filter(|s| !s.is_empty())
            && !sender.eq_ignore_ascii_case(&my_name)
        {
            data["senderComputer"] = json!(sender);
        }
    } else if let Some(level) = payload["level"].as_str().filter(|s| !s.is_empty()) {
        data["level"] = json!(level);
    }
    if let Some(reply_to) = payload.get("replyTo").filter(|v| v.is_object()) {
        data["replyTo"] = localize_reply(hub, &slot, &my_name, reply_to);
    }
    // A peer's words stay under the access they arrived with, including a copy saved before the
    // space existed. A later turn on this computer must not read them at Allow.
    if m.access.is_ceiling()
        && let Err(error) = crate::chat::team::conversation::hold(
            &hub.store,
            &space.id,
            payload["senderComputer"].as_str().unwrap_or(&m.from.computer),
            m.access,
        )
    {
        tracing::warn!(space = %space.id, error = format!("{error:#}"), "couldn't hold shared space ceiling");
    }

    let lane = Lane::main(&space.id);
    let turn = hub.store.max_turn(&space.id).max(1);
    // The origin's clock, so this copy sorts and reads as it did there when letters arrive in order.
    let created_at = payload["createdAt"].as_i64().filter(|at| *at > 0);
    match hub.add_entry_once_at(entry_id, &lane, kind, turn, &data, created_at) {
        Ok((_, added)) => capture(hub, "entry", "inbound", if added { "applied" } else { "duplicate" }),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), space = %space_id, "couldn't save synced space entry");
            capture(hub, "entry", "inbound", "failed");
        }
    }
}

fn handle_post(hub: &Arc<Hub>, network: &str, m: &Message, payload: &Value) {
    if m.access == Access::Deny {
        capture(hub, "post", "inbound", "denied");
        return;
    }
    let Some(space_id) = payload["spaceId"].as_str().filter(|id| valid_space_id(id)) else {
        return;
    };
    let Some(space) = find_by_space_id(hub, space_id) else {
        capture(hub, "post", "inbound", "unknown_space");
        return;
    };
    if !on_space_network(hub, network, &space) {
        capture(hub, "post", "inbound", "wrong_network");
        return;
    }
    if !is_origin(hub, &space) || !is_participant_computer(&space, &m.from.computer) {
        capture(hub, "post", "inbound", "unauthorized_peer");
        return;
    }
    // A notice (`wake: false` and `sync: true`) is the higher budget. It must not start the room:
    // that work is what the waking budget counts.
    if post_on_notice_budget(m) {
        capture(hub, "post", "inbound", "work_limited");
        return;
    }
    let Some(entry_id) = payload["entryId"].as_str().filter(|id| !id.is_empty() && id.len() <= 128) else {
        return;
    };
    let text = payload["text"].as_str().unwrap_or_default().trim();
    if text.is_empty() || text.len() > MAX_ENTRY_TEXT {
        capture(hub, "post", "inbound", "invalid_text");
        return;
    }
    let mut data = json!({
        "text": text,
        "senderComputer": m.from.computer,
        "senderAgent": m.from.agent,
    });
    if let Some(reply_to) = payload.get("replyTo").filter(|v| v.is_object()) {
        let Ok(slot) = hub.network.slot(Some(network)) else {
            capture(hub, "post", "inbound", "no_slot");
            return;
        };
        let my_name = slot.node.name().unwrap_or_default();
        data["replyTo"] = localize_reply(hub, &slot, &my_name, reply_to);
    }
    let lane = Lane::main(&space.id);
    let turn = hub.store.max_turn(&space.id) + 1;
    let Ok((entry, added)) = hub.add_entry_once(entry_id, &lane, EntryKind::User, turn, &data) else {
        capture(hub, "post", "inbound", "failed");
        return;
    };
    if !added {
        capture(hub, "post", "inbound", "duplicate");
        return;
    }
    if m.access.is_ceiling()
        && let Err(error) = crate::chat::team::conversation::hold(&hub.store, &space.id, &m.from.computer, m.access)
    {
        tracing::warn!(space = %space.id, error = format!("{error:#}"), "couldn't hold shared space ceiling");
    }
    broadcast_entry(hub, &space, &entry, Some(&m.from.computer));
    super::start(hub, &space, lane);
    capture(hub, "post", "inbound", "started");
}

/// The origin's room became busy or idle. Peers show that, so Stop is available while the turn runs elsewhere.
pub fn announce_activity(hub: &Hub, id: &str) {
    let Ok(Some(row)) = hub.store.bot(id) else {
        return;
    };
    let cfg = &row.config;
    if !cfg.is_shared_space() || !is_origin(hub, cfg) {
        return;
    }
    let Some(space) = cfg.shared_space.clone() else {
        return;
    };
    let Some(slot) = slot_for_space(hub, &space.network, &cfg.remote_members) else {
        return;
    };
    let Some(my_name) = slot.node.name() else {
        return;
    };
    let peers = peer_targets(&slot, &my_name, &space.origin, &cfg.remote_members, &[]);
    if peers.is_empty() {
        return;
    }
    let rt = hub.group_runtime(cfg);
    let status_value = serde_json::json!(rt.status);
    let word = status_value.as_str().unwrap_or("idle");
    let snapshot = format!("{word}\n{}\n{}", rt.activity, rt.started_at.unwrap_or(0));
    let Some(hub) = hub.me() else {
        return;
    };
    if !hub.group_remote.note_announced(id, &snapshot) {
        return;
    }
    let _ = hub.network.send_as(HANDLE);
    let control = json!({
        "kind": "activity",
        "spaceId": space.space_id,
        "status": word,
        "activity": rt.activity,
        "startedAt": rt.started_at,
    });
    for (computer, agent) in peers {
        spawn_space(&hub, slot.node.clone(), computer, agent, control.clone(), " ".to_owned(), "activity");
    }
}

fn handle_activity(hub: &Arc<Hub>, network: &str, m: &Message, payload: &Value) {
    let Some(space_id) = payload["spaceId"].as_str().filter(|id| valid_space_id(id)) else {
        return;
    };
    let Some(space) = find_by_space_id(hub, space_id) else {
        return;
    };
    if !on_space_network(hub, network, &space) {
        capture(hub, "activity", "inbound", "wrong_network");
        return;
    }
    let from_origin = space.shared_space.as_ref().is_some_and(|s| s.origin.eq_ignore_ascii_case(&m.from.computer));
    if !from_origin {
        capture(hub, "activity", "inbound", "unauthorized_peer");
        return;
    }
    let word = payload["status"].as_str().unwrap_or("idle");
    if word == "idle" {
        hub.group_remote.clear_shared(hub, &space.id);
        capture(hub, "activity", "inbound", "stopped");
        return;
    }
    let status = match word {
        "needsYou" => crate::hub::BotStatus::NeedsYou,
        "failed" => crate::hub::BotStatus::Failed,
        _ => crate::hub::BotStatus::Working,
    };
    let activity = payload["activity"].as_str().unwrap_or("Working…").to_owned();
    let started_at = payload["startedAt"].as_i64();
    hub.group_remote.set_shared(hub, &space.id, status, activity, started_at);
    capture(hub, "activity", "inbound", "started");
}

fn handle_stop(hub: &Arc<Hub>, network: &str, m: &Message, payload: &Value) {
    if m.access == Access::Deny {
        capture(hub, "stop", "inbound", "denied");
        return;
    }
    let Some(space_id) = payload["spaceId"].as_str().filter(|id| valid_space_id(id)) else {
        return;
    };
    let Some(space) = find_by_space_id(hub, space_id) else {
        return;
    };
    if !on_space_network(hub, network, &space) {
        capture(hub, "stop", "inbound", "wrong_network");
        return;
    }
    if !is_origin(hub, &space) || !is_participant_computer(&space, &m.from.computer) {
        capture(hub, "stop", "inbound", "unauthorized_peer");
        return;
    }
    super::stop(hub, &space.id);
    capture(hub, "stop", "inbound", "stopped");
}

fn is_participant_computer(space: &BotConfig, computer: &str) -> bool {
    if space.shared_space.as_ref().is_some_and(|s| s.origin.eq_ignore_ascii_case(computer)) {
        return true;
    }
    space.remote_members.iter().any(|m| m.computer.eq_ignore_ascii_case(computer))
}

fn split_member_address(address: &str, fallback_computer: &str) -> (String, String) {
    if let Some((handle, rest)) = address.rsplit_once('@') {
        let (computer, _) = crate::network::split_computer(rest);
        let comp = if computer.is_empty() { fallback_computer } else { computer };
        return (handle.to_owned(), comp.to_owned());
    }
    (address.to_owned(), fallback_computer.to_owned())
}

fn split_roster_for_local(
    hub: &Hub,
    slot: &Slot,
    my_name: &str,
    roster: &[RemoteMember],
) -> (Vec<String>, Vec<RemoteMember>) {
    let mut local_ids = Vec::new();
    let mut seen_local = HashSet::new();
    let mut remotes = Vec::new();
    let mut seen_remote = HashSet::new();

    for member in roster {
        let (handle, computer) = split_member_address(&member.address, &member.computer);
        if computer.eq_ignore_ascii_case(my_name) {
            if let Some(local_id) = hub.network.bot_for(&handle)
                && let Ok(Some(row)) = hub.store.bot(&local_id)
                && !row.deleted
                && !row.config.is_group()
                && row.config.offered_to_network
                && seen_local.insert(local_id.clone())
            {
                local_ids.push(local_id);
            }
            continue;
        }
        let target =
            Target { network: slot.id.clone(), address: Address { agent: handle.clone(), computer: computer.clone() } };
        let address = hub.network.address_text(&target);
        if !seen_remote.insert(address.to_ascii_lowercase()) {
            continue;
        }
        let (def_color, def_shape) = RemoteMember::avatar_for(&address);
        remotes.push(RemoteMember {
            address,
            name: if member.name.trim().is_empty() { handle } else { member.name.clone() },
            computer,
            avatar_color: if member.avatar_color.is_empty() { def_color } else { member.avatar_color.clone() },
            avatar_shape: if member.avatar_shape.is_empty() { def_shape } else { member.avatar_shape.clone() },
        });
    }
    (local_ids, remotes)
}

fn canonical_author(hub: &Hub, my_name: &str, raw: &str) -> String {
    if raw.contains('@') {
        let (handle, computer) = split_member_address(raw, my_name);
        return format!("{handle}@{computer}");
    }
    if let Some(handle) = hub.network.handle_of(raw) {
        return format!("{handle}@{my_name}");
    }
    if let Ok(Some(row)) = hub.store.bot(raw) {
        return format!("{}@{my_name}", handles::handle(&row.config.name));
    }
    raw.to_owned()
}

fn localize_author(hub: &Hub, slot: &Slot, my_name: &str, raw: &str) -> String {
    if raw == "user" {
        return "user".to_owned();
    }
    let (handle, computer) = split_member_address(raw, my_name);
    if computer.eq_ignore_ascii_case(my_name)
        && let Some(local_id) = hub.network.bot_for(&handle)
    {
        return local_id;
    }
    let target = Target { network: slot.id.clone(), address: Address { agent: handle, computer } };
    hub.network.address_text(&target)
}

fn peer_targets(
    slot: &Slot,
    my_name: &str,
    origin: &str,
    remotes: &[RemoteMember],
    previous: &[RemoteMember],
) -> Vec<(String, String)> {
    let mut computers = BTreeSet::new();
    for m in remotes.iter().chain(previous) {
        if !m.computer.is_empty() && !m.computer.eq_ignore_ascii_case(my_name) {
            computers.insert(m.computer.clone());
        }
    }
    if !origin.is_empty() && !origin.eq_ignore_ascii_case(my_name) {
        computers.insert(origin.to_owned());
    }
    computers
        .into_iter()
        .filter_map(|computer| {
            let anchor = anchor_agent(slot, &computer, remotes, previous)?;
            Some((computer, anchor))
        })
        .collect()
}

fn anchor_agent(slot: &Slot, computer: &str, remotes: &[RemoteMember], previous: &[RemoteMember]) -> Option<String> {
    if let Some(m) = remotes.iter().chain(previous).find(|m| m.computer.eq_ignore_ascii_case(computer)) {
        let (handle, _) = split_member_address(&m.address, computer);
        if !handle.is_empty() {
            return Some(handle);
        }
    }
    slot.node
        .directory()
        .into_iter()
        .find(|p| p.name.eq_ignore_ascii_case(computer))
        .and_then(|p| p.agents.into_iter().next().map(|a| a.id))
}

fn offline_notice(hub: &Hub, group_id: &str, origin: &str) {
    let lane = Lane::main(group_id);
    let turn = hub.store.max_turn(group_id);
    let _ = hub.add_entry(
        &lane,
        EntryKind::Notice,
        turn,
        &json!({
            "text": format!("{origin} is offline right now."),
            "level": "info",
        }),
    );
}

fn quote_for_wire(hub: &Hub, my_name: &str, reply: Option<&Value>) -> Value {
    let Some(reply) = reply.filter(|v| v.is_object()) else {
        return Value::Null;
    };
    let mut quoted = reply.clone();
    if let Some(author) = quoted["author"].as_str().filter(|author| *author != "user" && !author.is_empty()) {
        quoted["author"] = json!(canonical_author(hub, my_name, author));
    }
    quoted
}

fn localize_reply(hub: &Hub, slot: &Slot, my_name: &str, reply: &Value) -> Value {
    let mut quoted = reply.clone();
    if let Some(author) = quoted["author"].as_str().filter(|author| !author.is_empty()) {
        quoted["author"] = json!(localize_author(hub, slot, my_name, author));
    }
    quoted
}

/// The letter arrived on the network this space belongs to. Computer names are not unique across
/// networks, so a same-named computer elsewhere cannot post, stop, or write the transcript.
fn on_space_network(hub: &Hub, arrival: &str, space: &BotConfig) -> bool {
    let Some(saved) = space.shared_space.as_ref() else {
        return true;
    };
    let Ok(slot) = hub.network.slot(Some(arrival)) else {
        return false;
    };
    on_this_network(&slot, &saved.network)
}

/// A real letter fits in [`MAX_PARTS`]. A larger count is refused before any buffer is allocated.
fn part_count_ok(parts: u64) -> bool {
    (1..=MAX_PARTS).contains(&parts)
}

fn on_this_network(slot: &Slot, network: &str) -> bool {
    let network_id = slot.node.network_id();
    network.is_empty() || network_keys_match(network, &slot.id, &slot.name, network_id.as_deref())
}

/// How `agent` on `computer` may address `member` on this computer. A shared space's post is
/// admitted for one anchor bot; each other local member is checked on its own before it is asked.
pub(super) fn access_to_member(
    hub: &Hub,
    group: &BotConfig,
    computer: &str,
    agent: &str,
    member: &BotConfig,
) -> Access {
    let Some(space) = group.shared_space.as_ref() else {
        return Access::Allow;
    };
    let Some(slot) = slot_for_space(hub, &space.network, &group.remote_members) else {
        return Access::Deny;
    };
    let handle = hub.network.handle_of(&member.id).unwrap_or_else(|| handles::handle(&member.name));
    codync_network::rules::access(&slot.node.rules(), slot.node.default_access(), computer, agent, &handle)
}

fn hold_early(hub: &Arc<Hub>, network: &str, m: &Message, payload: &Value) {
    let mut pending = hub.space_pending.locked();
    if pending.early.len() >= MAX_HELD {
        pending.early.remove(0);
    }
    pending.early.push(EarlyEntry {
        network: network.to_owned(),
        agent: m.from.agent.clone(),
        computer: m.from.computer.clone(),
        access: m.access,
        payload: payload.clone(),
    });
}

fn flush_early(hub: &Arc<Hub>, space_id: &str) {
    let ready: Vec<EarlyEntry> = {
        let mut pending = hub.space_pending.locked();
        let (mine, rest) = std::mem::take(&mut pending.early)
            .into_iter()
            .partition(|entry| entry.payload["spaceId"].as_str() == Some(space_id));
        pending.early = rest;
        mine
    };
    for entry in ready {
        let message = Message {
            id: String::new(),
            from: Address { agent: entry.agent, computer: entry.computer },
            to: String::new(),
            body: String::new(),
            wake: false,
            reply_to: None,
            hops: 0,
            meta: None,
            access: entry.access,
        };
        handle_entry(hub, &entry.network, &message, &entry.payload, false);
    }
}

fn spawn_space(
    hub: &Arc<Hub>,
    node: Arc<codync_network::Node>,
    computer: String,
    agent: String,
    control: Value,
    body: String,
    kind: &'static str,
) {
    enqueue_many(hub, vec![LetterJob { node, computer, agent, control, body, kind }]);
}

/// Queues `jobs` for one computer as a contiguous batch. A later letter cannot pass an earlier one
/// on that computer, including a reply sent just after the user message it answers.
fn enqueue_many(hub: &Arc<Hub>, jobs: Vec<LetterJob>) {
    let Some(first) = jobs.first() else { return };
    let key = first.computer.to_ascii_lowercase();
    let mut lanes = hub.space_outbox.lanes.locked();
    let start = if lanes.contains_key(&key) {
        None
    } else {
        let (tx, rx) = mpsc::unbounded_channel();
        lanes.insert(key.clone(), tx);
        Some(rx)
    };
    let tx = lanes.get(&key).cloned().expect("the computer's lane is inserted before it is used");
    for job in jobs {
        let _ = tx.send(job);
    }
    drop(lanes);
    let Some(mut rx) = start else { return };
    let worker = hub.clone();
    tokio::spawn(async move {
        while let Some(job) = rx.recv().await {
            let outcome = send_parts(&job.node, &job.computer, &job.agent, &job.control, &job.body).await;
            if outcome == "failed" || outcome == "rate_limited" {
                tracing::warn!(peer = %job.computer, kind = job.kind, outcome, "shared space letter failed");
            }
            capture(&worker, job.kind, "outbound", outcome);
        }
    });
}

/// How many times one part is offered again after the receiver asks the sender to slow down.
const NOTICE_TRIES: u32 = 4;

/// The receiver's notice budget (`admit_notice`) says how long to wait. Anything else is a real failure.
fn notice_pause(error: &anyhow::Error) -> Option<Duration> {
    let text = format!("{error:#}");
    if !text.contains("slow down") {
        return None;
    }
    let secs = text
        .split("next one in ")
        .nth(1)
        .and_then(|rest| rest.split(['s', ' ']).next())
        .and_then(|n| n.trim().parse::<u64>().ok())
        .unwrap_or(1);
    Some(Duration::from_secs(secs.max(1)))
}

/// A transcript letter waits out a notice-budget refusal and tries again. A post does not: it
/// spends the work budget, whose wait is minutes, and Stop cannot cancel a send that is asleep.
/// Delivering it later would start the room after Stop.
fn retries_slowdown(kind: Option<&str>) -> bool {
    kind != Some("post")
}

async fn deliver_notice(node: &codync_network::Node, letter: &Letter, retry: bool) -> &'static str {
    let tries = if retry { NOTICE_TRIES } else { 1 };
    for _ in 0..tries {
        match node.send(letter.clone()).await {
            Ok(Sent::Delivered) => return "delivered",
            Ok(Sent::Queued) => return "queued",
            Err(error) => {
                if let Some(pause) = notice_pause(&error) {
                    if retry {
                        tokio::time::sleep(pause).await;
                        continue;
                    }
                    return "rate_limited";
                }
                tracing::warn!(error = format!("{error:#}"), "shared space letter failed");
                return "failed";
            }
        }
    }
    "rate_limited"
}

async fn send_parts(
    node: &codync_network::Node,
    computer: &str,
    agent: &str,
    control: &Value,
    body: &str,
) -> &'static str {
    let pieces = text_chunks(body);
    let parts = pieces.len();
    let mut outcome = "delivered";
    for (part, piece) in pieces.into_iter().enumerate() {
        let mut space = control.clone();
        space["part"] = json!(part);
        space["parts"] = json!(parts);
        // A post starts a room turn, so it is not a notice. The receiver's work budget admits it.
        // Sync, transcript and activity stay on the notice budget.
        let meta = json!({"sync": control["kind"].as_str() != Some("post"), META_KEY: space});
        let mut letter =
            Letter::new(HANDLE, Address { agent: agent.to_owned(), computer: computer.to_owned() }, piece).meta(meta);
        letter.wake = false;
        match deliver_notice(node, &letter, retries_slowdown(control["kind"].as_str())).await {
            "queued" if outcome == "delivered" => outcome = "queued",
            "delivered" | "queued" => {}
            other => return other,
        }
    }
    outcome
}

/// Publishes one finished line of a shared space this computer coordinates. Tool replies
/// (`send_message`) and the turn's own final text both come through here.
pub fn broadcast_saved(hub: &Arc<Hub>, entry: &Entry) {
    let share = matches!(entry.kind.as_str(), "user" | "notice") || entry.data["final"] == true;
    if !share {
        return;
    }
    let Ok(Some(row)) = hub.store.bot(&entry.bot_id) else {
        return;
    };
    if row.config.is_shared_space() && is_origin(hub, &row.config) {
        broadcast_entry(hub, &row.config, entry, None);
    }
}

fn capture(hub: &Hub, kind: &str, direction: &str, outcome: &str) {
    let props = json!({
        "kind": kind,
        "direction": direction,
        "outcome": outcome,
    });
    analytics::capture(hub, Event::SharedSpaceSynced, props.as_object().cloned().unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::{editor_after, outranks, text_chunks};

    #[test]
    fn a_later_version_replaces_an_earlier_one() {
        assert!(outranks(2, "a", 1, "z"));
        assert!(!outranks(1, "z", 2, "a"));
    }

    #[test]
    fn equal_versions_keep_the_editor_that_sorts_later() {
        assert!(outranks(2, "mac-mini", 2, "laptop"));
        assert!(!outranks(2, "laptop", 2, "mac-mini"));
        assert!(!outranks(2, "Laptop", 2, "laptop"));
        assert!(editor_after("zed", ""));
        assert!(!editor_after("", "zed"));
        assert!(!editor_after("", ""));
    }

    #[test]
    fn message_text_splits_on_the_wire_limit_and_char_boundaries() {
        let limit = codync_network::MAX_BODY;
        let long = "a".repeat(limit + 10);
        let chunks = text_chunks(&long);
        assert_eq!(chunks.len(), 2);
        assert!(chunks.iter().all(|chunk| chunk.len() <= limit));
        assert_eq!(chunks.concat(), long);

        let han = "字".repeat(limit / 3 + 2);
        let split = text_chunks(&han);
        assert!(split.len() > 1);
        assert!(split.iter().all(|chunk| chunk.len() <= limit && chunk.is_char_boundary(chunk.len())));
        assert_eq!(split.concat(), han);

        assert_eq!(text_chunks(""), vec![" ".to_owned()]);
    }

    #[test]
    fn a_letter_may_arrive_in_only_a_few_parts() {
        assert!(super::part_count_ok(1));
        assert!(super::part_count_ok(4), "256 KiB of text still fits");
        assert!(super::part_count_ok(super::MAX_PARTS));
        assert!(!super::part_count_ok(super::MAX_PARTS + 1));
        assert!(!super::part_count_ok(1_000_000_000));
    }

    #[test]
    fn a_computer_joins_when_it_was_not_already_on_the_roster() {
        let desk = remote("a@desk", "desk");
        let laptop = remote("b@laptop", "laptop");
        assert_eq!(
            super::joining_computers(&[desk.clone(), laptop], std::slice::from_ref(&desk)),
            vec!["laptop".to_owned()]
        );
        assert_eq!(
            super::joining_computers(std::slice::from_ref(&desk), std::slice::from_ref(&desk)),
            Vec::<String>::new()
        );
        assert!(!super::sends_definition(false, true), "a peer cannot introduce a new computer");
        assert!(super::sends_definition(true, true), "the origin can");
        assert!(super::sends_definition(false, false), "an existing peer still hears an edit");
        assert!(super::sends_transcript(true, true, false));
        assert!(!super::sends_transcript(true, true, true), "a deletion carries no transcript");
        assert!(!super::sends_transcript(false, true, false));
    }

    fn remote(address: &str, computer: &str) -> crate::store::RemoteMember {
        crate::store::RemoteMember {
            address: address.to_owned(),
            name: String::new(),
            computer: computer.to_owned(),
            avatar_color: String::new(),
            avatar_shape: String::new(),
        }
    }

    #[test]
    fn a_shared_space_refuses_a_roster_its_peers_would_drop() {
        assert!(super::roster_fits(32, 0));
        assert!(super::roster_fits(20, 12));
        assert!(!super::roster_fits(20, 13));
        assert!(!super::roster_fits(33, 0));
    }

    #[test]
    fn fragments_from_another_sender_do_not_join_the_letter() {
        let (hub, dir) = test_hub();
        let first = serde_json::json!({"kind": "entry", "spaceId": "s1", "entryId": "e1", "parts": 2, "part": 0});
        let attacker = letter("eve", "laptop", "space-bot", codync_network::Access::Allow, "poison");
        assert!(super::assemble(&hub, "net", &attacker, first.clone()).is_none(), "the first part waits");
        let mut last = first;
        last["part"] = serde_json::json!(1);
        let owner = letter("lead", "desk", "space-bot", codync_network::Access::Allow, "real");
        assert!(super::assemble(&hub, "net", &owner, last.clone()).is_none(), "the owner's part is a different letter");
        let tail = letter("eve", "laptop", "space-bot", codync_network::Access::Allow, "tail");
        let done = super::assemble(&hub, "net", &tail, last).expect("the attacker's own parts complete");
        assert_eq!(done["text"], "poisontail");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_part_under_a_different_access_drops_the_letter() {
        let (hub, dir) = test_hub();
        let first = serde_json::json!({"kind": "entry", "spaceId": "s1", "entryId": "e1", "parts": 2, "part": 0});
        let asked = letter("lead", "desk", "space-bot", codync_network::Access::Ask, "aaa");
        assert!(super::assemble(&hub, "net", &asked, first.clone()).is_none());
        let mut last = first;
        last["part"] = serde_json::json!(1);
        let allowed = letter("lead", "desk", "space-bot", codync_network::Access::Allow, "bbb");
        let done = super::assemble(&hub, "net", &allowed, last).expect("the mismatch is a finished refusal");
        assert!(done.is_null());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_computer_that_left_can_be_invited_again_and_a_dissolved_space_cannot() {
        let (hub, dir) = test_hub();
        let id = super::bot_id("s1");
        hub.store.save_bot(&space_row(&id)).expect("save");
        hub.store.delete_bot(&id).expect("leave");
        assert!(matches!(reopen(&hub, "s1", "desk", "net"), super::Reopen::Purged));
        assert!(hub.store.bot(&id).expect("read").is_none(), "the origin can save the space again");

        hub.store.save_bot(&space_row(&id)).expect("save again");
        hub.store.delete_bot(&id).expect("delete");
        super::mark_dissolved(&hub, "s1");
        assert!(matches!(reopen(&hub, "s1", "desk", "net"), super::Reopen::Dissolved));
        assert!(hub.store.bot(&id).expect("read").expect("row").deleted, "a dissolved space stays deleted");

        assert!(matches!(reopen(&hub, "s1", "laptop", "net"), super::Reopen::Dissolved));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_stranger_cannot_reopen_a_space_this_computer_left() {
        let (hub, dir) = test_hub();
        let id = super::bot_id("s1");
        hub.store.save_bot(&space_row(&id)).expect("save");
        hub.store.delete_bot(&id).expect("leave");
        assert!(matches!(reopen(&hub, "s1", "laptop", "net"), super::Reopen::Rejected));
        assert!(hub.store.bot(&id).expect("read").expect("row").deleted, "the row stays until the origin invites");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_same_origin_on_another_network_cannot_reopen_a_space_this_computer_left() {
        let (hub, dir) = test_hub();
        let id = super::bot_id("s1");
        hub.store.save_bot(&space_row(&id)).expect("save");
        hub.store.delete_bot(&id).expect("leave");
        assert!(matches!(reopen(&hub, "s1", "desk", "other-net"), super::Reopen::Rejected));
        assert!(hub.store.bot(&id).expect("read").expect("row").deleted, "the row stays on its own network");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_saved_network_matches_the_arrival_that_owns_it() {
        assert!(super::network_keys_match("net", "slot", "home", Some("net")));
        assert!(super::network_keys_match("slot", "slot", "home", Some("other")));
        assert!(super::network_keys_match("Home", "slot", "home", None));
        assert!(!super::network_keys_match("net", "slot", "home", Some("other")));
        assert!(!super::network_keys_match("", "slot", "home", Some("")));
    }

    #[test]
    fn an_existing_space_keeps_its_network() {
        assert_eq!(super::stored_network(Some("net-a"), "net-b", "arrival"), "net-a");
        assert_eq!(super::stored_network(Some("  "), "net-b", "arrival"), "net-b");
        assert_eq!(super::stored_network(None, "net-b", "arrival"), "net-b");
        assert_eq!(super::stored_network(None, " ", "arrival"), "arrival");
    }

    #[test]
    fn a_post_sent_as_a_notice_is_not_room_work() {
        let mut notice = letter("lead", "desk", "space-bot", codync_network::Access::Allow, "hello");
        notice.meta = Some(serde_json::json!({"sync": true}));
        assert!(super::post_on_notice_budget(&notice));
        notice.meta = Some(serde_json::json!({"sync": false}));
        assert!(!super::post_on_notice_budget(&notice));
        notice.wake = true;
        notice.meta = Some(serde_json::json!({"sync": true}));
        assert!(!super::post_on_notice_budget(&notice), "a waking letter already uses the work budget");
    }

    #[test]
    fn a_refused_post_is_not_tried_again_after_the_work_budget() {
        assert!(!super::retries_slowdown(Some("post")));
        assert!(super::retries_slowdown(Some("entry")), "a transcript letter still waits");
        assert!(super::retries_slowdown(Some("sync")));
        assert!(super::retries_slowdown(Some("activity")));
        assert!(super::retries_slowdown(None));
    }

    fn reopen(hub: &crate::hub::Hub, space_id: &str, from: &str, network_id: &str) -> super::Reopen {
        super::reopen_left_space(hub, space_id, from, "slot", "home", Some(network_id))
    }

    #[test]
    fn a_notice_budget_refusal_waits_and_another_refusal_does_not() {
        let slow =
            anyhow::anyhow!("desk refused it: too many messages between these two agents; slow down (next one in 2s)");
        assert_eq!(super::notice_pause(&slow), Some(std::time::Duration::from_secs(2)));
        let immediate = anyhow::anyhow!("slow down (next one in 0s)");
        assert_eq!(super::notice_pause(&immediate), Some(std::time::Duration::from_secs(1)));
        let other = anyhow::anyhow!("desk refused it: no agent called lead");
        assert!(super::notice_pause(&other).is_none());
    }

    fn letter(
        agent: &str,
        computer: &str,
        to: &str,
        access: codync_network::Access,
        body: &str,
    ) -> codync_network::Message {
        codync_network::Message {
            id: String::new(),
            from: codync_network::Address { agent: agent.to_owned(), computer: computer.to_owned() },
            to: to.to_owned(),
            body: body.to_owned(),
            wake: false,
            reply_to: None,
            hops: 0,
            meta: None,
            access,
        }
    }

    fn space_row(id: &str) -> crate::store::BotConfig {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "kind": "group",
            "name": "work",
            "members": ["a"],
            "sharedSpace": {
                "spaceId": "s1",
                "network": "net",
                "origin": "desk",
                "editor": "desk",
                "version": 1
            }
        }))
        .expect("space config")
    }

    fn test_hub() -> (std::sync::Arc<crate::hub::Hub>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-space-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).expect("store");
        let identity = crate::remote::identity::Identity::load_or_create(&dir).expect("identity");
        let hub = crate::hub::Hub::new(store, "space-test".into(), identity, "test".into(), 0);
        (hub, dir)
    }
}
