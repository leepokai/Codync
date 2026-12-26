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
    to: Addresses,
    text: String,
    quote: Option<String>,
    reply_to: Option<String>,
}

/// Whom a message is for: an address, or several separated by commas (or as a list).
#[derive(Deserialize)]
#[serde(untagged)]
enum Addresses {
    Text(String),
    List(Vec<String>),
}

impl Addresses {
    /// Each address once, in order.
    fn each(&self) -> Vec<&str> {
        let all: Vec<&str> = match self {
            Self::Text(text) => text.split(',').map(str::trim).collect(),
            Self::List(list) => list.iter().map(|address| address.trim()).collect(),
        };
        let mut each = Vec::new();
        for address in all {
            if !each.contains(&address) {
                each.push(address);
            }
        }
        each
    }
}

/// Whom a message is for, once its addresses are read.
#[derive(Debug, Default, PartialEq, Eq)]
struct Destination<'a> {
    user: bool,
    /// The group those bots are asked in, or that has the words.
    group: Option<&'a str>,
    bots: Vec<&'a str>,
    threads: Vec<&'a str>,
}

impl Destination<'_> {
    /// How many it names.
    fn len(&self) -> usize {
        usize::from(self.user) + usize::from(self.group.is_some()) + self.bots.len() + self.threads.len()
    }

    /// The kind of recipient, for analytics.
    fn kind(&self) -> &'static str {
        match self {
            Self { user: true, .. } => "user",
            Self { group: Some(_), .. } => "group",
            Self { bots, threads, .. } if threads.is_empty() && !bots.is_empty() => "bot",
            Self { bots, .. } if bots.is_empty() => "thread",
            _ => "mixed",
        }
    }
}

impl Message {
    fn destination(&self) -> Result<Destination<'_>> {
        ensure!(!self.text.trim().is_empty(), "text is required");
        let mut to = Destination::default();
        for address in self.to.each() {
            if address == "user" {
                to.user = true;
                continue;
            }
            let (kind, id) = address.split_once(':').unwrap_or_default();
            ensure!(!id.is_empty() && id.trim() == id, "name a recipient from list_bots or work_status");
            match kind {
                "bot" => to.bots.push(id),
                "thread" => to.threads.push(id),
                "group" => ensure!(to.group.replace(id).is_none(), "one group at a time"),
                _ => anyhow::bail!("unknown recipient"),
            }
        }
        ensure!(!to.user || to.len() == 1, "a message to the user goes to nobody else");
        ensure!(to.group.is_none() || to.threads.is_empty(), "a group has no threads: name its members, bot:<id>");
        ensure!(self.quote.is_none() || to.user, "only user messages quote a chat message");
        ensure!(
            self.reply_to.is_none() || to.len() == 1 && !to.user && to.group.is_none(),
            "replyTo must answer a request, and goes to whoever asked it alone"
        );
        Ok(to)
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
    let read = serde_json::from_value::<Message>(args.clone()).map_err(anyhow::Error::from);
    let to = match &read {
        Ok(message) => message.destination().map(|to| (message, to)),
        Err(error) => Err(anyhow::anyhow!("{error:#}")),
    };
    let (kind, recipients) = to.as_ref().map_or(("invalid", 0), |(_, to)| (to.kind(), to.len()));
    let result = match to {
        Ok((message, to)) => route(hub, caller, message, to).await,
        Err(error) => Err(error),
    };
    let outcome = match &result {
        Ok(v) if kind == "thread" && v["requestId"].is_string() => "fork",
        Ok(_) => "sent",
        Err(e) => e.downcast_ref::<work::ThreadRefused>().map_or("refused", |r| r.category),
    };
    let properties =
        json!({"destination": kind, "recipients": recipients, "outcome": outcome, "failed": result.is_err()});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::MessageRouted,
        properties.as_object().cloned().unwrap_or_default(),
    );
    result
}

async fn route(hub: &Arc<Hub>, caller: &str, message: &Message, to: Destination<'_>) -> Result<Value> {
    let cfg = hub.store.bot(caller)?.filter(|r| !r.deleted).ok_or_else(|| anyhow::anyhow!("unknown session"))?.config;
    let source = ChatOf::of_config(&cfg);
    let runtime = hub.runtime(caller);
    ensure!(source == ChatOf::Bot || runtime.turn_runs() && !runtime.turn_ended(), "no turn is running");
    ensure!(!matches!(source, ChatOf::Plan | ChatOf::PlanSide), "a plan thread cannot send messages");
    rounds::check_open(hub, caller)?;
    let text = &message.text;
    let to_user = json!({"text": text, "reply_to": message.quote});
    if to.user {
        ensure!(source != ChatOf::ThreadSide, "reply in this conversation");
        if source == ChatOf::Thread {
            ensure!(
                work::source_of(&hub.store, &cfg).own() && work::external::of_thread(&hub.store, &cfg).is_none(),
                "use the task's final answer"
            );
        }
        return outbox::call(hub, caller, "send_message", &to_user).await;
    }
    // Said in the group it talks in, that is what its own words there are.
    if to.bots.is_empty() && to.group.is_some() && super::group::chats::place(caller).map(|(page, _)| page) == to.group
    {
        return outbox::call(hub, caller, "send_message", &to_user).await;
    }
    // Before anybody has it.
    let bot = if to.bots.is_empty() && to.group.is_none() {
        None
    } else {
        ensure!(
            source != ChatOf::Thread || !cfg.plain && message.reply_to.is_none(),
            "no request belongs to this thread"
        );
        Some(work::acting_as(hub, caller, work::SEND)?)
    };
    let mut sent = Vec::new();
    for task in &to.threads {
        sent.push((format!("thread:{task}"), to_thread(hub, caller, source, task, message).await));
    }
    if let Some(bot) = bot {
        let to_bots = team::ToBots { to: &to.bots, group: to.group, text, reply_to: message.reply_to.as_deref() };
        match team::send(hub, &bot, caller, to_bots).await {
            Ok(asked) => sent.extend(asked.into_iter().map(|(to, asked)| (format!("bot:{to}"), asked))),
            Err(error) if sent.is_empty() => return Err(error),
            Err(error) => {
                let refused = |to: &&str| (format!("bot:{to}"), Err(anyhow::anyhow!("{error:#}")));
                sent.extend(to.bots.iter().map(refused));
            }
        }
    }
    of_each(sent)
}

/// What the call answers: what came of its one recipient, or the state of each of several. Refused only where nobody has
/// the message.
fn of_each(mut sent: Vec<team::Sent>) -> Result<Value> {
    if sent.len() == 1
        && let Some((_, only)) = sent.pop()
    {
        return only;
    }
    let mut notes = Vec::new();
    let nobody = sent.iter().all(|(_, came)| came.is_err());
    let each: Vec<Value> = sent
        .into_iter()
        .map(|(to, came)| match came {
            Ok(mut state) => {
                if let Some(note) = state.as_object_mut().and_then(|state| state.remove("note"))
                    && !notes.contains(&note)
                {
                    notes.push(note);
                }
                state["to"] = to.into();
                state
            }
            Err(error) => json!({"to": to, "state": "refused", "why": format!("{error:#}")}),
        })
        .collect();
    ensure!(!nobody, "nobody has it: {}", Value::from(each));
    let notes: Vec<&str> = notes.iter().filter_map(Value::as_str).collect();
    // interface-text-ok: the agent reads it
    Ok(json!({"to": each, "note": notes.join(" ")}))
}

/// `message` goes to the thread of task `id`.
async fn to_thread(hub: &Arc<Hub>, caller: &str, source: ChatOf, id: &str, message: &Message) -> Result<Value> {
    if source == ChatOf::ThreadSide
        && let Some(answered) = answer_thread(hub, caller, id, message)?
    {
        return Ok(answered);
    }
    ensure!(message.reply_to.is_none(), "answer in the request's conversation");
    if matches!(source, ChatOf::Thread | ChatOf::ThreadSide) {
        return work::asks::tell(hub, caller, id, &message.text).await;
    }
    let (hub, caller, id, text) = (hub.clone(), caller.to_owned(), id.to_owned(), message.text.trim().to_owned());
    tokio::task::spawn_blocking(move || team::ask_own_thread(&hub, &caller, &id, &text)).await?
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
            json!({"to":"user,bot:x"}),
            json!({"to":"group:g,thread:x"}),
            json!({"to":"group:g,group:h"}),
            json!({"to":"bot:x,bot:y","replyTo":"x"}),
        ] {
            let mut args = bad;
            args["text"] = "x".into();
            assert!(serde_json::from_value::<Message>(args).map_or(true, |m| m.destination().is_err()));
        }
    }

    /// Several are named in one text, as the listing says, or as a list, each asked once.
    #[test]
    fn several_recipients_come_in_a_text_or_a_list() {
        for to in [json!("bot:x, bot:y,group:g,bot:x"), json!(["bot:x", "bot:y", "group:g"])] {
            let message: Message = serde_json::from_value(json!({"to": to, "text": "x"})).expect("read");
            let named = message.destination().expect("named");
            assert_eq!((named.bots, named.group), (vec!["x", "y"], Some("g")));
        }
    }

    #[test]
    fn a_message_to_several_says_how_each_stands_and_fails_when_nobody_has_it() {
        let refused = || anyhow::anyhow!("unknown or hidden bot");
        let sent = vec![
            ("bot:x".to_owned(), Ok(json!({"state": "waiting", "note": "n"}))),
            ("bot:y".to_owned(), Err(refused())),
        ];
        let answer = of_each(sent).expect("one has it");
        assert_eq!(answer["to"][0], json!({"to": "bot:x", "state": "waiting"}));
        assert_eq!(answer["to"][1]["state"], "refused");
        assert_eq!(answer["note"], "n");
        assert!(of_each(vec![("bot:x".to_owned(), Err(refused())), ("bot:y".to_owned(), Err(refused()))]).is_err());
    }
}
