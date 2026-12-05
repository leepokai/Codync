//! Codync's ACP adapter for Codex: each session is a Codex thread on an `app-server` process of its own
//! ([`Session`]), and this answers the client's ACP requests by session id.

use super::session::{Session, Start};
use crate::native::serve::{self, Agent, Client, INVALID_PARAMS, RpcError};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// The name it answers `initialize` with.
pub const NAME: &str = "codync-codex";

/// How long `codex login status` gets.
const LOGIN_STATUS_TIMEOUT: Duration = Duration::from_secs(20);

/// Codex behind ACP, started as `bin`.
pub struct CodexAgent {
    bin: PathBuf,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
}

impl CodexAgent {
    pub fn new(bin: PathBuf) -> Arc<Self> {
        Arc::new(Self { bin, sessions: Mutex::default() })
    }

    /// Ends every session's process, once the client has gone away.
    pub async fn stop_all(&self) {
        let sessions: Vec<_> = self.sessions.lock().await.drain().map(|(_, s)| s).collect();
        for session in sessions {
            session.stop().await;
        }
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
        let session = Session::start(client, &self.bin, start, params, history).await?;
        let fields = session.fields().await;
        // Another open of the same thread that finished first loses its process.
        if let Some(raced) = self.sessions.lock().await.insert(session.id.clone(), session) {
            raced.stop().await;
        }
        Ok(fields)
    }

    async fn answer(&self, client: Arc<Client>, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            "initialize" => {
                tokio::spawn(report_login(client, self.bin.clone()));
                Ok(initialize())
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
                    Session::start(client, &self.bin, Start::Resume(id), &params, false).await?
                };
                let archived = session.archive().await;
                session.stop().await;
                archived.map(|()| json!({}))
            }
            "session/prompt" => self.session(&params).await?.prompt(&params["prompt"]).await,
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
    async fn request(self: Arc<Self>, client: Arc<Client>, method: String, params: Value) -> Result<Value, RpcError> {
        self.answer(client, &method, params).await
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
/// `_session/steering`; and its login, reported on `_auth/status_update`.
fn initialize() -> Value {
    json!({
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
    })
}

/// Sends whether `codex login status` says it's signed in as `_auth/status_update`; nothing when it doesn't answer.
async fn report_login(client: Arc<Client>, bin: PathBuf) {
    let status = tokio::process::Command::new(&bin).args(["login", "status"]).kill_on_drop(true).output();
    let Ok(Ok(out)) = tokio::time::timeout(LOGIN_STATUS_TIMEOUT, status).await else { return };
    let kind = if out.status.success() { "account" } else { "none" };
    let _ = client.notify("_auth/status_update", json!({"authStatus": {"kind": kind}})).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codync_reads_it_as_codex_with_steering_fork_and_delete() {
        let caps = crate::acp::Capabilities::from_initialize(&initialize());
        assert_eq!(caps.adapter, crate::acp::Adapter::Codex);
        assert!(caps.steering && caps.fork && caps.delete && caps.load && caps.resume && caps.close);
    }
}
