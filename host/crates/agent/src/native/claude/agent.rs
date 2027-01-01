//! Codync's ACP adapter for Claude Code: each session is a Claude Code process of its own on stream-json
//! ([`Session`]), and this answers the client's ACP requests by session id.

use super::launch::Start;
use super::session::{Session, Tasks};
use crate::native::serve::{self, Agent, Client, INVALID_PARAMS, RpcError};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, oneshot};

/// The name it answers `initialize` with.
pub const NAME: &str = "codync-claude";

/// How long `claude auth status` gets to say whether it's signed in.
const AUTH_STATUS_TIMEOUT: Duration = Duration::from_secs(20);

/// Claude Code behind ACP, started as `bin`.
pub struct ClaudeAgent {
    bin: PathBuf,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// The client asked for background work as tasks (`async_task_*`) in `initialize`.
    tasks: Mutex<Tasks>,
}

impl ClaudeAgent {
    pub fn new(bin: PathBuf) -> Arc<Self> {
        Arc::new(Self { bin, sessions: Mutex::default(), tasks: Mutex::default() })
    }

    /// Ends every session's process, once the client has gone away: all at once, so the last still ends before
    /// whoever stopped this adapter stops waiting for it.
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

    /// Starts session `id` on a new Claude Code process, ending the one it ran on before (a reload swaps in new
    /// instructions), and answers with its modes and options.
    async fn open(
        &self,
        client: Arc<Client>,
        id: &str,
        start: Start<'_>,
        params: &Value,
    ) -> Result<Arc<Session>, RpcError> {
        if let Some(old) = self.sessions.lock().await.remove(id) {
            old.stop().await;
        }
        let tasks = *self.tasks.lock().await;
        let session = Session::start(client, &self.bin, id, start, params, tasks).await?;
        // Another open of the same id that finished first loses its process.
        if let Some(raced) = self.sessions.lock().await.insert(id.to_owned(), session.clone()) {
            raced.stop().await;
        }
        Ok(session)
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
                let tasks = asked_tasks(&params);
                *self.tasks.lock().await = tasks;
                tokio::spawn(report_login(client, self.bin.clone()));
                Ok(initialize(tasks))
            }
            "session/new" => {
                let id = uuid::Uuid::new_v4().to_string();
                let session = self.open(client, &id, Start::New, &params).await?;
                let mut answer = session.fields().await;
                answer["sessionId"] = id.into();
                Ok(answer)
            }
            "session/fork" => {
                let source = session_id(&params)?;
                let id = uuid::Uuid::new_v4().to_string();
                let session = self.open(client, &id, Start::Fork(source), &params).await?;
                let mut answer = session.fields().await;
                answer["sessionId"] = id.into();
                Ok(answer)
            }
            "session/load" => {
                let id = session_id(&params)?.to_owned();
                let session = self.open(client, &id, Start::Resume, &params).await?;
                session.replay(Path::new(params["cwd"].as_str().unwrap_or_default())).await;
                Ok(session.fields().await)
            }
            "session/resume" => {
                let id = session_id(&params)?.to_owned();
                Ok(self.open(client, &id, Start::Resume, &params).await?.fields().await)
            }
            "session/close" => {
                if let Some(session) = self.sessions.lock().await.remove(session_id(&params)?) {
                    session.stop().await;
                }
                Ok(json!({}))
            }
            "session/prompt" => self.session(&params).await?.prompt(&params["prompt"], answered).await,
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

impl Agent for ClaudeAgent {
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
            session.cancel().await;
        }
    }

    async fn answered(self: Arc<Self>, _client: Arc<Client>, method: String, session: Option<String>, result: Value) {
        if !matches!(method.as_str(), "session/new" | "session/load" | "session/resume" | "session/fork") {
            return;
        }
        // A fork's answer names the new session; its request named the one it copied.
        let Some(id) = result["sessionId"].as_str().map(str::to_owned).or(session) else { return };
        let session = self.sessions.lock().await.get(&id).cloned();
        if let Some(session) = session {
            session.announce().await;
        }
    }
}

/// How the client's `initialize` asks to hear of what Claude Code does between prompts: a prompt going on with the turn
/// it owes (as `JetBrains` AIR's extension has it), or each of its own turns apart (`acp::claude::own_turns_meta`).
fn asked_tasks(params: &Value) -> Tasks {
    let meta = &params["clientCapabilities"]["_meta"];
    let air = meta["jetbrains"]["air"]["capabilities"].as_array();
    if air.is_some_and(|c| c.iter().any(|c| c == "asyncTasks")) {
        Tasks::All
    } else if meta["codync"]["ownTurns"] == true {
        Tasks::OwnTurns
    } else {
        Tasks::None
    }
}

fn session_id(params: &Value) -> Result<&str, RpcError> {
    params["sessionId"].as_str().ok_or_else(|| RpcError::new(INVALID_PARAMS, "no sessionId"))
}

/// What the adapter offers: sessions that load (with their history), resume, fork and close; images; `_session/steering`;
/// Claude's own `_meta` (`systemPrompt`, `claudeCode.options`); the background work it reports (`async_task_*`, under
/// `JetBrains` AIR's extension), when the client asked for it (`tasks`); and its login, on `_auth/status_update`.
fn initialize(tasks: Tasks) -> Value {
    let mut answer = json!({
        "protocolVersion": 1,
        "agentCapabilities": {
            "loadSession": true,
            "promptCapabilities": {"image": true, "embeddedContext": true},
            "mcpCapabilities": {"http": true, "sse": true},
            "sessionCapabilities": {"resume": {}, "close": {}, "fork": {}, "additionalDirectories": {}},
            "_meta": {"claudeCode": {}, "authStatus": {}},
        },
        "agentInfo": {"name": NAME, "title": "Claude Code", "version": env!("CARGO_PKG_VERSION")},
        "authMethods": [],
        "_meta": {"steering": {"supported": true}},
    });
    if tasks == Tasks::All {
        answer["_meta"]["jetbrains"] = json!({"air": {"version": 1, "capabilities": ["asyncTasks"]}});
    }
    answer
}

/// Sends the login `claude auth status` reports as `_auth/status_update`: `none` signed out, `account` signed in (a
/// claude.ai login, an API key or another provider). Says nothing when the CLI doesn't answer.
async fn report_login(client: Arc<Client>, bin: PathBuf) {
    let status = tokio::process::Command::new(&bin).args(["auth", "status", "--json"]).kill_on_drop(true).output();
    let Ok(Ok(out)) = tokio::time::timeout(AUTH_STATUS_TIMEOUT, status).await else { return };
    let Ok(status) = serde_json::from_slice::<Value>(&out.stdout) else { return };
    let kind = if signed_in(&status) { "account" } else { "none" };
    let _ = client.notify("_auth/status_update", json!({"authStatus": {"kind": kind}})).await;
}

/// Whether `claude auth status --json` says it can reach a model: logged in, an API key, or a provider other than
/// Anthropic's own (Bedrock, Vertex), whose credentials live outside Claude Code.
fn signed_in(status: &Value) -> bool {
    status["loggedIn"] == true
        || status["apiKeySource"].is_string()
        || status["apiProvider"].as_str().is_some_and(|p| p != "firstParty")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_are_reported_only_to_a_client_that_asks() {
        let asks = json!({"clientCapabilities": {"_meta": {"jetbrains": {"air": {"capabilities": ["asyncTasks"]}}}}});
        assert_eq!(asked_tasks(&asks), Tasks::All);
        let own = json!({"clientCapabilities": {"_meta": crate::acp::claude::own_turns_meta()}});
        assert_eq!(asked_tasks(&own), Tasks::OwnTurns);
        assert_eq!(asked_tasks(&json!({"clientCapabilities": {}})), Tasks::None);
    }

    #[test]
    fn a_login_an_api_key_or_another_provider_count_as_signed_in() {
        assert!(!signed_in(&json!({"loggedIn": false, "authMethod": "none", "apiProvider": "firstParty"})));
        assert!(signed_in(&json!({"loggedIn": true, "apiProvider": "firstParty"})));
        assert!(signed_in(&json!({"loggedIn": false, "apiKeySource": "ANTHROPIC_API_KEY"})));
        assert!(signed_in(&json!({"loggedIn": false, "apiProvider": "bedrock"})));
    }

    #[test]
    fn codync_reads_it_as_claude_with_steering_tasks_and_reloads() {
        let caps = crate::acp::Capabilities::from_initialize(&initialize(Tasks::All));
        assert_eq!(caps.adapter, crate::acp::Adapter::Claude);
        assert!(caps.steering && caps.tasks && caps.load && caps.resume && caps.close && caps.fork);
        assert!(!crate::acp::Capabilities::from_initialize(&initialize(Tasks::OwnTurns)).tasks);
    }
}
