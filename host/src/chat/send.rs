//! One public message tool. Resolve the principal before mapping to any owner's work box.
use super::{outbox, rounds, team, work};
use crate::{hub::Hub, mcp::ChatOf};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Message {
    to: String,
    text: String,
    quote: Option<String>,
    reply_to: Option<String>,
}

enum Destination<'a> {
    User,
    Bot(&'a str),
    Thread(&'a str),
}

impl Message {
    fn destination(&self) -> Result<Destination<'_>> {
        ensure!(!self.text.trim().is_empty(), "text is required");
        let destination = match self.to.as_str() {
            "user" => Destination::User,
            address => {
                let (kind, id) = address.split_once(':').unwrap_or_default();
                ensure!(!id.trim().is_empty() && id.trim() == id, "name a recipient from list_bots or work_status");
                match kind {
                    "bot" => Destination::Bot(id),
                    "thread" => Destination::Thread(id),
                    _ => anyhow::bail!("unknown recipient"),
                }
            }
        };
        ensure!(
            self.quote.is_none() || matches!(destination, Destination::User),
            "only user messages quote a chat message"
        );
        ensure!(
            self.reply_to.is_none() || matches!(destination, Destination::Bot(_) | Destination::Thread(_)),
            "replyTo must answer a request"
        );
        Ok(destination)
    }
}

/// `send_message` as an agent that isn't a Codync bot calls it (`team::assistant`): to `bot:<address>` or
/// `thread:<taskId>`, never to the user.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FromOutside {
    to: String,
    text: String,
    reply_to: Option<String>,
    client_request_id: Option<String>,
    /// Read by every call that takes one (`team::control`).
    access_limit: Option<String>,
}

/// An outside party's words to a thread.
pub(super) struct ToThread {
    /// The thread's task.
    pub task: String,
    pub text: String,
    pub client_request_id: Option<String>,
}

impl FromOutside {
    /// The message to a bot; an option only a thread takes is refused, never ignored.
    pub(super) fn to_bot(&self) -> Result<team::Message<'_>> {
        let to = self.to.strip_prefix("bot:").filter(|id| exact(id));
        let Some(to) = to else {
            anyhow::bail!(
                "send_message takes to \"bot:<id>\" (from list_bots) or \"thread:<taskId>\" (from thread_list)"
            );
        };
        ensure!(
            self.client_request_id.is_none() && self.access_limit.is_none(),
            "clientRequestId and accessLimit are only for a thread: leave them out for a bot"
        );
        Ok(team::Message { to, text: self.text.trim(), reply_to: self.reply_to.as_deref() })
    }

    /// The message to a thread.
    pub(super) fn into_thread(self) -> Result<ToThread> {
        let task = thread_named(&self.to).filter(|id| exact(id));
        let task = task.ok_or_else(|| anyhow::anyhow!("to: \"thread:<taskId>\", with a taskId from thread_list"))?;
        ensure!(!self.text.trim().is_empty(), "`text` is required");
        ensure!(self.reply_to.is_none(), "no thread waits for an answer from you: leave replyTo out");
        Ok(ToThread {
            task: task.to_owned(),
            client_request_id: self.client_request_id.filter(|id| !id.is_empty()),
            text: self.text,
        })
    }
}

/// Whether a recipient's `id` is there, with no space around it.
fn exact(id: &str) -> bool {
    !id.trim().is_empty() && id.trim() == id
}

/// The task `to` names, when it names a thread: what decides which rules an outside call goes by
/// (`team::control::access`).
pub(super) fn thread_named(to: &str) -> Option<&str> {
    to.strip_prefix("thread:")
}

pub async fn call(hub: &Arc<Hub>, caller: &str, args: &Value) -> Result<Value> {
    let result = route(hub, caller, args).await;
    let destination = match args["to"].as_str() {
        Some("user") => "user",
        Some(to) if to.starts_with("thread:") => "thread",
        Some(to) if to.starts_with("bot:") => "bot",
        _ => "invalid",
    };
    let outcome = match &result {
        Ok(v) if destination == "thread" && v["requestId"].is_string() => "fork",
        Ok(_) => "sent",
        Err(e) => e.downcast_ref::<work::ThreadRefused>().map_or("refused", |r| r.category),
    };
    let properties = json!({"destination":destination,"outcome":outcome,"failed":result.is_err()});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::MessageRouted,
        properties.as_object().cloned().unwrap_or_default(),
    );
    result
}

async fn route(hub: &Arc<Hub>, caller: &str, args: &Value) -> Result<Value> {
    let message: Message = serde_json::from_value(args.clone())?;
    let destination = message.destination()?;
    let cfg = hub.store.bot(caller)?.filter(|r| !r.deleted).ok_or_else(|| anyhow::anyhow!("unknown session"))?.config;
    let source = ChatOf::of_config(&cfg);
    let runtime = hub.runtime(caller);
    ensure!(source == ChatOf::Bot || runtime.turn_runs() && !runtime.turn_ended(), "no turn is running");
    ensure!(!matches!(source, ChatOf::Plan | ChatOf::PlanSide), "a plan thread cannot send messages");
    rounds::check_open(hub, caller)?;
    let text = &message.text;
    match destination {
        Destination::User => {
            ensure!(source != ChatOf::ThreadSide, "reply in this conversation");
            if source == ChatOf::Thread {
                ensure!(
                    work::source_of(&hub.store, &cfg).own() && work::external::of_thread(&hub.store, &cfg).is_none(),
                    "use the task's final answer"
                );
            }
            outbox::call(hub, caller, "send_message", &json!({"text":text,"reply_to":message.quote})).await
        }
        Destination::Thread(id) if matches!(source, ChatOf::Thread | ChatOf::ThreadSide) => {
            if source == ChatOf::ThreadSide
                && let Some(answered) = answer_thread(hub, caller, id, &message)?
            {
                return Ok(answered);
            }
            ensure!(message.reply_to.is_none(), "answer in the request's conversation");
            work::asks::tell(hub, caller, id, text).await
        }
        Destination::Thread(id) => {
            ensure!(message.reply_to.is_none(), "answer in the request's conversation");
            let (hub, caller, id, text) = (hub.clone(), caller.to_owned(), id.to_owned(), text.trim().to_owned());
            tokio::task::spawn_blocking(move || team::ask_own_thread(&hub, &caller, &id, &text)).await?
        }
        Destination::Bot(target) => {
            let bot = work::acting_as(hub, caller, work::SEND)?;
            ensure!(
                source != ChatOf::Thread || !cfg.plain && message.reply_to.is_none(),
                "no request belongs to this thread"
            );
            let to_bot = team::Message { to: target, text, reply_to: message.reply_to.as_deref() };
            team::send(hub, &bot, caller, to_bot).await
        }
    }
}

/// What the thread of task `id` asked the running turn of `caller`, a thread's fork, and `message` answers. None when
/// that thread asked it nothing: the message is a question of its own.
fn answer_thread(hub: &Hub, caller: &str, id: &str, message: &Message) -> Result<Option<Value>> {
    let bot = work::acting_as(hub, caller, work::SEND)?;
    let Ok(asker) = work::thread_of(hub, &bot, id) else { return Ok(None) };
    let answering = rounds::answering(hub, caller, &asker, message.reply_to.as_deref())?;
    answering.map(|answering| rounds::answer(hub, &answering, message.text.trim())).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// An agent that calls it as its listing says is never refused for a field.
    #[test]
    fn it_takes_every_field_it_is_listed_with() {
        let tools = outbox::tools();
        let listed = tools[0]["inputSchema"]["properties"].as_object().expect("its fields");
        for field in listed.keys() {
            let mut args = json!({"to": "bot:x", "text": "x"});
            args[field] = "x".into();
            assert!(serde_json::from_value::<Message>(args).is_ok(), "{field}");
        }
    }

    #[test]
    fn recipients_and_actions_are_explicit() {
        for bad in [
            json!({"text":"x"}),
            json!({"to":"user","from":"other"}),
            json!({"to":"bot:"}),
            json!({"to":"thread:x","now":true}),
            json!({"to":"thread:x","intent":"resume"}),
            json!({"to":"user","replyTo":"x"}),
            json!({"to":"coordinator","replyTo":"x"}),
            json!({"to":"bot:x","quote":"x"}),
        ] {
            let mut args = bad;
            args["text"] = "x".into();
            assert!(serde_json::from_value::<Message>(args).map_or(true, |m| m.destination().is_err()));
        }
    }
}
