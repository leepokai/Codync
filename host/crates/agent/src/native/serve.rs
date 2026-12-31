//! The agent side of ACP on stdio, for Codync's own adapters: requests from the client run each on a task of their
//! own (a `session/prompt` runs while `session/cancel` arrives), and the adapter sends the client updates and
//! requests of its own (a permission) through [`Client`].

use crate::acp::METHOD_NOT_FOUND;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, oneshot};

/// JSON-RPC's "internal error".
pub const INTERNAL_ERROR: i64 = -32603;
/// JSON-RPC's "invalid params".
pub const INVALID_PARAMS: i64 = -32602;
/// ACP's "resource not found": a session to load or resume that the agent doesn't have.
pub const RESOURCE_NOT_FOUND: i64 = -32002;

/// An error answer: its code, message and `data`.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), data: None }
    }

    /// An internal error whose `data.errorKind` names its category (`auth`, `rate_limit`, …).
    pub fn kind(kind: &str, message: impl Into<String>) -> Self {
        Self { code: INTERNAL_ERROR, message: message.into(), data: Some(json!({"errorKind": kind})) }
    }

    pub(super) fn json(&self) -> Value {
        let mut e = json!({"code": self.code, "message": self.message});
        if let Some(data) = &self.data {
            e["data"] = data.clone();
        }
        e
    }
}

impl From<anyhow::Error> for RpcError {
    fn from(e: anyhow::Error) -> Self {
        Self::new(INTERNAL_ERROR, format!("{e:#}"))
    }
}

/// What an adapter does with the client's messages.
pub trait Agent: Send + Sync + 'static {
    /// Answers a request. `answered` closes once the answer has gone to the client, for what must come behind it.
    fn request(
        self: Arc<Self>,
        client: Arc<Client>,
        method: String,
        params: Value,
        answered: oneshot::Receiver<()>,
    ) -> impl Future<Output = Result<Value, RpcError>> + Send;

    /// Takes a notification (`session/cancel`).
    fn notification(
        self: Arc<Self>,
        client: Arc<Client>,
        method: String,
        params: Value,
    ) -> impl Future<Output = ()> + Send;

    /// Runs once `method`'s answer `result` (about `session`, when the request named one) has gone to the client:
    /// what the client can only file under a session it knows of goes here (a new session's `/` commands).
    fn answered(
        self: Arc<Self>,
        client: Arc<Client>,
        method: String,
        session: Option<String>,
        result: Value,
    ) -> impl Future<Output = ()> + Send {
        let _ = (client, method, session, result);
        async {}
    }
}

type Waiting = Mutex<HashMap<i64, oneshot::Sender<Result<Value, Value>>>>;

/// The client, as an adapter writes to it.
pub struct Client {
    out: Mutex<Box<dyn AsyncWrite + Send + Unpin>>,
    waiting: Waiting,
    next: AtomicI64,
}

impl Client {
    pub fn new(out: impl AsyncWrite + Send + Unpin + 'static) -> Arc<Self> {
        Arc::new(Self { out: Mutex::new(Box::new(out)), waiting: Mutex::default(), next: AtomicI64::new(1) })
    }

    async fn write(&self, message: &Value) -> Result<()> {
        let mut line = serde_json::to_vec(message).context("encoding a message")?;
        line.push(b'\n');
        let mut out = self.out.lock().await;
        out.write_all(&line).await.context("writing to the client")?;
        out.flush().await.context("writing to the client")
    }

    /// Sends a notification.
    pub async fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.write(&json!({"jsonrpc": "2.0", "method": method, "params": params})).await
    }

    /// Sends `session/update` with `update` about `session`.
    pub async fn update(&self, session: &str, update: Value) -> Result<()> {
        self.notify("session/update", json!({"sessionId": session, "update": update})).await
    }

    /// Asks the client and waits for its answer.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.waiting.lock().await.insert(id, tx);
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).await?;
        match rx.await.context("the client went away before answering")? {
            Ok(result) => Ok(result),
            // interface-text-ok: what the host answered its own adapter, for the log
            Err(error) => anyhow::bail!("{method} refused: {error}"),
        }
    }

    async fn answer(&self, id: Value, answer: Result<Value, RpcError>) -> Result<()> {
        let message = match answer {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error.json()}),
        };
        self.write(&message).await
    }

    /// Hands a response to the request waiting for it.
    async fn settle(&self, message: &Value) {
        let Some(id) = message["id"].as_i64() else { return };
        if let Some(waiter) = self.waiting.lock().await.remove(&id) {
            let answer = match message.get("error") {
                Some(error) => Err(error.clone()),
                None => Ok(message["result"].clone()),
            };
            let _ = waiter.send(answer);
        }
    }
}

/// Serves `agent` on this process's stdin and stdout until the client closes stdin.
pub async fn serve_stdio(agent: Arc<impl Agent>) -> Result<()> {
    serve(agent, tokio::io::stdin(), tokio::io::stdout()).await
}

/// Serves `agent` on `input` and `output` until `input` ends.
pub async fn serve(
    agent: Arc<impl Agent>,
    input: impl tokio::io::AsyncRead + Unpin,
    output: impl AsyncWrite + Send + Unpin + 'static,
) -> Result<()> {
    let client = Client::new(output);
    let mut lines = BufReader::new(input).lines();
    while let Some(line) = lines.next_line().await.context("reading from the client")? {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            tracing::warn!(target: "agent", line = %crate::acp::truncate(&line, 200), "the client sent a line that isn't JSON");
            continue;
        };
        let method = message["method"].as_str().map(str::to_owned);
        match (method, message.get("id").cloned()) {
            (Some(method), Some(id)) => {
                let (agent, client) = (agent.clone(), client.clone());
                tokio::spawn(async move {
                    let session = message["params"]["sessionId"].as_str().map(str::to_owned);
                    let (answering, answered) = oneshot::channel();
                    let params = message["params"].clone();
                    let answer = agent.clone().request(client.clone(), method.clone(), params, answered).await;
                    let result = answer.as_ref().ok().cloned();
                    let sent = client.answer(id, answer).await;
                    drop::<oneshot::Sender<()>>(answering);
                    if let Err(e) = sent {
                        tracing::debug!(target: "agent", error = format!("{e:#}"), "answering the client");
                        return;
                    }
                    if let Some(result) = result {
                        agent.answered(client, method, session, result).await;
                    }
                });
            }
            (Some(method), None) => {
                let (agent, client) = (agent.clone(), client.clone());
                tokio::spawn(agent.notification(client, method, message["params"].clone()));
            }
            (None, Some(_)) => client.settle(&message).await,
            (None, None) => {}
        }
    }
    // Requests still waiting for the client get no answer now.
    client.waiting.lock().await.clear();
    Ok(())
}

/// The error for a method the adapter doesn't offer.
pub fn not_found(method: &str) -> RpcError {
    RpcError::new(METHOD_NOT_FOUND, format!("{method} is not supported"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, duplex};
    use tokio::sync::mpsc;

    /// Answers at once, and hands out what says that the answer has gone.
    struct Prompt(mpsc::UnboundedSender<oneshot::Receiver<()>>);

    impl Agent for Prompt {
        fn request(
            self: Arc<Self>,
            _client: Arc<Client>,
            _method: String,
            _params: Value,
            answered: oneshot::Receiver<()>,
        ) -> impl Future<Output = Result<Value, RpcError>> {
            let _ = self.0.send(answered);
            std::future::ready(Ok(json!("more than the client reads at once")))
        }

        async fn notification(self: Arc<Self>, _client: Arc<Client>, _method: String, _params: Value) {}
    }

    #[tokio::test]
    async fn an_answer_has_gone_once_the_client_took_all_of_it() {
        let (handed, mut hands) = mpsc::unbounded_channel();
        let ((mut to, input), (output, mut from)) = (duplex(1 << 10), duplex(8));
        tokio::spawn(serve(Arc::new(Prompt(handed)), input, output));
        to.write_all(b"{\"id\": 1, \"method\": \"session/prompt\"}\n").await.expect("asked");
        let mut answered = hands.recv().await.expect("the agent answers");
        from.read_exact(&mut [0; 8]).await.expect("its first words");
        assert_eq!(answered.try_recv(), Err(oneshot::error::TryRecvError::Empty), "the rest is on its way");
        let mut rest = String::new();
        BufReader::new(&mut from).read_line(&mut rest).await.expect("the rest");
        assert!(rest.ends_with("at once\"}\n"), "{rest}");
        assert!(answered.await.is_err(), "it has gone");
    }
}
