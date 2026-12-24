//! Two bots' conversation: a group whose members are exactly the two sides (`BotConfig::conversation`), which a
//! `send_message` request opens and the user reads and writes like any group. Each request is a message there, and each
//! of this computer's two bots gets a row in its own chat linking to it. The request wakes only its recipient, in its
//! chat for the conversation (`chat::group::speak`), and stays open until the recipient answers it
//! (`send_message` with `replyTo`, or anything it says to its peer from there), or its turns there are over with nothing
//! left running ([`turn_ended`]), which sends its last words instead, so a sender always hears.
//!
//! A side can be a thread, or an outside party (an app, a session, a cloud assistant). A thread an outside party
//! started is itself its side of their conversation ([`with_app`]).

use super::{Hold, RequestStatus};
use crate::LockExt;
use crate::access::Level;
use crate::access::Sender;
use crate::chat::group::{GroupTurn, TurnKind, chats};
use crate::chat::work::{self, external::StartedBy, peer::FROM, thread_reply::Asker};
use crate::hub::Hub;
use crate::network::addresses::Addresses;
use crate::store::{BotConfig, BotKind, Conversation, Entry, EntryKind, Lane, Peer, PeerRule, Store};
use anyhow::{Result, anyhow};
use codync_agent::acp::truncate;
use codync_network::Access;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

/// What a link row in a bot's chat shows of the request.
const LINK_BYTES: usize = 200;

/// The level `bot`'s side session in `conversation` runs at now (docs/features/conversations.md#the-one-rule): the
/// stricter of what this computer's rules let the other side do with it, read again at every turn, and the
/// conversation's floor. Read and Deny close the direction (no request gets this far), so they hold as Ask, and so does
/// a rule that can't be read.
pub fn level(hub: &Hub, conversation: &BotConfig, bot: &str) -> Access {
    hold(hub, conversation, bot).access()
}

/// What this computer's rules let the other side of `conversation` do with `bot` now.
fn rule(hub: &Hub, conversation: &BotConfig, bot: &str) -> Level {
    match conversation.conversation.as_ref().map(|c| c.peer.as_ref()) {
        None => Level::Allow,
        Some(None) if own_work(hub, conversation) => Level::Allow,
        Some(None) => crate::access::local_level(&hub.store),
        Some(Some(peer)) => peer.rule.as_ref().map_or(Level::Ask, |rule| peer_rule(hub, rule, bot)),
    }
}

/// `conversation` as its capsule draws it (docs/features/conversations.md#capsule): beside what is kept, the level its
/// side session here runs at now, the sides that are threads (whose rows the clients don't list), and the other side's
/// name apart from where it is.
pub fn wire(hub: &Hub, conversation: &BotConfig) -> Value {
    let Some(kept) = conversation.conversation.as_ref() else { return Value::Null };
    let mut v = json!(kept);
    let side = conversation.members.first().map_or("", String::as_str);
    v["level"] = Level::of(level(hub, conversation, side)).word().into();
    let sides: Vec<BotConfig> = conversation.members.iter().filter_map(|id| side_of(&hub.store, id)).collect();
    let threads = sides.iter().filter_map(|cfg| {
        let (task, _) = cfg.in_box().then(|| work::conversation_task(&hub.store, cfg)).flatten()?;
        let title = side_title(&hub.store, conversation, cfg);
        Some(json!({"id": cfg.id, "taskId": task, "title": title, "botId": cfg.owner()}))
    });
    v["threads"] = threads.collect();
    let mut counterparts = serde_json::Map::new();
    for viewer in &conversation.members {
        if let Some(other) = sides.iter().find(|cfg| cfg.id != *viewer) {
            counterparts.insert(viewer.clone(), side_title(&hub.store, conversation, other).into());
        }
    }
    v["counterparts"] = Value::Object(counterparts);
    v["topic"] = hub
        .store
        .kv_get(&format!("conversation.topic.{}", conversation.id))
        .map(Value::String)
        .or_else(|| {
            v["threads"]
                .as_array()?
                .iter()
                .find(|t| t["taskId"].as_str() == kept.origin.as_deref())
                .map(|t| t["title"].clone())
        })
        .unwrap_or(Value::Null);
    if let Some(Peer { name, rule: Some(PeerRule::Computer { computer, .. }), .. }) = &kept.peer {
        v["peer"]["place"] = computer.as_str().into();
        v["peer"]["label"] = name.strip_suffix(&format!(" on {computer}")).unwrap_or(name).into();
    }
    v
}

/// The access rules changed: the clients draw each conversation's level as it is now.
pub fn relevel(hub: &Hub) {
    for conversation in all(&hub.store) {
        hub.emit_bot(&conversation.id);
    }
}

/// Whether `conversation` is between a bot and its own thread: one bot's work, which the user's row for messages
/// between this computer's bots and threads doesn't hold (handed-out work goes on at Read and Deny too).
pub(crate) fn own_work(hub: &Hub, conversation: &BotConfig) -> bool {
    let [a, b] = conversation.members.as_slice() else { return false };
    let thread_of = |m: &str| hub.store.bot(m).ok().flatten().and_then(|row| row.config.thread_of);
    thread_of(a).as_deref() == Some(b.as_str()) || thread_of(b).as_deref() == Some(a.as_str())
}

/// How far the user lets the other side's words go to `bot` in `conversation` now, when both are threads of one bot: what
/// the rules give the app that started the other one there, and the user's row between the two apps. Below Ask that
/// direction is closed, answers included. Allow anywhere else.
fn between_threads(hub: &Hub, conversation: &BotConfig, bot: &str) -> Level {
    let of = |id: &str| hub.store.bot(id).ok().flatten().map(|row| row.config).filter(BotConfig::is_thread);
    let Some(other) = conversation.members.iter().find(|m| *m != bot).and_then(|m| of(m)) else { return Level::Allow };
    let (Some(me), Ok(Some(owner))) = (of(bot), hub.store.bot(other.owner())) else { return Level::Allow };
    let by = |cfg: &BotConfig| work::external::of_thread(&hub.store, cfg);
    let (from, to) = (by(&other), by(&me));
    work::level::domain_on_owner(hub, &owner.config, from.as_ref()).min(work::level::between(
        hub,
        from.as_ref(),
        to.as_ref(),
    ))
}

/// Whether the user closed the way to `bot` from the other side of `conversation` ([`between_threads`]): it reads none
/// of that side's words, answers included.
pub fn closed_to(hub: &Hub, conversation: &BotConfig, bot: &str) -> bool {
    !between_threads(hub, conversation, bot).sends()
}

/// The stricter of what the threads among `conversation`'s sides act as now (an outside app's thread: the app's level
/// for its bot), so a thread speaks no more freely than it may itself, and of how far the other's words may go to `bot`
/// ([`between_threads`]).
fn threads_act_as(hub: &Hub, conversation: &BotConfig, bot: &str) -> Access {
    conversation
        .members
        .iter()
        .filter_map(|m| hub.store.bot(m).ok().flatten().map(|row| row.config))
        .filter(|cfg| cfg.is_thread() && !cfg.is_group_chat())
        .fold(between_threads(hub, conversation, bot).ceiling(), |held, thread| {
            crate::access::stricter(held, work::ceiling_of(hub, &thread).0)
        })
}

/// What kind of conversation it is, by its sides on this computer (analytics `kind`).
pub fn kind(hub: &Hub, conversation: &BotConfig) -> &'static str {
    let threads = conversation
        .members
        .iter()
        .filter(|m| hub.store.bot(m).ok().flatten().is_some_and(|row| row.config.is_thread()))
        .count();
    let outside = conversation.conversation.as_ref().is_some_and(|c| c.peer.is_some());
    match threads {
        0 => "bot_bot",
        1 if outside => "outside_thread",
        1 => "bot_thread",
        _ => "thread_thread",
    }
}

/// What holds a turn at [`level`]: between this computer's own bots its row holds the turn alone, never what that turn
/// answers, reports or sends on, where the row applies again ([`super::Hold::row`]); the floor and another side's rule
/// go on with what it sends to others, and not with its answer to that side ([`super::Hold::of_side`]).
pub fn hold(hub: &Hub, conversation: &BotConfig, bot: &str) -> Hold {
    let Some(c) = conversation.conversation.as_ref() else { return Hold::FREE };
    let rule = rule(hub, conversation, bot).ceiling();
    let floor = Hold::of_side(c.floor.unwrap_or(Level::Allow).ceiling());
    let hold = floor.joined(Hold::message(threads_act_as(hub, conversation, bot)));
    if c.peer.is_some() { hold.joined(Hold::of_side(rule)) } else { hold.with_row(rule) }
}

/// Where the strictest level of what others than its other side said to the side session `side` is kept.
pub(crate) fn others_key(side: &str) -> String {
    format!("conversation.others.{side}")
}

/// `hold` of a turn of the side session `side`, with what others than its conversation's other side said to the turns
/// before it: what it says there and its answers may repeat any of that. The turn itself is held no further by it. Kept
/// for as long as the session goes on, which starts over with each exchange (`Actor::prepare_group`).
pub(crate) fn with_others(store: &Store, side: &str, hold: Hold) -> Hold {
    let key = others_key(side);
    let kept = store.kv_get(&key).map_or(Level::Allow, |word| Level::parse(&word).unwrap_or(Level::Ask));
    let others = crate::access::stricter(kept.ceiling(), hold.others);
    if others != kept.ceiling()
        && let Err(error) = store.kv_set(&key, Level::of(others).word())
    {
        tracing::warn!(chat = side, error = format!("{error:#}"), "couldn't keep the level of what others said");
    }
    Hold { others, ..hold }
}

/// The level of what `bot`'s conversation that asked request `entry` in `talk` reads with its answer, beside what its own
/// other side says there: what others had said to the session that asked, which the answer may repeat, and the words of
/// whoever answers, unless it is that other side too. A bot here answers with what it was asked from elsewhere there
/// ([`asked_there_too`]); an answer from another computer says that itself ([`others_in_answer`]).
pub(super) fn others_with_answer(hub: &Hub, entry: &str, talk: &BotConfig, bot: &str) -> Access {
    let Some(request) = record(hub, entry) else { return Access::Ask };
    let Some(asked_from) = request.origin.as_deref().and_then(|id| get(&hub.store, id)) else { return Access::Allow };
    let answer = match peer_of(talk) {
        None => asked_there_too(hub, talk, &request),
        Some(answers) if peer_of(&asked_from) == Some(answers) => Access::Allow,
        Some(_) => rule(hub, talk, bot).ceiling(),
    };
    crate::access::stricter(request.others.unwrap_or(Access::Allow), answer)
}

/// What holds the answer to request `entry` where that was asked, its words held to `held` where they were said; a
/// restart's reply keeps it. What else a bot here was asked there is over with the exchange, so it is counted now, as
/// [`others_with_answer`] does. All that holds an agent elsewhere counts as others' words, but in a conversation with it.
pub(super) fn held_as_read(hub: &Hub, entry: &str, held: Hold) -> Hold {
    let Some((request, talk)) = request_in(hub, entry) else { return held.joined(Hold::message(Access::Ask)) };
    let Some(asked_from) = request.origin.as_deref().and_then(|id| get(&hub.store, id)) else { return held };
    let others = match peer_of(&talk) {
        None => asked_there_too(hub, &talk, &request),
        Some(answers) if peer_of(&asked_from) == Some(answers) => return held,
        Some(_) => held.access(),
    };
    held.joined(Hold::message(others))
}

/// Request `entry` and the conversation it is in.
fn request_in(hub: &Hub, entry: &str) -> Option<(Record, BotConfig)> {
    record(hub, entry).zip(hub.store.entry(entry).and_then(|e| get(&hub.store, &e.bot_id)))
}

/// The other side of `conversation` when it isn't a bot here, by its id.
fn peer_of(conversation: &BotConfig) -> Option<&str> {
    conversation.conversation.as_ref()?.peer.as_ref().map(|peer| peer.id.as_str())
}

/// The level the answer to request `entry` of another computer's carries, given by a turn held to `held`: what others than
/// the side that asked said to the session that gives it, and what it was asked from elsewhere there.
pub(super) fn others_in_answer(hub: &Hub, entry: &str, held: Hold) -> Access {
    let too = request_in(hub, entry).map_or(Access::Ask, |(request, talk)| asked_there_too(hub, &talk, &request));
    crate::access::stricter(held.others, too)
}

/// The level of what the answer to `request` in `talk` may repeat of what else was asked there: the session that answers
/// may have read all of it since the last exchange ended, what came while it worked on this one too. What another
/// conversation asked counts at [`Conversation::floor`], which holds what any conversation passes on by asking there, and
/// every question at what others had said to the session that asked it ([`Record::others`]). A question back, from `talk`
/// itself, is about what one other conversation asked, which whoever asks back has read already.
fn asked_there_too(hub: &Hub, talk: &BotConfig, request: &Record) -> Access {
    let Some(asked) = asked_since(hub, &talk.id) else { return Access::Ask };
    let (here, asker) = (Some(talk.id.as_str()), request.origin.as_deref());
    let elsewhere: HashSet<Option<&str>> =
        asked.iter().map(asked_from).filter(|from| *from != here && *from != asker).collect();
    let floor = talk.conversation.as_ref().and_then(|c| c.floor).map_or(Access::Allow, Level::ceiling);
    let floor = if elsewhere.len() > usize::from(asker == here) { floor } else { Access::Allow };
    let others = others_told(talk, asked.iter().filter(|e| e.data["request"]["id"] != request.id));
    crate::access::stricter(floor, others)
}

/// The requests made in conversation `talk` since its last exchange ended; none when that can't be read.
fn asked_since(hub: &Hub, talk: &str) -> Option<Vec<Entry>> {
    let covered = super::conclusion::covered(&hub.store, talk).ok()?;
    let mut said = hub.store.messages_after(&Lane::main(talk), covered, i64::MAX).ok()?;
    said.retain(|e| e.data.get("request").is_some());
    Some(said)
}

/// The level of what others had said to whoever made these requests in `talk` ([`Record::others`]). With an agent
/// elsewhere only its own count: it has heard what a bot here asked it on the way to another answer, and that ends no
/// exchange here.
fn others_told<'a>(talk: &BotConfig, asked: impl Iterator<Item = &'a Entry>) -> Access {
    let peer = peer_of(talk);
    asked
        .map(|e| &e.data["request"])
        .filter(|request| peer.is_none_or(|peer| request["from"] == peer))
        .filter_map(|request| request.get("others").map(level_of_others))
        .fold(Access::Allow, crate::access::stricter)
}

/// The level a record or a letter names for what others had said to whoever asked ([`Record::others`]): Ask where it
/// doesn't read.
pub(super) fn level_of_others(named: &Value) -> Access {
    serde_json::from_value(named.clone()).unwrap_or(Access::Ask)
}

/// Where the request on message `e` was asked from: a conversation, or a thread; none: its asker's own chat.
fn asked_from(e: &Entry) -> Option<&str> {
    e.data["request"]["origin"].as_str().or_else(|| e.data[FROM]["taskId"].as_str())
}

/// What this computer's rules let the outside party `from` do with `thread` now: what they give it on the
/// thread's bot, or for a thread without one on any agent, and between it and the app that started the thread.
fn thread_rule(hub: &Hub, from: &Sender, thread: &BotConfig) -> Level {
    let Ok(Some(owner)) = hub.store.bot(thread.owner()) else { return Level::Ask };
    let owner = owner.config;
    if let Sender::App(id) = from
        && !crate::chat::team::control::clients::reaches_threads(&hub.store, id, &owner)
    {
        return Level::Deny;
    }
    let rows = crate::access::rows_for(hub, from);
    let on_owner = if owner.plain {
        crate::access::level(&rows, from, &[])
    } else {
        crate::access::on_bot_in(&rows, from, &owner, hub.network.handle_of(&owner.id).as_deref())
    };
    let started = work::external::of_thread(&hub.store, thread).and_then(|by| by.sender(&hub.store));
    let between = started.and_then(|to| crate::access::between_apps(&crate::access::load(&hub.store), from, &to));
    on_owner.min(between.unwrap_or(Level::Allow))
}

/// What this computer's rules let the peer `rule` names do with `bot` now.
fn peer_rule(hub: &Hub, rule: &PeerRule, bot: &str) -> Level {
    let Some(cfg) = hub.store.bot(bot).ok().flatten().map(|row| row.config) else { return Level::Ask };
    match rule {
        PeerRule::Computer { network, computer, agent, cloud } => {
            let Ok(slot) = hub.network.slot(Some(network)) else { return Level::Ask };
            let rules = crate::access::network_rules(&hub.store, network);
            let Ok(to) = Addresses::read(&hub.store).map(|book| book.of_bot(&cfg)) else { return Level::Ask };
            let level =
                Level::of(codync_network::rules::access(&rules, slot.node.default_access(), computer, agent, &to));
            match cloud {
                Some(client) => {
                    let names = [to.as_str()];
                    // An older computer names no client: only `cloud:*` rows apply then.
                    let client = Some(client.as_str()).filter(|c| !c.is_empty());
                    let through = super::assistant::letter_access(hub, client, &names, Some(&cfg));
                    level.min(through.map_or(Level::Deny, Level::of))
                }
                None => level,
            }
        }
        PeerRule::Sender { from } => {
            let Some(sender) = Sender::parse(&hub.store, from) else { return Level::Ask };
            if cfg.in_box() {
                return thread_rule(hub, &sender, &cfg);
            }
            if let Sender::App(id) = &sender
                && !crate::chat::team::control::clients::reaches(&hub.store, id, &cfg.id)
            {
                return Level::Deny;
            }
            let rows = crate::access::rows_for(hub, &sender);
            crate::access::on_bot_in(&rows, &sender, &cfg, hub.network.handle_of(&cfg.id).as_deref())
        }
    }
}

/// The other side of a conversation with one of this computer's bots.
#[derive(Clone, Copy)]
pub enum Side<'a> {
    /// Another bot on this computer.
    Bot(&'a BotConfig),
    /// An agent elsewhere, by its address (or the cloud assistant's id), and who it is to the access rules.
    Peer { id: &'a str, name: &'a str, rule: &'a PeerRule },
}

impl<'a> Side<'a> {
    pub fn id(self) -> &'a str {
        match self {
            Self::Bot(bot) => &bot.id,
            Self::Peer { id, .. } => id,
        }
    }

    pub fn name(self) -> &'a str {
        match self {
            Self::Bot(bot) => &bot.name,
            Self::Peer { name, .. } => name,
        }
    }

    fn is_bot(self) -> bool {
        matches!(self, Self::Bot(_))
    }

    fn peer(self) -> Option<Peer> {
        match self {
            Self::Bot(_) => None,
            Self::Peer { id, name, rule } => Some(Peer { id: id.into(), name: name.into(), rule: Some(rule.clone()) }),
        }
    }
}

/// How the conversation names `side`: a thread by its task.
fn other_name(hub: &Hub, side: Side<'_>) -> String {
    match side {
        Side::Bot(cfg) => work::side_name(&hub.store, cfg),
        Side::Peer { name, .. } => name.to_owned(),
    }
}

/// The side `id` of a conversation, when it is still there: a bot, or a thread, parked with its archived tasks or not.
fn side_of(store: &Store, id: &str) -> Option<BotConfig> {
    let bot = || store.bot(id).ok().flatten().filter(|row| !row.deleted).map(|row| row.config);
    work::thread_reply::author_thread(store, id).or_else(bot)
}

/// `side` of `conversation` as everything about that conversation names it: a thread as the other side may see it.
fn side_title(store: &Store, conversation: &BotConfig, side: &BotConfig) -> String {
    let viewer = conversation.members.iter().find(|m| **m != side.id).and_then(|m| side_of(store, m));
    let seen = viewer.and_then(|viewer| work::peer::seen_title(store, &viewer, side));
    seen.unwrap_or_else(|| work::side_name(store, side))
}

/// [`side_title`] of the side `id`, for a card or a capsule of a conversation that may be gone.
pub(crate) fn named_side(store: &Store, conversation: &str, id: &str) -> Option<String> {
    let side = side_of(store, id)?;
    Some(match get(store, conversation) {
        Some(talk) => side_title(store, &talk, &side),
        None => work::side_name(store, &side),
    })
}

/// `other` as the capsule in `chat` names it, and the outside app whose thread it is. A thread names a sibling as it
/// may see it (`work::peer`).
fn seen_from(hub: &Hub, chat: &str, other: Side<'_>) -> (String, Option<String>) {
    let Side::Bot(cfg) = other else { return (other_name(hub, other), None) };
    let viewer = hub.store.bot(chat).ok().flatten().map(|row| row.config);
    let seen = viewer.and_then(|viewer| work::peer::seen_title(&hub.store, &viewer, cfg));
    let app = work::external::of_thread(&hub.store, cfg).map(|by| by.label);
    (seen.unwrap_or_else(|| other_name(hub, other)), app)
}

// interface-text-ok: the names of two bots
fn title(first: &str, second: &str) -> String {
    format!("{first} ⇄ {second}")
}

/// The name of `bot`'s conversation with `other`. Two threads are named as each may see the other (an app's thread may
/// not see another app's title, `work::peer`): the first as the second sees it, the second as the first does.
fn pair_title(hub: &Hub, bot: &BotConfig, other: Side<'_>) -> String {
    if let Side::Bot(o) = other
        && let (Some(first), Some(second)) =
            (work::peer::seen_title(&hub.store, o, bot), work::peer::seen_title(&hub.store, bot, o))
    {
        return title(&first, &second);
    }
    title(&work::side_name(&hub.store, bot), &other_name(hub, other))
}

/// The conversation `id`, when it is one that is still there.
pub fn get(store: &Store, id: &str) -> Option<BotConfig> {
    chats::group(store, id).filter(|group| group.conversation.is_some())
}

fn all(store: &Store) -> Vec<BotConfig> {
    let rows = store.bots().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't list the conversations");
        Vec::new()
    });
    rows.into_iter().filter(|row| !row.deleted && row.config.conversation.is_some()).map(|row| row.config).collect()
}

/// Whether a conversation kept with a peer under `kept` is with the one `rule` names, their ids being the same: another
/// network's computer, or another client of the cloud assistant there, goes by rules of its own.
fn same_party(kept: Option<&PeerRule>, rule: &PeerRule) -> bool {
    let PeerRule::Computer { network, cloud, .. } = rule else { return true };
    match kept {
        Some(PeerRule::Computer { network: n, cloud: c, .. }) => (n, c) == (network, cloud),
        Some(PeerRule::Sender { .. }) => false,
        // An older host kept no rule, so it doesn't say which client wrote what is there.
        None => cloud.is_none(),
    }
}

/// The conversation of `bot` and `other` at `floor`, made when there is none yet: one per pair and floor, whoever asks
/// first. `floor`: the level a held side session carried as it opened it ([`Conversation::floor`]); Allow keeps none.
pub fn between(hub: &Hub, bot: &BotConfig, other: Side<'_>, floor: Access) -> Result<BotConfig> {
    let floor = floor.is_ceiling().then(|| Level::of(floor));
    let _g = hub.conversations.locked();
    let found = all(&hub.store).into_iter().find(|c| {
        let Some(talk) = c.conversation.as_ref() else { return false };
        talk.floor == floor
            && match other {
                Side::Bot(o) => {
                    talk.peer.is_none()
                        && c.members.len() == 2
                        && [&bot.id, &o.id].iter().all(|id| c.members.contains(id))
                }
                Side::Peer { id, rule, .. } => {
                    let same = |p: &Peer| p.id == id && same_party(p.rule.as_ref(), rule);
                    c.members == [bot.id.as_str()] && talk.peer.as_ref().is_some_and(same)
                }
            }
    });
    if let Some(mut found) = found {
        // The other side may go by a new name by now, and an older host kept no rule for it.
        let peer = other.peer();
        if let Some(talk) = found.conversation.as_mut()
            && peer.is_some()
            && talk.peer != peer
        {
            talk.peer = peer;
            found.name = pair_title(hub, bot, other);
            save(hub, &found)?;
        }
        return Ok(found);
    }
    let members = match other {
        Side::Bot(o) => vec![bot.id.clone(), o.id.clone()],
        Side::Peer { .. } => vec![bot.id.clone()],
    };
    let mut cfg: BotConfig = serde_json::from_value(json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "name": pair_title(hub, bot, other),
        "kind": BotKind::Group,
        "members": members,
    }))?;
    cfg.conversation = Some(Conversation { peer: other.peer(), floor, origin: None });
    cfg.created_at = crate::store::now_ms();
    save(hub, &cfg)?;
    announce(hub, &cfg, bot);
    Ok(cfg)
}

/// The conversation between `bot` and its thread `thread`, which `add_task` opens: made with `task` as its origin.
pub fn handed(hub: &Hub, bot: &str, thread: &str, task: &str) -> Result<BotConfig> {
    let row = |id: &str| hub.store.bot(id).ok().flatten().map(|row| row.config).ok_or_else(|| anyhow!("no bot {id}"));
    let (bot, thread) = (row(bot)?, row(thread)?);
    began_with(hub, between(hub, &bot, Side::Bot(&thread), Access::Allow)?, task)
}

/// The conversation between `thread` and the outside party `by` that started it, which `thread_launch` opens: made with
/// `task` as its origin.
pub fn with_app(hub: &Hub, thread: &BotConfig, by: &StartedBy, task: &str) -> Result<BotConfig> {
    let (id, name, rule) = super::assistant::party(hub, by)?;
    let party = Side::Peer { id: &id, name: &name, rule: &rule };
    began_with(hub, between(hub, thread, party, Access::Allow)?, task)
}

/// `talk` with `task` as what opened it, unless another did.
fn began_with(hub: &Hub, mut talk: BotConfig, task: &str) -> Result<BotConfig> {
    if let Some(c) = talk.conversation.as_mut().filter(|c| c.origin.is_none()) {
        c.origin = Some(task.to_owned());
        save(hub, &talk)?;
    }
    Ok(talk)
}

/// `conversation_started`: what kind of other side, and the level `bot`'s side session starts at.
fn announce(hub: &Hub, conversation: &BotConfig, bot: &BotConfig) {
    let peer = conversation.conversation.as_ref().and_then(|c| c.peer.as_ref());
    let other = match peer.and_then(|p| p.rule.as_ref()) {
        None => "local",
        Some(PeerRule::Computer { .. }) => "computer",
        Some(PeerRule::Sender { from }) => match Sender::parse(&hub.store, from) {
            Some(Sender::App(_)) => "app",
            Some(Sender::Session(_)) => "session",
            Some(Sender::Cloud(_)) | None => "cloud",
        },
    };
    let level = Level::of(level(hub, conversation, &bot.id)).word();
    let properties = json!({"kind": kind(hub, conversation), "other": other, "level": level});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::ConversationStarted,
        properties.as_object().cloned().unwrap_or_default(),
    );
}

fn save(hub: &Hub, cfg: &BotConfig) -> Result<()> {
    {
        let _g = hub.emit_lock.locked();
        hub.store.save_bot(cfg)?;
    }
    hub.emit_bot(&cfg.id);
    Ok(())
}

/// `bot` was renamed: the conversations it is in go by its new name, and by its threads' tasks as before.
pub fn renamed(hub: &Hub, bot: &str) {
    for mut conversation in all(&hub.store).into_iter().filter(|c| c.members.iter().any(|m| m == bot)) {
        let named = |id: &String| {
            let side = side_of(&hub.store, id);
            side.map_or_else(|| hub.bot_name(id), |side| side_title(&hub.store, &conversation, &side))
        };
        let mut names: Vec<String> = conversation.members.iter().map(named).collect();
        names.extend(conversation.conversation.as_ref().and_then(|c| c.peer.as_ref()).map(|p| p.name.clone()));
        let [first, second] = names.as_slice() else { continue };
        conversation.name = title(first, second);
        if let Err(error) = save(hub, &conversation) {
            tracing::warn!(chat = %conversation.id, error = format!("{error:#}"), "couldn't rename a conversation");
        }
    }
}

/// The conversations `bot` is in go with it, once their open requests ended (`Hub::delete_bot`).
pub fn of(store: &Store, bot: &str) -> Vec<String> {
    all(store).into_iter().filter(|c| c.members.iter().any(|m| m == bot)).map(|c| c.id).collect()
}

/// A request as this computer keeps it, on its message in the conversation (`data.request`): what a restart reads
/// back, and the rows in the bots' chats that follow its status.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Record {
    pub id: String,
    /// Who asked and who was asked: a bot's id, or the peer's.
    pub from: String,
    pub to: String,
    pub status: RequestStatus,
    /// The chain's handoffs so far.
    pub hops: u8,
    /// The conversation the asker asked from, where the answer goes; none: its own chat. Of a request from another
    /// computer, what that one calls it (`remote::asked_in`), which only tells its questions apart.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The link rows' entry ids.
    #[serde(default)]
    pub links: Vec<String>,
    /// The outcome waits for the asker's turn: a restart before that sends it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub relaying: bool,
    /// Why it failed or was cancelled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// While `relaying`: what holds the answer, which a restart's reply keeps ([`held_as_read`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Access>,
    /// While `relaying`: the level of others' words in it (`Hold::others`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_others: Option<Access>,
    /// The level of what others than its conversation's other side had said to the session that asked (`Hold::others`), or
    /// to whoever asked that one ([`open`]); none when nobody had, or at Allow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub others: Option<Access>,
}

impl Record {
    /// What held its answer, as kept for a restart's reply.
    pub(super) fn kept(&self) -> Hold {
        let held = self.held.unwrap_or(Access::Allow);
        Hold { others: self.held_others.unwrap_or(held), ..Hold::message(held) }
    }
}

/// What a capsule says before the other side's name, where it isn't just a message.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Lead {
    /// A thread asked its bot (`work::ask_chat`).
    Asked,
    /// The bot handed the thread its task (`work::dispatch`).
    HandedOut,
}

/// A capsule: the row in a chat or a thread that leads to a conversation (`data.conversation`). Who and how it stands,
/// never what is said; the level is the conversation's own ([`wire`]), read as it is now.
pub struct Link<'a> {
    pub conversation: &'a str,
    /// The other side, as this one may name it.
    pub name: &'a str,
    /// The other side began it.
    pub incoming: bool,
    pub lead: Option<Lead>,
    /// The outside app whose thread the other side is.
    pub app: Option<&'a str>,
    /// What an app that draws no capsule shows.
    pub text: &'a str,
}

/// A capsule's `data.conversation`: the conversation `id` it leads to, the other side's `name` (as this one may name it)
/// and the outside `app` whose thread it is, whether that side began it, and how it stands.
pub(crate) fn target(id: &str, name: &str, app: Option<&str>, incoming: bool, status: RequestStatus) -> Value {
    let mut to = json!({"id": id, "name": name, "status": status, "incoming": incoming});
    if let Some(app) = app {
        to["app"] = json!({"label": app});
    }
    to
}

/// Puts `link` in `chat` (a bot's chat or a thread), on turn `turn`. Answers its entry id.
pub fn link(hub: &Hub, chat: &str, turn: i64, link: &Link<'_>) -> Option<String> {
    let mut to = target(link.conversation, link.name, link.app, link.incoming, RequestStatus::Queued);
    if let Some(lead) = link.lead {
        to["lead"] = json!(lead);
    }
    let data = json!({"text": truncate(link.text, LINK_BYTES), "style": "info", "conversation": to});
    hub.add_entry(&Lane::main(chat), EntryKind::Notice, turn, &data).map(|e| e.id)
}

/// Makes `data`, the entry of an answer `thread` reads, the capsule of the conversation it was given in, which opens at
/// `message`, the one it answers. False when that is gone: the answer is read nowhere else then.
pub(crate) fn link_answer(hub: &Hub, thread: &str, message: &str, data: &mut Value) -> bool {
    let Some(talk) = hub.store.entry(message).and_then(|asked| get(&hub.store, &asked.bot_id)) else { return false };
    let request = record(hub, message);
    let row = |id: &str| hub.store.bot(id).ok().flatten().map(|row| row.config);
    // A question to its own bot keeps no record (`work::ask_chat`).
    let answerer = match &request {
        Some(request) => row(&request.to),
        None => row(thread).and_then(|cfg| row(cfg.owner())),
    };
    let peer = talk.conversation.as_ref().and_then(|c| c.peer.as_ref());
    let (name, app) = match (&answerer, peer) {
        (Some(cfg), _) => seen_from(hub, thread, Side::Bot(cfg)),
        (None, Some(peer)) => (peer.name.clone(), None),
        (None, None) => return false,
    };
    let status = request.map_or(RequestStatus::Completed, |request| request.status);
    data["conversation"] = target(&talk.id, &name, app.as_deref(), true, status);
    data["conversationAnchor"] = message.into();
    true
}

/// Shows `status` on the capsule `row`, unless `keep` says the one it has stays.
pub fn mark(hub: &Hub, row: &str, status: RequestStatus, keep: impl Fn(RequestStatus) -> bool) {
    let saved = hub.edit_entry(row, |e| {
        let now = serde_json::from_value(e.data["conversation"]["status"].clone()).ok();
        if now == Some(status) || now.is_none_or(&keep) {
            return Ok(false);
        }
        e.data["conversation"]["status"] = json!(status);
        Ok(true)
    });
    if let Err(error) = saved {
        tracing::warn!(row, error = format!("{error:#}"), "couldn't show where a conversation stands");
    }
}

/// A request about to be shown.
pub(super) struct New<'a> {
    pub id: &'a str,
    pub from: Side<'a>,
    pub to: Side<'a>,
    pub text: &'a str,
    pub hops: u8,
    pub origin: Option<&'a str>,
    /// What others had said to the session that asked, as the other computer it runs on says ([`Record::others`]); one
    /// that runs here is asked itself.
    pub others: Option<Access>,
    /// The thread that asked, where the answer goes (`data.fromThread`); none: the asker's chat.
    pub asker: Option<&'a Asker>,
}

/// Writes `request` into `conversation` and a row linking to it into the chat of each side that is a bot here.
/// Answers the message's entry id.
pub(super) fn open(hub: &Hub, conversation: &str, request: &New<'_>) -> Result<String> {
    // What it asks may repeat what others told the session that asks, or whoever asked that one something.
    let told = |from: &str| {
        let asked = get(&hub.store, from).zip(asked_since(hub, from));
        let asked = asked.map_or(Access::Ask, |(talk, asked)| others_told(&talk, asked.iter()));
        crate::access::stricter(hub.ceilings.held(&chats::id(from, request.from.id())).others, asked)
    };
    let record = Record {
        id: request.id.to_owned(),
        from: request.from.id().to_owned(),
        to: request.to.id().to_owned(),
        status: RequestStatus::Queued,
        hops: request.hops,
        origin: request.origin.map(str::to_owned),
        links: vec![],
        relaying: false,
        detail: None,
        held: None,
        held_others: None,
        others: request
            .others
            .or_else(|| request.origin.filter(|_| request.from.is_bot()).map(told))
            .filter(|level| level.is_ceiling()),
    };
    let mut data = json!({"text": request.text, "final": true, "author": request.from.id(), "request": record});
    if let Some(asker) = request.asker {
        data[FROM] = serde_json::to_value(asker)?;
    }
    let lane = Lane::main(conversation);
    let message = hub.add_entry(&lane, EntryKind::Agent, hub.store.max_turn(conversation) + 1, &data);
    let entry = message.ok_or_else(|| anyhow!("couldn't save bot message"))?.id;
    // The thread that asked has the asker's row, in place of its bot's chat (it is the conversation's side).
    let thread = request.asker.and_then(|a| work::thread_of_task(&hub.store, &a.bot_id, &a.task_id));
    let rows: Vec<(String, Side<'_>, i64)> = [(request.from, request.to, 0), (request.to, request.from, 1)]
        .into_iter()
        .filter_map(|(side, other, new_turn)| match side {
            // Its bot asks about its finished work: the thread hears nothing of it.
            Side::Bot(bot) if new_turn == 1 && bot.in_box() && request.asker.is_none() && other.is_bot() => None,
            Side::Bot(bot) => {
                let chat = thread.clone().filter(|_| new_turn == 0).unwrap_or_else(|| bot.id.clone());
                Some((chat, other, new_turn))
            }
            Side::Peer { .. } => None,
        })
        .collect();
    for (chat, other, new_turn) in rows {
        let (name, app) = seen_from(hub, &chat, other);
        let row = Link {
            conversation,
            name: &name,
            incoming: new_turn == 1,
            lead: None,
            app: app.as_deref(),
            text: request.text,
        };
        // The recipient's opens its next turn.
        let Some(link) = link(hub, &chat, hub.store.max_turn(&chat) + new_turn, &row) else {
            finish(hub, &entry, &End::Cancelled("Cancelled before execution."), false);
            return Err(anyhow!("couldn't save bot message"));
        };
        change(hub, &entry, |r| r.links.push(link));
    }
    Ok(entry)
}

/// The record kept on message `entry`.
pub(super) fn record(hub: &Hub, entry: &str) -> Option<Record> {
    serde_json::from_value(hub.store.entry(entry)?.data.get("request")?.clone()).ok()
}

/// The thread that asked message `entry`'s request, if one did. A request a host before 2.64.3 left open names the
/// routine run that asked as `request.run` instead.
pub(super) fn asker(hub: &Hub, entry: &str) -> Option<Asker> {
    let data = hub.store.entry(entry)?.data;
    if let Some(from) = data.get(FROM) {
        return serde_json::from_value(from.clone()).ok();
    }
    let request = data.get("request")?;
    let (bot, run) = (request.get("from")?.as_str()?, request.get("run")?.as_str()?);
    let asker = work::thread_reply::of_run(hub, bot, run);
    // Kept as `fromThread`: rewriting the record drops `request.run`, and a later restart reads this.
    let saved = hub.edit_entry(entry, |e| {
        e.data[FROM] = serde_json::to_value(&asker)?;
        Ok(true)
    });
    if let Err(error) = saved {
        tracing::warn!(entry, error = format!("{error:#}"), "couldn't save the run that asked a bot request");
    }
    Some(asker)
}

/// Saves `change`d record of `entry`, and its status on the rows that link to it.
fn change(hub: &Hub, entry: &str, change: impl FnOnce(&mut Record)) -> Option<Record> {
    let mut changed = None;
    let saved = hub.edit_entry(entry, |e| {
        let Some(mut record) = e.data.get("request").and_then(|r| serde_json::from_value::<Record>(r.clone()).ok())
        else {
            return Ok(false);
        };
        change(&mut record);
        e.data["request"] = serde_json::to_value(&record)?;
        changed = Some(record);
        Ok(true)
    });
    if let Err(error) = saved {
        tracing::warn!(entry, error = format!("{error:#}"), "couldn't save a bot request");
    }
    let record = changed?;
    show_status(hub, entry, &record.links);
    Some(record)
}

/// Shows request `entry`'s status on its `links`. Each link reads the status under the lock every save of the request
/// takes (`Hub::edit_entry`), so a change that lands meanwhile (a Stop while the recipient takes it up) isn't written
/// over by an older one.
pub(super) fn show_status(hub: &Hub, entry: &str, links: &[String]) {
    for link in links {
        let _ = hub.edit_entry(link, |e| {
            let Some(status) = hub.store.entry(entry).and_then(|r| r.data.get("request")?.get("status").cloned())
            else {
                return Ok(false);
            };
            if e.data["conversation"]["status"] == status && e.data["conversationAnchor"] == entry {
                return Ok(false);
            }
            e.data["conversationAnchor"] = entry.into();
            e.data["conversation"]["status"] = status;
            Ok(true)
        });
    }
}

/// The recipient (or its computer) took the request.
pub(super) fn started(hub: &Hub, entry: &str) {
    change(hub, entry, |r| {
        if r.status == RequestStatus::Queued {
            r.status = RequestStatus::Sent;
        }
    });
}

/// How a request ended, as the conversation shows it.
pub(super) enum End<'a> {
    /// The reply, written there unless the recipient's own message there already says it.
    Replied {
        text: &'a str,
        shown: bool,
        /// What the answering turn was held to (`Ceilings::answers_at`): a reply it read under Ask passes on under Ask,
        /// however far the conversation itself lets it go.
        held: Hold,
    },
    /// The recipient finished with nothing to add (`(pass)` / empty turn): ended normally, no reply written.
    Passed,
    /// Its turn, or work it handed out for the request, didn't finish. `held`: what held that, whose words `why` may
    /// repeat.
    Unfinished {
        why: &'a str,
        held: Hold,
    },
    Failed(&'a str),
    Cancelled(&'a str),
}

/// Ends the request on `entry`: its status, and in the conversation the reply or why there is none. `relaying`: a
/// bot here asked, whose turn hasn't taken the outcome yet; the whole reply is kept for a restart to send.
pub(super) fn finish(hub: &Hub, entry: &str, end: &End<'_>, relaying: bool) {
    let (status, detail) = match end {
        End::Replied { .. } | End::Passed => (RequestStatus::Completed, None),
        End::Failed(why) | End::Unfinished { why, .. } => (RequestStatus::Failed, Some((*why).to_owned())),
        End::Cancelled(why) => (RequestStatus::Cancelled, Some((*why).to_owned())),
    };
    let kept = match end {
        End::Replied { text, .. } => Some(*text),
        End::Passed => Some(""),
        End::Unfinished { .. } | End::Failed(_) | End::Cancelled(_) => None,
    };
    if relaying
        && let Some(text) = kept
        && let Err(error) = hub.store.kv_set(&super::relaying_key(entry), text)
    {
        tracing::warn!(entry, error = format!("{error:#}"), "couldn't keep a reply for its sender's turn");
    }
    let held = match end {
        End::Replied { held, .. } | End::Unfinished { held, .. } if relaying => Some(held_as_read(hub, entry, *held)),
        _ => None,
    };
    let Some(record) = change(hub, entry, |r| {
        r.status = status;
        r.relaying = relaying;
        r.detail.clone_from(&detail);
        (r.held, r.held_others) = held.map(|held| (held.access(), held.others)).unzip();
    }) else {
        return;
    };
    let Some(asked) = hub.store.entry(entry) else { return };
    let conversation = asked.bot_id.clone();
    let (lane, turn) = (Lane::main(&conversation), hub.store.max_turn(&conversation));
    match end {
        End::Replied { text, shown: false, held } => {
            let mut data = json!({"text": text, "final": true, "author": record.to});
            work::thread_reply::sign(hub, &record.to, &mut data);
            // Whoever reads it there later is held as others' words held the turn it came from (`group::raised`).
            if held.others.is_ceiling() {
                work::level::stamp(&mut data, held.others);
            }
            hub.add_entry(&lane, EntryKind::Agent, turn, &data);
        }
        End::Replied { .. } | End::Passed => {}
        End::Unfinished { why, .. } | End::Failed(why) | End::Cancelled(why) => {
            hub.add_entry(&lane, EntryKind::Notice, turn, &json!({"text": why, "style": "error"}));
        }
    }
}

/// Whether a bot's own chat asked request `entry`, not a side session of its: the chat waits for the answer.
pub fn asked_by_chat(hub: &Hub, entry: &str) -> bool {
    record(hub, entry).is_some_and(|request| request.origin.is_none())
}

/// The outcome of `entry`'s request reached its asker's turn (or the user stopped that turn first).
pub(super) fn taken(hub: &Hub, entry: &str) -> Option<(String, Value)> {
    let mut e = hub.store.entry(entry)?;
    let request = e.data.get_mut("request")?.as_object_mut()?;
    request.remove("relaying")?;
    request.remove("held");
    request.remove("heldOthers");
    Some((entry.to_owned(), e.data))
}

/// A request of `bot`'s peer's it may answer now, from `turn`'s running turn: the one `reply_to` names, else, when the
/// turn is `bot`'s in a conversation and `to` is the other side there, the only open one (talking to your peer there
/// is answering it).
pub(super) fn answers(hub: &Hub, bot: &str, turn: &str, to: &str, reply_to: Option<&str>) -> Result<Option<String>> {
    // A thread's side session answers what its thread was asked.
    let bot = crate::store::group_chat_member(turn).filter(|_| crate::store::is_thread_side_id(turn)).unwrap_or(bot);
    let open = hub.team.open_for(bot);
    let Some(conversation) = at(hub, turn) else {
        anyhow::ensure!(reply_to.is_none(), "replyTo must be answered from its conversation");
        return Ok(None);
    };
    let named = match hub.network.recipient(to) {
        Ok(crate::network::Recipient::Here(id)) => id,
        Ok(crate::network::Recipient::There(target)) => hub.network.address_text(&target),
        Err(_) => to.to_owned(),
    };
    let peer = conversation.conversation.as_ref().and_then(|c| c.peer.as_ref());
    let is_peer = match peer {
        Some(peer) => [to, named.as_str()].iter().any(|n| *n == peer.id || *n == peer.name),
        None => named != bot && conversation.members.contains(&named),
    };
    let mut here = open.into_iter().filter(|r| {
        r.conversation == conversation.id
            && (is_peer || (peer.is_none() && r.thread_sender.as_deref() == Some(named.as_str())))
    });
    if let Some(id) = reply_to {
        anyhow::ensure!(here.any(|r| r.id == id), "no open request {id} from that recipient in this conversation");
        return Ok(Some(id.to_owned()));
    }
    let first = here.next();
    anyhow::ensure!(here.next().is_none(), "several requests are open: specify replyTo");
    Ok(first.map(|r| r.id))
}

/// The conversation `turn`'s running turn is in.
pub(super) fn at(hub: &Hub, turn: &str) -> Option<BotConfig> {
    let lane = hub.runtime(turn).lane?;
    (lane.chat != turn).then(|| get(&hub.store, &lane.chat)).flatten()
}

/// Whether `bot` still has something running for conversation `conversation` that will bring it back there: a task
/// it added from there (or its report, waiting to be told), or a request it sent from there.
pub(super) fn busy(hub: &Hub, bot: &str, conversation: &str) -> bool {
    work::unfinished_from(&hub.store, bot, conversation)
        || hub.groups.reports_waiting(conversation, bot)
        || hub.team.sent_from(bot, conversation)
        || super::remote::sent_from(hub, bot, conversation)
}

/// `bot`'s turn in conversation `conversation` is over: unless something will bring it back there ([`busy`]) or a
/// card there waits for the user, the requests it took up are answered with what it said (a report's turn that said
/// nothing, or failed, with the report). `waiting`: the requests whose own turn hasn't begun, which answers them.
pub fn turn_ended(
    hub: &Hub,
    bot: &str,
    turn: &GroupTurn,
    result: &Result<Option<String>>,
    card_open: bool,
    waiting: &[&str],
) {
    let conversation = &turn.lane.chat;
    let started: Vec<String> = hub
        .team
        .open_for(bot)
        .into_iter()
        .filter(|r| r.started && r.conversation == *conversation && !waiting.contains(&r.id.as_str()))
        .map(|r| r.id)
        .collect();
    if started.is_empty() {
        return;
    }
    // A host going down cuts the turn off: the next start settles the request (`restart`).
    if hub.routines.stopping() {
        return;
    }
    let report = (turn.asked.kind == TurnKind::Report).then_some(turn.asked.fallback.as_deref()).flatten();
    if (result.is_ok() || report.is_some()) && (card_open || busy(hub, bot, conversation)) {
        return;
    }
    let said = result.as_ref().ok().and_then(Option::as_deref);
    let held = hub.ceilings.answers_at(&chats::id(conversation, bot));
    for id in started {
        let Some(request) = hub.team.take(&id) else { continue };
        match (said, report, result) {
            (Some(text), ..) => request.complete(text, true, held),
            (None, Some(report), _) => request.complete(report, false, held),
            (None, None, Err(error)) => request.unfinished(&format!("{error:#}"), held),
            (None, None, Ok(_)) => request.pass(),
        }
    }
}

/// A task `bot` added from `conversation` ended with no turn there to tell of it (stopped, or its report went to the
/// bot's own chat): once nothing else is running for it, the requests there end with `outcome`, at `held`, the
/// task's level.
pub fn work_over(
    hub: &Hub,
    bot: &str,
    conversation: &str,
    outcome: &std::result::Result<String, String>,
    held: Access,
) {
    if hub.routines.stopping() || get(&hub.store, conversation).is_none() || busy(hub, bot, conversation) {
        return;
    }
    // A turn of its there ends them itself.
    let side = chats::id(conversation, bot);
    if hub.runtime(&side).turn_runs() {
        return;
    }
    let held = with_others(&hub.store, &side, Hold::message(held));
    for open in hub.team.open_for(bot).into_iter().filter(|r| r.started && r.conversation == conversation) {
        let Some(request) = hub.team.take(&open.id) else { continue };
        match outcome {
            Ok(text) => request.complete(text, false, held),
            Err(why) => request.unfinished(why, held),
        }
    }
}

/// Stop in `conversation`, or it is being deleted: the requests there are cancelled, and their askers hear so.
pub fn cancel(hub: &Hub, conversation: &str) {
    // Dropping one cancels it.
    drop(hub.team.take_all(|r| r.conversation() == conversation));
    super::remote::cancel_in(hub, conversation);
}

/// Requests `bot` was asked go with it.
pub fn forget_bot(hub: &Hub, bot: &str) {
    drop(hub.team.take_all(|r| r.member() == bot));
}

/// The open requests `bot` was asked up to `until` (ms), taken out: dropped, each is cancelled and its sender hears so.
pub fn asked_until(hub: &Hub, bot: &str, until: i64) -> Vec<super::BotRequest> {
    hub.team.take_all(|r| r.member() == bot && !r.lifetime.query() && r.asked_at <= until)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    #[tokio::test]
    async fn two_bots_share_one_conversation_apart_from_their_group() {
        let hub = hub();
        // A rename checks the folder, which has to exist on Windows too.
        let dir = std::env::temp_dir().to_string_lossy().into_owned();
        let (a, b) = (bot("a", "Ada", &dir), bot("b", "Bo", &dir));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let first = between(&hub, &a, Side::Bot(&b), Access::Allow).expect("made");
        let again = between(&hub, &b, Side::Bot(&a), Access::Allow).expect("found");
        assert_eq!((first.id.as_str(), first.name.as_str()), (again.id.as_str(), "Ada ⇄ Bo"));
        // The user's group of the same two is another chat, and neither finds the other.
        let members = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(crate::chat::group::with_members(&hub.store, &members).expect("read"), None);
        let group = hub.create_bot(
            serde_json::from_value(json!({"id": "", "name": "Both", "kind": "group", "members": ["a", "b"]}))
                .expect("a group"),
        );
        let group = group.expect("created")["id"].as_str().expect("an id").to_owned();
        assert_ne!(group, first.id);
        assert_eq!(between(&hub, &a, Side::Bot(&b), Access::Allow).expect("found").id, first.id);

        // Someone elsewhere is a peer, not a member.
        let rule =
            PeerRule::Computer { network: "n".into(), computer: "laptop".into(), agent: "rev".into(), cloud: None };
        let peer = Side::Peer { id: "rev@laptop", name: "Rev on laptop", rule: &rule };
        let away = between(&hub, &a, peer, Access::Allow).expect("made");
        assert_eq!(away.members, ["a"]);
        assert_ne!(away.id, first.id);

        hub.update_bot(&json!({"id": "b", "name": "Bea"})).expect("renamed");
        assert_eq!(get(&hub.store, &first.id).expect("there").name, "Ada ⇄ Bea");
    }

    /// A thread's row carries its bot's name, but its conversations go by its task.
    #[tokio::test]
    async fn a_renamed_bots_threads_keep_their_names() {
        let hub = hub();
        // A rename checks the folder, which has to exist on Windows too.
        let dir = std::env::temp_dir().to_string_lossy().into_owned();
        let thread = BotConfig { thread_of: Some("a".into()), ..bot("thread-1", "Ada", &dir) };
        for cfg in [&bot("a", "Ada", &dir), &thread] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let task = json!({"id": "t1", "title": "Fix login", "brief": "x", "status": "working", "order": 1,
            "createdAt": 0, "thread": "thread-1"});
        hub.store.kv_set("work.a", &json!([task]).to_string()).expect("saved");
        let talk = handed(&hub, "a", "thread-1", "t1").expect("made");
        assert_eq!(talk.name, "Ada ⇄ Fix login");
        hub.update_bot(&json!({"id": "a", "name": "Eve"})).expect("renamed");
        assert_eq!(get(&hub.store, &talk.id).expect("there").name, "Eve ⇄ Fix login");
    }

    /// Two clients of the cloud assistant write through one computer, under one address: each has its own conversation,
    /// so neither's level is ever read for the other's words.
    #[tokio::test]
    async fn two_cloud_clients_behind_one_address_get_a_conversation_each() {
        let hub = hub();
        let a = bot("a", "Ada", "/tmp");
        hub.store.save_bot(&a).expect("saved");
        let rule = |network: &str, cloud: Option<&str>| PeerRule::Computer {
            network: network.into(),
            computer: "laptop".into(),
            agent: "cloud-assistant".into(),
            cloud: cloud.map(str::to_owned),
        };
        let with = |rule: &PeerRule| {
            let peer = Side::Peer { id: "cloud-assistant@laptop", name: "Assistant", rule };
            between(&hub, &a, peer, Access::Allow).expect("a conversation")
        };
        let (one, two, elsewhere) = (rule("n", Some("one")), rule("n", Some("two")), rule("m", Some("one")));
        let first = with(&one);
        let others = [with(&two).id, with(&elsewhere).id, with(&rule("n", None)).id];
        assert!(!others.contains(&first.id) && others[0] != others[1], "{others:?}");
        let again = with(&one);
        assert_eq!(again.id, first.id);
        let kept = again.conversation.and_then(|c| c.peer).and_then(|p| p.rule);
        assert_eq!(kept, Some(one), "another client's letter never changed whose rules hold it");
    }

    #[tokio::test]
    async fn a_routine_runs_request_saved_by_an_older_host_still_names_its_run() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let ab = between(&hub, &a, Side::Bot(&b), Access::Allow).expect("made");
        let new = New {
            id: "r1",
            from: Side::Bot(&a),
            to: Side::Bot(&b),
            text: "look",
            hops: 1,
            origin: None,
            others: None,
            asker: None,
        };
        let entry = open(&hub, &ab.id, &new).expect("asked");
        assert!(asker(&hub, &entry).is_none());
        // The shape a host before 2.64.3 saved: the run's task id in `request.run`, no `fromThread`.
        hub.edit_entry(&entry, |e| {
            e.data["request"]["run"] = json!("run-1");
            Ok(true)
        })
        .expect("edited");
        let old = asker(&hub, &entry).expect("the run");
        assert_eq!((old.bot_id.as_str(), old.task_id.as_str(), old.to_chat), ("a", "run-1", true));
        // Rewriting the record drops `request.run`; the run stays named for the next restart.
        change(&hub, &entry, |r| r.status = RequestStatus::Sent);
        assert!(record(&hub, &entry).is_some());
        let again = asker(&hub, &entry).expect("the run, after a rewrite");
        assert_eq!(again.task_id, "run-1");
    }

    /// An answer a thread reads leads to its question in their conversation, naming the side that answered as that thread
    /// may, and stands as the request does.
    #[tokio::test]
    async fn an_answer_leads_to_the_message_it_answers_and_names_who_gave_it() {
        let hub = hub();
        for cfg in [bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp")] {
            hub.store.save_bot(&cfg).expect("saved");
        }
        for id in ["thread-1", "thread-2"] {
            let thread = BotConfig { thread_of: Some("a".into()), ..bot(id, "Ada", "/tmp") };
            hub.store.save_bot(&thread).expect("saved");
        }
        let tasks = json!([
            {"id": "t1", "title": "Fix login", "brief": "x", "status": "working", "order": 1, "createdAt": 0,
                "thread": "thread-1"},
            {"id": "t2", "title": "Rate limits", "brief": "x", "status": "working", "order": 2, "createdAt": 0,
                "thread": "thread-2", "source": {"kind": "user"},
                "startedBy": {"client": "x", "label": "Cursor", "level": "ask", "from": "app:x"}},
        ]);
        hub.store.kv_set("work.a", &tasks.to_string()).expect("saved");
        let row = |id: &str| hub.store.bot(id).expect("read").expect("saved").config;
        let thread = row("thread-1");
        let rule =
            PeerRule::Computer { network: "n".into(), computer: "desk".into(), agent: "rev".into(), cloud: None };
        let (bo, sibling) = (row("b"), row("thread-2"));
        let away = Side::Peer { id: "rev@desk", name: "Rev on desk", rule: &rule };
        let answered = |to: Side<'_>, end: &End<'_>| {
            let talk = between(&hub, &thread, to, Access::Allow).expect("made");
            let asked = New {
                id: "r",
                from: Side::Bot(&thread),
                to,
                text: "which one?",
                hops: 0,
                origin: None,
                others: None,
                asker: None,
            };
            let message = open(&hub, &talk.id, &asked).expect("asked");
            finish(&hub, &message, end, false);
            let mut data = json!({"text": "this one"});
            assert!(link_answer(&hub, "thread-1", &message, &mut data));
            assert_eq!((&data["text"], &data["conversationAnchor"]), (&json!("this one"), &json!(message)));
            assert_eq!(
                (&data["conversation"]["id"], &data["conversation"]["incoming"]),
                (&json!(talk.id), &json!(true))
            );
            data["conversation"].clone()
        };
        let replied = End::Replied { text: "this one", shown: false, held: Hold::FREE };
        let bots = answered(Side::Bot(&bo), &replied);
        assert_eq!((&bots["name"], &bots["status"], bots.get("app")), (&json!("Bo"), &json!("completed"), None));
        let siblings = answered(Side::Bot(&sibling), &End::Cancelled("Recipient stopped."));
        assert_eq!((&siblings["name"], &siblings["status"]), (&json!("Rate limits"), &json!("cancelled")));
        assert_eq!(siblings["app"], json!({"label": "Cursor"}), "as its other capsules name it");
        let others = answered(away, &End::Failed("It ended."));
        assert_eq!((&others["name"], &others["status"]), (&json!("Rev on desk"), &json!("failed")));

        // A question to its own bot is a plain message there.
        let own = handed(&hub, "a", "thread-1", "t1").expect("made");
        let question = json!({"text": "which branch?", "final": true, "author": "thread-1"});
        let question = hub.add_entry(&Lane::main(&own.id), EntryKind::Agent, 1, &question).expect("asked").id;
        let mut data = json!({"text": "main"});
        assert!(link_answer(&hub, "thread-1", &question, &mut data));
        assert_eq!(data["conversation"], target(&own.id, "Ada", None, true, RequestStatus::Completed));

        // Where the conversation is gone, the words are all there is.
        hub.delete_bot(&own.id).expect("deleted");
        let mut data = json!({"text": "main"});
        assert!(!link_answer(&hub, "thread-1", &question, &mut data));
        assert_eq!(data, json!({"text": "main"}));
    }

    /// The level is read from the rules at every turn, never kept: a rule changed mid-conversation applies at once,
    /// and the floor a held sender opened it at always holds.
    #[tokio::test]
    async fn a_side_session_runs_at_the_rule_as_it_is_now_and_never_above_the_floor() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let here = between(&hub, &a, Side::Bot(&b), Access::Allow).expect("made");
        assert_eq!(level(&hub, &here, "b"), Access::Allow);
        crate::access::set_local(&hub.store, Level::Auto).expect("set");
        assert_eq!(level(&hub, &here, "b"), Access::Auto, "lowered: from the next turn");
        crate::access::set_local(&hub.store, Level::Deny).expect("set");
        assert_eq!(level(&hub, &here, "b"), Access::Ask, "closed holds as Ask, never free");
        crate::access::set_local(&hub.store, Level::Allow).expect("set");
        // A held side session messaging on opens its own row, held to what it carried.
        let floored = between(&hub, &a, Side::Bot(&b), Access::Ask).expect("made");
        assert_ne!(floored.id, here.id, "the floor is its own conversation");
        assert_eq!(between(&hub, &b, Side::Bot(&a), Access::Ask).expect("found").id, floored.id);
        assert_eq!(level(&hub, &floored, "b"), Access::Ask, "the rule is Allow, the floor is Ask");
        assert_eq!(level(&hub, &here, "b"), Access::Allow, "the two bots' own talk keeps no floor");
    }

    /// What was asked in a conversation from elsewhere goes with an answer given there, at the level all ask there at, until
    /// the exchange ends. One that asks back has read the words of the one conversation that is about, not a second's.
    #[tokio::test]
    async fn an_answer_carries_what_was_asked_there_from_elsewhere() {
        let hub = hub();
        let a = bot("a", "Ada", "/tmp");
        hub.store.save_bot(&a).expect("saved");
        let rule =
            PeerRule::Computer { network: "n".into(), computer: "laptop".into(), agent: "rev".into(), cloud: None };
        let rev = Side::Peer { id: "rev@laptop", name: "Rev on laptop", rule: &rule };
        let talk = between(&hub, &a, rev, Access::Auto).expect("made");
        let asked = |talk: &BotConfig, from: &str| {
            let new = New {
                id: from,
                from: rev,
                to: Side::Bot(&a),
                text: "what of this?",
                hops: 0,
                origin: Some(from),
                others: None,
                asker: None,
            };
            open(&hub, &talk.id, &new).expect("asked")
        };
        // Held at Ask by the rule for the one that asks, which its answer never carries.
        let carries = |entry: &str| others_in_answer(&hub, entry, Hold::of_side(Access::Ask));
        let (one, back) = (asked(&talk, "one"), asked(&talk, &talk.id));
        assert_eq!((carries(&one), carries(&back)), (Access::Allow, Access::Allow), "one conversation asked");
        let two = asked(&talk, "two");
        for entry in [&one, &two, &back] {
            assert_eq!(carries(entry), Access::Auto);
        }
        assert_eq!(others_in_answer(&hub, &one, Hold::message(Access::Ask)), Access::Ask, "what others said, too");

        let through = hub.store.last_seq(&talk.id).to_string();
        hub.store.kv_set(&format!("conversation.boundary.{}", talk.id), &through).expect("the exchange ended");
        assert_eq!(carries(&asked(&talk, "one")), Access::Allow, "over with the exchange");

        let free = between(&hub, &a, rev, Access::Allow).expect("made");
        let entries = ["one", "two"].map(|from| asked(&free, from));
        assert_eq!(entries.map(|entry| carries(&entry)), [Access::Allow; 2], "nothing held what either asked");
    }

    /// What others had said to one session that asked may be in the answer another gets there, whatever level the asking
    /// turn was at. The one it was said to counts it with its own question ([`others_with_answer`]).
    #[tokio::test]
    async fn an_answer_carries_what_others_had_said_to_whoever_else_asked_there() {
        let hub = hub();
        let bots = [bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"), bot("c", "Cy", "/tmp")];
        for cfg in &bots {
            hub.store.save_bot(cfg).expect("saved");
        }
        let [a, b, c] = &bots;
        let rule =
            PeerRule::Computer { network: "n".into(), computer: "laptop".into(), agent: "rev".into(), cloud: None };
        let from = ["rev@laptop", "lead@laptop"]
            .map(|id| between(&hub, a, Side::Peer { id, name: id, rule: &rule }, Access::Allow).expect("made").id);
        let talk = between(&hub, a, Side::Bot(b), Access::Allow).expect("made");
        let asks = |talk: &BotConfig, [by, to]: [&BotConfig; 2], from: &str| {
            let new = New {
                id: from,
                from: Side::Bot(by),
                to: Side::Bot(to),
                text: "what of this?",
                hops: 0,
                origin: Some(from),
                others: None,
                asker: None,
            };
            open(&hub, &talk.id, &new).expect("asked")
        };
        let ask = |from: &str| asks(&talk, [a, b], from);
        let further = between(&hub, b, Side::Bot(c), Access::Allow).expect("made");
        let asks_on = || record(&hub, &asks(&further, [b, c], &talk.id)).expect("kept").others;
        let heard = |entry: &str| others_with_answer(&hub, entry, &talk, "a");
        let first = ask(&from[1]);
        assert_eq!((heard(&first), asks_on()), (Access::Allow, None), "nobody else had said anything");
        hub.ceilings.hold(&chats::id(&from[0], "a"), Hold { others: Access::Ask, ..Hold::FREE });
        let told = ask(&from[0]);
        assert_eq!([heard(&told), heard(&first)], [Access::Ask; 2]);
        assert_eq!(asks_on(), Some(Access::Ask), "what it asks a third on the way may repeat it too");
        // As the answering computer says it, where the asker's own question isn't counted.
        assert_eq!(
            [&told, &first].map(|entry| others_in_answer(&hub, entry, Hold::FREE)),
            [Access::Allow, Access::Ask]
        );

        hub.edit_entry(&told, |e| {
            e.data["request"]["others"] = "sometimes".into();
            Ok(true)
        })
        .expect("saved");
        assert_eq!(heard(&first), Access::Ask, "what doesn't read is held");

        let through = hub.store.last_seq(&talk.id).to_string();
        hub.store.kv_set(&format!("conversation.boundary.{}", talk.id), &through).expect("the exchange ended");
        assert_eq!(asks_on(), None, "over with the exchange");
    }

    /// An agent elsewhere has heard what a bot here asked it on the way to other answers: no answer to it, and nothing asked
    /// on the way to one, counts what others had said to whoever asked that. What it asked itself counts.
    #[tokio::test]
    async fn an_answer_to_an_agent_elsewhere_counts_nothing_of_what_it_was_asked_itself() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let rule =
            PeerRule::Computer { network: "n".into(), computer: "laptop".into(), agent: "rev".into(), cloud: None };
        let rev = Side::Peer { id: "rev@laptop", name: "Rev on laptop", rule: &rule };
        let talk = between(&hub, &a, rev, Access::Allow).expect("made");
        let further = between(&hub, &a, Side::Bot(&b), Access::Allow).expect("made");
        let asks = |talk: &BotConfig, [from, to]: [Side<'_>; 2], origin: &str, others: Option<Access>| {
            let new = New {
                id: &format!("{} from {origin}", from.id()),
                from,
                to,
                text: "what of this?",
                hops: 0,
                origin: Some(origin),
                others,
                asker: None,
            };
            open(&hub, &talk.id, &new).expect("asked")
        };
        let carries = |entry: &str| others_in_answer(&hub, entry, Hold::of_side(Access::Auto));
        let asks_on =
            || record(&hub, &asks(&further, [Side::Bot(&a), Side::Bot(&b)], &talk.id, None)).expect("kept").others;
        asks(&talk, [Side::Bot(&a), rev], "editor", Some(Access::Ask));
        let theirs = [talk.id.as_str(), "home"].map(|from| asks(&talk, [rev, Side::Bot(&a)], from, None));
        assert_eq!(
            theirs.each_ref().map(|entry| carries(entry)),
            [Access::Allow; 2],
            "asked back, and of its own accord"
        );
        assert_eq!(asks_on(), None);

        asks(&talk, [rev, Side::Bot(&a)], "lead", Some(Access::Ask));
        assert_eq!(theirs.each_ref().map(|entry| carries(entry)), [Access::Ask; 2]);
        assert_eq!(asks_on(), Some(Access::Ask));
    }

    /// A restart's reply is held as the answer was: what else its bot was asked there holds the turn that reads it, also
    /// once that exchange is over.
    #[tokio::test]
    async fn an_answer_kept_for_a_restart_keeps_what_else_was_asked_there() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let rule =
            PeerRule::Computer { network: "n".into(), computer: "laptop".into(), agent: "rev".into(), cloud: None };
        let from = ["rev@laptop", "lead@laptop"]
            .map(|id| between(&hub, &a, Side::Peer { id, name: id, rule: &rule }, Access::Allow).expect("made").id);
        let talk = between(&hub, &a, Side::Bot(&b), Access::Allow).expect("made");
        let asks = |origin: Option<&str>, others: Option<Access>| {
            let new = New {
                id: origin.unwrap_or("chat"),
                from: Side::Bot(&a),
                to: Side::Bot(&b),
                text: "look",
                hops: 0,
                origin,
                others,
                asker: None,
            };
            open(&hub, &talk.id, &new).expect("asked")
        };
        let (entry, chats) = (asks(Some(&from[0]), None), asks(None, None));
        asks(Some(&from[1]), Some(Access::Ask));
        let read = |entry: &str, held: Hold| super::super::answered_at(&hub, entry, "a").joined(held);
        for entry in [&entry, &chats] {
            let now = read(entry, Hold::FREE);
            finish(&hub, entry, &End::Replied { text: "done", shown: true, held: Hold::FREE }, true);
            let through = hub.store.last_seq(&talk.id).to_string();
            let boundary = format!("conversation.boundary.{}", talk.id);
            hub.store.kv_set(&boundary, &through).expect("the exchange ended");
            assert_eq!(read(entry, record(&hub, entry).expect("kept").kept()), now);
            hub.store.kv_set(&boundary, "0").expect("set back");
        }
        assert_eq!(record(&hub, &entry).expect("kept").kept(), Hold::message(Access::Ask));
    }

    /// What an agent elsewhere may repeat of what it was told from here is nothing new to it: its line there carries none of
    /// it, nor what is read there with it. In any other conversation it counts as others' words, after a restart too.
    #[tokio::test]
    async fn what_an_agent_elsewhere_heard_from_here_holds_its_answer_as_others_words_only_in_another_conversation() {
        let hub = hub();
        let a = bot("a", "Ada", "/tmp");
        hub.store.save_bot(&a).expect("saved");
        let rule = |agent: &str| PeerRule::Computer {
            network: "n".into(),
            computer: "laptop".into(),
            agent: agent.into(),
            cloud: None,
        };
        let (rev, lead) = (rule("rev"), rule("lead"));
        let with = |id: &str, rule: &PeerRule| {
            between(&hub, &a, Side::Peer { id, name: id, rule }, Access::Allow).expect("made").id
        };
        let (talk, elsewhere) = (with("rev@laptop", &rev), with("lead@laptop", &lead));
        let heard = Hold::of_side(Access::Ask);
        for (origin, read) in [(None, heard), (Some(&talk), heard), (Some(&elsewhere), Hold::message(Access::Ask))] {
            let new = New {
                id: origin.map_or("chat", String::as_str),
                from: Side::Bot(&a),
                to: Side::Peer { id: "rev@laptop", name: "Rev", rule: &rev },
                text: "look",
                hops: 0,
                origin: origin.map(String::as_str),
                others: None,
                asker: None,
            };
            let entry = open(&hub, &talk, &new).expect("asked");
            assert_eq!(held_as_read(&hub, &entry, heard), read, "{origin:?}");
            finish(&hub, &entry, &End::Replied { text: "done", shown: false, held: heard }, true);
            assert_eq!(record(&hub, &entry).expect("kept").kept(), read, "{origin:?}");
        }
        let lines = hub.store.messages_after(&Lane::main(&talk), 0, 10).expect("read");
        let answers: Vec<&Entry> = lines.iter().filter(|e| e.data["text"] == "done").collect();
        assert_eq!(answers.len(), 3);
        assert!(answers.iter().all(|e| e.data.get("level").is_none()), "{answers:?}");
    }

    /// An answer kept for after a restart keeps what others said to the session that gave it apart from what held its turn:
    /// neither is the other's.
    #[tokio::test]
    async fn an_answer_kept_for_a_restart_keeps_what_others_said() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let talk = between(&hub, &a, Side::Bot(&b), Access::Allow).expect("made");
        let new = New {
            id: "r",
            from: Side::Bot(&a),
            to: Side::Bot(&b),
            text: "look",
            hops: 0,
            origin: None,
            others: None,
            asker: None,
        };
        let entry = open(&hub, &talk.id, &new).expect("asked");
        let held = Hold { others: Access::Ask, ..Hold::of_side(Access::Auto) };
        finish(&hub, &entry, &End::Replied { text: "done", shown: true, held }, true);
        let kept = record(&hub, &entry).expect("kept").kept();
        assert_eq!((kept.access(), kept.others), (Access::Auto, Access::Ask));
        finish(&hub, &entry, &End::Replied { text: "done", shown: true, held: Hold::of_side(Access::Auto) }, true);
        assert_eq!(record(&hub, &entry).expect("kept").kept(), Hold::of_side(Access::Auto));
    }

    /// What others said to a side session goes with what it says there later too, and holds its later turns no further.
    #[test]
    fn a_side_sessions_later_answers_carry_what_others_said_to_it() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let turn = |side: &str, hold| with_others(&store, side, hold);
        assert_eq!(turn("s", Hold::FREE), Hold::FREE);
        assert_eq!(turn("s", Hold::message(Access::Auto)), Hold::message(Access::Auto));
        let later = turn("s", Hold::FREE);
        assert_eq!((later.others, later.access()), (Access::Auto, Access::Allow));
        turn("s", Hold::message(Access::Ask));
        assert_eq!(turn("s", Hold::message(Access::Auto)).others, Access::Ask, "the strictest");
        assert_eq!(turn("t", Hold::FREE), Hold::FREE, "another session heard none of it");
        store.kv_set(&others_key("t"), "sometimes").expect("saved");
        assert_eq!(turn("t", Hold::FREE).others, Access::Ask, "what doesn't read is held");
    }

    #[tokio::test]
    async fn an_outside_party_is_held_to_its_rule_and_one_without_a_rule_to_ask() {
        let hub = hub();
        let a = bot("a", "Ada", "/tmp");
        hub.store.save_bot(&a).expect("saved");
        let rule = PeerRule::Sender { from: "session:codex-1".into() };
        let talk = between(&hub, &a, Side::Peer { id: "session:k", name: "codex-1", rule: &rule }, Access::Allow)
            .expect("made");
        let default = Sender::Session("codex-1".into()).default_level().ceiling();
        assert_eq!(level(&hub, &talk, "a"), default);
        crate::access::change(&hub.store, |rows| {
            rows.push(crate::access::Row::new("session:codex-1", "*", Level::Auto));
            Ok(())
        })
        .expect("ruled");
        assert_eq!(level(&hub, &talk, "a"), Access::Auto);
        // A row an older host made keeps no rule: Ask until its next request names it.
        let mut old = talk.clone();
        if let Some(c) = old.conversation.as_mut()
            && let Some(peer) = c.peer.as_mut()
        {
            peer.rule = None;
        }
        assert_eq!(level(&hub, &old, "a"), Access::Ask);
    }

    /// A recipient that finishes with nothing to add (`(pass)` / `Ok(None)`) ends the request normally instead of
    /// marking it failed, posts no error notice, and tells waiting askers it had nothing to add.
    #[tokio::test]
    async fn a_passed_request_completes_normally_and_tells_waiting_senders_nothing_to_add() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let talk = between(&hub, &a, Side::Bot(&b), Access::Allow).expect("made");
        let entry = open(
            &hub,
            &talk.id,
            &New {
                id: "req-pass",
                from: Side::Bot(&a),
                to: Side::Bot(&b),
                text: "FYI no reply needed",
                hops: 0,
                origin: None,
                others: None,
                asker: None,
            },
        )
        .expect("opened");
        finish(&hub, &entry, &End::Passed, true);
        let rec = record(&hub, &entry).expect("record");
        assert_eq!(rec.status, RequestStatus::Completed);
        assert_eq!(rec.detail, None);
        let history = hub.store.history(&talk.id, i64::MAX, 20).expect("history");
        assert!(history.iter().all(|e| e.data["style"] != "error"), "no error notice: {history:?}");
        assert_eq!(hub.store.kv_get(&super::super::relaying_key(&entry)).as_deref(), Some(""));

        // Sender-side wording for both bot-to-bot and thread-to-thread replies.
        let mut reply = super::super::BotReply::with_access(Access::Allow);
        reply.outcome = Ok(String::new());
        assert!(reply.words().contains("had nothing to add"), "{}", reply.words());
        assert!(
            reply.line().contains("outcome=\"replied\"") && reply.line().contains("had nothing to add"),
            "{}",
            reply.line()
        );
        reply.via = super::super::Via::TellThread;
        assert!(reply.words().contains("had nothing to add"), "{}", reply.words());

        // `turn_ended` with `Ok(None)` uses `pass()`, never `failed`.
        let open_entry = open(
            &hub,
            &talk.id,
            &New {
                id: "req-pass-2",
                from: Side::Bot(&a),
                to: Side::Bot(&b),
                text: "just letting you know",
                hops: 0,
                origin: None,
                others: None,
                asker: None,
            },
        )
        .expect("opened");
        let back = super::super::Back::Assistant { request: "req-pass-2".into() };
        let mut lifetime =
            super::super::MessageLifetime::new(&hub, "req-pass-2", "just letting you know", back, "Bo", 0);
        lifetime.entry = Some(open_entry.clone());
        let req = super::super::BotRequest {
            lead: String::new(),
            member: "b".into(),
            conversation: talk.id.clone(),
            asked_at: 0,
            lifetime,
        };
        hub.team.push(req, true);
        let (reply_tx, _reply_rx) = tokio::sync::oneshot::channel();
        let turn = GroupTurn {
            local_conversation: true,
            lane: Lane::main(&talk.id),
            asked: crate::chat::group::Asked {
                kind: TurnKind::Request,
                lead: None,
                hops: 0,
                hold: Hold::FREE,
                fallback: None,
                title: None,
                failed: false,
                request: None,
                delivers: None,
                question: None,
            },
            prompt: String::new(),
            shown: 0,
            epoch: 0,
            fresh: false,
            reply: reply_tx,
            answers: Vec::new(),
        };
        turn_ended(&hub, "b", &turn, &Ok(None), false, &[]);
        let rec2 = record(&hub, &open_entry).expect("record");
        assert_eq!(rec2.status, RequestStatus::Completed);
        assert_eq!(rec2.detail, None);
    }
}
