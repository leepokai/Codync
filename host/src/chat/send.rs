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
    now: Option<bool>,
    intent: Option<Intent>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Intent {
    Resume,
}

enum Destination<'a> {
    User,
    Coordinator,
    Bot(&'a str),
    Thread(&'a str),
}

impl Message {
    fn destination(&self) -> Result<Destination<'_>> {
        ensure!(!self.text.trim().is_empty(), "text is required");
        let destination = match self.to.as_str() {
            "user" => Destination::User,
            "coordinator" => Destination::Coordinator,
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
        ensure!(
            self.intent.is_none() && self.now.is_none()
                || matches!(destination, Destination::Thread(_))
                    && self.reply_to.is_none()
                    && !(self.intent.is_some() && self.now.is_some()),
            "now and resume are separate task actions"
        );
        Ok(destination)
    }
}

/// `send_message` as an agent that isn't a Codync bot calls it (`team::assistant`): to `bot:<address>` or
/// `thread:<taskId>`, never to the user or a coordinator.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FromOutside {
    to: String,
    text: String,
    reply_to: Option<String>,
    now: Option<bool>,
    intent: Option<Intent>,
    client_request_id: Option<String>,
    /// Read by every call that takes one (`team::control`).
    access_limit: Option<String>,
}

/// An outside party's words to a thread.
pub(super) struct ToThread {
    /// The thread's task.
    pub task: String,
    pub text: String,
    pub now: bool,
    pub resume: bool,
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
            self.now.is_none()
                && self.intent.is_none()
                && self.client_request_id.is_none()
                && self.access_limit.is_none(),
            "now, intent, clientRequestId and accessLimit are only for a thread: leave them out for a bot"
        );
        Ok(team::Message { to, text: self.text.trim(), reply_to: self.reply_to.as_deref() })
    }

    /// The message to a thread.
    pub(super) fn into_thread(self) -> Result<ToThread> {
        let task = thread_named(&self.to).filter(|id| exact(id));
        let task = task.ok_or_else(|| anyhow::anyhow!("to: \"thread:<taskId>\", with a taskId from thread_list"))?;
        ensure!(!self.text.trim().is_empty(), "`text` is required");
        ensure!(self.reply_to.is_none(), "no thread waits for an answer from you: leave replyTo out");
        ensure!(
            self.now.is_none() || self.intent.is_none(),
            "now is for a thread that works, intent \"resume\" for one that ended: give one of them"
        );
        Ok(ToThread {
            task: task.to_owned(),
            now: self.now == Some(true),
            resume: self.intent.is_some(),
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
        Some("coordinator") => "coordinator",
        Some(to) if to.starts_with("thread:") => "thread",
        Some(to) if to.starts_with("bot:") => "bot",
        _ => "invalid",
    };
    let outcome = match &result {
        Ok(v) if destination == "thread" && v["requestId"].is_string() => "fork",
        Ok(_) if args["intent"] == "resume" => "resumed",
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
    ensure!(source != ChatOf::Plan, "a plan thread cannot send messages");
    rounds::check_open(hub, caller)?;
    if source == ChatOf::ThreadSide {
        ensure!(message.intent.is_none() && message.now.is_none(), "a side session cannot steer work");
    }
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
        Destination::Coordinator => {
            ensure!(source == ChatOf::Thread, "only a delegated thread asks its coordinator");
            ensure!(!work::direct(hub, &cfg), "answer the user here in this thread");
            work::ask_chat::ask(hub, caller, &json!({"question":text})).await
        }
        Destination::Thread(id) if source != ChatOf::ThreadSide => {
            ensure!(message.reply_to.is_none(), "answer in the request's conversation");
            let words = json!({"thread":id,"text":text,"now":message.now,"resume":message.intent.is_some()});
            if source == ChatOf::Thread {
                ensure!(
                    message.now.is_none() && message.intent.is_none(),
                    "only the coordinator controls task delivery"
                );
                work::peer::call(hub, caller, work::TELL, &words).await
            } else {
                hub.ceilings.check_tool(caller, work::TELL)?;
                work::call(hub, caller, work::TELL, &words).await
            }
        }
        Destination::Thread(_) | Destination::Bot(_) => {
            let target = match destination {
                Destination::Thread(id) => work::thread_of(hub, cfg.owner(), id)?,
                Destination::Bot(id) => id.to_owned(),
                _ => unreachable!(),
            };
            let bot = work::acting_as(hub, caller, work::SEND)?;
            ensure!(
                source != ChatOf::Thread || !cfg.plain && message.reply_to.is_none(),
                "no request belongs to this thread"
            );
            let to_bot = team::Message { to: &target, text, reply_to: message.reply_to.as_deref() };
            team::send(hub, &bot, caller, to_bot).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recipients_and_actions_are_explicit() {
        for bad in [
            json!({"text":"x"}),
            json!({"to":"user","from":"other"}),
            json!({"to":"bot:"}),
            json!({"to":"thread:x","now":true,"intent":"resume"}),
            json!({"to":"user","replyTo":"x"}),
            json!({"to":"coordinator","now":false}),
            json!({"to":"bot:x","quote":"x"}),
        ] {
            let mut args = bad;
            args["text"] = "x".into();
            assert!(serde_json::from_value::<Message>(args).map_or(true, |m| m.destination().is_err()));
        }
    }
}
