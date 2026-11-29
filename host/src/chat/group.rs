//! Group chats (Grok Bot's design): several bots and the user in one conversation.
//!
//! A group is a roster row (`BotKind::Group`) with a member list and its own
//! transcript, but no agent. When the user writes, the group runs a *room turn*:
//! up to [`MAX_ROUNDS`] rounds in which the members answer one at a time, each in
//! its **own** session (a member's history is unified across its chats), told
//! what was said since it last spoke. In the first round everyone answers unless
//! the user @-mentions someone; later rounds only ask the members another member
//! @-mentioned and who haven't spoken or been asked since. A member with nothing
//! to add says `(pass)`, and a round where nobody speaks ends the turn. A newer
//! message in the same lane (or Stop) moves the lane's epoch, which ends a running
//! room turn before its next speaker. A member's answer the room turn didn't wait
//! for (busy elsewhere, or overdue) gets a late room turn for who it @-mentions
//! ([`rooms`]).

mod rooms;

use crate::agent::bot::{Cmd, NoticeStyle};
use crate::analytics::{self, Event};
use crate::hub::{BotStatus, Hub};
use crate::remote::push::{self, AlertKind};
use crate::store::{BotConfig, BotKind, Entry, EntryKind, Lane, Store};
use anyhow::{Result, anyhow, bail};
pub use rooms::Budget;
pub use rooms::Rooms;
use rooms::{FuseReason, Gate, Turn};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::oneshot;

const MAX_ROUNDS: usize = 3;
/// A member's turn that runs longer counts as a pass (a test shortens it: `Rooms::set_member_timeout`).
const MEMBER_TIMEOUT: Duration = Duration::from_mins(10);
/// The notice used for every watchdog fuse reason, with no wire-format change.
const WATCHDOG_NOTICE: &str =
    "⚠️ [Watchdog] Group chat paused (too many automated replies / loop detected). Send a new message to resume.";
/// Room lines a member is shown per turn.
const HISTORY_LINES: i64 = 24;
/// A bot's line in another member's prompt is clipped (the user's never is).
const LINE_CHARS: usize = 2000;
const PASS: &str = "(pass)";

/// One member's turn in a room, queued on its actor like any other turn.
pub struct GroupTurn {
    pub lane: Lane,
    pub prompt: String,
    /// The newest message `prompt` shows (its `seq`): a reaction goes on what the member saw.
    pub shown: i64,
    /// The room turn that asked; a member skips it once a newer one started (see [`Rooms::current`]), unless `late`.
    pub epoch: u64,
    /// Queued while the member was busy elsewhere: it answers once free whatever the room did since. Only the
    /// group's Stop, the room asking the member again, or the member leaving the group drops it (Stop in the
    /// member's own chat doesn't).
    pub late: bool,
    /// The reply the room sees, or `None` for a pass.
    pub reply: oneshot::Sender<Result<Option<String>>>,
    /// The user's message the room turn answers: one a voice call carried makes the reply the call's (`chat::calls`).
    pub answers: Vec<String>,
}

/// Existing, distinct agent bots (not groups, not the group itself).
pub fn valid_members(store: &Store, group_id: &str, ids: &[String]) -> Result<Vec<String>> {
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
    if out.is_empty() {
        bail!("a group needs at least one bot");
    }
    Ok(out)
}

/// A group whose members are exactly `members`.
pub fn with_members(store: &Store, members: &[String]) -> Result<Option<String>> {
    let mut wanted = members.to_vec();
    wanted.sort();
    Ok(store.bots()?.into_iter().find_map(|row| {
        let mut have = row.config.members.clone();
        have.sort();
        (!row.deleted && row.config.is_group() && have == wanted).then_some(row.config.id)
    }))
}

/// The user wrote in a group lane: start a room turn there (ending one still running).
pub fn start(hub: &Arc<Hub>, group: &BotConfig, lane: Lane) {
    let turn = hub.groups.start(&lane);
    spawn(hub, group.id.clone(), lane, turn);
}

/// Stop in `group`: ends its room turn and the member turns in it ([`Rooms::stop`]).
pub fn stop(hub: &Hub, group: &str) {
    if !hub.groups.stop(group) {
        return;
    }
    let Ok(Some(row)) = hub.store.bot(group) else { return };
    for member in &row.config.members {
        let _ = hub.send_cmd(member, Cmd::CancelGroup { chat: group.to_owned() });
    }
}

/// Runs `turn` in the background, then the late room turns that follow it up ([`Rooms::ended`]).
fn spawn(hub: &Arc<Hub>, group_id: String, lane: Lane, turn: Turn) {
    let hub = hub.clone();
    tokio::spawn(async move {
        // The newest message each member was shown when last asked: what it passed on, it has seen.
        let mut asked: HashMap<String, i64> = HashMap::new();
        let mut turn = Some(turn);
        while let Some(t) = turn {
            if let Err(error) = run(&hub, &group_id, &lane, &t, &mut asked).await {
                tracing::warn!(group = group_id, error = format!("{error:#}"), "room turn failed");
            }
            turn = hub.groups.ended(&lane, t.epoch, t.budget);
        }
    });
}

async fn run(hub: &Arc<Hub>, group_id: &str, lane: &Lane, turn: &Turn, asked: &mut HashMap<String, i64>) -> Result<()> {
    let mut last_reply: Option<(String, String, String)> = None;
    let mut later: Vec<(String, String)> = vec![];
    'rounds: for round in 0..MAX_ROUNDS {
        let group = group(hub, group_id)?;
        let members = members(hub, &group);
        let since_user = since_last_user_message(hub, lane)?;
        let since_late = turn.late.map(|seq| hub.store.messages_after(lane, seq - 1, HISTORY_LINES)).transpose()?;
        let mut spoke = 0;
        for member in speakers(&members, &since_user, since_late.as_deref(), round, asked) {
            if !hub.groups.current(lane, turn.epoch) {
                return Ok(());
            }
            match hub.groups.admit(lane, turn.epoch) {
                Gate::Stale => return Ok(()),
                Gate::Fused(reason) => {
                    fuse(hub, lane, reason);
                    break 'rounds;
                }
                Gate::Allow => {}
            }
            if later.iter().any(|(id, _)| id == &member.id) {
                continue;
            }
            let (prompt, shown) = ask(hub, &group, &members, member, lane)?;
            asked.insert(member.id.clone(), shown);
            let (reply, answer) = oneshot::channel();
            let busy = busy_elsewhere(hub, &member.id, lane);
            let group_turn = GroupTurn {
                lane: lane.clone(),
                prompt,
                shown,
                epoch: turn.epoch,
                late: busy,
                reply,
                answers: answers(&since_user),
            };
            if hub.send_cmd(&member.id, Cmd::Group(group_turn)).is_err() {
                continue;
            }
            // The room doesn't wait on a turn elsewhere (it can run for hours): it says so, and the member
            // answers here when it's done.
            if busy {
                later.push((member.id.clone(), member.name.clone()));
                let names: Vec<String> = later.iter().map(|(_, name)| name.clone()).collect();
                if let Some(text) = hub.groups.notice_busy(lane, &names) {
                    notice(hub, lane, &text);
                }
                tokio::spawn(answered_late(hub.clone(), lane.clone(), member.clone(), answer, turn.budget, Push::Done));
                continue;
            }
            // A failed or cancelled member turn counts as a pass; its error shows in the room.
            let mut answer = answer;
            match tokio::time::timeout(hub.groups.member_timeout(), &mut answer).await {
                Ok(Ok(Ok(Some(text)))) => {
                    spoke += 1;
                    let mentions: Vec<String> = named_by(&members, &member.id, &text).map(|m| m.id.clone()).collect();
                    let (gate, fused_now) = hub.groups.replied(lane, turn.budget, &member.id, &text, &mentions);
                    if fused_now {
                        fuse(hub, lane, gate.reason().unwrap_or(FuseReason::PingPong));
                        break 'rounds;
                    }
                    last_reply = Some((member.id.clone(), member.name.clone(), text));
                }
                Ok(_) => {}
                // Overdue: the room stops waiting, but the member's answer still lands in the lane.
                Err(_) => {
                    tokio::spawn(answered_late(
                        hub.clone(),
                        lane.clone(),
                        member.clone(),
                        answer,
                        turn.budget,
                        Push::Quiet,
                    ));
                }
            }
        }
        if spoke == 0 {
            break;
        }
    }
    if let Some((from, name, text)) = last_reply {
        alert(hub, group_id, &from, &name, &text)?;
    }
    Ok(())
}

/// Whether a late answer gets its own "done" push.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Push {
    /// A busy member's: it alerts like a room turn's last reply.
    Done,
    /// An overdue member's.
    Quiet,
}

/// A member's answer the room turn didn't wait for: who it @-mentions gets a late room turn ([`Rooms::late`]).
/// Dropping the member's turn (see [`GroupTurn::late`]) ends this wait.
async fn answered_late(
    hub: Arc<Hub>,
    lane: Lane,
    member: BotConfig,
    answer: oneshot::Receiver<Result<Option<String>>>,
    budget: Budget,
    push: Push,
) {
    let Ok(Ok(Some(text))) = answer.await else { return };
    // The prompt is refreshed when a busy turn finally starts, so its @-mention can name a member who joined or
    // was renamed after it was queued. Match against the current roster, not the one captured at queue time.
    let Ok(group) = group(&hub, &lane.chat) else { return };
    let members = members(&hub, &group);
    let mentions: Vec<String> = named_by(&members, &member.id, &text).map(|m| m.id.clone()).collect();
    // A late answer counts like any other reply: without this, a queue of busy/overdue members could exceed
    // both limits. A reply from before the user's newest message is ignored by `Rooms::replied`.
    let (gate, fused_now) = hub.groups.replied(&lane, budget, &member.id, &text, &mentions);
    if fused_now {
        fuse(&hub, &lane, gate.reason().unwrap_or(FuseReason::PingPong));
        return;
    }
    if push == Push::Done
        && let Err(error) = alert(&hub, &lane.chat, &member.id, &member.name, &text)
    {
        tracing::warn!(group = lane.chat, error = format!("{error:#}"), "late room reply not pushed");
    }
    let named = !mentions.is_empty();
    if named && let Some(turn) = hub.groups.late(&lane, hub.store.last_spoke(&lane, &member.id), budget) {
        spawn(&hub, group.id, lane, turn);
    }
}

fn notice(hub: &Hub, lane: &Lane, text: &str) {
    let data = serde_json::json!({"text": text, "style": NoticeStyle::Info});
    hub.add_entry(lane, EntryKind::Notice, hub.store.max_turn(&lane.chat), &data);
}

/// The one user-facing notice and content-free event for every reason a room pauses.
fn fuse(hub: &Hub, lane: &Lane, reason: FuseReason) {
    if !hub.groups.announce_fuse(lane, reason) {
        return;
    }
    notice(hub, lane, WATCHDOG_NOTICE);
    analytics::capture(
        hub,
        Event::GroupReplyFused,
        serde_json::Map::from_iter([("reason".into(), serde_json::Value::from(reason.as_str()))]),
    );
}

/// The "done" push for `name`'s reply in the group.
fn alert(hub: &Hub, group_id: &str, from: &str, name: &str, text: &str) -> Result<()> {
    if let Some(group) = hub.store.bot(group_id)?.map(|r| r.config) {
        push::notify(hub, &group, Some(from), &format!("{name} in {}", group.name), text, AlertKind::Done, None);
    }
    Ok(())
}

/// `member` runs a turn outside this room, so a room turn would queue behind it.
fn busy_elsewhere(hub: &Hub, member: &str, lane: &Lane) -> bool {
    let r = hub.runtime(member);
    matches!(r.status, BotStatus::Working | BotStatus::NeedsInput) && r.lane.as_ref() != Some(lane)
}

/// A member's room turn starts: it shows the room as it is now, not as it was when the turn was queued (it may
/// have waited behind another turn of the member's).
pub fn refresh(hub: &Hub, turn: &mut GroupTurn, me: &str) -> Result<()> {
    let group = group(hub, &turn.lane.chat)?;
    let members = members(hub, &group);
    let me = members.iter().find(|m| m.id == me).ok_or_else(|| anyhow!("no longer in the group"))?;
    (turn.prompt, turn.shown) = ask(hub, &group, &members, me, &turn.lane)?;
    turn.answers = answers(&since_last_user_message(hub, &turn.lane)?);
    Ok(())
}

fn group(hub: &Hub, id: &str) -> Result<BotConfig> {
    Ok(hub.store.bot(id)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("group deleted"))?.config)
}

/// `me`'s prompt for a turn in the room, and the newest message it shows (its `seq`).
fn ask(hub: &Hub, group: &BotConfig, members: &[BotConfig], me: &BotConfig, lane: &Lane) -> Result<(String, i64)> {
    let shown = hub.store.messages_after(lane, 0, 1)?.last().map_or(0, |e| e.seq);
    Ok((member_prompt(hub, group, members, me, lane)?, shown))
}

fn members(hub: &Hub, group: &BotConfig) -> Vec<BotConfig> {
    group
        .members
        .iter()
        .filter_map(|id| hub.store.bot(id).ok().flatten())
        .filter(|r| !r.deleted)
        .map(|r| r.config)
        .collect()
}

/// The lane's messages since the user last wrote there, that message included.
fn since_last_user_message(hub: &Hub, lane: &Lane) -> Result<Vec<Entry>> {
    let recent = hub.store.messages_after(lane, 0, HISTORY_LINES)?;
    let start = recent.iter().rposition(|e| e.kind == EntryKind::User.as_str()).unwrap_or(0);
    Ok(recent[start..].to_vec())
}

/// The user's message a room turn answers: the first of `since` (see [`since_last_user_message`]).
fn answers(since: &[Entry]) -> Vec<String> {
    since.first().filter(|e| e.kind == EntryKind::User.as_str()).map(|e| e.id.clone()).into_iter().collect()
}

/// Who speaks in `round`, each round starting one member later so the same bot doesn't always speak first. The
/// user's room turn asks who their message names (or everyone) first; a late one asks who the late answers name,
/// looking only at messages from the oldest of them on (`since_late`).
fn speakers<'a>(
    members: &'a [BotConfig],
    since_user: &[Entry],
    since_late: Option<&[Entry]>,
    round: usize,
    asked: &HashMap<String, i64>,
) -> Vec<&'a BotConfig> {
    let mut out = match since_late {
        Some(since) => cited(members, since, asked),
        None if round == 0 => responders(members, since_user),
        None => cited(members, since_user, asked),
    };
    if !out.is_empty() {
        let offset = round % out.len();
        out.rotate_left(offset);
    }
    out
}

/// Who answers the user: the members @-mentioned or replied to since the user's last message, or
/// everyone when nobody (or `@all` / `@everyone`) is.
fn responders<'a>(members: &'a [BotConfig], messages: &[Entry]) -> Vec<&'a BotConfig> {
    let texts: Vec<&str> = messages.iter().filter_map(|e| e.data["text"].as_str()).collect();
    let everyone = texts.iter().any(|t| names_everyone(t));
    let replied = |m: &BotConfig| messages.iter().any(|e| e.data["replyTo"]["author"] == m.id.as_str());
    let named: Vec<&BotConfig> = members.iter().filter(|m| replied(m) || texts.iter().any(|t| names(t, m))).collect();
    if everyone || named.is_empty() { members.iter().collect() } else { named }
}

/// Who answers in a later round: the members another member @-mentioned since the user's last
/// message (`@all` / `@everyone`: all the others) and who haven't spoken or been `asked` since.
/// Nobody, and the room turn ends: a member pulls a teammate in by naming it.
fn cited<'a>(members: &'a [BotConfig], messages: &[Entry], asked: &HashMap<String, i64>) -> Vec<&'a BotConfig> {
    let mut cited_at: HashMap<&str, i64> = HashMap::new();
    // The newest message each member answered or passed on.
    let mut seen: HashMap<&str, i64> = asked.iter().map(|(id, seq)| (id.as_str(), *seq)).collect();
    for e in messages.iter().filter(|e| e.kind == EntryKind::Agent.as_str()) {
        let Some(author) = e.data["author"].as_str() else { continue };
        let at = seen.entry(author).or_default();
        *at = (*at).max(e.seq);
        for member in named_by(members, author, e.data["text"].as_str().unwrap_or_default()) {
            cited_at.insert(&member.id, e.seq);
        }
    }
    let pending = |m: &&BotConfig| {
        cited_at.get(m.id.as_str()).is_some_and(|cited| seen.get(m.id.as_str()).is_none_or(|seen| seen < cited))
    };
    members.iter().filter(pending).collect()
}

/// The members other than `author` that `text` @-mentions (all of them on `@all` / `@everyone`).
fn named_by<'a>(members: &'a [BotConfig], author: &str, text: &str) -> impl Iterator<Item = &'a BotConfig> {
    let everyone = names_everyone(text);
    members.iter().filter(move |m| m.id != author && (everyone || names(text, m)))
}

/// `@all` or `@everyone` in `text`.
fn names_everyone(text: &str) -> bool {
    mentions(text, "all") || mentions(text, "everyone")
}

/// `member` @-mentioned in `text`.
fn names(text: &str, member: &BotConfig) -> bool {
    handles(&member.name).iter().any(|h| mentions(text, h))
}

/// Ways to @-mention a bot: its full name, without spaces, or its first word (lowercased).
fn handles(name: &str) -> Vec<String> {
    let lower = name.trim().to_lowercase();
    let mut out = vec![lower.clone(), lower.split_whitespace().collect::<String>()];
    if let Some(first) = lower.split_whitespace().next() {
        out.push(first.to_owned());
    }
    out.retain(|h| !h.is_empty());
    out.dedup();
    out
}

/// `@handle` in `text`, not followed by more of a Latin word (`@al` isn't `@alice`).
/// CJK names are often followed straight by the message, so only ASCII letters end a match early.
fn mentions(text: &str, handle: &str) -> bool {
    let lower = text.to_lowercase();
    let needle = format!("@{handle}");
    lower
        .match_indices(&needle)
        .any(|(i, _)| lower[i + needle.len()..].chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_')))
}

fn member_prompt(hub: &Hub, group: &BotConfig, members: &[BotConfig], me: &BotConfig, lane: &Lane) -> Result<String> {
    let peers: Vec<&BotConfig> = members.iter().filter(|m| m.id != me.id).collect();
    let peer_names = if peers.is_empty() {
        "just the user".to_owned()
    } else {
        peers.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
    };
    let about = group.description.trim();
    let room = if about.is_empty() { format!("\"{}\"", group.name) } else { format!("\"{}\" — {about}", group.name) };
    let mut out =
        vec![format!("You are {}, one participant in a group chat ({room}) with the user and {peer_names}.", me.name)];
    if !peers.is_empty() {
        out.push("Other participants in the room:".into());
        for p in &peers {
            let about =
                if p.description.trim().is_empty() { String::new() } else { format!(" ({})", p.description.trim()) };
            out.push(format!("- {}{about}", p.name));
        }
    }
    out.push(format!(
        "You have your full toolkit here. Do the work first, then answer: your final reply of this turn is \
         the one message the room sees. Keep it short and conversational. After this round, only the \
         participants someone @-mentions answer again: @-mention another participant when you need their \
         answer or action, and only then. If you have nothing new worth adding, reply exactly \"{PASS}\". Never \
         reveal private one-on-one context. Reactions are rare: react(emoji, to) only where a person would, \
         never to a question or a request, `to` naming whose newest message (\"user\" or a participant). With \
         nothing to add, a reaction and \"{PASS}\" agrees without a message."
    ));
    out.push(String::new());

    let seen = hub.store.last_spoke(lane, &me.id);
    let mut lines: Vec<String> = vec![];
    let header = format!("[Group chat: \"{}\" - with {peer_names}]", group.name);
    for e in hub.store.messages_after(lane, seen, HISTORY_LINES)? {
        lines.push(line(hub, group, &e, me));
    }
    out.push(header);
    if lines.is_empty() {
        out.push("No new messages in the room since your last turn.".into());
    } else {
        out.push("New messages in the room (oldest first):".into());
        out.extend(lines);
    }
    out.push(String::new());
    out.push(format!(
        "It's your turn, {}. Reply to the room if you have something worth adding, or reply exactly \"{PASS}\" if you don't.",
        me.name
    ));
    Ok(out.join("\n"))
}

fn line(hub: &Hub, group: &BotConfig, e: &Entry, me: &BotConfig) -> String {
    let text = e.data["text"].as_str().unwrap_or_default();
    let reacted = crate::chat::reactions::describe(hub, e);
    if e.kind == EntryKind::User.as_str() {
        // As in the member's own chat (its skills), with the files the group keeps.
        let root = crate::chat::uploads::root(group);
        let attachments = e.data["attachments"].as_array().map_or(&[][..], Vec::as_slice);
        let reply = crate::chat::replies::note(hub, &me.id, &e.data["replyTo"]).map(|n| format!("{n} "));
        return format!(
            "User: {}{}{reacted}",
            reply.unwrap_or_default(),
            crate::chat::prompt::of_message(&hub.store, &me.skills, &root, text, attachments)
        );
    }
    let author = e.data["author"].as_str().unwrap_or_default();
    let text = codync_agent::acp::truncate(text, LINE_CHARS);
    if author == me.id {
        format!("{} (you): {text}{reacted}", me.name)
    } else {
        format!("{}: {text}{reacted}", hub.bot_name(author))
    }
}

/// A member's final text is a pass (the room doesn't see it). The clients' step filters mirror this exact set
/// (`Entry+WorkingSteps.swift`, `trace-turns.ts`), so it stays narrower than a routine's [`ends_in_pass`].
pub fn is_pass(text: &str) -> bool {
    let t = text.trim().trim_matches(|c: char| c == '"' || c == '.' || c == '*').to_lowercase();
    t.is_empty() || t == PASS || t == "pass"
}

/// What may close or wrap a routine's pass: quotes, markdown emphasis, a full stop (`**(pass)**`, `(pass)。`).
const PASS_WRAP: &[char] = &['"', '\'', '*', '.', '!', '?', '。', '！', '？'];
/// What a parting pass may follow on its line: the end of a sentence, never a word or a list marker.
const SENTENCE_END: &[char] = &['.', '!', '?', '…', '。', '！', '？'];

/// A routine's final text is a pass when its last non-blank line is one, or ends a sentence with one: the prompt
/// asks for `(pass)` alone, and a quiet run that wrote a reason first ("Product newsletter, doesn't qualify. (pass)")
/// still says nothing. What came before stays in the run's trace. A status line that ends in the token
/// ("- lint (pass)") is a report, not a pass.
pub fn ends_in_pass(text: &str) -> bool {
    is_pass(text) || last_line_ends_in_pass(text)
}

fn last_line_ends_in_pass(text: &str) -> bool {
    let Some(line) = text.lines().rev().find(|line| !line.trim().is_empty()) else {
        return false;
    };
    let line = line.trim_end_matches(|c: char| c.is_whitespace() || PASS_WRAP.contains(&c)).to_lowercase();
    let Some(before) = line.strip_suffix(PASS) else {
        return false;
    };
    let before = before.trim_end_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '*'));
    before.is_empty() || before.ends_with(SENTENCE_END)
}

#[cfg(test)]
mod tests;
