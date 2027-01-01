//! One ACP session on its own Claude Code process: what Claude Code writes goes to the client as `session/update`s
//! as it arrives, a turn is one user message and its `result`, and Claude Code's own questions (a permission, an MCP
//! server's form) go to the client as requests.

use super::config::{self, Config};
use super::launch::{self, Start};
use super::launch_files::{self, Files};
use super::process::{Out, Process, Refused};
use super::{Reader, tool_call};
use crate::acp::{AUTH_REQUIRED, NO_ANSWER};
use crate::events::{Event, Task, TaskChange, TaskEnd, TaskKind, ToolContent, TurnEnd, TurnOutcome};
use crate::native::serve::{Client, INTERNAL_ERROR, INVALID_PARAMS, RESOURCE_NOT_FOUND, RpcError};
use crate::native::to_acp;
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, mpsc, oneshot};

/// A `session/cancel` this soon before its `session/prompt` was meant for it: the two cross on their way in, since
/// each request runs on a task of its own.
const CANCEL_CROSSING: Duration = Duration::from_secs(1);

/// How long after a turn's end Claude Code has to begin the turn of its own it owes for background work that ended
/// unheard ([`Reader::take_unheard`]) before that turn counts as ended with nothing more to say: 30 s;
/// `CODYNC_CLAUDE_OWN_TURN_START_SECS` sets it for the end-to-end test.
fn own_turn_start() -> Duration {
    let secs = std::env::var("CODYNC_CLAUDE_OWN_TURN_START_SECS").ok().and_then(|s| s.parse().ok());
    Duration::from_secs(secs.unwrap_or(30))
}

/// How long a session that didn't start gets to say why before it counts as a plain failure.
const START_FAILURE_WAIT: Duration = Duration::from_secs(2);

/// What the client hears of what Claude Code does between its prompts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tasks {
    #[default]
    None,
    /// The work it runs in the background and the turns it begins by itself (`async_task_*`): a prompt ends with its
    /// own turn, and one of Claude Code's own that follows is a task of its own.
    OwnTurns,
    /// The same, but a prompt goes on with the turn Claude Code owes for work that ended unheard, and what a subagent
    /// it left running says is a turn of its own.
    All,
}

/// How the turn a prompt waits for ended.
enum Ended {
    Turn {
        end: TurnEnd,
        result: Value,
        cancelled: bool,
    },
    /// The client's cancel took the prompt's message off Claude Code's queue: no turn began, so no `result` comes.
    Dropped,
    Exited(String),
}

/// Where the session's turns stand.
#[derive(Default)]
struct Turn {
    /// The prompt waiting for its turn's end.
    waiting: Option<Waiting>,
    /// The last one whose wait ended, until the client has its answer ([`Waiting::answered`]).
    answering: Option<oneshot::Receiver<()>>,
    /// Messages sent (a prompt, steering) that Claude Code hasn't echoed yet: a `result` that comes before them ends
    /// a turn they aren't in yet, so the prompt waits on for the turn they start.
    unread: HashSet<String>,
    /// The client cancelled the running turn.
    cancelled: bool,
    /// When a cancel came with no turn running: the prompt it crossed with answers `cancelled`.
    early_cancel: Option<Instant>,
    /// A turn Claude Code began by itself (to answer what background work said), as a task's id.
    own: Option<String>,
    own_count: u64,
    /// That turn is owed, not begun yet: background work ended unheard as the turn before ended. The wait's number,
    /// so a later wait isn't ended by an earlier one's clock.
    owed: Option<u64>,
    waits: u64,
}

/// A prompt waiting for its turn's end.
struct Waiting {
    /// The prompt's message.
    message: String,
    /// It asks for a compaction Claude Code hasn't begun: a turn of its own that it owed goes first.
    compacts: bool,
    answer: oneshot::Sender<Ended>,
    /// Closes once the client has the prompt's answer.
    answered: oneshot::Receiver<()>,
}

/// A turn of Claude Code's own it owes ([`Turn::owe_own`]).
struct Owed {
    /// The wait's number ([`Turn::owed`]).
    wait: u64,
    /// The turn begun for it, as a task's id, unless a turn of its own already ran and goes on.
    began: Option<String>,
}

impl Turn {
    /// The prompt a `result` answers: once Claude Code has read every message sent for it, or at once when the client
    /// cancelled it (an interrupt during the `UserPromptSubmit` hooks drops the message unechoed, and the prompt would
    /// wait for an echo that never comes; the cancel's `cancel_queued` drops the rest). With whether it was cancelled.
    fn take_waiting(&mut self) -> Option<(oneshot::Sender<Ended>, bool)> {
        if !self.unread.is_empty() && !self.cancelled {
            return None;
        }
        let cancelled = self.cancelled;
        self.end_wait().map(|waiting| (waiting, cancelled))
    }

    /// The prompt to answer `cancelled` at once when an interrupt's answer (`interrupted`) lists its message under
    /// `cancelled`: Claude Code took it off its queue and began no turn for it, so no `result` would ever answer it.
    fn take_dequeued(&mut self, interrupted: &Value) -> Option<oneshot::Sender<Ended>> {
        let message = &self.waiting.as_ref()?.message;
        if !interrupted["cancelled"].as_array().is_some_and(|ids| ids.iter().any(|id| id == message.as_str())) {
            return None;
        }
        self.end_wait()
    }

    /// The wait ends: the next prompt starts from a clean state.
    fn end_wait(&mut self) -> Option<oneshot::Sender<Ended>> {
        self.unread.clear();
        self.cancelled = false;
        let waiting = self.waiting.take()?;
        self.answering = Some(waiting.answered);
        Some(waiting.answer)
    }

    /// A turn of Claude Code's own begins: its task's id.
    fn begin_own(&mut self) -> String {
        self.own_count += 1;
        let id = format!("claude-turn-{}", self.own_count);
        self.own = Some(id.clone());
        id
    }

    /// At a `result` [`take_waiting`](Self::take_waiting) left the prompt waiting at: the turn that ended was one Claude
    /// Code began by itself as the prompt was sent, when its words passed for the prompt's answer. Its task's id, unless
    /// it was told as it began.
    fn untold_own(&mut self) -> Option<String> {
        let unread = self.waiting.as_ref().is_some_and(|w| self.unread.contains(&w.message));
        (unread && self.own.is_none()).then(|| self.begin_own())
    }

    /// The turn of its own Claude Code owes for background work that ended unheard: the one that ran goes on, or a
    /// new one begins.
    fn owe_own(&mut self) -> Owed {
        self.waits += 1;
        self.owed = Some(self.waits);
        let began = if self.own.is_some() { None } else { Some(self.begin_own()) };
        Owed { wait: self.waits, began }
    }
}

pub struct Session {
    pub id: String,
    process: Arc<Process>,
    client: Arc<Client>,
    config: Mutex<Config>,
    turn: Mutex<Turn>,
    tasks: Tasks,
    /// The `/` commands, sent once the client has the session's id.
    commands: Value,
    /// Claude Code exited: the session can't take another turn.
    ended: AtomicBool,
}

impl Session {
    /// Starts Claude Code on session `id` in `params.cwd` and reads what it says from then on.
    pub async fn start(
        client: Arc<Client>,
        bin: &Path,
        id: &str,
        start: Start<'_>,
        params: &Value,
        tasks: Tasks,
    ) -> Result<Arc<Self>, RpcError> {
        let cwd = params["cwd"].as_str().map(PathBuf::from).ok_or_else(|| RpcError::new(INVALID_PARAMS, "no cwd"))?;
        let env = launch::env(params);
        let bypass = bypass_allowed(&env);
        let mut args = launch::args(id, start, params, bypass);
        launch::add_schema(&mut args, bin, params);
        let (files, named) = Files::write(&launch_files::dir(), id, &launch::files(params, bypass))
            .map_err(|e| RpcError::kind("launch_files", format!("Claude Code didn't start: {e:#}")))?;
        args.extend(named);
        let (process, mut rx) = Process::spawn(bin, &args, files, &env, &cwd).map_err(not_started)?;
        let init = match process.control(json!({"subtype": "initialize"})).await {
            Ok(init) => init,
            Err(e) => {
                let error = start_error(start, id, &e, &mut rx).await;
                process.stop().await;
                return Err(error);
            }
        };
        let session = Arc::new(Self {
            id: id.to_owned(),
            process,
            client,
            config: Mutex::new(Config::from_initialize(&init, bypass)),
            turn: Mutex::default(),
            tasks,
            commands: commands(&init),
            ended: AtomicBool::new(false),
        });
        let reader = super::prompt::resume_reader(id, &cwd).await;
        tokio::spawn(session.clone().pump(reader, rx));
        Ok(session)
    }

    /// The `modes` and `configOptions` a session's answer carries.
    pub async fn fields(&self) -> Value {
        self.config.lock().await.session_fields()
    }

    /// Sends the `/` commands, once the client has the session's answer.
    pub async fn announce(&self) {
        self.send(self.commands.clone()).await;
    }

    /// Sends the session's saved conversation as updates, as `session/load` does before it answers.
    pub async fn replay(&self, cwd: &Path) {
        let Some(path) = super::prompt::transcript(&self.id, cwd).await else { return };
        let Ok(text) = tokio::fs::read_to_string(&path).await else { return };
        let mut reader = Reader::new();
        for line in super::prompt::replay_lines(&text) {
            for event in reader.read(line).events {
                if let Some(update) = to_acp::update(&event) {
                    self.send(update).await;
                }
            }
        }
    }

    /// Runs one turn on `prompt` (ACP content blocks) and answers as `session/prompt` does. `answered` closes once that
    /// answer has gone to the client.
    pub async fn prompt(&self, prompt: &Value, answered: oneshot::Receiver<()>) -> Result<Value, RpcError> {
        if self.ended.load(Ordering::Acquire) {
            return Err(RpcError::new(INTERNAL_ERROR, "The Claude Code session has ended."));
        }
        let uuid = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        {
            // Held while the message is written: a cancel's interrupt, which waits for it, goes after the message.
            // Claude Code takes an interrupt that comes first as one with nothing to stop, then runs the whole turn.
            let mut turn = self.turn.lock().await;
            if turn.early_cancel.take().is_some_and(|at| at.elapsed() < CANCEL_CROSSING) {
                return Ok(json!({"stopReason": "cancelled"}));
            }
            let compacts = crate::compaction::asked(prompt);
            turn.waiting = Some(Waiting { message: uuid.clone(), compacts, answer: tx, answered });
            turn.cancelled = false;
            turn.unread.insert(uuid.clone());
            if let Err(e) = self.process.send_user(&uuid, super::prompt::content(prompt)).await {
                turn.end_wait();
                return Err(e.into());
            }
        }
        match rx.await {
            Ok(Ended::Turn { end, result, cancelled }) => answer(&end, &result, cancelled),
            Ok(Ended::Dropped) => Ok(json!({"stopReason": "cancelled"})),
            Ok(Ended::Exited(why)) => {
                Err(RpcError::new(INTERNAL_ERROR, format!("The Claude Code session has ended: {why}")))
            }
            Err(_) => Err(RpcError::new(INTERNAL_ERROR, "The Claude Code session has ended.")),
        }
    }

    /// Hands `prompt` to the running turn (`_session/steering`); with no turn running it is left for a prompt.
    pub async fn steer(&self, prompt: &Value) -> Result<Value, RpcError> {
        let uuid = uuid::Uuid::new_v4().to_string();
        {
            let mut turn = self.turn.lock().await;
            if turn.waiting.is_none() {
                return Ok(json!({"outcome": "promptRequired"}));
            }
            turn.unread.insert(uuid.clone());
        }
        if let Err(e) = self.process.send_user(&uuid, super::prompt::content(prompt)).await {
            self.turn.lock().await.unread.remove(&uuid);
            return Err(e.into());
        }
        Ok(json!({"outcome": "injected"}))
    }

    /// Stops the running turn, which then answers `cancelled`, or the one Claude Code began by itself; with none
    /// running, the prompt it crossed with.
    pub async fn cancel(&self) {
        {
            let mut turn = self.turn.lock().await;
            if turn.waiting.is_some() {
                turn.cancelled = true;
            } else if turn.own.is_none() {
                turn.early_cancel = Some(Instant::now());
                return;
            }
        }
        // `cancel_queued`: the messages queued behind the running one (steering) are cancelled with it, not run after
        // it. Claude Code without `interrupt_cancel_queued_v1` ignores it and runs them as a turn of its own.
        let interrupt = json!({"subtype": "interrupt", "cancel_queued": true});
        match self.process.control(interrupt).await {
            Ok(interrupted) => {
                if let Some(waiting) = self.turn.lock().await.take_dequeued(&interrupted) {
                    let _ = waiting.send(Ended::Dropped);
                }
            }
            Err(e) => tracing::debug!(target: "agent", error = format!("{e:#}"), "interrupting Claude Code"),
        }
    }

    /// Switches the permission mode.
    pub async fn set_mode(&self, mode: &str) -> Result<(), RpcError> {
        if !self.config.lock().await.modes().iter().any(|m| m["id"] == mode) {
            return Err(RpcError::new(INVALID_PARAMS, format!("no mode {mode}")));
        }
        self.process.control(json!({"subtype": "set_permission_mode", "mode": mode})).await?;
        self.config.lock().await.mode = mode.to_owned();
        self.client.update(&self.id, json!({"sessionUpdate": "current_mode_update", "currentModeId": mode})).await?;
        Ok(())
    }

    /// Sets one config option (`session/set_config_option`) and answers with all of them.
    pub async fn set_option(&self, id: &str, value: &Value) -> Result<Value, RpcError> {
        let text = value.as_str().unwrap_or_default();
        match id {
            config::MODE => self.set_mode(text).await?,
            config::MODEL => self.set_model(text).await?,
            config::EFFORT => {
                if !self.config.lock().await.takes_effort(text) {
                    return Err(RpcError::new(INVALID_PARAMS, format!("the model takes no effort {text}")));
                }
                self.flags(json!({"effortLevel": text})).await?;
                self.config.lock().await.effort = Some(text.to_owned());
            }
            config::FAST => {
                let on = value == true || text == "on";
                // Claude Code acts on `fastMode: true` only when its flag doesn't hold it already (2.1.325).
                if on {
                    self.flags(json!({"fastMode": false})).await?;
                }
                self.flags(json!({"fastMode": on})).await?;
                self.config.lock().await.fast = on;
            }
            other => return Err(RpcError::new(INVALID_PARAMS, format!("no option {other}"))),
        }
        Ok(json!({"configOptions": self.config.lock().await.options()}))
    }

    /// Switches the model (`session/set_model`, or the `model` option). One the list doesn't name is still Claude
    /// Code's to take: started on a full id (a settings file's `model: claude-fable-5-2`), it lists that id where the
    /// alias was, yet takes the alias (`fable`, #1407); the session then stands on the listed model it runs.
    pub async fn set_model(&self, model: &str) -> Result<(), RpcError> {
        let listed = self.config.lock().await.knows(model);
        let asked = listed.as_deref().unwrap_or(model);
        let answer = match self.process.control(json!({"subtype": "set_model", "model": asked})).await {
            Ok(answer) => answer,
            Err(e) if !e.is::<Refused>() => return Err(RpcError::kind(NO_ANSWER, format!("{e:#}"))),
            Err(_) if listed.is_none() => {
                return Err(RpcError::kind("model_not_found", format!("Claude Code has no model {model}")));
            }
            Err(e) => return Err(e.into()),
        };
        let mut config = self.config.lock().await;
        let runs = answer["model"].as_str().and_then(|m| config.knows(m));
        config.model = listed.or(runs).unwrap_or_else(|| model.to_owned());
        config.effort = None;
        Ok(())
    }

    async fn flags(&self, settings: Value) -> Result<(), RpcError> {
        self.process.control(json!({"subtype": "apply_flag_settings", "settings": settings})).await?;
        Ok(())
    }

    /// Ends the session's process.
    pub async fn stop(&self) {
        self.process.stop().await;
    }

    /// Reads what Claude Code says until it exits.
    async fn pump(self: Arc<Self>, mut reader: Reader, mut rx: mpsc::UnboundedReceiver<Out>) {
        while let Some(out) = rx.recv().await {
            match out {
                Out::Line(line) if line["type"] == "control_request" => {
                    tokio::spawn(self.clone().asked(line));
                }
                Out::Line(line) => self.said(&mut reader, line).await,
                Out::Exited { code, stderr } => {
                    self.ended.store(true, Ordering::Release);
                    self.lost(&mut reader).await;
                    let why = if stderr.is_empty() { format!("exit code {code:?}") } else { stderr };
                    let waiting = std::mem::take(&mut *self.turn.lock().await).waiting;
                    if let Some(waiting) = waiting {
                        let _ = waiting.answer.send(Ended::Exited(why));
                    }
                }
            }
        }
    }

    /// One line of Claude Code's stream: its updates to the client, its turn's end to the waiting prompt.
    async fn said(self: &Arc<Self>, reader: &mut Reader, line: Value) {
        if line["type"] == "user" && line["isReplay"] == true {
            if let Some(uuid) = line["uuid"].as_str() {
                self.turn.lock().await.unread.remove(uuid);
            }
            return;
        }
        // What a `/` command prints is no answer of the model's.
        if matches!(line["type"].as_str(), Some("assistant" | "stream_event")) && line["local_command_source"].is_null()
        {
            self.spoke(&line).await;
        }
        let mode = line["permissionMode"].as_str().map(str::to_owned);
        let record = reader.read(line);
        for event in record.events {
            match event {
                Event::TurnEnded(end) => self.turn_ended(end, &record.native, reader.take_unheard()).await,
                Event::Task(task) => self.report(task).await,
                event => {
                    if matches!(event, Event::Compaction(_))
                        && let Some(waiting) = &mut self.turn.lock().await.waiting
                    {
                        waiting.compacts = false;
                    }
                    if let Some(update) = to_acp::update(&event) {
                        self.send(update).await;
                    }
                }
            }
        }
        if let Some(mode) = mode {
            self.mode_changed(mode).await;
        }
    }

    /// `line` is a model's: with no prompt it can belong to, Claude Code began a turn by itself, reported as a task.
    async fn spoke(&self, line: &Value) {
        let subagent = !line["parent_tool_use_id"].is_null();
        // In a chat, what a subagent it left running says is no turn of Claude Code's own, whose end would never come.
        if subagent && self.tasks != Tasks::All {
            return;
        }
        let (id, answering) = {
            let mut turn = self.turn.lock().await;
            let prompted = turn.waiting.as_ref().is_some_and(|w| subagent || !w.compacts);
            if prompted || turn.own.is_some() {
                turn.owed = None;
                return;
            }
            (turn.begin_own(), turn.answering.take())
        };
        // The prompt before it is answered first: the client takes a turn that begins before that for a part of its own.
        if let Some(answered) = answering {
            let _ = answered.await;
        }
        self.task(id, own_turn_started()).await;
    }

    /// A turn's `result`: the waiting prompt's answer, once Claude Code has read every message sent for it. When
    /// background work ended that the model didn't hear of (`unheard`), Claude Code goes on with a turn of its own
    /// about it: that turn is announced before the answer (or the turn of its own that ended goes on), so the client
    /// takes it as part of this one and waits for its end (#774 follow-up: a "still running, will report" line taken
    /// as the report).
    async fn turn_ended(self: &Arc<Self>, end: TurnEnd, result: &Value, unheard: bool) {
        self.fast_mode_reported(result).await;
        let unheard_done = unheard && self.tasks == Tasks::All && end.outcome == TurnOutcome::Completed;
        let (waiting, untold, own, owed) = {
            let mut turn = self.turn.lock().await;
            let waiting = turn.take_waiting();
            let untold = turn.untold_own();
            let goes_on = unheard_done && waiting.as_ref().is_none_or(|(_, cancelled)| !cancelled);
            let (own, owed) = if goes_on { (None, Some(turn.owe_own())) } else { (turn.own.take(), None) };
            (waiting, untold, own, owed)
        };
        if let Some(id) = untold {
            self.task(id, own_turn_started()).await;
        }
        if let Some(id) = own {
            let ended = if end.outcome == TurnOutcome::Failed { TaskEnd::Failed } else { TaskEnd::Completed };
            // Why it failed, as a prompt's answer says it: the host moves to another agent on it.
            let error = answer(&end, result, false).err().map(|e| e.json());
            self.report(Task { id, change: TaskChange::Ended(ended), error }).await;
        }
        if let Some(owed) = owed {
            if let Some(id) = owed.began {
                self.task(id, own_turn_started()).await;
            }
            tokio::spawn(self.clone().owed_turn(owed.wait));
        }
        if let Some((waiting, cancelled)) = waiting {
            let _ = waiting.send(Ended::Turn { end, result: result.clone(), cancelled });
        }
    }

    /// Claude Code didn't begin the turn it owed within [`own_turn_start`]: it ends, with nothing more said.
    async fn owed_turn(self: Arc<Self>, wait: u64) {
        tokio::time::sleep(own_turn_start()).await;
        let id = {
            let mut turn = self.turn.lock().await;
            if turn.owed != Some(wait) {
                return;
            }
            turn.owed = None;
            turn.own.take()
        };
        if let Some(id) = id {
            tracing::debug!(target: "agent", "Claude Code didn't begin the turn it owed for background work");
            self.task(id, TaskChange::Ended(TaskEnd::Completed)).await;
        }
    }

    /// Claude Code exited: the tasks it ran, and a turn of its own, end with it.
    async fn lost(&self, reader: &mut Reader) {
        let own = {
            let mut turn = self.turn.lock().await;
            turn.owed = None;
            turn.own.take()
        };
        if let Some(id) = own {
            // Said, so a thread's own turn that ends with the process isn't read as one that failed without a reason.
            let error = Some(json!({"code": -32603, "message": "Claude Code exited"}));
            self.report(Task { id, change: TaskChange::Ended(TaskEnd::Failed), error }).await;
        }
        for id in reader.lose_running() {
            self.task(id, TaskChange::Ended(TaskEnd::Lost)).await;
        }
    }

    async fn task(&self, id: String, change: TaskChange) {
        self.report(Task { id, change, error: None }).await;
    }

    async fn report(&self, task: Task) {
        if self.tasks == Tasks::None {
            return;
        }
        if let Some(update) = to_acp::update(&Event::Task(task)) {
            self.send(update).await;
        }
    }

    /// A turn's `result` reports Fast mode's state; a change goes to the client.
    async fn fast_mode_reported(&self, result: &Value) {
        let options = {
            let mut config = self.config.lock().await;
            let before = config.clone();
            if let Some(state) = result["fast_mode_state"].as_str() {
                config.fast = state != "off";
            }
            config.fast_reason(result["fast_mode_disabled_reason"].as_str());
            (*config != before).then(|| config.options())
        };
        if let Some(options) = options {
            self.send(json!({"sessionUpdate": "config_option_update", "configOptions": options})).await;
        }
    }

    async fn mode_changed(&self, mode: String) {
        let changed = {
            let mut config = self.config.lock().await;
            (config.mode != mode).then(|| config.mode.clone_from(&mode)).is_some()
        };
        if changed {
            self.send(json!({"sessionUpdate": "current_mode_update", "currentModeId": mode})).await;
        }
    }

    async fn send(&self, update: Value) {
        if let Err(e) = self.client.update(&self.id, update).await {
            tracing::debug!(target: "agent", error = format!("{e:#}"), "sending the client an update");
        }
    }

    /// A question Claude Code asks on its control channel, answered from the client.
    async fn asked(self: Arc<Self>, line: Value) {
        let Some(request_id) = line["request_id"].as_str() else { return };
        let request = &line["request"];
        let answer = match request["subtype"].as_str() {
            Some("can_use_tool") => self.permission(request).await,
            Some("elicitation") => self.elicitation(request).await,
            // interface-text-ok: Claude Code reads it
            other => Err(format!("{} is not supported", other.unwrap_or("this request"))),
        };
        if let Err(e) = self.process.answer(request_id, answer).await {
            tracing::debug!(target: "agent", error = format!("{e:#}"), "answering Claude Code");
        }
    }

    /// `can_use_tool` as a `session/request_permission`, and the option picked as Claude Code's answer.
    async fn permission(&self, request: &Value) -> Result<Value, String> {
        let tool = request["tool_name"].as_str().unwrap_or_default();
        let input = &request["input"];
        let id = request["tool_use_id"].as_str().unwrap_or_default();
        let mut call = tool_call(id, tool, Some(input), "pending", None);
        call.parent = request["agent_id"].as_str().map(str::to_owned);
        if tool == "Write" {
            call.content = write_preview(input).await.map(|diff| vec![diff]);
        }
        let mut tool_call = to_acp::update(&Event::ToolUpdated(Box::new(call))).unwrap_or_default();
        if let Some(fields) = tool_call.as_object_mut() {
            fields.remove("sessionUpdate");
        }
        let options = permission_options(tool, request);
        let params = json!({"sessionId": self.id, "toolCall": tool_call, "options": options});
        let picked = match self.client.request("session/request_permission", params).await {
            Ok(answer) if answer["outcome"]["outcome"] == "selected" => {
                answer["outcome"]["optionId"].as_str().map(str::to_owned)
            }
            Ok(_) => None,
            Err(e) => {
                tracing::debug!(target: "agent", error = format!("{e:#}"), "asking the client for a permission");
                None
            }
        };
        Ok(permission_answer(picked.as_deref(), input, request))
    }

    /// An MCP server's form as `elicitation/create`, and the user's answer back; anything else is declined.
    async fn elicitation(&self, request: &Value) -> Result<Value, String> {
        let schema = &request["requested_schema"];
        if !schema.is_object() {
            return Ok(json!({"action": "decline"}));
        }
        let params = json!({"sessionId": self.id, "mode": "form", "message": request["message"],
            "requestedSchema": schema});
        match self.client.request("elicitation/create", params).await {
            Ok(answer) => Ok(json!({"action": answer["action"], "content": answer["content"]})),
            Err(e) => {
                tracing::debug!(target: "agent", error = format!("{e:#}"), "asking the client to fill a form");
                Ok(json!({"action": "cancel"}))
            }
        }
    }
}

fn own_turn_started() -> TaskChange {
    TaskChange::Started {
        kind: TaskKind::Turn,
        name: "Claude is responding".to_owned(),
        description: None,
        tool_call: None,
    }
}

/// The `session/prompt` answer for a turn that ended as `end` (`cancelled`: the client stopped it), with the tokens
/// it used.
fn answer(end: &TurnEnd, result: &Value, cancelled: bool) -> Result<Value, RpcError> {
    let reason = |r: &str| {
        let mut answer = json!({"stopReason": r});
        if r == "end_turn"
            && let Some(value) = result.get("structured_output")
        {
            answer["_meta"]["structuredOutput"] = value.clone();
        }
        if let Some(usage) = usage(&result["usage"]) {
            answer["usage"] = usage;
        }
        Ok(answer)
    };
    if cancelled {
        return reason("cancelled");
    }
    match (end.outcome, result["stop_reason"].as_str(), result["subtype"].as_str()) {
        (_, Some("refusal"), _) => reason("refusal"),
        (_, Some("max_tokens"), _) => reason("max_tokens"),
        (TurnOutcome::Completed, ..) => reason("end_turn"),
        (TurnOutcome::Interrupted, ..) => reason("cancelled"),
        // No validated output survived. Let the workflow validator request a correction.
        (TurnOutcome::Failed, _, Some("error_max_structured_output_retries")) => {
            Ok(json!({"stopReason":"end_turn","_meta":{"schemaMiss":true}}))
        }
        (TurnOutcome::Failed, _, Some("error_max_turns")) => reason("max_turn_requests"),
        (TurnOutcome::Failed, ..) => {
            let message = end.error.clone().unwrap_or_else(|| "Claude Code couldn't finish the turn".to_owned());
            Err(match end.category.as_deref() {
                Some("authentication_failed") => {
                    RpcError { code: AUTH_REQUIRED, message, data: Some(json!({"errorKind": "authentication_failed"})) }
                }
                Some(category) => RpcError::kind(category, message),
                None => RpcError::new(INTERNAL_ERROR, message),
            })
        }
    }
}

/// A `result`'s token counts as ACP's `usage`.
fn usage(usage: &Value) -> Option<Value> {
    if !usage.is_object() {
        return None;
    }
    let count = |key: &str| usage[key].as_u64().unwrap_or(0);
    let (input, read, write, output) = (
        count("input_tokens"),
        count("cache_read_input_tokens"),
        count("cache_creation_input_tokens"),
        count("output_tokens"),
    );
    let mut acp = json!({"inputTokens": input, "cachedReadTokens": read, "cachedWriteTokens": write,
        "outputTokens": output, "totalTokens": input + read + write + output});
    // What it wrote, by TTL: the host's exact cache life (`codync_mem::cache_ttl`). ACP's `Usage` has no field for it.
    let by_ttl = &usage["cache_creation"];
    if by_ttl.is_object() {
        let bucket = |key: &str| by_ttl[key].as_u64().unwrap_or(0);
        acp["_meta"] = json!({"cacheWrites": {"5m": bucket("ephemeral_5m_input_tokens"), "1h": bucket("ephemeral_1h_input_tokens")}});
    }
    Some(acp)
}

/// The diff a `Write` waiting for permission would make: the file as it is now (none if it doesn't exist) against the
/// new text. None for a file too large to preview or that can't be read, so an overwrite never reads as a new file.
async fn write_preview(input: &Value) -> Option<ToolContent> {
    const LARGEST: u64 = 1 << 20;
    let path = input["file_path"].as_str()?;
    let new_text = input["content"].as_str()?.to_owned();
    let old_text = match tokio::fs::metadata(path).await {
        Ok(meta) if meta.len() > LARGEST => return None,
        Ok(_) => tokio::fs::read_to_string(path).await.ok()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return None,
    };
    Some(ToolContent::Diff { path: path.to_owned(), old_text, new_text })
}

/// Whether Claude Code may offer `bypassPermissions`: it refuses it to root unless `IS_SANDBOX=1`, as Claude Code
/// itself sees it: the child's `env` overrides the host's own.
fn bypass_allowed(env: &[(String, String)]) -> bool {
    #[cfg(unix)]
    // SAFETY: `geteuid` reads the process's own id and can't fail.
    let root = unsafe { libc::geteuid() == 0 };
    #[cfg(not(unix))]
    let root = false;
    bypass_allowed_for(root, env, std::env::var_os("IS_SANDBOX"))
}

fn bypass_allowed_for(root: bool, env: &[(String, String)], host_sandbox: Option<std::ffi::OsString>) -> bool {
    let sandbox = env
        .iter()
        .find(|(name, _)| name == "IS_SANDBOX")
        .map_or_else(|| host_sandbox.is_some_and(|v| v == "1"), |(_, v)| v == "1");
    !root || sandbox
}

/// Why a session didn't start: a resumed or forked one Claude Code doesn't have is ACP's resource-not-found. Claude Code says
/// so in the `result` it writes before it exits (`startup_failure_reason`), or, older, on stderr.
async fn start_error(start: Start<'_>, id: &str, e: &anyhow::Error, rx: &mut mpsc::UnboundedReceiver<Out>) -> RpcError {
    let reopened = match start {
        Start::New => None,
        Start::Resume => Some(id),
        Start::Fork(source) => Some(source),
    };
    if let Some(wanted) = reopened {
        let said_missing = async {
            while let Some(out) = rx.recv().await {
                match out {
                    Out::Line(line) if line["startup_failure_reason"] == "resume_target_not_found" => return true,
                    Out::Exited { stderr, .. } => return stderr.contains("No conversation found"),
                    Out::Line(_) => {}
                }
            }
            false
        };
        if tokio::time::timeout(START_FAILURE_WAIT, said_missing).await.unwrap_or(false) {
            return RpcError::new(RESOURCE_NOT_FOUND, format!("No Claude Code session {wanted}"));
        }
    }
    RpcError::new(INTERNAL_ERROR, format!("Claude Code didn't start: {e:#}"))
}

/// The answer to a session whose Claude Code the system didn't start: its own category when the command line is what it
/// refused (a line break in an argument to a `.cmd`, or more than it takes), which no user can fix.
fn not_started(e: anyhow::Error) -> RpcError {
    use std::io::ErrorKind::{ArgumentListTooLong, InvalidFilename, InvalidInput};
    match e.downcast_ref::<std::io::Error>().map(std::io::Error::kind) {
        // `InvalidFilename` is what Windows answers to a command line past its limit.
        Some(ArgumentListTooLong | InvalidFilename | InvalidInput) => {
            RpcError::kind("launch_arguments", format!("Claude Code didn't start: {e:#}"))
        }
        _ => e.into(),
    }
}

/// The `/` commands Claude Code's `initialize` answer lists, as `available_commands_update`.
fn commands(init: &Value) -> Value {
    let listed: Vec<Value> = init["commands"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let mut entry =
                json!({"name": c["name"].as_str()?, "description": c["description"].as_str().unwrap_or_default()});
            if let Some(hint) = c["argumentHint"].as_str().filter(|h| !h.is_empty()) {
                entry["input"] = json!({"hint": hint});
            }
            Some(entry)
        })
        .collect();
    json!({"sessionUpdate": "available_commands_update", "availableCommands": listed})
}

/// The answers a permission offers: leaving plan mode for each mode, or allowing once, always (Claude Code's own
/// suggested rules) or refusing.
fn permission_options(tool: &str, request: &Value) -> Vec<Value> {
    let option = |id: &str, name: &str, kind: &str| json!({"optionId": id, "name": name, "kind": kind});
    if tool == "ExitPlanMode" {
        return vec![
            option("exit-plan-auto", "Yes, and use auto mode", "allow_always"),
            option("exit-plan-accept-edits", "Yes, and auto-accept edits", "allow_always"),
            option("exit-plan-default", "Yes, and manually approve edits", "allow_once"),
            option("reject", "No, keep planning", "reject_once"),
        ];
    }
    let mut options = Vec::new();
    if request["permission_suggestions"].as_array().is_some_and(|s| !s.is_empty()) {
        options.push(option("allow-with-updates", "Always allow", "allow_always"));
    }
    options.push(option("allow-once", "Allow", "allow_once"));
    options.push(option("reject", "Reject", "reject_once"));
    options
}

/// Claude Code's answer to `can_use_tool` for the option picked (`None`: the request was cancelled).
// interface-text-ok: Claude Code reads it
fn permission_answer(picked: Option<&str>, input: &Value, request: &Value) -> Value {
    let allow = |updates: Option<Value>| {
        let mut answer = json!({"behavior": "allow", "updatedInput": input});
        if let Some(updates) = updates {
            answer["updatedPermissions"] = updates;
        }
        answer
    };
    let set_mode = |mode: &str| Some(json!([{"type": "setMode", "mode": mode, "destination": "session"}]));
    match picked {
        Some("allow-once") => allow(None),
        Some("allow-with-updates") => allow(Some(request["permission_suggestions"].clone())),
        Some("exit-plan-auto") => allow(set_mode("auto")),
        Some("exit-plan-accept-edits") => allow(set_mode("acceptEdits")),
        Some("exit-plan-default") => allow(set_mode("default")),
        Some(_) => json!({"behavior": "deny", "message": "The user refused this tool call."}),
        None => json!({"behavior": "deny", "message": "The user cancelled.", "interrupt": true}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_the_system_refused_has_a_category_of_its_own() {
        let kind = |error: std::io::Error| {
            not_started(anyhow::Error::from(error).context("starting claude.cmd")).data.map(|d| d["errorKind"].clone())
        };
        let batch = std::io::Error::new(std::io::ErrorKind::InvalidInput, "batch file arguments are invalid");
        assert_eq!(kind(batch), Some(json!("launch_arguments")));
        assert_eq!(kind(std::io::ErrorKind::ArgumentListTooLong.into()), Some(json!("launch_arguments")));
        // What Windows answers to a command line past its limit (ERROR_FILENAME_EXCED_RANGE).
        #[cfg(windows)]
        assert_eq!(kind(std::io::Error::from_raw_os_error(206)), Some(json!("launch_arguments")));
        assert_eq!(kind(std::io::ErrorKind::NotFound.into()), None);
    }

    /// The prompt `message` waits in `turn`: its turn's end, and what says that the client has its answer.
    fn waits(turn: &mut Turn, message: &str) -> (oneshot::Receiver<Ended>, oneshot::Sender<()>) {
        let ((answer, ended), (answering, answered)) = (oneshot::channel(), oneshot::channel());
        turn.waiting = Some(Waiting { message: message.to_owned(), compacts: false, answer, answered });
        (ended, answering)
    }

    /// Claude Code ends the prompt's turn and begins one by itself in one go.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_turn_claude_code_begins_behind_a_prompts_is_told_once_the_client_has_the_answer() {
        let folder = std::env::temp_dir().join(format!("codync-claude-behind-{}", uuid::Uuid::new_v4()));
        let (files, _) = Files::write(&folder, "s1", &[]).expect("a folder for its files");
        let (process, _lines) = Process::spawn(Path::new("cat"), &[], files, &[], Path::new("/")).expect("a process");
        let (to_client, client) = tokio::io::duplex(1 << 16);
        let session = Arc::new(Session {
            id: "s1".to_owned(),
            process,
            client: Client::new(to_client),
            config: Mutex::new(Config::from_initialize(&json!({}), false)),
            turn: Mutex::default(),
            tasks: Tasks::OwnTurns,
            commands: Value::Null,
            ended: AtomicBool::new(false),
        });
        let mut told = tokio::io::AsyncBufReadExt::lines(tokio::io::BufReader::new(client));
        let mut reader = Reader::new();
        let (ended, answering) = waits(&mut *session.turn.lock().await, "m1");
        session.said(&mut reader, json!({"type": "result", "subtype": "success"})).await;
        assert!(matches!(ended.await, Ok(Ended::Turn { .. })), "the prompt's turn is over");

        let words =
            json!({"type": "assistant", "message": {"id": "m2", "content": [{"type": "text", "text": "Next."}]}});
        {
            let mut goes_on = std::pin::pin!(session.said(&mut reader, words));
            assert!(futures::poll!(&mut goes_on).is_pending(), "the answer is still on its way");
            assert!(futures::poll!(std::pin::pin!(told.next_line())).is_pending(), "nothing is told before it");
            drop(answering);
            goes_on.await;
        }
        let first = told.next_line().await.expect("read").expect("a line");
        let first: Value = serde_json::from_str(&first).expect("JSON");
        assert_eq!(first["params"]["update"]["taskType"], "turn", "{first}");
        session.stop().await;
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_cancelled_turn_ends_at_its_result_with_messages_claude_code_never_read() {
        let mut turn = Turn::default();
        let _waits = waits(&mut turn, "prompt");
        turn.unread.extend(["prompt".to_owned(), "steered".to_owned()]);
        assert!(turn.take_waiting().is_none(), "an unread message is still part of the turn");
        turn.cancelled = true;
        let (_, cancelled) = turn.take_waiting().expect("a cancel ends the turn at its result");
        assert!(cancelled);
        assert!(turn.unread.is_empty(), "the next prompt doesn't wait for them");
    }

    #[test]
    fn an_interrupt_that_dequeued_the_prompts_message_ends_its_wait() {
        let mut turn = Turn::default();
        let _waits = waits(&mut turn, "m1");
        turn.unread.insert("m1".to_owned());
        turn.cancelled = true;
        assert!(turn.take_dequeued(&json!({})).is_none(), "a running turn ends at its result");
        assert!(turn.take_dequeued(&json!({"cancelled": ["m2"]})).is_none(), "another message dequeued");
        assert!(turn.take_dequeued(&json!({"still_queued": [], "cancelled": ["m1"]})).is_some());
        assert!(turn.waiting.is_none() && turn.unread.is_empty() && !turn.cancelled, "the next prompt starts clean");
    }

    #[test]
    fn exhausted_schema_attempts_allow_a_host_correction_but_other_errors_do_not() {
        let end = TurnEnd { outcome: TurnOutcome::Failed, reason: None, error: None, category: None };
        let result = json!({"subtype":"error_max_structured_output_retries"});
        let missed = answer(&end, &result, false).unwrap();
        assert_eq!(missed["stopReason"], "end_turn");
        assert_eq!(missed["_meta"]["schemaMiss"], true);
        assert_eq!(answer(&end, &result, true).unwrap()["stopReason"], "cancelled");
        assert!(answer(&end, &json!({"subtype":"error_during_execution"}), false).is_err());
    }

    #[test]
    fn only_a_finished_turn_delivers_the_structured_answer() {
        let end = TurnEnd { outcome: TurnOutcome::Completed, reason: None, error: None, category: None };
        let result = json!({"subtype":"success","structured_output":{"count":3}});
        assert_eq!(answer(&end, &result, false).unwrap()["_meta"]["structuredOutput"]["count"], 3);
        assert!(answer(&end, &result, true).unwrap().get("_meta").is_none());
    }

    #[test]
    fn a_turns_answer_carries_its_tokens_and_a_cancel_wins() {
        let end = TurnEnd { outcome: TurnOutcome::Completed, reason: None, error: None, category: None };
        let result = json!({"subtype": "success", "usage": {"input_tokens": 3, "cache_read_input_tokens": 40,
            "cache_creation_input_tokens": 7, "output_tokens": 5}});
        let answer = answer(&end, &result, false).expect("a completed turn");
        assert_eq!(answer["stopReason"], "end_turn");
        assert_eq!(
            answer["usage"],
            json!({"inputTokens": 3, "cachedReadTokens": 40, "cachedWriteTokens": 7, "outputTokens": 5,
                "totalTokens": 55})
        );
        assert_eq!(super::answer(&end, &result, true).expect("cancelled")["stopReason"], "cancelled");
        let by_ttl = json!({"usage": {"input_tokens": 3, "cache_creation_input_tokens": 7,
            "cache_creation": {"ephemeral_5m_input_tokens": 2, "ephemeral_1h_input_tokens": 5}}});
        let answer = super::answer(&end, &by_ttl, false).expect("a completed turn");
        assert_eq!(answer["usage"]["_meta"]["cacheWrites"], json!({"5m": 2, "1h": 5}), "what it wrote, by TTL");
        // Claude Code 2.1.337's own result line (a scripted model writes nothing to a cache): the split is there.
        let fixture = include_str!("../fixtures/claude-2.1.337-tool-permission.jsonl");
        let recorded = fixture
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|l| l["type"] == "result")
            .expect("the fixture's result");
        let answer = super::answer(&end, &recorded, false).expect("a completed turn");
        assert_eq!(answer["usage"]["_meta"]["cacheWrites"], json!({"5m": 0, "1h": 0}));
    }

    #[test]
    fn a_permission_offers_always_only_with_claudes_own_rules() {
        let with = json!({"permission_suggestions": [{"type": "addRules"}]});
        let ids = |options: Vec<Value>| {
            options.iter().map(|o| o["optionId"].as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(ids(permission_options("Bash", &with)), ["allow-with-updates", "allow-once", "reject"]);
        assert_eq!(ids(permission_options("Bash", &json!({}))), ["allow-once", "reject"]);
        assert_eq!(ids(permission_options("ExitPlanMode", &json!({})))[3], "reject");
    }

    #[test]
    fn each_option_answers_claude_code_as_it_reads_it() {
        let input = json!({"command": "ls"});
        let request = json!({"permission_suggestions": [{"type": "addRules", "rules": []}]});
        assert_eq!(
            permission_answer(Some("allow-once"), &input, &request),
            json!({"behavior": "allow", "updatedInput": input})
        );
        assert_eq!(
            permission_answer(Some("allow-with-updates"), &input, &request)["updatedPermissions"],
            request["permission_suggestions"]
        );
        assert_eq!(
            permission_answer(Some("exit-plan-accept-edits"), &input, &request)["updatedPermissions"][0]["mode"],
            "acceptEdits"
        );
        assert_eq!(permission_answer(Some("reject"), &input, &request)["behavior"], "deny");
        assert_eq!(permission_answer(None, &input, &request)["interrupt"], true);
    }

    #[test]
    fn root_gets_bypass_only_when_the_childs_effective_is_sandbox_is_1() {
        let var = |v: &str| vec![("IS_SANDBOX".to_owned(), v.to_owned())];
        let host = |v: &str| Some(std::ffi::OsString::from(v));
        // (root, child env, host IS_SANDBOX, allowed)
        let table = [
            (false, vec![], None, true),
            (true, vec![], None, false),
            (true, var(""), None, false),
            (true, var("true"), None, false),
            (true, var("1"), None, true),
            (true, vec![], host("1"), true),
            (true, var("0"), host("1"), false),
            (true, var("1"), host("0"), true),
        ];
        for (root, env, own, allowed) in table {
            assert_eq!(bypass_allowed_for(root, &env, own), allowed, "{root} {env:?}");
        }
    }
}
