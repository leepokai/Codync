//! A page: the one conversation of a set of participants. A group the user made is one ([`is_group`]). The others
//! (`BotConfig::conversation`) have a group's row too, whose members are its sides here: two bots or several, a bot and
//! its thread, two threads, or one of them and an outside party (an app, a session, an agent elsewhere). The user reads
//! and writes each of them; what is said there runs in rounds (`chat::rounds`). Each round leaves one capsule in the chat or thread of each side here ([`placed`]).
//!
//! A thread an outside party started is itself its side of their conversation ([`with_app`]).

use crate::LockExt;
use crate::access::Level;
use crate::access::Sender;
use crate::chat::group::{across::members, chats};
use crate::chat::rounds::Ask;
use crate::chat::work::{self, external::StartedBy};
use crate::hub::Hub;
use crate::network::addresses::Addresses;
use crate::store::rounds::records::{of_work, stands};
use crate::store::rounds::{Back, Levels, Round};
use crate::store::{BotConfig, BotKind, Conversation, Peer, PeerRule, RemoteMember, Store};
use anyhow::{Result, anyhow};
use codync_network::Access;
use serde_json::{Value, json};

/// What holds `bot`'s fork in `conversation` now (docs/features/conversations.md#the-one-rule): the strictest of what the
/// rules say now ([`rules`]), what was said in its open round, and this computer's own row, once it read something there
/// that came under that (`SideState::own_row`). A round that can't be read holds as Ask.
pub fn hold(hub: &Hub, conversation: &BotConfig, bot: &str) -> super::Hold {
    let round = match hub.store.open_round(&conversation.id) {
        Ok(None) => super::Hold::FREE,
        Ok(Some(round)) => {
            let row = if round.side(bot).own_row { own_row(hub) } else { Access::Allow };
            super::Hold::message(round.level()).with_row(row)
        }
        Err(error) => {
            tracing::warn!(chat = %conversation.id, error = format!("{error:#}"), "couldn't read what holds a round");
            super::Hold::message(Access::Ask)
        }
    };
    rules(hub, conversation, bot).joined(round)
}

/// What the rules hold `bot`'s side of `conversation` to now: what this computer's let the other side do with it, read
/// again at every turn, and what its threads act as ([`threads_act_as`]). Read and Deny close the direction (no request
/// gets this far), so they hold as Ask, and so does a rule that can't be read. Between this computer's own bots its row
/// holds the turn alone, never what that turn answers, reports or sends on, where the row applies again
/// ([`super::Hold::row`]); all the rest goes on with it.
pub(super) fn rules(hub: &Hub, conversation: &BotConfig, bot: &str) -> super::Hold {
    let Some(c) = &conversation.conversation else { return super::Hold::message(others_let(hub, conversation, bot)) };
    let rule = |peer: &Peer| peer.rule.as_ref().map_or(Level::Ask, |rule| lets(hub, rule, bot));
    let rule = c.peer.as_ref().map_or(Level::Allow, rule).ceiling();
    let hold = super::Hold::message(crate::access::stricter(threads_act_as(hub, conversation, bot), rule));
    if is_under_own_row(hub, conversation) { hold.with_row(own_row(hub)) } else { hold }
}

/// What this computer's rules let the other computers whose bots are in `group` do with `bot`, which reads what those
/// say: the strictest. One of theirs goes by the rows for every bot here.
fn others_let(hub: &Hub, group: &BotConfig, bot: &str) -> Access {
    let others = group.others().filter(|member| member.id != bot);
    let here = hub.store.bot(bot).ok().flatten().is_some();
    let level = |member: &RemoteMember| {
        let rule = members::rule(member);
        let level = if here { lets(hub, &rule, bot) } else { lets_any(hub, &rule) };
        level.ceiling()
    };
    others.map(level).fold(Access::Allow, crate::access::stricter)
}

/// This computer's own row, as it holds a turn now.
pub fn own_row(hub: &Hub) -> Access {
    crate::access::local_level(&hub.store).ceiling()
}

/// Whether what `conversation`'s sides say to each other comes under this computer's own row: both are the user's own,
/// and not a bot and its thread ([`own_work`]).
pub(super) fn is_under_own_row(hub: &Hub, conversation: &BotConfig) -> bool {
    conversation.conversation.as_ref().is_some_and(|c| c.peer.is_none()) && !own_work(hub, conversation)
}

/// The levels of the words `bot`'s fork in `conversation` handles in a round held by `round`, by whose they are: the
/// rules hold what is said on that page itself, as they are now.
pub fn handled(hub: &Hub, conversation: &BotConfig, bot: &str, round: &Levels) -> Levels {
    let mut levels = round.clone();
    levels.join(&Levels::from(&conversation.id, rules(hub, conversation, bot).without_row()));
    levels
}

/// What a message from `turn`'s running turn carries: the words that turn handles, all it handled there and not only what
/// it reads now, by whose they are. That is only told apart in a fork's turn on a page
/// ([`crate::chat::rounds::Rounds::handled`]): whatever else holds the turn is nobody's in particular.
pub fn carries(hub: &Hub, turn: &str) -> Levels {
    let carried = hub.ceilings.carried(turn);
    let handled = hub.rounds.handled(turn).unwrap_or_default().read_at(carried);
    if handled.strictest() == carried { handled } else { handled.with(&Levels::of_others(carried)) }
}

/// The level a message from `turn`'s running turn carries to `agent`, which nothing can hold to one: that of the words in
/// it that aren't `agent`'s own (docs/architecture/permissions/agents-nothing-can-hold.md).
pub fn carried_to(hub: &Hub, turn: &str, agent: &PeerRule) -> Access {
    let its_own = |place: &str| get(&hub.store, place).is_some_and(|page| is_with(&hub.store, &page, agent));
    carries(hub, turn).others_than(its_own)
}

/// Whether `agent` is the other side of `conversation`, whatever address it had when it last wrote or was written to
/// there.
fn is_with(store: &Store, conversation: &BotConfig, agent: &PeerRule) -> bool {
    let peer = conversation.conversation.as_ref().and_then(|c| c.peer.as_ref()).and_then(|peer| peer.rule.as_ref());
    match (peer, agent) {
        (Some(PeerRule::Sender { from }), PeerRule::Sender { from: agent }) => {
            let agent = Sender::parse(store, agent);
            agent.is_some() && Sender::parse(store, from) == agent
        }
        (Some(peer), agent) => peer == agent,
        (None, _) => false,
    }
}

/// Whether the other side of `conversation` is an agent a fork there may write to and nothing can hold to a level: only
/// that agent's own held words go to it ([`carried_to`]).
pub fn is_with_unheld(hub: &Hub, conversation: &BotConfig) -> bool {
    let peer = conversation.conversation.as_ref().and_then(|c| c.peer.as_ref()).and_then(|peer| peer.rule.as_ref());
    match peer {
        Some(PeerRule::Sender { from }) => {
            matches!(Sender::parse(&hub.store, from), Some(Sender::Session(_) | Sender::Cloud(_)))
        }
        Some(rule) => super::remote::target(rule).is_some_and(|to| !super::remote::offers_bot(hub, &to)),
        None => false,
    }
}

/// The level `bot`'s fork in `conversation` runs at now ([`hold`]).
pub fn level(hub: &Hub, conversation: &BotConfig, bot: &str) -> Access {
    hold(hub, conversation, bot).access()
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
    let peer = kept.peer.as_ref().map(|peer| json!({"id": peer.id, "name": peer.name}));
    v["sides"] = sides.iter().map(|side| party_of(&hub.store, conversation, side)).chain(peer).collect();
    v["topic"] = hub
        .store
        .kv_get(&topic_key(&conversation.id))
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
pub(crate) fn threads_act_as(hub: &Hub, conversation: &BotConfig, bot: &str) -> Access {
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
        _ if is_group(conversation) => "group",
        0 if conversation.members.len() > 2 => "several",
        0 => "bot_bot",
        1 if outside => "outside_thread",
        1 => "bot_thread",
        _ => "thread_thread",
    }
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
pub(in crate::chat) fn lets(hub: &Hub, rule: &PeerRule, bot: &str) -> Level {
    let Some(cfg) = hub.store.bot(bot).ok().flatten().map(|row| row.config) else { return Level::Ask };
    match rule {
        PeerRule::Computer { network, computer, agent, cloud } => {
            // As saved, so they hold what goes on from the last host before the network is up again.
            let saved = crate::network::saved::load(&hub.store).into_iter().find(|saved| saved.id == *network);
            let Some(saved) = saved else { return Level::Ask };
            let rules = crate::access::network_rules(&hub.store, network);
            let Ok(to) = Addresses::read(&hub.store).map(|book| book.of_bot(&cfg)) else { return Level::Ask };
            let level = Level::of(codync_network::rules::access(&rules, saved.default_now(), computer, agent, &to));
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

/// What this computer's rules let the agent `rule` names on another computer do with every bot here.
fn lets_any(hub: &Hub, rule: &PeerRule) -> Level {
    let PeerRule::Computer { network, computer, agent, .. } = rule else { return Level::Ask };
    let saved = crate::network::saved::load(&hub.store).into_iter().find(|saved| saved.id == *network);
    let Some(saved) = saved else { return Level::Ask };
    let rules = crate::access::network_rules(&hub.store, network);
    Level::of(codync_network::rules::access(&rules, saved.default_now(), computer, agent, NO_BOT))
}

/// An address no bot has, so only the rows for all of them match.
const NO_BOT: &str = "";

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
    work::names::author_thread(store, id).or_else(bot)
}

/// `id`, who takes part in `talk` or wrote there, as `me` reads of them: the outside party by its name, a sibling thread
/// as `me` may see it (`work::names`), any other by its own ([`work::side_name`]).
pub fn seen(hub: &Hub, talk: &BotConfig, me: &BotConfig, id: &str) -> String {
    let peer = talk.conversation.as_ref().and_then(|c| c.peer.as_ref()).filter(|peer| peer.id == id);
    if let Some(peer) = peer {
        return peer.name.clone();
    }
    if let Some(member) = talk.remote(id) {
        return member.named();
    }
    let Some(other) = hub.store.bot(id).ok().flatten().map(|row| row.config) else { return hub.bot_name(id) };
    work::names::seen_title(&hub.store, me, &other).unwrap_or_else(|| work::side_name(&hub.store, &other))
}

/// Whom `me` talks with in `talk`, as `me` reads of them ([`seen`]). None when they are gone.
pub fn other_side(hub: &Hub, talk: &BotConfig, me: &BotConfig) -> Option<String> {
    let peer = talk.conversation.as_ref().and_then(|c| c.peer.as_ref()).map(|peer| &peer.id);
    let others = peer.into_iter().chain(talk.sides().filter(|m| **m != me.id));
    let mut names: Vec<String> = others.map(|other| seen(hub, talk, me, other)).collect();
    if is_group(talk) {
        names.push("the user".to_owned());
    }
    // interface-text-ok: the names of those who talk there
    (!names.is_empty()).then(|| names.join(", "))
}

/// `side` of `conversation` as everything about that conversation names it: a thread as the other side may see it.
fn side_title(store: &Store, conversation: &BotConfig, side: &BotConfig) -> String {
    let viewer = conversation.members.iter().find(|m| **m != side.id).and_then(|m| side_of(store, m));
    let seen = viewer.and_then(|viewer| work::names::seen_title(store, &viewer, side));
    seen.unwrap_or_else(|| work::side_name(store, side))
}

/// The side `id` of `page` as the clients draw it (`{id, name, bot?}`): what it goes by there, as the others may see it,
/// and the bot on this computer whose mark it has.
pub(crate) fn party(store: &Store, page: &BotConfig, id: &str) -> Option<Value> {
    if let Some(peer) = page.conversation.as_ref().and_then(|c| c.peer.as_ref()).filter(|peer| peer.id == id) {
        return Some(json!({"id": id, "name": peer.name}));
    }
    if let Some(member) = page.remote(id) {
        return Some(json!({"id": id, "name": member.name, "computer": member.computer}));
    }
    Some(party_of(store, page, &side_of(store, id)?))
}

/// [`party`], for `side`, a bot or a thread here.
fn party_of(store: &Store, page: &BotConfig, side: &BotConfig) -> Value {
    json!({"id": side.id, "name": side_title(store, page, side), "bot": side.owner()})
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
/// may see it (`work::names`).
fn seen_from(hub: &Hub, chat: &str, other: Side<'_>) -> (String, Option<String>) {
    let Side::Bot(cfg) = other else { return (other_name(hub, other), None) };
    let viewer = hub.store.bot(chat).ok().flatten().map(|row| row.config);
    let seen = viewer.and_then(|viewer| work::names::seen_title(&hub.store, &viewer, cfg));
    let app = work::external::of_thread(&hub.store, cfg).map(|by| by.label);
    (seen.unwrap_or_else(|| other_name(hub, other)), app)
}

// interface-text-ok: the names of bots
fn title(sides: &[String]) -> String {
    sides.join(" ⇄ ")
}

/// The name of `bot`'s conversation with `other`. Two threads are named as each may see the other (an app's thread may
/// not see another app's title, `work::names`): the first as the second sees it, the second as the first does.
fn pair_title(hub: &Hub, bot: &BotConfig, other: Side<'_>) -> String {
    if let Side::Bot(o) = other
        && let (Some(first), Some(second)) =
            (work::names::seen_title(&hub.store, o, bot), work::names::seen_title(&hub.store, bot, o))
    {
        return title(&[first, second]);
    }
    title(&[work::side_name(&hub.store, bot), other_name(hub, other)])
}

/// The page `id`, a group's too, when it is one that is still there.
pub fn get(store: &Store, id: &str) -> Option<BotConfig> {
    chats::group(store, id)
}

/// Whether `page` is a group the user made, which they take part in.
pub const fn is_group(page: &BotConfig) -> bool {
    page.conversation.is_none()
}

/// The conversation whose page `chat` is a side's fork on, and that side.
pub fn of_fork<'a>(store: &Store, chat: &'a str) -> Option<(&'a str, &'a str)> {
    chats::place(chat).filter(|(page, _)| get(store, page).is_some())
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

/// The conversation of `bot` and `other`, made when there is none yet: one per pair, whoever asks first and whatever
/// level they carry (a round is held to it).
pub fn between(hub: &Hub, bot: &BotConfig, other: Side<'_>) -> Result<BotConfig> {
    let _g = hub.conversations.locked();
    let found = all(&hub.store).into_iter().find(|c| {
        let Some(talk) = c.conversation.as_ref() else { return false };
        match other {
            Side::Bot(o) => {
                talk.peer.is_none() && c.members.len() == 2 && [&bot.id, &o.id].iter().all(|id| c.members.contains(id))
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
    made(hub, bot, &pair_title(hub, bot, other), &members, other.peer())
}

/// The page `asker` shares with all of `others`, each another bot of this computer: with one of them the page of the two
/// ([`between`]), with several one page of them all, made when there is none yet.
pub fn among(hub: &Hub, asker: &BotConfig, others: &[&BotConfig]) -> Result<BotConfig> {
    if let [other] = others {
        return between(hub, asker, Side::Bot(other));
    }
    let _g = hub.conversations.locked();
    let sides: Vec<&BotConfig> = std::iter::once(asker).chain(others.iter().copied()).collect();
    let shared = |page: &BotConfig| {
        let alone = page.conversation.as_ref().is_some_and(|c| c.peer.is_none());
        alone && page.members.len() == sides.len() && sides.iter().all(|side| page.members.contains(&side.id))
    };
    if let Some(found) = all(&hub.store).into_iter().find(shared) {
        return Ok(found);
    }
    let names: Vec<String> = sides.iter().map(|side| work::side_name(&hub.store, side)).collect();
    let members: Vec<String> = sides.iter().map(|side| side.id.clone()).collect();
    made(hub, asker, &title(&names), &members, None)
}

/// Makes the page `called` so, of `members` here and `peer`, which `bot` is a side of.
fn made(hub: &Hub, bot: &BotConfig, called: &str, members: &[String], peer: Option<Peer>) -> Result<BotConfig> {
    let mut cfg: BotConfig = serde_json::from_value(json!({
        "id": uuid::Uuid::new_v4().to_string(), "name": called, "kind": BotKind::Group, "members": members,
    }))?;
    cfg.conversation = Some(Conversation { peer, origin: None });
    cfg.created_at = crate::store::now_ms();
    save(hub, &cfg)?;
    announce(hub, &cfg, bot);
    Ok(cfg)
}

/// One read-only source for a result. There is no peer bot or network
/// address. A peer without a trusted rule always reads at Ask.
pub(crate) fn workflow(hub: &Hub, bot: &BotConfig, run: &str, title: &str) -> Result<Option<String>> {
    let _guard = hub.conversations.locked();
    let id = format!("workflow-result-{run}");
    let peer = Peer { id: format!("workflow:{run}"), name: title.to_owned(), rule: None };
    if let Some(row) = hub.store.bot(&id)? {
        return Ok((!row.deleted
            && row.config.members == [bot.id.as_str()]
            && row.config.conversation.as_ref().and_then(|c| c.peer.as_ref()) == Some(&peer))
        .then_some(id));
    }
    let mut cfg: BotConfig = serde_json::from_value(json!({
        "id":id, "name":title, "kind":BotKind::Group, "members":[bot.id],
    }))?;
    cfg.conversation = Some(Conversation { peer: Some(peer), origin: None });
    cfg.created_at = crate::store::now_ms();
    save(hub, &cfg)?;
    Ok(Some(id))
}

/// The conversation between `bot` and its thread `thread`, which `add_task` opens: made with `task` as its origin.
pub fn handed(hub: &Hub, bot: &str, thread: &str, task: &str) -> Result<BotConfig> {
    let row = |id: &str| hub.store.bot(id).ok().flatten().map(|row| row.config).ok_or_else(|| anyhow!("no bot {id}"));
    let (bot, thread) = (row(bot)?, row(thread)?);
    began_with(hub, between(hub, &bot, Side::Bot(&thread))?, task)
}

/// The conversation between `thread` and the outside party `by` that started it, which `thread_launch` opens: made with
/// `task` as its origin.
pub fn with_app(hub: &Hub, thread: &BotConfig, by: &StartedBy, task: &str) -> Result<BotConfig> {
    let (id, name, rule) = super::assistant::party(hub, by)?;
    let party = Side::Peer { id: &id, name: &name, rule: &rule };
    began_with(hub, between(hub, thread, party)?, task)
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

/// What each side of `conversation` goes by, the one somewhere else last.
// interface-text-ok: the names of bots
fn side_names(hub: &Hub, conversation: &BotConfig) -> Vec<String> {
    let named = |id: &String| {
        let side = side_of(&hub.store, id);
        side.map_or_else(|| hub.bot_name(id), |side| side_title(&hub.store, conversation, &side))
    };
    let peer = conversation.conversation.as_ref().and_then(|c| c.peer.as_ref()).map(|peer| peer.name.clone());
    conversation.members.iter().map(named).chain(peer).collect()
}

/// `side`, a bot or a thread, goes by another name now: so do the conversations it is in, and what its other sides' homes
/// have of them, each by the name that side may see.
pub fn renamed(hub: &Hub, side: &str) {
    for mut conversation in all(&hub.store).into_iter().filter(|c| c.members.iter().any(|m| m == side)) {
        let names = side_names(hub, &conversation);
        if names.len() > 1 {
            conversation.name = title(&names);
            if let Err(error) = save(hub, &conversation) {
                tracing::warn!(chat = %conversation.id, error = format!("{error:#}"), "couldn't rename a conversation");
            }
        }
        if let Err(error) = renamed_at_homes(hub, &conversation, side) {
            tracing::warn!(chat = %conversation.id, error = format!("{error:#}"), "couldn't rename a conversation's side");
        }
    }
}

/// [`renamed`], in the other homes of `conversation`, and on the messages `side`, a thread, wrote on its page.
fn renamed_at_homes(hub: &Hub, conversation: &BotConfig, side: &str) -> Result<()> {
    let homes = conversation.members.iter().filter(|m| *m != side).filter_map(|m| side_of(&hub.store, m));
    let homes: Vec<(String, String)> = homes.map(|me| (me.id.clone(), seen(hub, conversation, &me, side))).collect();
    let several = is_several(conversation);
    let thread = side_of(&hub.store, side).filter(BotConfig::in_box);
    let task = thread.and_then(|thread| work::conversation_task(&hub.store, &thread));
    hub.change_rounds(|c| {
        for (home, name) in &homes {
            c.rename_side(home, &conversation.id, several.then_some(side), name)?;
        }
        let Some((task, title)) = &task else { return Ok(()) };
        let path = format!("$.{}.taskId", work::names::FROM);
        let homes = homes.iter().map(|(home, _)| home.as_str());
        for chat in homes.chain([conversation.id.as_str()]) {
            c.edit_where(chat, &path, task, |data| {
                let from = &mut data[work::names::FROM];
                // One that stands in for a title the other side may not see stays.
                let changed = from["titleHidden"] != true && from["title"] != title.as_str();
                if changed {
                    from["title"] = title.as_str().into();
                }
                changed
            })?;
        }
        Ok(())
    })
}

/// The conversations `bot` is in go with it, once what was asked there ended (`Hub::delete_bot`).
pub fn of(store: &Store, bot: &str) -> Vec<String> {
    all(store).into_iter().filter(|c| c.members.iter().any(|m| m == bot)).map(|c| c.id).collect()
}

/// The conversations with the outside party `peer`, by its id there.
pub(in crate::chat) fn with_peer(store: &Store, peer: &str) -> Vec<BotConfig> {
    let with = |c: &BotConfig| c.conversation.as_ref().and_then(|c| c.peer.as_ref()).is_some_and(|p| p.id == peer);
    all(store).into_iter().filter(with).collect()
}

/// Where the topic of conversation `page` is kept: what its newest conclusion was about.
pub fn topic_key(page: &str) -> String {
    format!("conversation.topic.{page}")
}

/// Whether `page` is one that three bots or more share.
pub const fn is_several(page: &BotConfig) -> bool {
    page.conversation.is_some() && page.members.len() > 2
}

/// Whether what a member of `talk` asks another there comes under this computer's own row: any two of the user's own, on
/// a page of theirs ([`is_under_own_row`]) or in a group.
pub(super) fn asks_under_own_row(hub: &Hub, talk: &BotConfig) -> bool {
    is_group(talk) || is_under_own_row(hub, talk)
}

/// What the capsule of `talk` in `me`'s chat or thread says of it (`data.conversation`): the page, the other side as
/// `me` may name it (each of several in `with`), and the outside app whose thread that is. Who and how it stands, never what is said there; how it
/// stands is the record's (`store::rounds::records`).
pub fn capsule(hub: &Hub, talk: &BotConfig, me: &BotConfig) -> Value {
    if is_group(talk) {
        return json!({"id": talk.id, "name": talk.name, "group": true});
    }
    let name = other_side(hub, talk, me).unwrap_or_else(|| talk.name.clone());
    let mut to = json!({"id": talk.id, "name": name});
    if is_several(talk) {
        let others = talk.members.iter().filter(|m| **m != me.id).filter_map(|m| side_of(&hub.store, m));
        to["with"] = others
            .map(|other| json!({"id": other.id, "bot": other.owner(), "name": seen(hub, talk, me, &other.id)}))
            .collect();
        return to;
    }
    let peer = talk.conversation.as_ref().is_some_and(|c| c.peer.is_some());
    let other = talk.members.iter().find(|m| !peer && **m != me.id);
    if let Some(other) = other.and_then(|m| hub.store.bot(m).ok().flatten()).map(|row| row.config) {
        marked(&mut to, Some(other.owner()), work::external::of_thread(&hub.store, &other).map(|by| by.label));
    }
    to
}

/// Whose mark a capsule shows: the other side's bot `bot`, or a thread's; none for one that isn't on this computer. And
/// the outside `app` whose thread that is.
fn marked(to: &mut Value, bot: Option<&str>, app: Option<String>) {
    if let Some(bot) = bot {
        to["bot"] = bot.into();
    }
    if let Some(app) = app {
        to["app"] = json!({"label": app});
    }
}

/// The capsule a question puts in the chat or thread of one of its sides (`rounds::ask`).
pub struct Placed {
    pub home: String,
    /// It opens that home's next turn, where the asker's joins the one that asked.
    pub opens_turn: bool,
    pub to: Value,
}

/// The capsules of one message, which asks each of `asks`: one for each side that is a bot or a thread here, put there
/// unless their round has one, or the work of a thread that asks its own bot has. A group's members have none, since the
/// user reads them there: only a home that asked from outside it.
pub fn placed(hub: &Hub, asks: &[Ask<'_>]) -> Vec<Placed> {
    let Some(ask) = asks.first() else { return Vec::new() };
    // The user follows a group in the group: another computer's has a row here for it.
    if let (Back::Group { row, after }, Side::Bot(bot)) = (&ask.back, ask.to) {
        let mut to = json!({"id": ask.page, "name": bot.name, "after": after});
        marked(&mut to, Some(&bot.id), None);
        return vec![Placed { home: row.clone(), opens_turn: true, to }];
    }
    if let Some(talk) = get(&hub.store, ask.page).filter(|talk| is_group(talk) || is_several(talk)) {
        let of = |home: &str, opens_turn: bool| {
            let me = hub.store.bot(home).ok().flatten()?.config;
            Some(Placed { home: home.to_owned(), opens_turn, to: capsule(hub, &talk, &me) })
        };
        let from_outside = !is_group(&talk) || ask.place != Some(ask.page);
        let asker = ask.back.home().filter(|_| from_outside).and_then(|home| of(home, false));
        let asked = asks.iter().filter(|_| !is_group(&talk)).filter_map(|ask| of(ask.to.id(), true));
        return asker.into_iter().chain(asked).collect();
    }
    // A thread may ask on a page it is no side of: its bot's with another computer, or an app's.
    let asker = ask.back.home().map(str::to_owned);
    let of = |side: Side<'_>, other: Side<'_>, incoming: bool| {
        let Side::Bot(bot) = side else { return None };
        let home = asker.clone().filter(|_| !incoming).unwrap_or_else(|| bot.id.clone());
        if incoming && has_works_capsule(hub, &home, other) {
            return None;
        }
        let (name, app) = seen_from(hub, &home, other);
        let mut to = json!({"id": ask.page, "name": name});
        marked(&mut to, if let Side::Bot(cfg) = other { Some(cfg.owner()) } else { None }, app);
        Some(Placed { home, opens_turn: incoming, to })
    };
    [of(ask.from, ask.to, false), of(ask.to, ask.from, true)].into_iter().flatten().collect()
}

/// Whether `asker` is a thread of `home`'s whose work has a capsule there: that one leads to the page of the two and says
/// how the work stands, so what the thread asks on the way needs no second.
fn has_works_capsule(hub: &Hub, home: &str, asker: Side<'_>) -> bool {
    let Side::Bot(thread) = asker else { return false };
    let Some((task, _)) = work::conversation_task(&hub.store, thread).filter(|_| thread.owner() == home) else {
        return false;
    };
    hub.store.record(home, &of_work(&task)).ok().flatten().is_some_and(|record| record.capsule.is_some())
}

/// What `me` reads the page of `talk` by (`search_history`'s `where`): the address of the other side.
pub fn address(hub: &Hub, talk: &BotConfig, me: &BotConfig) -> Option<String> {
    if is_group(talk) {
        return Some(format!("group:{}", talk.id));
    }
    if let Some(peer) = talk.conversation.as_ref().and_then(|c| c.peer.as_ref()) {
        return Some(format!("bot:{}", peer.id));
    }
    let others = talk.members.iter().filter(|m| **m != me.id);
    let mut all: Vec<String> = others.map(|other| address_of(hub, other, me)).collect::<Option<_>>()?;
    all.sort_unstable();
    (!all.is_empty()).then(|| all.join(","))
}

/// The address of the side `other`, a bot or a thread here, for `me`.
fn address_of(hub: &Hub, other: &str, me: &BotConfig) -> Option<String> {
    let other = hub.store.bot(other).ok().flatten()?.config;
    if !other.is_thread() {
        return Some(format!("bot:{}", other.id));
    }
    if other.owner() != me.owner() {
        return Some(format!("bot:{}", other.owner()));
    }
    work::conversation_task(&hub.store, &other).map(|(task, _)| format!("thread:{task}"))
}

/// A talk of a home that isn't over: a round is open there, or something asked there still waits.
pub struct Talk {
    pub page: String,
    pub with: String,
    /// What it is about, unless it is held: a topic may repeat what was said there.
    pub topic: Option<String>,
    pub state: &'static str,
    /// What the home reads its page by ([`address`]).
    pub at: Option<String>,
}

/// The talks of `me`, a bot or a thread, that aren't over.
pub fn talks(hub: &Hub, me: &BotConfig) -> Vec<Talk> {
    let rounds = hub.store.rounds_going_on().unwrap_or_else(|error| {
        tracing::warn!(bot = %me.id, error = format!("{error:#}"), "couldn't list the open talks");
        Vec::new()
    });
    let talk = |round: &Round| {
        let talk = get(&hub.store, &round.page).filter(|talk| talk.members.contains(&me.id))?;
        let asked = hub.store.questions_of(&round.page, round.n).unwrap_or_default();
        let held = crate::access::stricter(round.level(), level(hub, &talk, &me.id)).is_ceiling();
        Some(Talk {
            with: other_side(hub, &talk, me).unwrap_or_else(|| "the user".to_owned()),
            topic: round.topic.clone().filter(|_| !held),
            state: stands(round, &asked).unwrap_or("open"),
            at: address(hub, &talk, me),
            page: talk.id,
        })
    };
    rounds.iter().filter_map(talk).collect()
}

/// The group `id` that bot `me` is in, another computer's too.
pub fn group_of(store: &Store, me: &str, id: &str) -> Option<BotConfig> {
    let group = store.bot(id).ok().flatten().filter(|row| !row.deleted)?.config;
    (group.is_group() && is_group(&group) && group.members.iter().any(|member| member == me)).then_some(group)
}

/// The conversations of `me` that `at` is the [`address`] of, whatever order it names several sides in.
pub fn at_address(hub: &Hub, me: &BotConfig, at: &str) -> Vec<BotConfig> {
    if let Some(group) = at.strip_prefix("group:") {
        return group_of(&hub.store, &me.id, group).into_iter().collect();
    }
    let mut named: Vec<&str> = at.split(',').map(str::trim).collect();
    named.sort_unstable();
    let at = named.join(",");
    let mut pages = all(&hub.store);
    pages.retain(|page| page.members.contains(&me.id) && address(hub, page, me).as_ref() == Some(&at));
    pages
}

/// The conversation `turn`'s running turn is in.
pub(in crate::chat) fn at(hub: &Hub, turn: &str) -> Option<BotConfig> {
    let lane = hub.runtime(turn).lane?;
    (lane.chat != turn).then(|| get(&hub.store, &lane.chat)).flatten()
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
        let first = between(&hub, &a, Side::Bot(&b)).expect("made");
        let again = between(&hub, &b, Side::Bot(&a)).expect("found");
        assert_eq!((first.id.as_str(), first.name.as_str()), (again.id.as_str(), "Ada ⇄ Bo"));
        // The user's group of the same two is another chat, and neither finds the other.
        let members = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(crate::chat::group::with_members(&hub.store, &members, &[]).expect("read"), None);
        let group = hub.create_bot(
            serde_json::from_value(json!({"id": "", "name": "Both", "kind": "group", "members": ["a", "b"]}))
                .expect("a group"),
        );
        let group = group.expect("created")["id"].as_str().expect("an id").to_owned();
        assert_ne!(group, first.id);
        assert_eq!(between(&hub, &a, Side::Bot(&b)).expect("found").id, first.id);

        // Someone elsewhere is a peer, not a member.
        let rule =
            PeerRule::Computer { network: "n".into(), computer: "laptop".into(), agent: "rev".into(), cloud: None };
        let peer = Side::Peer { id: "rev@laptop", name: "Rev on laptop", rule: &rule };
        let away = between(&hub, &a, peer).expect("made");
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
            between(&hub, &a, peer).expect("a conversation")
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

    /// The level is read from the rules at every turn, never kept: a rule changed mid-conversation applies at once, and
    /// what a round was held to holds the rest of it, not the next one.
    #[tokio::test]
    async fn a_fork_runs_at_the_rule_as_it_is_now_and_never_above_its_round() {
        let hub = hub();
        let (a, b) = (bot("a", "Ada", "/tmp"), bot("b", "Bo", "/tmp"));
        for cfg in [&a, &b] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let here = between(&hub, &a, Side::Bot(&b)).expect("made");
        assert_eq!(level(&hub, &here, "b"), Access::Allow);
        crate::access::set_local(&hub.store, Level::Auto).expect("set");
        assert_eq!(level(&hub, &here, "b"), Access::Auto, "lowered: from the next turn");
        crate::access::set_local(&hub.store, Level::Deny).expect("set");
        assert_eq!(level(&hub, &here, "b"), Access::Ask, "closed holds as Ask, never free");
        crate::access::set_local(&hub.store, Level::Allow).expect("set");
        // Something held joins the round: the rest of it is held as far, both ways, in the same conversation.
        let held = Levels::of_others(Access::Ask);
        let (mut round, _) = hub.change_rounds(|c| c.join(&here.id, "a", &held)).expect("opened");
        for side in ["a", "b"] {
            assert_eq!(level(&hub, &here, side), Access::Ask, "the rule is Allow, the round is Ask");
        }
        assert_eq!(hold(&hub, &here, "b"), super::super::Hold::message(Access::Ask), "and it goes on with the turn");
        round.state = crate::store::rounds::RoundState::Settled;
        hub.change_rounds(|c| c.save_round(&round)).expect("over");
        assert_eq!(level(&hub, &here, "b"), Access::Allow, "the next round starts from the rules");
    }

    #[tokio::test]
    async fn an_outside_party_is_held_to_its_rule_and_one_without_a_rule_to_ask() {
        let hub = hub();
        let a = bot("a", "Ada", "/tmp");
        hub.store.save_bot(&a).expect("saved");
        let rule = PeerRule::Sender { from: "session:codex-1".into() };
        let talk = between(&hub, &a, Side::Peer { id: "session:k", name: "codex-1", rule: &rule }).expect("made");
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

    /// What goes on from the last host starts while a network still comes up: its rules hold that already, one that names
    /// a bot by its address too.
    #[tokio::test]
    async fn a_computers_rules_hold_before_its_network_is_up() {
        use crate::network::saved::{Saved, save};
        use codync_network::{Connector, Rule};
        let hub = hub();
        let rule =
            PeerRule::Computer { network: "home".into(), computer: "laptop".into(), agent: "rev".into(), cloud: None };
        let page = |id: &str, name: &str| {
            let cfg = bot(id, name, "/tmp");
            hub.store.save_bot(&cfg).expect("saved");
            between(&hub, &cfg, Side::Peer { id: "rev@laptop", name: "Rev", rule: &rule }).expect("made")
        };
        let (ada, bo) = (page("a", "Ada"), page("b", "Bo"));
        let levels = || (level(&hub, &ada, "a"), level(&hub, &bo, "b"));
        assert_eq!(levels(), (Access::Ask, Access::Ask), "this computer isn't in that network");
        save(&hub.store, &[Saved::new("home".into(), "home".into(), Connector::Private)]).expect("saved");
        assert_eq!(levels(), (Access::Auto, Access::Auto), "its default");
        let rules = [(Access::Ask, "bo"), (Access::Allow, "*")];
        let rules = rules.map(|(access, to)| Rule::new(access, "*@laptop", to).expect("a rule"));
        crate::access::set_network(&hub.store, "home", &rules).expect("ruled");
        crate::network::prepare(&hub);
        assert_eq!(levels(), (Access::Allow, Access::Ask));
    }
}
