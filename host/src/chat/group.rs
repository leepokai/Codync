//! Group chats: several bots and the user on one page.
//!
//! A group is a roster row (`BotKind::Group`) with a member list and its own transcript, but no agent. A page between
//! agents (`chat::team::conversation`) has the same shape: a row with members, and for each a chat of its beside its own
//! ([`chats`]). Whose turn it is on either is up to the rounds (`chat::rounds`); here is what a turn there is
//! ([`GroupTurn`]), how a message reads to a member ([`line`]), and when a reply is a pass ([`is_pass`]).

pub mod across;
pub mod chats;
pub mod work;

use crate::agent::bot::{Cmd, NoticeStyle};
use crate::chat::team::Hold;
use crate::hub::Hub;
use crate::prompt::{Element, Tag};
use crate::remote::push::{self, AlertKind, AlertSource, Words};
use crate::store::{BotConfig, BotKind, Entry, EntryKind, Lane, RemoteMember, Store};
use anyhow::{Result, bail};
use tokio::sync::oneshot;

/// Room lines a member is shown per turn.
pub(super) const HISTORY_LINES: i64 = 24;
pub(super) const PASS: &str = "(pass)";
/// When a bot reacts, in a room and on a page.
// interface-text-ok: the agent reads it
pub(super) const REACTIONS: &str = "Reactions are rare: react(emoji, to) only where a person would, never to a \
question or a request, `to` naming whose newest message (\"user\" or a participant).";
/// How a message there is named.
// interface-text-ok: the agent reads it
pub(super) const MESSAGE_IDS: &str = "Each room_message carries its message's id: send_message to user takes it as \
quote, send_file as reply_to.";

/// What a member's turn on a page is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TurnKind {
    /// It answers the user.
    Room,
    /// It tells the page how tasks it started there went.
    Report,
    /// A follow-up it set there came due.
    FollowUp,
    /// It looks at a turn that seems stuck (`chat::work::watch`).
    Watchdog,
    /// It takes up what it was asked, or reads what became of what it asked from there.
    Exchange,
}

/// What a member's turn on a page is asked for.
pub struct Asked {
    pub kind: TurnKind,
    /// What its prompt says it is for, to say again to another session.
    pub lead: Option<String>,
    /// How far into its chain what the turn is for was (reports, a request, a reply, the turn a follow-up was set in):
    /// a task or message of it carries the chain on.
    pub hops: u8,
    /// What this computer's rules allow the sender of the text it works on: what holds the turn.
    pub hold: Hold,
}

impl Asked {
    pub(super) const fn of(kind: TurnKind, hops: u8) -> Self {
        Self { kind, lead: None, hops, hold: Hold::FREE }
    }
}

/// One member's turn on its page, queued on its chat there ([`chats`]).
pub struct GroupTurn {
    pub lane: Lane,
    pub asked: Asked,
    pub prompt: String,
    /// The newest message `prompt` shows (its `seq`): a reaction goes on what the member saw.
    pub shown: i64,
    /// Its chat's session there is new: the prompt says all of it.
    pub fresh: bool,
    /// The reply the page sees, or `None` for a pass.
    pub reply: oneshot::Sender<Result<Option<String>>>,
    /// The user's message the turn answers: one a voice call carried makes the reply the call's (`chat::calls`).
    pub answers: Vec<String>,
    /// What it is for there (`chat::rounds`), which says what it reads as it starts and takes it to its end.
    pub page: crate::chat::rounds::Turn,
}

/// Existing, distinct agent bots (not groups, not the group itself), none where the group has some of other computers
/// (`beside_others`).
pub fn valid_members(store: &Store, group_id: &str, ids: &[String], beside_others: bool) -> Result<Vec<String>> {
    let mut out: Vec<String> = vec![];
    for id in ids.iter().map(|i| i.trim()) {
        if id.is_empty() || id == group_id || out.iter().any(|o| o == id) {
            continue;
        }
        match store.bot(id)? {
            Some(row) if !row.deleted && row.config.kind == BotKind::Agent => out.push(id.to_owned()),
            Some(row) if row.config.is_group() => bail!("a group can't be a member of another group"),
            _ => {}
        }
    }
    if out.is_empty() && !beside_others {
        bail!("a group needs at least one bot");
    }
    Ok(out)
}

/// A group the user made whose members are exactly `members` and, of other computers, `others`.
pub fn with_members(store: &Store, members: &[String], others: &[RemoteMember]) -> Result<Option<String>> {
    let all = |members: &[String], others: &[RemoteMember]| {
        let mut all: Vec<String> = members.iter().chain(others.iter().map(|other| &other.id)).cloned().collect();
        all.sort();
        all
    };
    let wanted = all(members, others);
    Ok(store.bots()?.into_iter().find_map(|row| {
        let cfg = row.config;
        let is_users = !row.deleted && cfg.is_group_here() && cfg.conversation.is_none();
        (is_users && all(&cfg.members, &cfg.remote_members) == wanted).then_some(cfg.id)
    }))
}

/// Every member's dreaming reads what the user just wrote in `group`, also one that passes or isn't asked.
pub(super) fn heard(hub: &Hub, group: &BotConfig) {
    for member in &group.members {
        let _ = hub.send_cmd(member, Cmd::DreamRecount);
    }
}

/// `lane` shows that whoever goes by `name` there couldn't be asked, and why.
pub(super) fn couldnt_answer(hub: &Hub, lane: &Lane, name: &str, error: &anyhow::Error) {
    let text = format!("{name} couldn't answer here: {error:#}");
    let data = serde_json::json!({"text": text, "style": NoticeStyle::Error});
    hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(&lane.chat), &data);
}

/// The "done" push for what a member (its id and name) said in the group.
pub(super) fn alert(
    hub: &Hub,
    group_id: &str,
    (from, name): (&str, &str),
    text: &str,
    source: AlertSource,
) -> Result<()> {
    if let Some(group) = hub.store.bot(group_id)?.map(|r| r.config) {
        let title = format!("{name} · {}", group.name);
        let (title, said) = (Words::Theirs(&title), Words::Theirs(text));
        push::notify(hub, &group, Some(from), title, said, AlertKind::Done, source, None);
    }
    Ok(())
}

/// The skills any of the group's members has on: what a `/<id>` in the room can ask for.
pub(crate) fn members_skills(hub: &Hub, group: &BotConfig) -> Vec<String> {
    members(hub, group).into_iter().flat_map(|m| m.skills).collect()
}

/// Whoever takes part in `group`, the bots of other computers last.
pub(in crate::chat) fn members(hub: &Hub, group: &BotConfig) -> Vec<BotConfig> {
    group
        .members
        .iter()
        .filter_map(|id| hub.store.bot(id).ok().flatten())
        .filter(|r| !r.deleted)
        .map(|r| r.config)
        .chain(group.sides().filter_map(|id| group.remote(id)).map(RemoteMember::as_side))
        .collect()
}

/// What a turn reads of a message held further than it: that it is there, never its words, which are for a turn held as
/// strictly.
// interface-text-ok: the agent reads it
pub(in crate::chat) const WITHHELD: &str =
    "(A message held to a lower level by the user's access rules: this turn can't read it.)";

/// `count` messages were only said to be there ([`WITHHELD`]).
pub(super) fn count_withheld(hub: &Hub, count: usize) {
    if count > 0 {
        let properties = serde_json::json!({"count": count});
        let properties = properties.as_object().cloned().unwrap_or_default();
        crate::analytics::capture(hub, crate::analytics::Event::RoomWordsWithheld, properties);
    }
}

/// Whether a turn held by `reading` (none: a page's side reading its round, which holds it as strictly) may read the
/// words of message `e`: held as strictly as the turn that wrote it ([`held_at`]).
pub(in crate::chat) fn covers(reading: Option<Hold>, e: &Entry) -> bool {
    reading.is_none_or(|hold| hold.reads(held_at(e)))
}

/// The level room message `e` is held to: that of the turn that wrote it; a word this host doesn't know is Ask.
pub(super) fn held_at(e: &Entry) -> codync_network::Access {
    use crate::access::Level;
    use codync_network::Access;
    let word = e.data[crate::chat::work::level::FIELD].as_str();
    word.map_or(Access::Allow, |w| Level::parse(w).map_or(Access::Ask, Level::ceiling))
}

/// What the user's message `e` quotes (`replyTo`), as a turn held by `hold` reads it: of a message held further,
/// that it is there ([`WITHHELD`]).
fn quoted(hub: &Hub, e: &Entry, hold: Option<Hold>) -> serde_json::Value {
    let quote = &e.data["replyTo"];
    match quote["id"].as_str().and_then(|id| hub.store.entry(id)).filter(|of| !covers(hold, of)) {
        Some(of) => crate::chat::replies::quote_of(&of.id, quote["author"].as_str().unwrap_or_default(), WITHHELD),
        None => quote.clone(),
    }
}

/// A room line: a `<room_message>` with its message's id, which `send_message` and `send_file` take as `reply_to`,
/// and who said it (`user`, a participant, or `… (you)`); words `hold` doesn't cover show as [`WITHHELD`], a bot's past
/// `clip` characters are cut, which the line then says.
pub(super) fn line(
    hub: &Hub,
    group: &BotConfig,
    e: &Entry,
    me: &BotConfig,
    hold: Option<Hold>,
    clip: Option<usize>,
) -> Element {
    let text = if covers(hold, e) { e.data["text"].as_str().unwrap_or_default() } else { WITHHELD };
    let reacted = crate::chat::reactions::describe(hub, e);
    let message = Element::new(Tag::RoomMessage).attr("id", &e.id);
    if e.kind == EntryKind::User.as_str() {
        // As in the member's own chat (its skills), with the files the group keeps.
        let root = crate::chat::uploads::root(group);
        let message = message.attr("from", "user");
        let message = message.children(crate::chat::replies::note(hub, &me.id, &quoted(hub, e, hold)).as_ref());
        let mut asked =
            crate::chat::prompt::of_message(&hub.store, crate::market::Askable::codync(&me.skills), &root, &e.data);
        asked.words.push_str(&reacted);
        return asked.within(message);
    }
    let author = e.data["author"].as_str().unwrap_or_default();
    let reply;
    let text = if e.data["request"].is_null() {
        reply = crate::chat::team::conclusion::outward(text);
        &reply
    } else {
        text
    };
    let text = match clip.filter(|clip| text.len() > *clip) {
        Some(clip) => format!("{}\n(Shortened here: the message goes on.)", codync_agent::acp::truncate(text, clip)),
        None => text.to_owned(),
    };
    let from = if author == me.id {
        format!("{} (you)", me.name)
    } else {
        crate::chat::team::conversation::seen(hub, group, me, author)
    };
    message.attr("from", from).data(&format!("{text}{reacted}"))
}

/// A member's final text is a pass (the room doesn't see it). The clients' step filters mirror this exact set
/// (`Entry+WorkingSteps.swift`, `steps.ts`), so it stays narrower than a routine's [`ends_in_pass`].
pub fn is_pass(text: &str) -> bool {
    let t = text.trim().trim_matches(|c: char| c == '"' || c == '.' || c == '*').to_lowercase();
    t.is_empty() || t == PASS || t == "pass"
}

/// What may close or wrap a pass: quotes, markdown emphasis, a full stop (`**(pass)**`, `(pass)。`).
const PASS_WRAP: &[char] = &['"', '\'', '*', '.', '!', '?', '。', '！', '？'];
/// What a parting pass may follow on its line: the end of a sentence, never a word or a list marker.
const SENTENCE_END: &[char] = &['.', '!', '?', '…', '。', '！', '？'];

/// A routine's final text is a pass when its last non-blank line is one, or ends a sentence with one: its prompt
/// asks for `(pass)` alone, and a quiet run that wrote a reason first ("Product newsletter, doesn't qualify. (pass)")
/// still says nothing. What came before stays in the run's trace. A status line that ends in the token
/// ("- lint (pass)") is a report, not a pass.
pub fn ends_in_pass(text: &str) -> bool {
    is_pass(text) || parting_pass(text).is_some()
}

/// Whether a reply is nothing but a pass, whatever closes or wraps it (`(pass)。`): it stays in the trace too, where
/// [`without_parting_pass`] would leave the user an empty reply.
pub fn only_passes(text: &str) -> bool {
    is_pass(text) || without_parting_pass(text).is_some_and(|said| said.is_empty())
}

/// `text` without the pass it closes with, for a reply that says something and then passes too ("Done. (pass)"): the
/// token goes with the quotes or emphasis around it alone, and what was said stays as written. `None`: it closes with
/// no pass.
pub fn without_parting_pass(text: &str) -> Option<String> {
    let at = parting_pass(text)?;
    let said = text[..at].trim_end_matches(wraps);
    // Emphasis or a quote that opened before the token closes after it: "**Done. (pass)**".
    let closing = if said.len() == at { &text[at + PASS.len()..] } else { "" };
    Some(said.trim_end().chars().chain(closing.chars().filter(|c| wraps(*c))).collect())
}

/// Where the pass that ends `text`'s last non-blank line starts: alone there, or after the end of a sentence.
fn parting_pass(text: &str) -> Option<usize> {
    let text = text.trim_end();
    let line = text.rfind('\n').map_or(0, |newline| newline + 1);
    let end = text.trim_end_matches(|c: char| c.is_whitespace() || PASS_WRAP.contains(&c)).len();
    let at = end.checked_sub(PASS.len()).filter(|at| *at >= line)?;
    if !text.get(at..end)?.eq_ignore_ascii_case(PASS) {
        return None;
    }
    let before = text[line..at].trim_end_matches(|c: char| c.is_whitespace() || wraps(c));
    (before.is_empty() || before.ends_with(SENTENCE_END)).then_some(at)
}

/// A quote or markdown emphasis.
fn wraps(c: char) -> bool {
    matches!(c, '"' | '\'' | '*')
}

#[cfg(test)]
mod tests;
