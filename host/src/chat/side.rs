//! `/side <question>`: one question about the chat so far, answered off to the side.
//!
//! The bot's room may be busy for an hour on the user's last request, and a question about what it has found so far
//! shouldn't wait in that queue or talk the bot into a new turn. `/side` takes the chat's recent messages as a snapshot
//! and asks a throwaway agent of the bot's harness, or of the next in its list that can answer (see
//! [`crate::chat::oneshot::side`]): its own session in the bot's folder, in the bot's own permission mode, inside the
//! OS sandbox, which keeps everything of the user's read only (`crate::sandbox`, the policy a plan thread runs under).
//! What that mode asks about is an approval card the user answers ([`cards`]); Codync never answers one. Nothing is
//! kept: the answer lands in the chat as a notice, and the bot's own turn, session and memory never see it. Where the
//! sandbox can't hold the bot's agent (no sandbox on this computer, an agent whose tools run outside its process, a
//! folder inside a temporary one) side questions don't run, and every client says why (`sideUnavailable`). The same
//! text without the command is an ordinary message, and a group has no single bot to ask.

pub mod cards;

use crate::agent::bot::NoticeStyle;
use crate::agent::fallback::jobs::{Answer, Gateways, Jobs, Left, Unfit};
use crate::agent::fallback::{self, Reason};
use crate::analytics::{SideEnd, SideUnavailable};
use crate::hub::Hub;
use crate::prompt::{Element, Tag};
use crate::sandbox::Profile;
use crate::store::{BotConfig, Entry, EntryKind, Lane, Store};
use anyhow::Result;
use serde_json::json;
use std::sync::Arc;

/// Messages the snapshot shows the side agent: what a long turn has found, not the whole history.
const SNAPSHOT_LINES: i64 = 24;
/// Chars one snapshot line is clipped to: a pasted log shouldn't crowd out the question.
const LINE_CHARS: usize = 2000;

/// The question in a `/side` message, or `None` when the text isn't one. `Some("")` is `/side` alone.
/// (`/sidebar` and `/sideswipe` are other commands, and `@bot /side …` is an ordinary message.)
pub fn parse(text: &str) -> Option<&str> {
    let rest = text.trim_start().strip_prefix("/side")?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some(rest.trim())
}

/// Answers the saved side question `e` in `cfg`'s chat, or says why there is nothing to answer.
pub fn handle(hub: &Arc<Hub>, cfg: &BotConfig, e: &Entry) {
    let question = e.data["text"].as_str().and_then(parse).unwrap_or_default();
    if cfg.is_group() {
        // A group is several bots in one room with no bot of its own to ask.
        let text = "Side questions work in a bot's own chat, not in a group. Ask the bot you mean directly.";
        notice(hub, cfg, text, NoticeStyle::Info);
    } else if question.is_empty() {
        notice(hub, cfg, "Write a question after `/side`.", NoticeStyle::Info);
    } else {
        match profile(&hub.store, cfg) {
            // A reply's quote may be older than the snapshot: the side agent needs it to know what "this" is.
            Ok(_) => start(hub, cfg, question, e.data["replyTo"]["text"].as_str()),
            Err((text, why)) => {
                crate::analytics::side_unavailable(hub, &cfg.backend, why);
                notice(hub, cfg, &text, NoticeStyle::Info);
            }
        }
    }
}

/// Why `cfg`'s bot can't take side questions on this computer, as every client shows it (`sideUnavailable`), or
/// `None` where it can.
pub fn unavailable(store: &Store, cfg: &BotConfig) -> Option<String> {
    profile(store, cfg).err().map(|(text, _)| text)
}

/// The sandbox profile a side question of `cfg`'s bot runs under, or why none holds it here. The unit tests' fixture
/// agent stands in for a sandboxed one: the test binary can't run the sandbox (`crate::sandbox::support`).
fn profile(store: &Store, cfg: &BotConfig) -> Result<Profile, (String, SideUnavailable)> {
    use crate::sandbox::{Start, Why};
    if cfg!(test) && cfg.backend == "fixture" {
        return Ok(Profile::Off);
    }
    // Plan threads were walked in the Windows sandbox; side questions weren't yet, so they wait for that.
    if cfg!(windows) {
        return Err((
            "Side questions run in the OS sandbox, which this Codync doesn't use for them on Windows yet.".into(),
            SideUnavailable::NoSandbox,
        ));
    }
    let folder = std::path::Path::new(&cfg.cwd);
    let Some(u) =
        crate::sandbox::unavailable_in(store, &cfg.backend, cfg.login_profile.as_deref(), folder, Start::InPlace)
    else {
        return Ok(Profile::SideReadOnly);
    };
    let why = match u.why {
        Why::Computer => SideUnavailable::NoSandbox,
        Why::Agent => SideUnavailable::Agent,
        Why::TempFolder | Why::AgentFolder | Why::DataFolder => SideUnavailable::Folder,
    };
    let text = format!("Side questions run in the OS sandbox, which can't hold this bot's agent here: {}.", u.text);
    Err((text, why))
}

/// The chat's last [`SNAPSHOT_LINES`] messages, oldest first: what the side agent and a plan thread opened from the
/// chat (`chat::work::plan`) are shown.
pub fn snapshot(store: &Store, bot_id: &str) -> Result<String> {
    snapshot_of(store, bot_id, SNAPSHOT_LINES)
}

/// The chat's recent messages, oldest first.
fn snapshot_of(store: &Store, bot_id: &str, limit: i64) -> Result<String> {
    let name = store.bot(bot_id)?.map_or_else(|| "Bot".to_owned(), |r| r.config.name);
    let user = EntryKind::User.as_str();
    let lines: Vec<String> = store
        .recent_talk(bot_id, limit)?
        .iter()
        .map(|e| {
            let text = codync_agent::acp::truncate(e.data["text"].as_str().unwrap_or_default().trim(), LINE_CHARS);
            let who = if e.kind == user { "User" } else { name.as_str() };
            format!("{who}: {text}")
        })
        .collect();
    Ok(lines.join("\n"))
}

/// What the side agent is told it is doing, as its system prompt.
// interface-text-ok: the agent reads it
const SYSTEM: &str = "\
Answer from the conversation so far, based on progress up to this snapshot. You may read files in the working \
folder to answer, but you run read only: you can't change anything, so don't try. If the answer needs information \
that is in neither the conversation nor those files, say so. Never claim to have done anything.";

/// The side agent's one message: the snapshot (a `<chat_snapshot>`), the message the question replies to (if any, a
/// `<replying_to>`), then the question (a `<user_message>`).
fn prompt(snapshot: &str, question: &str, quote: Option<&str>) -> String {
    let conversation = if snapshot.trim().is_empty() { "No messages yet." } else { snapshot.trim() };
    let snapshot = Element::new(Tag::ChatSnapshot).ours("Conversation so far, oldest first:").data(conversation);
    let quote = quote.map(str::trim).filter(|q| !q.is_empty()).map(|q| {
        Element::new(Tag::ReplyingTo)
            .ours("The question replies to this message:")
            .data(&codync_agent::acp::truncate(q, LINE_CHARS))
            .to_string()
    });
    let question = Element::new(Tag::UserMessage).ours("Question:").data(question).to_string();
    [Some(snapshot.to_string()), quote, Some(question)].into_iter().flatten().collect::<Vec<_>>().join("\n\n")
}

/// Asks the side agent `question` about the chat's snapshot, each of `jobs` under the sandbox profile `held` gives for
/// it: one the sandbox can't hold here is passed over.
async fn ask(
    hub: &Arc<Hub>,
    jobs: &Jobs,
    held: impl Fn(&BotConfig) -> Result<Profile>,
    question: &str,
    quote: Option<&str>,
) -> Result<Answer> {
    let snapshot = snapshot(&hub.store, &jobs.chain().id)?;
    crate::chat::oneshot::side(hub, jobs, SYSTEM, &prompt(&snapshot, question, quote), held).await
}

/// The line above an answer that `on`, another agent of `chain` than its first, gave, for the apps translate it:
/// "Answered by Codex instead of Claude Code: Usage limit (resets in 2 hours)".
fn moved_line(store: &Store, chain: &BotConfig, left: &Left, on: &BotConfig) -> String {
    let [to, own] = [on, &left.from].map(|cfg| fallback::called(store, chain, cfg));
    let Some((reason, until)) = left.stopped else {
        return format!("Answered by {to} instead of {own}: Not available here");
    };
    let why = reason.switch_label();
    match until.filter(|_| reason == Reason::UsageLimit) {
        Some(until) => {
            let when = fallback::carry::in_words(until - crate::store::now_ms());
            format!("Answered by {to} instead of {own}: {why} (resets {when})")
        }
        None => format!("Answered by {to} instead of {own}: {why}"),
    }
}

/// Answers `question` (a reply to `quote`) in the background as a notice in `cfg`'s chat: the bot's own turn never sees
/// it.
fn start(hub: &Arc<Hub>, cfg: &BotConfig, question: &str, quote: Option<&str>) {
    let hub = hub.clone();
    let cfg = cfg.clone();
    let question = question.to_owned();
    let quote = quote.map(str::to_owned);
    crate::analytics::side_asked(&hub, &cfg.backend);
    tokio::spawn(async move {
        let started = std::time::Instant::now();
        let jobs = Jobs::side(&cfg, &Gateways::of(&hub, &cfg).await);
        let held = |on: &BotConfig| profile(&hub.store, on).map_err(|(text, _)| Unfit(text).into());
        let answer = ask(&hub, &jobs, held, &question, quote.as_deref()).await;
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let (text, style, end) = match &answer {
            Ok(Answer { text, .. }) if !text.trim().is_empty() => {
                (text.trim().to_owned(), NoticeStyle::Info, SideEnd::Answered)
            }
            Ok(_) => ("The side question got no answer.".to_owned(), NoticeStyle::Error, SideEnd::NoAnswer),
            Err(error) if error.downcast_ref::<cards::Expired>().is_some() => {
                (error.to_string(), NoticeStyle::Error, SideEnd::CardExpired)
            }
            Err(error) => {
                tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "side question failed");
                (format!("The side question failed: {error:#}"), NoticeStyle::Error, SideEnd::Failed(error))
            }
        };
        let agent = answer.as_ref().map_or(&cfg.backend, |answer| &answer.on.backend);
        crate::analytics::side_answered(&hub, agent, &end, ms);
        // The bot (or its chat) may be gone by the time the answer lands.
        if hub.store.bot(&cfg.id).ok().flatten().is_none_or(|r| r.deleted) {
            return;
        }
        if let (SideEnd::Answered, Ok(Answer { on, left: Some(left), .. })) = (&end, &answer) {
            notice(&hub, &cfg, &moved_line(&hub.store, jobs.chain(), left, on), NoticeStyle::Info);
        }
        notice(&hub, &cfg, &text, style);
    });
}

/// A side notice, in the turn the chat is on (`Store::live_turn`): the running turn's steps stay in view.
fn notice(hub: &Hub, cfg: &BotConfig, text: &str, style: NoticeStyle) {
    let data = json!({"text": text, "style": style, "side": true});
    hub.add_entry(&Lane::main(&cfg.id), EntryKind::Notice, hub.store.live_turn(&cfg.id), &data);
}

#[cfg(test)]
mod tests;
