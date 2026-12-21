//! One ACP session on a Codex thread, on an `app-server` process of its own: what Codex says goes to the client as
//! `session/update`s, a turn is `turn/start` until `turn/completed`, and Codex's approvals and forms go to the client
//! as requests.

use super::Reader;
use super::config::{self, Config};
use super::input;
use super::question;
use super::skills::{self, Skill};
use crate::acp::{AUTH_REQUIRED, Acp, Incoming, Request};
use crate::events::{Event, ToolCall, ToolContent, TurnEnd, TurnOutcome};
use crate::native::serve::{Client, INTERNAL_ERROR, INVALID_PARAMS, RpcError};
use crate::native::to_acp;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, mpsc, oneshot};

/// A `session/cancel` this soon before its `session/prompt` was meant for it: the two cross on their way in.
const CANCEL_CROSSING: Duration = Duration::from_secs(1);

/// How often a running command's output goes to the client again (ACP resends the whole of it each time).
const OUTPUT_EVERY: Duration = Duration::from_millis(250);

/// How the session's thread opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start<'a> {
    New,
    Resume(&'a str),
    Fork(&'a str),
}

impl Start<'_> {
    fn method(self) -> &'static str {
        match self {
            Self::New => "thread/start",
            Self::Resume(_) => "thread/resume",
            Self::Fork(_) => "thread/fork",
        }
    }
}

/// How the turn a prompt waits for ended.
enum Ended {
    Turn(TurnEnd),
    Exited(String),
}

pub struct Session {
    /// The thread's id, which is the ACP session's.
    pub id: String,
    cwd: String,
    /// The skills Codex has on, listed as `/` commands.
    skills: Mutex<Vec<Skill>>,
    /// Held while the skills are listed again, so an older answer never replaces a newer one.
    relisting: Mutex<()>,
    acp: Arc<Acp>,
    client: Arc<Client>,
    config: Mutex<Config>,
    /// What `turn/start` sends again after the client changed it (`None`: Codex's own).
    changed: Mutex<Changes>,
    /// The running turn's id.
    turn: Mutex<Option<String>>,
    waiting: Mutex<Option<oneshot::Sender<Ended>>>,
    cancelled: AtomicBool,
    /// When a cancel came with no turn running: the prompt it crossed with answers `cancelled`.
    early_cancel: Mutex<Option<Instant>>,
    /// The thread's token totals so far (`thread/tokenUsage/updated`), which a turn's usage is measured from.
    totals: Mutex<Value>,
    /// Each running command's output so far, and when the client last got it.
    output: Mutex<HashMap<String, (String, Option<Instant>)>>,
    ended: AtomicBool,
}

/// Settings the client changed since the last turn.
#[derive(Default)]
struct Changes {
    /// What puts the thread in the mode the client picked (`Config::switch`).
    mode: Option<Value>,
    model: Option<String>,
    effort: Option<String>,
}

impl Changes {
    /// Takes back `unsent` changes for the next turn, where the client hasn't made newer ones meanwhile.
    fn keep_newer(&mut self, unsent: Self) {
        self.mode = self.mode.take().or(unsent.mode);
        self.model = self.model.take().or(unsent.model);
        self.effort = self.effort.take().or(unsent.effort);
    }
}

impl Session {
    /// Starts `bin app-server` in `params.cwd` and opens the thread; `history` gets the thread's past turns, as
    /// `session/load` replays them.
    pub async fn start(
        client: Arc<Client>,
        bin: &Path,
        start: Start<'_>,
        params: &Value,
        history: bool,
    ) -> Result<Arc<Self>, RpcError> {
        let cwd = params["cwd"].as_str().ok_or_else(|| RpcError::new(INVALID_PARAMS, "no cwd"))?;
        let command = format!("{} app-server", crate::shell::quote(&bin.to_string_lossy()));
        let (acp, inbox) = Acp::spawn(&command, cwd, &[])?;
        let opened = async {
            let info = json!({"name": "codync", "title": "Codync", "version": env!("CARGO_PKG_VERSION")});
            acp.request("initialize", json!({"clientInfo": info})).await?;
            acp.notify("initialized", json!({})).await?;
            let opened = acp.request(start.method(), thread_params(start, params, history)).await?;
            let (models, skills) =
                tokio::join!(acp.request("model/list", json!({})), acp.request("skills/list", json!({"cwds": [cwd]})));
            // A Codex without `skills/list` goes on with `/compact` alone.
            let skills = skills.unwrap_or_else(|e| {
                tracing::warn!(target: "agent", error = format!("{e:#}"), "listing Codex's skills");
                Value::Null
            });
            anyhow::Ok((opened, models.map(|m| m["data"].clone()).unwrap_or_default(), skills))
        }
        .await;
        let (opened, models, skills) = match opened {
            Ok(opened) => opened,
            Err(e) => {
                acp.kill_nested().await;
                return Err(start_error(start, &e));
            }
        };
        let id = opened["thread"]["id"].as_str().unwrap_or_default().to_owned();
        let session = Arc::new(Self {
            id,
            cwd: cwd.to_owned(),
            skills: Mutex::new(skills::from_list(&skills)),
            relisting: Mutex::default(),
            acp,
            client,
            config: Mutex::new(Config::new(&opened, models.as_array().cloned().unwrap_or_default())),
            changed: Mutex::default(),
            turn: Mutex::default(),
            waiting: Mutex::default(),
            cancelled: AtomicBool::new(false),
            early_cancel: Mutex::default(),
            totals: Mutex::default(),
            output: Mutex::default(),
            ended: AtomicBool::new(false),
        });
        let mut reader = Reader::new();
        reader.read(json!({"id": 0, "result": opened}));
        if history {
            session.replay(&mut reader, &opened["thread"]).await;
        }
        tokio::spawn(session.clone().pump(reader, inbox));
        Ok(session)
    }

    /// Sends the `/` commands, once the client has the session's answer.
    pub async fn announce(&self) {
        let commands = skills::commands(&self.skills.lock().await);
        if let Some(update) = to_acp::update(&commands) {
            self.send(update).await;
        }
    }

    /// Codex's skills changed on disk (`skills/changed`): the client gets the new list.
    async fn relist_skills(&self) {
        let _one_at_a_time = self.relisting.lock().await;
        let listed = match self.acp.request("skills/list", json!({"cwds": [self.cwd], "forceReload": true})).await {
            Ok(listed) => skills::from_list(&listed),
            Err(e) => {
                tracing::warn!(target: "agent", error = format!("{e:#}"), "listing Codex's changed skills");
                return;
            }
        };
        let changed = {
            let mut skills = self.skills.lock().await;
            let changed = *skills != listed;
            *skills = listed;
            changed
        };
        if changed {
            self.announce().await;
        }
    }

    /// `prompt` as Codex's input, with the skill it opens with.
    async fn input(&self, prompt: &Value) -> Value {
        let mut input = input::user_input(prompt);
        if let (Some(items), Some(skill)) = (input.as_array_mut(), skills::picked(prompt, &self.skills.lock().await)) {
            items.push(skill);
        }
        input
    }

    async fn send(&self, update: Value) {
        if let Err(e) = self.client.update(&self.id, update).await {
            tracing::debug!(target: "agent", error = format!("{e:#}"), "sending the client an update");
        }
    }

    /// The `modes` and `configOptions` a session's answer carries, with its id.
    pub async fn fields(&self) -> Value {
        let mut fields = self.config.lock().await.session_fields();
        fields["sessionId"] = self.id.clone().into();
        fields
    }

    /// The thread's saved turns as updates, read as the items they ended with.
    async fn replay(&self, reader: &mut Reader, thread: &Value) {
        for turn in thread["turns"].as_array().into_iter().flatten() {
            for item in turn["items"].as_array().into_iter().flatten() {
                // Started then completed, so a tool call is announced before its result.
                for method in ["item/started", "item/completed"] {
                    let line = json!({"method": method, "params": {"threadId": self.id, "item": item}});
                    for event in reader.read(line).events {
                        if let Some(update) = to_acp::update(&event) {
                            self.send(update).await;
                        }
                    }
                }
            }
        }
    }

    /// Runs one turn on `prompt` and answers as `session/prompt` does; `/compact` compacts the thread instead.
    pub async fn prompt(&self, prompt: &Value) -> Result<Value, RpcError> {
        if self.ended.load(Ordering::Acquire) {
            return Err(RpcError::new(INTERNAL_ERROR, "The Codex session has ended"));
        }
        if self.early_cancel.lock().await.take().is_some_and(|at| at.elapsed() < CANCEL_CROSSING) {
            return Ok(json!({"stopReason": "cancelled"}));
        }
        let (tx, rx) = oneshot::channel();
        self.cancelled.store(false, Ordering::Release);
        *self.waiting.lock().await = Some(tx);
        let before = self.totals.lock().await.clone();
        #[cfg(unix)]
        let commands_before = self.command_sessions().await;
        let started = if input::is_compact(prompt) {
            self.acp.request("thread/compact/start", json!({"threadId": self.id})).await
        } else {
            let sent = std::mem::take(&mut *self.changed.lock().await);
            let started = self.acp.request("turn/start", self.turn_params(&self.input(prompt).await, &sent)).await;
            if started.is_err() {
                // Codex took none of it: the next turn sends it again, unless the client has changed it since.
                self.changed.lock().await.keep_newer(sent);
            }
            started
        };
        if let Err(e) = started {
            self.waiting.lock().await.take();
            return Err(rpc_error(&e));
        }
        let ended = rx.await;
        self.turn.lock().await.take();
        #[cfg(unix)]
        if self.cancelled.load(Ordering::Acquire)
            && let Some(kept) = &commands_before
        {
            self.end_stopped_commands(kept).await;
        }
        match ended {
            Ok(Ended::Turn(end)) => {
                let usage = turn_usage(&before, &*self.totals.lock().await);
                self.answer(&end).map(|mut answer| {
                    if let Some(usage) = usage {
                        answer["usage"] = usage;
                    }
                    answer
                })
            }
            Ok(Ended::Exited(why)) => Err(RpcError::new(INTERNAL_ERROR, format!("The Codex session has ended: {why}"))),
            Err(_) => Err(RpcError::new(INTERNAL_ERROR, "The Codex session has ended")),
        }
    }

    /// `turn/start`'s params, with what the client `changed` since the last turn (Codex keeps it for later turns).
    fn turn_params(&self, input: &Value, changed: &Changes) -> Value {
        let mut params = json!({"threadId": self.id, "input": input});
        for (key, value) in changed.mode.as_ref().and_then(Value::as_object).into_iter().flatten() {
            params[key] = value.clone();
        }
        if let Some(model) = &changed.model {
            params["model"] = model.as_str().into();
        }
        if let Some(effort) = &changed.effort {
            params["effort"] = effort.as_str().into();
        }
        params
    }

    fn answer(&self, end: &TurnEnd) -> Result<Value, RpcError> {
        let reason = |r: &str| Ok(json!({"stopReason": r}));
        if self.cancelled.load(Ordering::Acquire) {
            return reason("cancelled");
        }
        match end.outcome {
            TurnOutcome::Completed => reason("end_turn"),
            TurnOutcome::Interrupted => reason("cancelled"),
            TurnOutcome::Failed => {
                let message = end.error.clone().unwrap_or_else(|| "Codex couldn't finish the turn".to_owned());
                Err(match end.category.as_deref() {
                    Some("unauthorized") => {
                        RpcError { code: AUTH_REQUIRED, message, data: Some(json!({"errorKind": "unauthorized"})) }
                    }
                    Some(category) => RpcError::kind(category, message),
                    None => RpcError::new(INTERNAL_ERROR, message),
                })
            }
        }
    }

    /// Adds `prompt` to the running turn (`turn/steer`); with none running it waits for a prompt.
    pub async fn steer(&self, prompt: &Value) -> Result<Value, RpcError> {
        let Some(turn) = self.turn.lock().await.clone() else { return Ok(json!({"outcome": "promptRequired"})) };
        let params = json!({"threadId": self.id, "expectedTurnId": turn, "input": self.input(prompt).await});
        match self.acp.request("turn/steer", params).await {
            Ok(_) => Ok(json!({"outcome": "injected"})),
            Err(e) => {
                tracing::debug!(target: "agent", error = format!("{e:#}"), "steering Codex; the turn ended meanwhile");
                Ok(json!({"outcome": "promptRequired"}))
            }
        }
    }

    /// Stops the running turn, which then answers `cancelled`; a turn still starting stops once Codex says it started
    /// (`turn/started`: before it Codex answers `turn/interrupt` "no active turn"), and with none running the prompt it
    /// crossed with answers `cancelled`.
    pub async fn cancel(&self) {
        if self.waiting.lock().await.is_none() {
            *self.early_cancel.lock().await = Some(Instant::now());
            return;
        }
        self.cancelled.store(true, Ordering::Release);
        let turn = self.turn.lock().await.clone();
        if let Some(turn) = turn {
            self.interrupt(&turn).await;
        }
    }

    async fn interrupt(&self, turn: &str) {
        if let Err(e) = self.acp.request("turn/interrupt", json!({"threadId": self.id, "turnId": turn})).await {
            tracing::debug!(target: "agent", error = format!("{e:#}"), "interrupting Codex");
        }
    }

    /// The sessions Codex's commands run in, so a stop ends only those its turn starts after; `None` when they can't
    /// be listed, and a stop then ends none.
    #[cfg(unix)]
    async fn command_sessions(&self) -> Option<Vec<libc::pid_t>> {
        let listed = crate::process::sessions_under(self.acp.pid()?).await;
        listed
            .inspect_err(|e| tracing::debug!(target: "agent", error = format!("{e:#}"), "listing Codex's commands"))
            .ok()
    }

    /// Ends the commands a stopped turn left running, but those running before it (`kept`): Codex ends the turn but
    /// not its command (openai/codex#42717).
    #[cfg(unix)]
    async fn end_stopped_commands(&self, kept: &[libc::pid_t]) {
        if let Some(pid) = self.acp.pid()
            && let Err(e) = crate::process::end_sessions_under(pid, kept).await
        {
            tracing::debug!(target: "agent", error = format!("{e:#}"), "ending a stopped Codex turn's commands");
        }
    }

    pub async fn set_mode(&self, mode: &str) -> Result<(), RpcError> {
        let params = self.config.lock().await.switch(mode);
        let params = params.ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("no mode {mode}")))?;
        self.changed.lock().await.mode = Some(params);
        self.client.update(&self.id, json!({"sessionUpdate": "current_mode_update", "currentModeId": mode})).await?;
        Ok(())
    }

    pub async fn set_model(&self, model: &str) -> Result<(), RpcError> {
        let Some(known) = self.config.lock().await.knows(model) else {
            return Err(RpcError::kind("model_not_found", format!("Codex has no model {model}")));
        };
        let mut config = self.config.lock().await;
        config.model.clone_from(&known);
        config.effort = None;
        self.changed.lock().await.model = Some(known);
        Ok(())
    }

    pub async fn set_option(&self, id: &str, value: &Value) -> Result<Value, RpcError> {
        let text = value.as_str().unwrap_or_default();
        match id {
            config::MODE => self.set_mode(text).await?,
            config::MODEL => self.set_model(text).await?,
            config::EFFORT => {
                if !self.config.lock().await.takes_effort(text) {
                    return Err(RpcError::new(INVALID_PARAMS, format!("the model takes no effort {text}")));
                }
                self.config.lock().await.effort = Some(text.to_owned());
                self.changed.lock().await.effort = Some(text.to_owned());
            }
            other => return Err(RpcError::new(INVALID_PARAMS, format!("no option {other}"))),
        }
        Ok(json!({"configOptions": self.config.lock().await.options()}))
    }

    /// Takes the thread out of Codex's history (`session/delete`).
    pub async fn archive(&self) -> Result<(), RpcError> {
        self.acp.request("thread/archive", json!({"threadId": self.id})).await.map_err(|e| rpc_error(&e))?;
        Ok(())
    }

    pub async fn stop(&self) {
        self.acp.kill_nested().await;
    }

    async fn pump(self: Arc<Self>, mut reader: Reader, mut inbox: mpsc::UnboundedReceiver<Incoming>) {
        while let Some(incoming) = inbox.recv().await {
            match incoming {
                Incoming::Notification { method, .. } if method == "skills/changed" => {
                    let session = self.clone();
                    tokio::spawn(async move { session.relist_skills().await });
                }
                Incoming::Notification { method, params } => {
                    if let Some(turn) = self.started(&method, &params).await {
                        // A cancel that came while the turn was starting stops it now.
                        let session = self.clone();
                        tokio::spawn(async move { session.interrupt(&turn).await });
                    }
                    self.said(&mut reader, json!({"method": method, "params": params})).await;
                }
                Incoming::Request(request) => {
                    tokio::spawn(self.clone().asked(request));
                }
                Incoming::Update(_) => {}
                Incoming::Closed { stderr_tail } => {
                    self.ended.store(true, Ordering::Release);
                    if let Some(waiting) = self.waiting.lock().await.take() {
                        let _ = waiting.send(Ended::Exited(stderr_tail));
                    }
                }
            }
        }
    }

    /// Notes the turn `turn/started` names as the running one; its id when a cancel waits to stop it.
    async fn started(&self, method: &str, params: &Value) -> Option<String> {
        let turn =
            params["turn"]["id"].as_str().filter(|_| method == "turn/started" && params["threadId"] == *self.id)?;
        *self.turn.lock().await = Some(turn.to_owned());
        self.cancelled.load(Ordering::Acquire).then(|| turn.to_owned())
    }

    async fn said(&self, reader: &mut Reader, line: Value) {
        if line["method"] == "thread/tokenUsage/updated" {
            *self.totals.lock().await = line["params"]["tokenUsage"]["total"].clone();
        }
        for event in reader.read(line).events {
            match event {
                Event::TurnEnded(end) => {
                    if let Some(waiting) = self.waiting.lock().await.take() {
                        let _ = waiting.send(Ended::Turn(end));
                    }
                }
                Event::Model { model } => self.config.lock().await.model = model,
                // The client's own message, which it already has; a replay sends it.
                Event::UserText { .. } => {}
                Event::ToolOutput { id, delta } => self.printed(id, &delta).await,
                event => {
                    if let Event::ToolUpdated(call) = &event
                        && call.status.as_deref().is_some_and(|s| s != "in_progress")
                    {
                        self.output.lock().await.remove(&call.id);
                    }
                    if let Some(update) = to_acp::update(&event) {
                        self.send(update).await;
                    }
                }
            }
        }
    }

    /// A running command printed `delta`: the client gets all it printed so far, at most every [`OUTPUT_EVERY`] (the
    /// finished item carries the whole output anyway).
    async fn printed(&self, id: String, delta: &str) {
        let text = {
            let mut output = self.output.lock().await;
            let (text, sent) = output.entry(id.clone()).or_default();
            text.push_str(delta);
            if sent.is_some_and(|at| at.elapsed() < OUTPUT_EVERY) {
                return;
            }
            *sent = Some(Instant::now());
            text.clone()
        };
        let call = ToolCall { id, content: Some(vec![ToolContent::Text(text)]), ..ToolCall::default() };
        if let Some(update) = to_acp::update(&Event::ToolUpdated(Box::new(call))) {
            self.send(update).await;
        }
    }

    /// One of Codex's requests, answered from the client; anything unknown is left to answer itself.
    async fn asked(self: Arc<Self>, request: Request) {
        let params = request.params().clone();
        let answer = match request.method() {
            "item/commandExecution/requestApproval" => {
                let picked = self.permission(&params, "execute", &params["command"]).await;
                json!({"decision": decision(picked.as_deref())})
            }
            "item/fileChange/requestApproval" => {
                let picked = self.permission(&params, "edit", &params["reason"]).await;
                json!({"decision": decision(picked.as_deref())})
            }
            "item/permissions/requestApproval" => {
                let picked = self.permission(&params, "other", &params["reason"]).await;
                match picked.as_deref() {
                    Some("allow-once") => json!({"permissions": params["permissions"], "scope": "turn"}),
                    Some("allow-always") => json!({"permissions": params["permissions"], "scope": "session"}),
                    _ => json!({"permissions": {}}),
                }
            }
            "mcpServer/elicitation/request" => self.elicitation(&params).await,
            "item/tool/requestUserInput" => self.user_input(&params).await,
            _ => return,
        };
        if let Err(e) = request.respond(answer).await {
            tracing::debug!(target: "agent", error = format!("{e:#}"), "answering Codex");
        }
    }

    /// An approval as `session/request_permission` on its item's tool call; the option picked, `None` if cancelled.
    async fn permission(&self, params: &Value, kind: &str, title: &Value) -> Option<String> {
        let mut raw = Map::new();
        for key in ["command", "cwd", "reason", "permissions", "grantRoot"] {
            if !params[key].is_null() {
                raw.insert(key.to_owned(), params[key].clone());
            }
        }
        self.ask_permission(&params["itemId"], kind, title.as_str().unwrap_or(kind), Value::Object(raw), true).await
    }

    /// Codex's approval of an MCP tool call (an empty form marked `codex_approval_kind: mcp_tool_call`) as
    /// `session/request_permission`, its answer as Codex's elicitation reply: once, for the session where Codex offers
    /// it, refused, or cancelled.
    async fn tool_approval(&self, params: &Value) -> Value {
        static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let meta = &params["_meta"];
        // Titled as other agents title an MCP call, so a plan thread's gate knows Codync's own tools.
        let tool = meta["tool_name"].as_str().unwrap_or("a tool");
        let title = format!("{tool} ({} MCP Server)", params["serverName"].as_str().unwrap_or("an"));
        let id = format!("codex-mcp-approval-{}", ASKED.fetch_add(1, Ordering::Relaxed));
        let raw = json!({"server": params["serverName"], "tool": meta["tool_name"], "arguments": meta["tool_params"],
            "message": params["message"]});
        let picked = self.ask_permission(&id.into(), "other", &title, raw, offers_session(meta)).await;
        tool_approval_reply(picked.as_deref(), meta)
    }

    /// Asks the client about one tool call, with "for this session" where `session` offers it: the option picked, `None`
    /// if cancelled.
    async fn ask_permission(&self, id: &Value, kind: &str, title: &str, raw: Value, session: bool) -> Option<String> {
        let tool_call = json!({"toolCallId": id, "title": title, "kind": kind, "status": "pending", "rawInput": raw});
        let option = |id: &str, name: &str, kind: &str| json!({"optionId": id, "name": name, "kind": kind});
        let mut options = vec![option("allow-once", "Yes", "allow_once")];
        if session {
            options.push(option("allow-always", "Yes, for this session", "allow_always"));
        }
        options.push(option("reject", "No", "reject_once"));
        let ask = json!({"sessionId": self.id, "toolCall": tool_call, "options": options});
        match self.client.request("session/request_permission", ask).await {
            Ok(answer) if answer["outcome"]["outcome"] == "selected" => {
                answer["outcome"]["optionId"].as_str().map(str::to_owned)
            }
            _ => None,
        }
    }

    /// An MCP server's form as `elicitation/create`, Codex's approval of an MCP tool call as a permission card; any
    /// other kind is declined.
    async fn elicitation(&self, params: &Value) -> Value {
        if params["mode"] != "form" || !params["requestedSchema"].is_object() {
            return json!({"action": "decline"});
        }
        if is_tool_approval(params) {
            return self.tool_approval(params).await;
        }
        self.form(&params["message"], &params["requestedSchema"]).await
    }

    /// Asks the client to fill a form (`elicitation/create`): its `{action, content}`, `cancel` when it can't.
    async fn form(&self, message: &Value, schema: &Value) -> Value {
        let ask = json!({"sessionId": self.id, "mode": "form", "message": message, "requestedSchema": schema});
        match self.client.request("elicitation/create", ask).await {
            Ok(answer) => json!({"action": answer["action"], "content": answer["content"]}),
            Err(e) => {
                tracing::debug!(target: "agent", error = format!("{e:#}"), "asking the client to fill a form");
                json!({"action": "cancel"})
            }
        }
    }

    /// Codex's own questions (`request_user_input`), each put to the user as a form (`question::answers`).
    async fn user_input(&self, params: &Value) -> Value {
        question::answers(params, |message, schema| async move { self.form(&message, &schema).await }).await
    }
}

/// Whether an MCP elicitation is Codex's own approval of a tool call: marked so, with nothing to fill in.
fn is_tool_approval(params: &Value) -> bool {
    params["_meta"]["codex_approval_kind"] == "mcp_tool_call"
        && params["requestedSchema"]["properties"].as_object().is_none_or(Map::is_empty)
}

/// Whether Codex's MCP tool approval offers to remember the answer for the session (its `persist`).
fn offers_session(meta: &Value) -> bool {
    let persist = &meta["persist"];
    persist == "session" || persist.as_array().is_some_and(|p| p.iter().any(|m| m == "session"))
}

/// Codex's reply to its MCP tool approval for the option picked: "for this session" only where its `persist` offers
/// it (else once); a refusal declines, a cancelled card cancels.
fn tool_approval_reply(picked: Option<&str>, meta: &Value) -> Value {
    match picked {
        Some("allow-always") if offers_session(meta) => {
            json!({"action": "accept", "content": null, "_meta": {"persist": "session"}})
        }
        Some("allow-once" | "allow-always") => json!({"action": "accept", "content": null, "_meta": null}),
        Some(_) => json!({"action": "decline", "content": null, "_meta": null}),
        None => json!({"action": "cancel", "content": null, "_meta": null}),
    }
}

/// Codex's decision for the option picked: a refusal goes on with the turn, a cancelled card ends it.
fn decision(picked: Option<&str>) -> &'static str {
    match picked {
        Some("allow-once") => "accept",
        Some("allow-always") => "acceptForSession",
        Some(_) => "decline",
        None => "cancel",
    }
}

/// `thread/start`, `thread/resume` or `thread/fork`'s params: the folder, and Codync's MCP servers and `CODEX_CONFIG`
/// (a plan thread's read-only sandbox) as config. No approval preset: the thread opens in the one Codex's own config
/// gives it, and the client switches it to the mode it wants (`session/set_mode`).
fn thread_params(start: Start<'_>, params: &Value, history: bool) -> Value {
    let mut config = codex_config();
    for (name, server) in input::mcp_servers(&params["mcpServers"]) {
        config.insert(format!("mcp_servers.{name}"), server);
    }
    let mut out = json!({"cwd": params["cwd"], "config": config});
    // Inside the app's sandbox Codex runs none of its own (Seatbelt can't nest).
    if crate::footprint::outer_sandbox() && !config.contains_key("sandbox_mode") {
        out["sandbox"] = "danger-full-access".into();
    }
    match start {
        Start::New => {}
        Start::Resume(id) => {
            out["threadId"] = id.into();
            out["excludeTurns"] = (!history).into();
        }
        Start::Fork(id) => {
            out["threadId"] = id.into();
            out["excludeTurns"] = true.into();
        }
    }
    out
}

/// The config the client gave this adapter in `CODEX_CONFIG` (a JSON object), as `config` overrides.
fn codex_config() -> Map<String, Value> {
    let config = std::env::var(super::CODEX_CONFIG).ok().and_then(|c| serde_json::from_str::<Value>(&c).ok());
    match config {
        Some(Value::Object(config)) => config,
        _ => Map::new(),
    }
}

/// Why the thread didn't open: one Codex doesn't have is ACP's resource-not-found.
fn start_error(start: Start<'_>, e: &anyhow::Error) -> RpcError {
    let message = format!("{e:#}");
    if let Start::Resume(id) | Start::Fork(id) = start
        && message.contains("no rollout found")
    {
        return RpcError::new(-32002, format!("No Codex session {id}"));
    }
    RpcError::new(INTERNAL_ERROR, format!("Codex didn't start: {message}"))
}

/// Codex's error answer as this adapter's, its category kept.
fn rpc_error(e: &anyhow::Error) -> RpcError {
    match e.downcast_ref::<crate::acp::RpcError>() {
        Some(r) => RpcError {
            code: r.code,
            message: r.message.clone(),
            data: r.kind.as_ref().map(|kind| json!({"errorKind": kind})),
        },
        None => RpcError::new(INTERNAL_ERROR, format!("{e:#}")),
    }
}

/// The tokens a turn used, from the thread's totals before it and after it, as ACP's `usage`. Codex counts what it
/// read from and wrote to the cache within `inputTokens` (unverified for the writes by a run, as for the reads by its
/// `TokenUsage` docs), so both come out of it.
fn turn_usage(before: &Value, after: &Value) -> Option<Value> {
    if !after.is_object() {
        return None;
    }
    let used = |key: &str| after[key].as_u64().unwrap_or(0).saturating_sub(before[key].as_u64().unwrap_or(0));
    let (cached, written) = (used("cachedInputTokens"), used("cacheWriteInputTokens"));
    Some(json!({
        "inputTokens": used("inputTokens").saturating_sub(cached + written),
        "cachedReadTokens": cached,
        "cachedWriteTokens": written,
        "outputTokens": used("outputTokens"),
        "thoughtTokens": used("reasoningOutputTokens"),
        "totalTokens": used("totalTokens"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turns_usage_is_what_the_threads_totals_grew_by() {
        let before = json!({"inputTokens": 100, "cachedInputTokens": 60, "outputTokens": 10,
            "reasoningOutputTokens": 4, "totalTokens": 110});
        let after = json!({"inputTokens": 250, "cachedInputTokens": 160, "cacheWriteInputTokens": 30,
            "outputTokens": 30, "reasoningOutputTokens": 9, "totalTokens": 280});
        assert_eq!(
            turn_usage(&before, &after),
            Some(json!({"inputTokens": 20, "cachedReadTokens": 100, "cachedWriteTokens": 30, "outputTokens": 20,
                "thoughtTokens": 5, "totalTokens": 170}))
        );
        assert_eq!(turn_usage(&Value::Null, &Value::Null), None);
    }

    #[test]
    fn a_thread_gets_codyncs_servers_and_opens_in_codexs_own_preset() {
        let params = json!({"cwd": "/w", "mcpServers": [{"name": "chat", "command": "/bin/codync", "args": ["mcp"], "env": []}]});
        for start in [Start::New, Start::Resume("t1"), Start::Fork("t1")] {
            let opened = thread_params(start, &params, true);
            assert_eq!(opened["config"]["mcp_servers.chat"]["command"], "/bin/codync");
            for picked_by_codync in ["approvalPolicy", "approvalsReviewer", "sandbox"] {
                assert!(opened.get(picked_by_codync).is_none(), "{start:?} sets {picked_by_codync}");
            }
        }
        let resumed = thread_params(Start::Resume("t1"), &params, true);
        assert_eq!((resumed["threadId"].as_str(), resumed["excludeTurns"].as_bool()), (Some("t1"), Some(false)));
    }

    #[tokio::test]
    async fn a_connector_budget_reaches_codex_under_the_renamed_server_on_start_resume_and_fork() {
        use crate::{mcp_names, mcp_timeout};

        let dir = std::env::temp_dir().join(format!("codync-server-budget-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "[mcp_servers.ops]\ncommand = 'owned-by-codex'\n").unwrap();
        let cwd = dir.to_string_lossy();
        let mut servers = json!([
            {"name":"ops", "command":"/bin/codync", "args":["mcp","remote","--connector","ops"],
                "env":[{"name":"CODYNC_HOME","value":"/data"}], "_meta":{(mcp_timeout::META_KEY):600,"other":true}},
            {"name":"plain", "command":"/bin/codync", "args":["mcp"], "env":[]},
        ]);
        mcp_names::avoid_clashes(mcp_names::Agent::Codex, &mut servers, &cwd, Some(dir.clone()), "codync").await;
        assert_eq!(servers[0]["_meta"]["other"], true);
        let params = json!({"cwd": cwd, "mcpServers": servers});
        assert_eq!(params["mcpServers"][0]["_meta"][mcp_timeout::META_KEY], 600);
        for start in [Start::New, Start::Resume("same-thread"), Start::Fork("same-thread")] {
            let config = &thread_params(start, &params, false)["config"];
            assert_eq!(
                config["mcp_servers.codync-ops"],
                json!({
                    "command":"/bin/codync", "args":["mcp","remote","--connector","ops"],
                    "env":{"CODYNC_HOME":"/data"}, "tool_timeout_sec":600,
                })
            );
            assert!(config.get("mcp_servers.ops").is_none());
            assert!(config["mcp_servers.plain"].get("tool_timeout_sec").is_none());
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn codexs_mcp_tool_approval_is_a_permission_card_and_only_its_offered_session_grant_is_kept() {
        let approval = json!({"mode": "form", "serverName": "chat", "message": "Allow save_plan?",
            "requestedSchema": {"type": "object", "properties": {}},
            "_meta": {"codex_approval_kind": "mcp_tool_call", "tool_name": "save_plan", "persist": ["session", "always"]}});
        assert!(is_tool_approval(&approval));
        let mut form = approval.clone();
        form["requestedSchema"]["properties"] = json!({"name": {"type": "string"}});
        assert!(!is_tool_approval(&form), "a form with a field is the server's own question");
        assert!(!is_tool_approval(&json!({"mode": "form", "requestedSchema": {"properties": {}}})));

        let meta = &approval["_meta"];
        assert_eq!(tool_approval_reply(Some("allow-once"), meta)["action"], "accept");
        assert_eq!(tool_approval_reply(Some("allow-always"), meta)["_meta"], json!({"persist": "session"}));
        assert_eq!(tool_approval_reply(Some("allow-always"), &json!({}))["_meta"], Value::Null, "not offered: once");
        assert!(offers_session(meta) && offers_session(&json!({"persist": "session"})));
        assert!(!offers_session(&json!({"persist": "always"})), "no card option it would quietly drop");
        assert_eq!(tool_approval_reply(Some("reject"), meta)["action"], "decline");
        assert_eq!(tool_approval_reply(None, meta)["action"], "cancel");
    }

    #[test]
    fn a_cancelled_card_cancels_and_a_refusal_declines() {
        assert_eq!(decision(Some("allow-always")), "acceptForSession");
        assert_eq!(decision(Some("reject")), "decline");
        assert_eq!(decision(None), "cancel");
    }

    #[test]
    fn a_turn_codex_refused_keeps_its_changes_for_the_next_unless_newer_ones_came() {
        let unsent = Changes {
            mode: Some(json!({"approvalPolicy": "never"})),
            model: Some("gpt-a".into()),
            effort: Some("low".into()),
        };
        let mut since = Changes { model: Some("gpt-b".into()), ..Changes::default() };
        since.keep_newer(unsent);
        assert_eq!(since.mode, Some(json!({"approvalPolicy": "never"})));
        assert_eq!(since.model.as_deref(), Some("gpt-b"), "the newer choice wins");
        assert_eq!(since.effort.as_deref(), Some("low"));
    }
}
