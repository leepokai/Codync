//! `/side <question>`: one question about the chat so far, answered off to the side.
//!
//! The bot's room may be busy for an hour on the user's last request, and a question about what it has found so far
//! shouldn't wait in that queue or talk the bot into a new turn. `/side` takes the chat's recent messages as a
//! snapshot and asks a throwaway agent of the bot's harness (see [`crate::chat::oneshot`]) — its own session, no
//! tools, nothing kept: the answer lands in the chat as a notice, and the bot's own turn, session and memory never
//! see it. Only a Claude Code bot can run this way — its session can be opened with no tools at all — so a bot on
//! another harness says so instead of answering with tools it can't put down. The same text without the command is
//! an ordinary message, and a group has no single bot to ask.

pub(crate) mod fallback;

use crate::agent::bot::NoticeStyle;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Lane, Store};
use anyhow::{Result, bail};
use serde_json::json;
use std::sync::Arc;

/// Messages the snapshot shows the side agent: what a long turn has found, not the whole history.
const SNAPSHOT_LINES: i64 = 24;
/// Chars one snapshot line is clipped to: a pasted log shouldn't crowd out the question.
const LINE_CHARS: usize = 2000;
/// Messages, and chars in each, a read-only side question gets from the app's snapshot.
const READ_ONLY_LINES: usize = 24;
const READ_ONLY_CHARS: usize = 1_200;
/// Earlier side questions a follow-up carries.
const READ_ONLY_HISTORY: usize = 8;

/// One main-conversation message a side question is asked from, as the app read it.
pub struct ContextLine {
    pub who: String,
    pub text: String,
}

/// One answered side question earlier in the same side conversation.
pub struct HistoryTurn {
    pub question: String,
    pub answer: String,
}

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

/// A snapshot the app sent, oldest first: deliberate messages only, clipped so a paste-in doesn't crowd out the
/// question. Empty when every line was blank.
fn context_text(context: &[ContextLine]) -> String {
    context
        .iter()
        .rev()
        .take(READ_ONLY_LINES)
        .rev()
        .filter_map(|line| {
            let text = line.text.trim();
            (!text.is_empty()).then(|| {
                let who = line.who.trim();
                let who = if who.is_empty() { "Bot" } else { who };
                format!("{who}: {}", codync_agent::acp::truncate(text, READ_ONLY_CHARS))
            })
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The prompt for a question beside the chat: the main conversation's snapshot, then the earlier side questions so
/// a follow-up can say "that one" and still be understood.
fn side_chat_prompt(snapshot: &str, question: &str, history: &[HistoryTurn]) -> String {
    let conversation = if snapshot.trim().is_empty() { "No messages yet." } else { snapshot.trim() };
    let earlier = history
        .iter()
        .rev()
        .take(READ_ONLY_HISTORY)
        .rev()
        .filter_map(|turn| {
            let question = turn.question.trim();
            let answer = turn.answer.trim();
            (!question.is_empty() && !answer.is_empty()).then(|| {
                format!(
                    "Q: {}\nA: {}",
                    codync_agent::acp::truncate(question, READ_ONLY_CHARS),
                    codync_agent::acp::truncate(answer, READ_ONLY_CHARS)
                )
            })
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let earlier = if earlier.is_empty() { "No earlier side questions." } else { earlier.as_str() };
    format!(
        "Conversation so far, oldest first:\n\n{conversation}\n\nSide conversation so far, oldest first:\n\n{earlier}\n\nQuestion: {question}"
    )
}

/// Answers one question beside the chat without saving anything: no user entry, no notice, no turn. The app keeps
/// the side conversation and sends the main chat's recent messages as `context`; a follow-up includes the side
/// questions it already answered in `history`.
pub async fn ask_read_only(
    hub: &Arc<Hub>,
    bot_id: &str,
    question: &str,
    context: &[ContextLine],
    history: &[HistoryTurn],
) -> Result<String> {
    ask_read_only_with(hub, bot_id, question, context, history, None).await
}

/// [`ask_read_only`], with an explicit fallback for tests. `None` reads `CODYNC_SIDE_FALLBACK_URL`.
pub(crate) async fn ask_read_only_with(
    hub: &Arc<Hub>,
    bot_id: &str,
    question: &str,
    context: &[ContextLine],
    history: &[HistoryTurn],
    fallback: Option<fallback::SideFallbackConfig>,
) -> Result<String> {
    let question = codync_agent::acp::truncate(question.trim(), LINE_CHARS);
    if question.is_empty() {
        bail!("Write a question.");
    }
    let row = hub.store.bot(bot_id)?.filter(|r| !r.deleted);
    let backend = row.as_ref().map_or("", |row| row.config.backend.as_str());
    let started = std::time::Instant::now();
    crate::analytics::panel_side_asked(hub, backend);
    let result = async {
        let from_app = context_text(context);
        let chat_snapshot =
            if from_app.is_empty() && row.is_some() { snapshot(&hub.store, bot_id)? } else { from_app };
        let user_prompt = side_chat_prompt(&chat_snapshot, &question, history);
        if let Some(row) = row
            .as_ref()
            .filter(|row| !row.config.is_group() && crate::chat::oneshot::can_suppress_tools(&row.config))
        {
            match crate::chat::oneshot::one_shot_with(
                hub,
                &row.config,
                SYSTEM,
                &user_prompt,
                crate::chat::oneshot::Tools::Off,
            )
            .await
            {
                Ok(answer) if !answer.trim().is_empty() => return Ok(answer.trim().to_owned()),
                Ok(_) => bail!("The side question got no answer."),
                Err(error) if error.downcast_ref::<crate::chat::oneshot::ToolsCannotBeOff>().is_none() => {
                    return Err(error);
                }
                Err(_) => {}
            }
        }
        let resolved = match fallback {
            Some(config) => Some(config),
            None => fallback::SideFallbackConfig::from_env()?,
        };
        let Some(config) = resolved else {
            bail!(
                "Side questions without tools need a Claude Code bot, or {} configured to an OpenAI-compatible tool-free endpoint.",
                fallback::ENV_URL
            );
        };
        match fallback::ask_openai_compatible(&config, SYSTEM, &user_prompt).await {
            Ok(answer) if !answer.trim().is_empty() => Ok(answer),
            Ok(_) => bail!("The side question got no answer."),
            Err(error) => Err(error),
        }
    }
    .await;
    let (outcome, ms) = (outcome_of(&result), u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
    crate::analytics::panel_side_answered(hub, backend, outcome, ms);
    result
}

fn outcome_of(result: &Result<String>) -> crate::analytics::SideOutcome {
    match result {
        Ok(answer) if !answer.trim().is_empty() => crate::analytics::SideOutcome::Answered,
        Err(error) if error.to_string().contains("tool-free endpoint") => crate::analytics::SideOutcome::Unsupported,
        Err(_) | Ok(_) => crate::analytics::SideOutcome::Failed,
    }
}

/// Asks the throwaway agent `question` about the chat's snapshot and returns its answer.
async fn ask(hub: &Arc<Hub>, cfg: &BotConfig, question: &str, quote: Option<&str>) -> Result<String> {
    let snapshot = snapshot(&hub.store, &cfg.id)?;
    let tools = crate::chat::oneshot::Tools::Off;
    crate::chat::oneshot::one_shot_with(hub, cfg, SYSTEM, &prompt(&snapshot, question, quote), tools).await
}

/// What the user is told when the bot's harness can't open a session without tools.
const NEEDS_CLAUDE: &str =
    "Side questions need a bot on Claude Code: it is the only agent Codync can open without tools.";

/// Answers `question` (a reply to `quote`) in the background, as a notice in `cfg`'s chat: the bot's own turn never sees it.
fn start(hub: &Arc<Hub>, cfg: &BotConfig, question: &str, quote: Option<&str>) {
    let hub = hub.clone();
    let cfg = cfg.clone();
    let question = question.to_owned();
    let quote = quote.map(str::to_owned);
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
            Err(error) => {
                tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "side question failed");
                (
                    format!("The side question failed: {error:#}"),
                    NoticeStyle::Error,
                    crate::analytics::SideOutcome::Failed,
                )
            }
        };
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        crate::analytics::side_answered(&hub, &cfg.backend, outcome, ms);
        // The bot (or its chat) may be gone by the time the answer lands.
        if hub.store.bot(&cfg.id).ok().flatten().is_none_or(|r| r.deleted) {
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
