//! `/side <question>`: one question about the chat so far, answered off to the side.
//!
//! The bot's room may be busy for an hour on the user's last request, and a question about what it has found so far
//! shouldn't wait in that queue or talk the bot into a new turn. `/side` takes the chat's recent messages as a
//! snapshot and asks a throwaway agent of the bot's harness (see [`crate::chat::oneshot`]) — its own session, no
//! tools, nothing kept: the answer lands in the chat as a notice, and the bot's own turn, session and memory never
//! see it. Only a Claude Code bot can run this way — its session can be opened with no tools at all — so a bot on
//! another harness says so instead of answering with tools it can't put down. The same text without the command is
//! an ordinary message, and a group has no single bot to ask.

use crate::agent::bot::NoticeStyle;
use crate::hub::Hub;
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
        // A reply's quote may be older than the snapshot: the side agent needs it to know what "this" is.
        start(hub, cfg, question, e.data["replyTo"]["text"].as_str());
    }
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
const SYSTEM: &str = "\
Answer from the conversation so far, based on progress up to this snapshot. Do not call any tool. If the answer \
needs information that is not in the conversation, say so. Never claim to have done anything.";

/// The side agent's one message: the snapshot, the message the question replies to (if any), then the question.
fn prompt(snapshot: &str, question: &str, quote: Option<&str>) -> String {
    let conversation = if snapshot.trim().is_empty() { "No messages yet." } else { snapshot.trim() };
    let quote = quote.map(str::trim).filter(|q| !q.is_empty()).map_or_else(String::new, |q| {
        format!("The question replies to this message:\n{}\n\n", codync_agent::acp::truncate(q, LINE_CHARS))
    });
    format!("Conversation so far, oldest first:\n\n{conversation}\n\n{quote}Question: {question}")
}

/// Asks the throwaway agent `question` about the chat's snapshot and returns its answer.
async fn ask(hub: &Arc<Hub>, cfg: &BotConfig, question: &str, quote: Option<&str>) -> Result<String> {
    let snapshot = snapshot(&hub.store, &cfg.id)?;
    let tools = crate::chat::oneshot::Tools::Off;
    crate::chat::oneshot::one_shot_with(hub, cfg, SYSTEM, &prompt(&snapshot, question, quote), tools).await
}

/// What the user is told when they ask a paused bot a side question: nothing was spent, and nothing is retried when
/// the bot is resumed (a side question belongs to the moment it is asked).
const PAUSED: &str = "The side question was not answered: the bot is paused. Ask again after you resume it.";

/// What the user is told when the bot's harness can't open a session without tools.
const NEEDS_CLAUDE: &str =
    "Side questions need a bot on Claude Code: it is the only agent Codync can open without tools.";

/// Answers `question` (a reply to `quote`) in the background, as a notice in `cfg`'s chat: the bot's own turn never sees it.
fn start(hub: &Arc<Hub>, cfg: &BotConfig, question: &str, quote: Option<&str>) {
    let hub = hub.clone();
    let cfg = cfg.clone();
    let question = question.to_owned();
    let quote = quote.map(str::to_owned);
    // Paused, or a pause transaction that has already closed admission: the question would spend, so it is not
    // started at all, and the user hears why.
    if hub.paused(&cfg.id) || hub.pause.blocked(cfg.owner()) {
        notice(hub.as_ref(), &cfg, PAUSED, NoticeStyle::Info);
        return;
    }
    crate::analytics::side_asked(&hub, &cfg.backend);
    tokio::spawn(async move {
        let started = std::time::Instant::now();
        let (text, style, outcome) = match ask(&hub, &cfg, &question, quote.as_deref()).await {
            Ok(answer) if !answer.trim().is_empty() => {
                (answer.trim().to_owned(), NoticeStyle::Info, crate::analytics::SideOutcome::Answered)
            }
            Ok(_) => (
                "The side question got no answer.".to_owned(),
                NoticeStyle::Error,
                crate::analytics::SideOutcome::Failed,
            ),
            Err(error) if error.downcast_ref::<crate::chat::oneshot::ToolsCannotBeOff>().is_some() => {
                (NEEDS_CLAUDE.to_owned(), NoticeStyle::Info, crate::analytics::SideOutcome::Unsupported)
            }
            // A pause that landed while the agent or its session was set up: it spent nothing, and the notice says so
            // instead of reporting the bot's agent as failed.
            Err(error) if error.downcast_ref::<crate::chat::oneshot::Paused>().is_some() => {
                (PAUSED.to_owned(), NoticeStyle::Info, crate::analytics::SideOutcome::Paused)
            }
            Err(error) => {
                tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "side question failed");
                (
                    format!("The side question failed: {error:#}"),
                    NoticeStyle::Error,
                    crate::analytics::SideOutcome::Failed,
                )
            }
        };
        // A pause landed while the side agent answered: the paused bot answers nothing, so the answer is not put up
        // and the user is told why. Nothing is retried on a resume (a side question belongs to its moment).
        let withheld = hub.paused(&cfg.id) || hub.pause.blocked(cfg.owner());
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let outcome = if withheld { crate::analytics::SideOutcome::Paused } else { outcome };
        crate::analytics::side_answered(&hub, &cfg.backend, outcome, ms);
        // The bot (or its chat) may be gone by the time the answer lands.
        if hub.store.bot(&cfg.id).ok().flatten().is_none_or(|r| r.deleted) {
            return;
        }
        if withheld {
            notice(&hub, &cfg, PAUSED, NoticeStyle::Info);
            return;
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
