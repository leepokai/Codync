//! Codync's ACP adapter for Codex: each session is a Codex thread on an `app-server` process of its own
//! ([`Session`]), and this answers the client's ACP requests by session id.

use super::session::{Session, Start, Tells};
use crate::acp::claude::{asks_own_turns, background_tasks_meta, reports_tasks};
use crate::native::serve::{self, Agent, Client, INVALID_PARAMS, RpcError};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex, oneshot};

/// The name it answers `initialize` with.
pub const NAME: &str = "codync-codex";

/// Codex behind ACP, started as `bin`.
pub struct CodexAgent {
    bin: PathBuf,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// Whether a client that asks hears which commands Codex's turns leave running: on Windows alone, where it can't
    /// tell by itself. Elsewhere each runs in a session of its own, which the client finds.
    can_tell: bool,
    /// What the client asked for in `initialize`.
    tells: Mutex<Tells>,
}

impl CodexAgent {
    pub fn new(bin: PathBuf) -> Arc<Self> {
        Self::telling(bin, cfg!(windows))
    }

    fn telling(bin: PathBuf, can_tell: bool) -> Arc<Self> {
        Arc::new(Self { bin, sessions: Mutex::default(), can_tell, tells: Mutex::default() })
    }

    /// Ends every session's process, once the client has gone away.
    pub async fn stop_all(&self) {
        let sessions: Vec<_> = self.sessions.lock().await.drain().map(|(_, s)| s).collect();
        futures::future::join_all(sessions.iter().map(|s| s.stop())).await;
    }

    async fn session(&self, params: &Value) -> Result<Arc<Session>, RpcError> {
        let id = session_id(params)?;
        self.sessions
            .lock()
            .await
            .get(id)
            .cloned()
            .ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("no session {id}")))
    }

    /// Opens a thread on a new process, ending the one the session ran on before, and answers with its fields.
    async fn open(
        &self,
        client: Arc<Client>,
        start: Start<'_>,
        params: &Value,
        history: bool,
    ) -> Result<Value, RpcError> {
        if let Start::Resume(id) = start
            && let Some(old) = self.sessions.lock().await.remove(id)
        {
            old.stop().await;
        }
        let tells = *self.tells.lock().await;
        let session = Session::start(client, &self.bin, start, params, history, tells).await?;
        let fields = session.fields().await;
        // Another open of the same thread that finished first loses its process.
        if let Some(raced) = self.sessions.lock().await.insert(session.id.clone(), session) {
            raced.stop().await;
        }
        Ok(fields)
    }

    async fn answer(
        &self,
        client: Arc<Client>,
        method: &str,
        params: Value,
        answered: oneshot::Receiver<()>,
    ) -> Result<Value, RpcError> {
        match method {
            "initialize" => {
                let asked = &params["clientCapabilities"];
                let own_turns = reports_tasks(asked) || asks_own_turns(asked);
                let commands = self.can_tell && own_turns;
                *self.tells.lock().await = Tells { commands, own_turns };
                tokio::spawn(report_login(client, self.bin.clone()));
                Ok(initialize(commands && reports_tasks(asked)))
            }
            "session/new" => self.open(client, Start::New, &params, false).await,
            "session/load" => self.open(client, Start::Resume(session_id(&params)?), &params, true).await,
            "session/resume" => self.open(client, Start::Resume(session_id(&params)?), &params, false).await,
            "session/fork" => self.open(client, Start::Fork(session_id(&params)?), &params, false).await,
            "session/close" => {
                if let Some(session) = self.sessions.lock().await.remove(session_id(&params)?) {
                    session.stop().await;
                }
                Ok(json!({}))
            }
            "session/delete" => {
                let id = session_id(&params)?;
                let held = self.sessions.lock().await.remove(id);
                let session = if let Some(session) = held {
                    session
                } else {
                    let mut params = params.clone();
                    if params["cwd"].is_null() {
                        params["cwd"] = std::env::temp_dir().to_string_lossy().into_owned().into();
                    }
                    Session::start(client, &self.bin, Start::Resume(id), &params, false, Tells::default()).await?
                };
                let archived = session.archive().await;
                session.stop().await;
                archived.map(|()| json!({}))
            }
            "session/prompt" => {
                let schema = &params["_meta"]["outputSchema"];
                self.session(&params).await?.prompt(&params["prompt"], schema, answered).await
            }
            "_session/steering" => self.session(&params).await?.steer(&params["prompt"]).await,
            "session/set_mode" => {
                let mode = params["modeId"].as_str().unwrap_or_default();
                self.session(&params).await?.set_mode(mode).await?;
                Ok(json!({}))
            }
            "session/set_model" => {
                let model = params["modelId"].as_str().unwrap_or_default();
                self.session(&params).await?.set_model(model).await?;
                Ok(json!({}))
            }
            "session/set_config_option" => {
                let id = params["configId"].as_str().unwrap_or_default();
                self.session(&params).await?.set_option(id, &params["value"]).await
            }
            other => Err(serve::not_found(other)),
        }
    }
}

impl Agent for CodexAgent {
    async fn request(
        self: Arc<Self>,
        client: Arc<Client>,
        method: String,
        params: Value,
        answered: oneshot::Receiver<()>,
    ) -> Result<Value, RpcError> {
        self.answer(client, &method, params, answered).await
    }

    async fn notification(self: Arc<Self>, _client: Arc<Client>, method: String, params: Value) {
        if method == "session/cancel"
            && let Ok(session) = self.session(&params).await
        {
            session.cancel(params["_meta"]["codync"]["ownTurn"].as_str()).await;
        }
    }

    async fn answered(self: Arc<Self>, _client: Arc<Client>, method: String, session: Option<String>, result: Value) {
        if !matches!(method.as_str(), "session/new" | "session/load" | "session/resume" | "session/fork") {
            return;
        }
        // A fork's answer names the new thread; the others the one asked for.
        let Some(id) = result["sessionId"].as_str().map(str::to_owned).or(session) else { return };
        let session = self.sessions.lock().await.get(&id).cloned();
        if let Some(session) = session {
            session.announce().await;
        }
    }
}

fn session_id(params: &Value) -> Result<&str, RpcError> {
    params["sessionId"].as_str().ok_or_else(|| RpcError::new(INVALID_PARAMS, "no sessionId"))
}

/// What the adapter offers: sessions that load (with their history), resume, fork, close and delete; images;
/// `_session/steering`; its login, reported on `_auth/status_update`; and the commands its turns leave running
/// (`async_task_*`, as Claude Code's adapter reports them), when the client asked for them (`tasks`).
fn initialize(tasks: bool) -> Value {
    let mut answer = json!({
        "protocolVersion": 1,
        "agentCapabilities": {
            "loadSession": true,
            "promptCapabilities": {"image": true, "embeddedContext": true},
            "mcpCapabilities": {"http": true, "sse": false},
            "sessionCapabilities": {"resume": {}, "close": {}, "fork": {}, "delete": {}},
            "_meta": {"authStatus": {}},
        },
        "agentInfo": {"name": NAME, "title": "Codex", "version": env!("CARGO_PKG_VERSION")},
        "authMethods": [],
        "_meta": {"steering": {"supported": true}},
    });
    if tasks {
        answer["_meta"]["jetbrains"] = background_tasks_meta()["jetbrains"].take();
    }
    answer
}

/// Sends how Codex is signed in as `_auth/status_update`; nothing when it can't tell.
async fn report_login(client: Arc<Client>, bin: PathBuf) {
    let Some(login) = crate::backends::codex_login(&bin, &[]).await else { return };
    let _ = client.notify("_auth/status_update", json!({"authStatus": {"kind": login.kind()}})).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::claude::own_turns_meta;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, duplex};

    const WITHIN: std::time::Duration = std::time::Duration::from_secs(30);

    /// What drives the adapter, on a stand-in for Codex whose shell keeps its commands running (`codex_shell.py`), in
    /// a folder of its own.
    struct Host {
        to: DuplexStream,
        from: Lines<BufReader<DuplexStream>>,
        folder: PathBuf,
        /// What the adapter said it can do.
        offers: Value,
        /// The updates since the last answer.
        updates: Vec<Value>,
    }

    impl Drop for Host {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    impl Host {
        /// A session of an adapter that `can_tell`, asked for what `asks` says.
        async fn open(can_tell: bool, asks: Value) -> Self {
            Self::open_with_catalog(can_tell, asks, true).await
        }

        async fn open_with_catalog(can_tell: bool, asks: Value, available: bool) -> Self {
            let folder = std::env::temp_dir().join(format!("codync-codex-shell-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&folder).unwrap();
            if !available {
                std::fs::write(folder.join("catalog-offline"), "").unwrap();
            }
            let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex_shell.py");
            let agent = CodexAgent::telling(crate::shell::python_bin(&script, &folder), can_tell);
            let ((to, input), (output, from)) = (duplex(1 << 16), duplex(1 << 16));
            tokio::spawn(serve::serve(agent, input, output));
            let from = BufReader::new(from).lines();
            let mut host = Self { to, from, folder, offers: Value::Null, updates: Vec::new() };
            host.offers = host.call("initialize", json!({"clientCapabilities": {"_meta": asks}})).await;
            host.call("session/new", json!({"cwd": host.folder, "mcpServers": []})).await;
            host
        }

        async fn write(&mut self, message: Value) {
            self.to.write_all(format!("{message}\n").as_bytes()).await.unwrap();
        }

        /// The next line that is `wanted`, keeping the updates before it. One that never comes fails the test.
        async fn until(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
            let comes = tokio::time::timeout(WITHIN, self.next(wanted)).await;
            comes.expect("the adapter says it in time")
        }

        async fn next(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
            loop {
                let line = self.from.next_line().await.unwrap().expect("the adapter still speaks");
                let line: Value = serde_json::from_str(&line).unwrap();
                if line["method"] == "session/update" {
                    self.updates.push(line["params"]["update"].clone());
                }
                if wanted(&line) {
                    return line;
                }
            }
        }

        /// The update that is `wanted`, one kept already or the next to come.
        async fn hears(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
            if let Some(update) = self.updates.iter().find(|update| wanted(update)) {
                return update.clone();
            }
            self.until(|line| wanted(&line["params"]["update"])).await["params"]["update"].take()
        }

        async fn call(&mut self, method: &str, params: Value) -> Value {
            self.write(json!({"id": method, "method": method, "params": params})).await;
            self.until(|line| line["id"] == method).await["result"].take()
        }

        async fn prompt(&mut self, text: &str) -> Value {
            self.call("session/prompt", saying(text)).await
        }

        /// Asks for `mode`: whether the thread is in it, or the kind of the refusal.
        async fn mode(&mut self, mode: &str) -> Result<(), String> {
            self.write(
                json!({"id": "mode", "method": "session/set_mode", "params": {"sessionId": "t1", "modeId": mode}}),
            )
            .await;
            let answer = self.until(|line| line["id"] == "mode").await;
            answer["error"]["data"]["errorKind"].as_str().map_or(Ok(()), |kind| Err(kind.to_owned()))
        }

        /// What the client heard of background tasks since it last asked, each as its id and what became of it.
        fn told(&mut self) -> Vec<String> {
            let updates = std::mem::take(&mut self.updates);
            let of_task = |update: &Value| {
                let id = update["asyncTaskId"].as_str()?;
                Some(format!("{id} {}", update["state"].as_str().unwrap_or("runs")))
            };
            updates.iter().filter_map(of_task).collect()
        }

        /// What it hears by the end of a turn that does what `text` says.
        async fn turn(&mut self, text: &str) -> Vec<String> {
            self.prompt(text).await;
            self.told()
        }
    }

    /// What `session/prompt` takes to say `text`.
    fn saying(text: &str) -> Value {
        json!({"sessionId": "t1", "prompt": [{"type": "text", "text": text}]})
    }

    #[tokio::test]
    async fn a_failed_catalog_does_not_drop_the_open_model_or_claim_another_is_missing() {
        let mut host = Host::open_with_catalog(false, json!({}), false).await;
        let method = "session/set_model";
        host.write(json!({"id":1,"method":method,"params":{"sessionId":"t1","modelId":"other"}})).await;
        let refused = host.until(|line| line["id"] == 1).await;
        assert_eq!(refused["error"]["data"]["errorKind"], crate::acp::NO_ANSWER);
        host.write(json!({"id":2,"method":method,"params":{"sessionId":"t1","modelId":"gpt"}})).await;
        assert!(host.until(|line| line["id"] == 2).await.get("error").is_none());
        check_effort_default(host).await;
    }

    #[tokio::test]
    async fn unavailable_effort_keeps_the_session_and_sends_the_turn_once() {
        check_effort_default(Host::open(false, json!({})).await).await;
    }

    async fn check_effort_default(mut host: Host) {
        let options = host
            .call("session/set_config_option", json!({"sessionId":"t1","configId":"reasoning_effort","value":"medium"}))
            .await;
        assert!(options["configOptions"].is_array());
        assert_eq!(options["codyncEffortSkipped"], true);
        host.prompt("record effort").await;
        let log = std::fs::read_to_string(host.folder.join("effort.jsonl")).unwrap();
        assert_eq!(log.lines().collect::<Vec<_>>(), ["null"]);
    }

    #[tokio::test]
    async fn speed_is_sent_on_each_turn_and_standard_clears_fast() {
        let mut host = Host::open(false, json!({})).await;
        for (pick, expected) in [
            (None, "null"),
            (Some("priority"), r#""priority""#),
            (None, r#""priority""#),
            (Some("removed-tier"), "null"),
            (Some("default"), r#""default""#),
        ] {
            if let Some(value) = pick {
                let options = host
                    .call(
                        "session/set_config_option",
                        json!({"sessionId":"t1","configId":"codex_service_tier","value":value}),
                    )
                    .await;
                assert!(options["configOptions"].is_array());
            }
            host.prompt("record speed").await;
            assert_eq!(std::fs::read_to_string(host.folder.join("speed.json")).unwrap(), expected);
        }
    }

    #[test]
    fn codync_reads_it_as_codex_with_steering_fork_and_delete() {
        let caps = crate::acp::Capabilities::from_initialize(&initialize(false));
        assert_eq!(caps.adapter, crate::acp::Adapter::Codex);
        assert!(caps.steering && caps.fork && caps.delete && caps.load && caps.resume && caps.close);
        assert!(!caps.tasks);
    }

    #[tokio::test]
    async fn a_client_that_asks_hears_which_commands_a_turn_leaves_running() {
        for (asks, waits) in [(background_tasks_meta(), true), (own_turns_meta(), false)] {
            let mut host = Host::open(true, asks).await;
            let caps = crate::acp::Capabilities::from_initialize(&host.offers);
            assert_eq!(caps.tasks, waits, "a thread's task waits on them, a chat doesn't");
            assert_eq!(host.turn("start build\nstart server\nfinish build").await, ["server runs"]);
            assert_eq!(host.turn("start watch").await, ["watch runs"], "each is told once");
            assert_eq!(host.turn("finish server").await, ["server completed"]);
            assert_eq!(host.turn("quit").await, ["watch lost"]);
        }
    }

    #[tokio::test]
    async fn a_thread_codex_never_answers_about_doesnt_hide_the_others() {
        let mut host = Host::open(true, own_turns_meta()).await;
        assert_eq!(host.turn("silent watch\nstart server").await, ["server runs"]);
    }

    #[tokio::test]
    async fn stopping_a_turn_ends_the_commands_it_started_alone() {
        let mut host = Host::open(true, own_turns_meta()).await;
        host.turn("start server").await;
        host.write(json!({"id": "stopped", "method": "session/prompt", "params": saying("start build\nhang")})).await;
        host.until(|line| line["params"]["update"]["toolCallId"] == "build").await;
        host.write(json!({"method": "session/cancel", "params": {"sessionId": "t1"}})).await;
        let answer = host.until(|line| line["id"] == "stopped").await;
        assert_eq!(answer["result"]["stopReason"], "cancelled");
        // Updates come in order: with this turn's answer, all of the stopped one's have come too.
        host.prompt("finish server").await;
        let ended = |update: &Value| update["toolCallId"] == "build" && update["status"] == "failed";
        assert!(host.updates.iter().any(ended), "the stopped turn's command ended");
        assert_eq!(host.told(), ["server completed"], "nothing of it runs on, and an earlier turn's command did");
    }

    #[tokio::test]
    async fn a_client_that_cant_be_told_hears_nothing_and_its_turns_end_as_before() {
        for (can_tell, asks, codex) in
            [(false, background_tasks_meta(), ""), (true, json!({}), ""), (true, background_tasks_meta(), "forget\n")]
        {
            let mut host = Host::open(can_tell, asks).await;
            let answer = host.prompt(&format!("{codex}start server")).await;
            assert_eq!(answer["stopReason"], "end_turn");
            assert_eq!(host.told(), [] as [String; 0]);
        }
    }

    #[tokio::test]
    async fn a_client_that_asks_hears_of_each_turn_codex_begins_by_itself() {
        for asks in [background_tasks_meta(), own_turns_meta()] {
            let mut host = Host::open(false, asks).await;
            host.prompt("goal 2").await;
            host.hears(|update| update["asyncTaskId"] == "own-2" && update["state"] == "completed").await;
            assert_eq!(host.told(), ["own-1 runs", "own-1 completed", "own-2 runs", "own-2 completed"]);
        }
        let mut host = Host::open(false, json!({})).await;
        host.prompt("goal 2").await;
        host.prompt("nothing").await;
        assert_eq!(host.told(), [] as [String; 0], "one that doesn't ask hears of none");
    }

    #[tokio::test]
    async fn a_turn_codex_begins_by_itself_is_a_goals_while_one_is_active() {
        let mut host = Host::open(false, own_turns_meta()).await;
        for (goes_on, kind) in [("goal 1", "goal"), ("report 1", "turn"), ("goal 1", "goal")] {
            host.prompt(goes_on).await;
            let began = host.hears(|update| update["sessionUpdate"] == "async_task_spawned").await;
            assert_eq!(began["taskType"], kind, "{goes_on}");
            host.told();
        }
    }

    /// The host passes a Stop on to each turn that begins after it: that one may be over by the time it comes.
    #[tokio::test]
    async fn a_cancel_of_a_turn_codex_began_that_is_over_isnt_the_next_prompts() {
        let mut host = Host::open(false, own_turns_meta()).await;
        host.prompt("goal 1").await;
        host.hears(|update| update["asyncTaskId"] == "own-1" && update["state"] == "completed").await;
        let named = json!({"sessionId": "t1", "_meta": {"codync": {"ownTurn": "own-1"}}});
        host.write(json!({"method": "session/cancel", "params": named})).await;
        assert_eq!(host.prompt("nothing").await["stopReason"], "end_turn");
    }

    /// Codex begins it at once, here while the prompt's answer still waits on what the turn left running.
    #[tokio::test]
    async fn a_turn_codex_begins_by_itself_comes_after_the_answer_of_the_prompt_before() {
        let mut host = Host::open(true, own_turns_meta()).await;
        assert_eq!(host.turn("silent watch\nstart server\ngoal serve").await, ["server runs"]);
        host.hears(|update| update["toolCallId"] == "serve").await;
        assert_eq!(host.told(), ["own-1 runs"], "its command isn't one the prompt's turn left running");
    }

    #[tokio::test]
    async fn a_turn_codex_began_by_itself_that_fails_says_why() {
        let mut host = Host::open(false, own_turns_meta()).await;
        host.prompt("goal fail").await;
        let ended = host.hears(|update| update["state"] == "failed").await;
        let error = &ended["error"];
        assert_eq!(error["message"], "Out of usage");
        assert!(error["data"]["errorKind"].is_string(), "the host moves on by it: {error}");
    }

    /// Codex works in a turn it began by itself, on a command `serve` that ends with nothing but a stop.
    async fn working_by_itself(mode: &str) -> Host {
        let mut host = Host::open(true, own_turns_meta()).await;
        assert_eq!(host.mode(mode).await, Ok(()));
        host.prompt("goal serve").await;
        host.hears(|update| update["toolCallId"] == "serve").await;
        host
    }

    #[tokio::test]
    async fn a_cancel_stops_a_turn_codex_began_by_itself_and_what_it_runs() {
        let mut host = working_by_itself("workspace").await;
        let named = json!({"sessionId": "t1", "_meta": {"codync": {"ownTurn": "own-1"}}});
        host.write(json!({"method": "session/cancel", "params": named})).await;
        host.until(|line| line["params"]["update"]["state"] == "stopped").await;
        let answer = host.prompt("start build").await;
        assert_eq!(answer["stopReason"], "end_turn", "the stop was that turn's alone");
        assert_eq!(host.told(), ["own-1 runs", "own-1 stopped", "build runs"], "its command didn't run on");
    }

    #[tokio::test]
    async fn a_turn_codex_began_by_itself_keeps_its_mode_as_a_prompts_does() {
        let mut host = working_by_itself("agent-full-access").await;
        assert_eq!(host.mode("read-only").await, Err(crate::acp::MODE_NEXT_TURN.to_owned()));
    }

    /// A session in Default whose turn runs a command until it is stopped, on a `codex` (`forget`: an old one).
    async fn working_in_default(codex: &str) -> Host {
        let mut host = Host::open(false, json!({})).await;
        assert_eq!(host.mode("workspace").await, Ok(()));
        host.write(
            json!({"id": "held", "method": "session/prompt", "params": saying(&format!("{codex}\nstart build\nhang"))}),
        )
        .await;
        host.until(|line| line["params"]["update"]["toolCallId"] == "build").await;
        host
    }

    #[tokio::test]
    async fn a_running_turn_takes_auto_review_at_once_and_is_said_to_ask_only_at_the_next() {
        let next_turn = Err(crate::acp::MODE_NEXT_TURN.to_owned());
        let mut host = working_in_default("").await;
        assert_eq!(host.mode("agent").await, Ok(()));
        for mode in ["read-only", "agent-full-access", "workspace"] {
            assert_eq!(host.mode(mode).await, next_turn, "{mode}");
        }
        assert_eq!(host.mode("agent").await, Ok(()), "picked back before it took");
        let asked = std::fs::read_to_string(host.folder.join("reviewers.jsonl")).unwrap();
        let asked: Vec<Value> = asked.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let to = |reviewer| json!({"threadId": "t1", "turnId": "turn-1", "approvalsReviewer": reviewer});
        assert_eq!(
            asked,
            [to("auto_review"), to("user"), to("auto_review")],
            "nothing is asked of Codex that it can't change"
        );
    }

    #[tokio::test]
    async fn a_codex_that_cant_change_a_running_turn_takes_the_mode_at_the_next() {
        let mut host = working_in_default("forget").await;
        assert_eq!(host.mode("agent").await, Err(crate::acp::MODE_NEXT_TURN.to_owned()));
        host.write(json!({"method": "session/cancel", "params": {"sessionId": "t1"}})).await;
        host.until(|line| line["id"] == "held").await;
        assert_eq!(host.mode("agent").await, Ok(()));
    }
}
