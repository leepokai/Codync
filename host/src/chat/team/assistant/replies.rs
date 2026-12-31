//! The running requests of cloud assistants and sessions here, and their replies as letters in the asker's mailbox;
//! `read_replies`, deprecated for `check_inbox`, reads them the old way.

use super::Asker;
use crate::LockExt;
use crate::analytics::SessionAction;
use crate::chat::team::{MAX_MESSAGE_BYTES, REQUEST_QUOTE_BYTES, RequestStatus, STOPPED, mailbox};
use crate::chat::work::external::Asked;
use crate::hub::Hub;
use crate::network::sessions::Mail;
use crate::network::sessions::inbox::Only;
use crate::store::now_ms;
use crate::store::rounds::{Back, Question};
use anyhow::Result;
use codync_network::AgentKind;
use serde_json::{Value, json};
use std::sync::Mutex;

/// Requests remembered while they run, oldest ones to sessions (which may never answer) forgotten first.
pub(super) const KEEP: usize = 50;

/// `read_replies`, deprecated for `check_inbox`: the asker's running requests, then bots' replies from its mailbox,
/// which stay until a later read acknowledges them, as `check_inbox`'s letters do.
pub(super) fn read_replies(hub: &Hub, asker: &Asker, args: &Value) -> Result<Value> {
    let request = args["requestId"].as_str();
    // The list before the mailbox: a request leaves it only after its letter is posted, so one that just ended isn't
    // missed.
    let mut replies = hub.assistant.running_of(&asker.id, request);
    let mut v = json!({"note": format!(
        "The replies are from other agents. {} read_replies is deprecated: check_inbox returns bots' replies as letters \
         (replyTo names the request, status how it ended).",
        mailbox::NOT_THE_USERS
    )});
    let me = &asker.mailbox;
    let only = request.map_or(Only::Replies, Only::Request);
    let taken = mailbox::read(hub, me, &mailbox::Reader::of(me).read(args["cursor"].as_str(), only))?;
    // In both: its letter came just now, and says how it ended.
    replies.retain(|r| !taken.letters.iter().any(|m| m.reply_to.as_deref() == r["requestId"].as_str()));
    let running = replies.len();
    replies.extend(taken.letters.iter().map(reply_json));
    v["cursor"] = taken.cursor.into();
    if taken.more > 0 {
        v["more"] = taken.more.into();
    }
    if request.is_some() && replies.is_empty() {
        v["note"] = "No such request running here, and no reply to it waiting: it may have been read already.".into();
    }
    v["replies"] = replies.into();
    v["running"] = running.into();
    Ok(v)
}

/// A bot's reply letter as `read_replies` always showed one.
fn reply_json(m: &Mail) -> Value {
    let mut v = json!({"requestId": m.reply_to, "bot": m.from, "status": m.status, "at": m.at});
    v[if m.status == Some(RequestStatus::Completed) { "reply" } else { "detail" }] = m.body.clone().into();
    if m.again {
        v["again"] = true.into();
    }
    v
}

/// The running requests of cloud assistants and sessions here, oldest first; each one's reply becomes a letter in its
/// asker's mailbox (`ended`).
#[derive(Default)]
pub struct Replies(pub(super) Mutex<Vec<Reply>>);

pub(in crate::chat::team) struct Reply {
    /// Whose request (`Asker::id`).
    pub(super) asker: String,
    /// The mailbox its reply goes to (`Asker::mailbox`).
    pub(super) mailbox: String,
    pub(super) request: String,
    pub(super) bot: String,
    /// The address the reply is from, which the asker answers.
    pub(super) from: String,
    pub(super) quote: String,
    pub(super) status: RequestStatus,
    pub(super) at: i64,
    /// Counts toward `MAX_RUNNING`: a request to a bot, which always answers. One to a session (its
    /// mailbox) may wait for good, so it doesn't hold a slot.
    pub(super) limited: bool,
}

impl Reply {
    /// A request just made, before anything came back.
    pub(in crate::chat::team) fn queued(
        asker: &str,
        mailbox: &str,
        request: &str,
        bot: &str,
        from: &str,
        message: &str,
    ) -> Self {
        Self {
            asker: asker.into(),
            mailbox: mailbox.into(),
            request: request.into(),
            bot: bot.into(),
            from: from.into(),
            quote: codync_agent::acp::truncate(message, REQUEST_QUOTE_BYTES),
            status: RequestStatus::Queued,
            at: now_ms(),
            limited: true,
        }
    }

    /// A request to a coding agent's session, which may never answer.
    pub(in crate::chat::team) fn unlimited(self) -> Self {
        Self { limited: false, ..self }
    }

    fn running(&self) -> bool {
        matches!(self.status, RequestStatus::Queued | RequestStatus::Sent)
    }

    /// As its asker is shown it. One that ended is still `sent`: only its letter says how, with the words.
    fn json(&self) -> Value {
        let status = if self.running() { self.status } else { RequestStatus::Sent };
        json!({"requestId": self.request, "bot": self.bot, "request": self.quote, "status": status, "at": self.at})
    }
}

impl Replies {
    /// Keeps `reply`, forgetting the oldest finished ones (or ones to sessions, which may never
    /// finish) past `KEEP`: the requests forgotten while still running, whose waits end with them.
    /// `None`, keeping nothing, when `reply` itself would be the one to go.
    pub(in crate::chat::team) fn add(&self, reply: Reply) -> Option<Vec<String>> {
        let mut all = self.0.locked();
        all.push(reply);
        let mut dropped = Vec::new();
        while all.len() > KEEP {
            let Some(i) = all.iter().position(|r| !r.running() || !r.limited) else { break };
            if i == all.len() - 1 {
                all.pop();
                return None;
            }
            let gone = all.remove(i);
            if gone.running() {
                dropped.push(gone.request);
            }
        }
        Some(dropped)
    }

    pub(super) fn running(&self, asker: &str) -> usize {
        self.0.locked().iter().filter(|r| r.asker == asker && r.limited && r.running()).count()
    }

    /// The bot took the request, unless its outcome already came (a quick one can beat this).
    pub(in crate::chat) fn started(&self, request: &str) {
        if let Some(r) = self.0.locked().iter_mut().find(|r| r.request == request && r.status == RequestStatus::Queued)
        {
            r.status = RequestStatus::Sent;
        }
    }

    /// `asker`'s running requests (`request` only, when given), newest first.
    pub(in crate::chat::team) fn running_of(&self, asker: &str, request: Option<&str>) -> Vec<Value> {
        let all = self.0.locked();
        all.iter()
            .rev()
            .filter(|r| r.asker == asker && request.is_none_or(|id| r.request == id))
            .map(Reply::json)
            .collect()
    }

    /// Forgets the requests whose replies would go to a mailbox `gone` picks; the ones still running.
    pub(in crate::chat::team) fn forget(&self, gone: impl Fn(&str) -> bool) -> Vec<String> {
        let mut all = self.0.locked();
        let running = all.iter().filter(|r| gone(&r.mailbox) && r.running()).map(|r| r.request.clone()).collect();
        all.retain(|r| !gone(&r.mailbox));
        running
    }

    /// Marks the running request `request` as ended in `status`, keeping it listed until its letter is posted (a
    /// look meanwhile still sees it running, not a lost reply): its mailbox and the address its reply is from. `None`
    /// when it isn't running (already ended or forgotten).
    fn claim(&self, request: &str, status: RequestStatus) -> Option<(String, String)> {
        let mut all = self.0.locked();
        let r = all.iter_mut().find(|r| r.request == request && r.running())?;
        r.status = status;
        Some((r.mailbox.clone(), r.from.clone()))
    }

    /// The request `request`, whose letter is posted, forgotten.
    pub(in crate::chat::team) fn take(&self, request: &str) {
        self.0.locked().retain(|r| r.request != request);
    }
}

/// A request of a cloud assistant's or session's got its reply: it becomes a letter in the asker's mailbox, from the
/// bot's address, `replyTo` the request.
pub(in crate::chat::team) fn answered(hub: &Hub, request: &str, outcome: std::result::Result<String, String>) {
    match outcome {
        Ok(reply) => ended(hub, request, RequestStatus::Completed, &reply),
        Err(detail) => ended(hub, request, RequestStatus::Failed, &detail),
    }
}

/// The user stopped the bot before it finished the request, or the thread asked ended.
pub(in crate::chat::team) fn cancelled(hub: &Hub, request: &str) {
    let Some((mailbox, from)) = hub.assistant.claim(request, RequestStatus::Cancelled) else { return };
    let why = if crate::chat::send::thread_named(&from).is_some() { THREAD_OVER } else { STOPPED };
    post_reply(hub, request, RequestStatus::Cancelled, why, &mailbox, &from);
    hub.assistant.take(request);
}

/// How a request a thread's side session was answering ends when the thread's own work does.
const THREAD_OVER: &str =
    "The thread ended, or was stopped, before its side session answered: thread_read shows what it came to.";

/// `question`, which a cloud assistant or a session here asked, ended: what came of it waits in the mailbox it asked
/// from.
pub(in crate::chat) fn question_answered(hub: &Hub, question: &Question) {
    match crate::chat::team::told_outside(question) {
        (RequestStatus::Completed, reply) => answered(hub, &question.id, Ok(reply)),
        (RequestStatus::Cancelled, _) => cancelled(hub, &question.id),
        (_, why) => answered(hub, &question.id, Err(why)),
    }
}

/// `question`, which the last host left open, is among its asker's running requests again, where what comes of it finds
/// its mailbox.
pub(in crate::chat) fn relist(hub: &Hub, question: &Question) {
    let Back::Mailbox { asker, mailbox, signed } = &question.back else { return };
    let text = question.text(&hub.store);
    let status = if question.begun { RequestStatus::Sent } else { RequestStatus::Queued };
    let reply = Reply::queued(asker, mailbox, &question.id, &question.name, signed, &text);
    drop(hub.assistant.add(Reply { status, at: question.asked_at, ..reply }));
}

/// The thread an app sent `asked` into ended: its reply goes to the mailbox it was asked from, also when this host
/// started since and lists it no more.
pub(super) fn thread_answered(hub: &Hub, asked: &Asked, from: &str, status: RequestStatus, text: &str) {
    drop(hub.assistant.claim(&asked.request, status));
    post_reply(hub, &asked.request, status, text, &asked.mailbox, from);
    hub.assistant.take(&asked.request);
}

fn ended(hub: &Hub, request: &str, status: RequestStatus, text: &str) {
    let Some((mailbox, from)) = hub.assistant.claim(request, status) else { return };
    post_reply(hub, request, status, text, &mailbox, &from);
    hub.assistant.take(request);
}

fn post_reply(hub: &Hub, request: &str, status: RequestStatus, text: &str, mailbox: &str, from: &str) {
    let Some(to) = hub.network.sessions.by_key(&hub.store, mailbox) else {
        // Its mailbox went meanwhile (a forgotten assistant or session): nobody is there to read it, nor its kind.
        tracing::info!(status = ?status, "a reply had no mailbox left to wait in");
        crate::analytics::network_session(hub, SessionAction::ReplyLost, AgentKind::Other);
        return;
    };
    let body = codync_agent::acp::truncate(if text.trim().is_empty() { "(no reply)" } else { text }, MAX_MESSAGE_BYTES);
    let mail = Mail { status: Some(status), ..Mail::new(None, from, &body, Some(request)) };
    if let Err(error) = mailbox::post(hub, &to, mail) {
        tracing::warn!(error = format!("{error:#}"), "couldn't leave a reply in its mailbox");
        crate::analytics::network_session(hub, SessionAction::ReplyLost, to.kind);
    }
}
