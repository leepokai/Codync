//! `codync-host mcp local`: a local connector's command, started with the keys the host gives it, so they never sit
//! in the agent's MCP config, and relayed on stdio. When it can't start, or ends before it answers anything (`docker`
//! with its daemon stopped, #713), the chat hears why (`connectorFailed`) and this answers in its place as a server
//! with no tools: an agent that stops every turn for one server that failed (Antigravity) goes on without it.

use super::stderr;
use crate::agent::server_notice;
use crate::market::unavailable::Stage;
use anyhow::Result;
use serde_json::{Value, json};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines, Stdin, Stdout};
use tokio::process::{Child, ChildStdin};
use tokio::sync::mpsc;

/// The agent's side of the connection: its messages, one per line.
type AgentLines = Lines<BufReader<Stdin>>;

/// How long the host may take to give the command and keys: it first checks the registry for a newer version (15 s)
/// and reads each saved 1Password value (up to 20 s each).
const RUNTIME_WAIT: Duration = Duration::from_mins(3);

/// How long a command whose stdout closed may take to end before it's stopped: it can't answer any more.
const EXIT_WAIT: Duration = Duration::from_secs(2);

/// How a started command's relay ended.
enum Relayed {
    /// It ended after it answered, or after the agent left.
    Ended(ExitStatus),
    /// It ended without answering the agent, which is still there: why, and the agent's messages it left unanswered.
    Silent { why: String, unanswered: Vec<String> },
}

/// Runs connector `connector` for `bot`'s chat on stdio until the agent closes it.
pub async fn serve_local(connector: String, bot: Option<String>, port: u16) -> Result<()> {
    let token = tokio::task::spawn_blocking(super::local_token).await.unwrap_or_default();
    let token = token.trim();
    let mut agent = BufReader::new(tokio::io::stdin()).lines();
    let (stage, error, unanswered) = match start(&connector, token, port).await {
        Ok(child) => {
            let listed = super::listed::Listed::Connector { id: connector.clone() };
            let listing = super::listed::Recorder::new(listed, port, token);
            match relay(child, &mut agent, listing, || answered(&connector, token, port)).await? {
                Relayed::Ended(status) => exit(&connector, status),
                Relayed::Silent { why, unanswered } => (Stage::Exited, why, unanswered),
            }
        }
        Err((stage, error)) => (stage, error, Vec::new()),
    };
    tracing::warn!(connector, ?stage, error, "a connector isn't running; serving it with no tools");
    if let Some(bot) = &bot {
        let body = json!({"botId": bot, "id": connector, "stage": stage, "error": error});
        if let Err(error) = super::host_call(port, token, "connectorFailed", &body, Duration::from_secs(10)).await {
            tracing::warn!(error = format!("{error:#}"), "couldn't tell the host a connector isn't running");
        }
    }
    serve_empty(&connector, &error, unanswered, agent).await
}

/// Tells the host connector `connector` answered, so its failures in a row start over (`connectorRan`); in the
/// background, as the relay goes on.
fn answered(connector: &str, token: &str, port: u16) {
    let (body, token) = (json!({"id": connector}), token.to_owned());
    tokio::spawn(async move {
        if let Err(error) = super::host_call(port, &token, "connectorRan", &body, Duration::from_secs(10)).await {
            tracing::debug!(error = format!("{error:#}"), "couldn't tell the host a connector answered");
        }
    });
}

/// Ends this process as the command ended. Not by returning: `tokio::io::stdin` reads on a blocking thread the
/// runtime waits for on shutdown, so with the agent still there this would look alive until its next message.
fn exit(connector: &str, status: ExitStatus) -> ! {
    if status.success() {
        std::process::exit(0);
    }
    tracing::warn!(connector, %status, "a connector's command ended unsuccessfully");
    std::process::exit(1)
}

/// The connector's command, started with its keys; why not when it can't be.
async fn start(connector: &str, token: &str, port: u16) -> Result<Child, (Stage, String)> {
    let credentials = |e: &dyn std::fmt::Display| (Stage::Credentials, format!("its keys couldn't be read: {e}"));
    let res = super::host_call(port, token, "connectorRuntime", &json!({"id": connector}), RUNTIME_WAIT)
        .await
        .map_err(|e| credentials(&e))?;
    if !res.status().is_success() {
        return Err(credentials(&res.status()));
    }
    let v: Value = res.json().await.map_err(|e| credentials(&e))?;
    let command = v["command"].as_str().ok_or((Stage::Start, "it isn't a local connector".to_owned()))?;
    let mut child = tokio::process::Command::new(codync_agent::shell::program(command));
    child.args(v["args"].as_array().into_iter().flatten().filter_map(Value::as_str));
    for (k, v) in v["env"].as_object().into_iter().flatten() {
        if let Some(v) = v.as_str() {
            child.env(k, v);
        }
    }
    child
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| (Stage::Start, server_notice::not_started(command, &e)))
}

/// Relays the agent's messages to `child` and its answers back until it ends, calling `on_answer` when it first
/// answers. The agent's messages are kept until then, so one that ends before that can be answered in its place.
/// `listing` records what the command lists, for a session in Codync's sandbox (`mcp::listed`).
async fn relay(
    mut child: Child,
    agent: &mut AgentLines,
    mut listing: super::listed::Recorder,
    on_answer: impl FnOnce(),
) -> Result<Relayed> {
    let mut from_child = child.stdout.take().expect("the command's stdout is piped");
    let err = tokio::spawn(stderr::tail(child.stderr.take().expect("the command's stderr is piped"), false));
    let (to_child, lines) = mpsc::unbounded_channel();
    tokio::spawn(feed(child.stdin.take().expect("the command's stdin is piped"), lines));
    let mut to_child = Some(to_child);
    let mut out = tokio::io::stdout();
    let mut unanswered = Some(Vec::new());
    let mut on_answer = Some(on_answer);
    let mut buf = vec![0; 64 * 1024];
    loop {
        tokio::select! {
            line = agent.next_line(), if to_child.is_some() => match line? {
                Some(line) => {
                    if let Some(kept) = &mut unanswered {
                        kept.push(line.clone());
                    }
                    // Fails only once the command stopped reading, which `feed` logged.
                    let _ = to_child.as_ref().expect("read only while the agent is there").send(line);
                }
                // The agent left: `feed` ends and closes the command's stdin, which ends it.
                None => to_child = None,
            },
            read = from_child.read(&mut buf) => {
                let n = read?;
                if n == 0 {
                    break;
                }
                unanswered = None;
                if let Some(on_answer) = on_answer.take() {
                    on_answer();
                }
                listing.bytes(&buf[..n]);
                out.write_all(&buf[..n]).await?;
                out.flush().await?;
            }
        }
    }
    let status = if let Ok(status) = tokio::time::timeout(EXIT_WAIT, child.wait()).await {
        status?
    } else {
        child.start_kill()?;
        child.wait().await?
    };
    Ok(match unanswered {
        Some(unanswered) if to_child.is_some() => {
            let why = stderr::reason(server_notice::ended(status), &stderr::finish(err).await);
            Relayed::Silent { why, unanswered }
        }
        _ => Relayed::Ended(status),
    })
}

/// Writes the agent's `lines` to the command's stdin until the agent leaves or the command stops reading, apart from
/// the relay's reading: a command busy writing a large answer before it reads again is still read.
async fn feed(mut stdin: ChildStdin, mut lines: mpsc::UnboundedReceiver<String>) {
    while let Some(line) = lines.recv().await {
        if let Err(error) = write_line(&mut stdin, line.as_bytes()).await {
            tracing::debug!(error = format!("{error:#}"), "a connector's command stopped reading");
            return;
        }
    }
}

async fn write_line(to: &mut (impl tokio::io::AsyncWrite + Unpin), line: &[u8]) -> std::io::Result<()> {
    to.write_all(line).await?;
    to.write_all(b"\n").await?;
    to.flush().await
}

/// An MCP server with no tools, telling why in its instructions: it answers `unanswered`, then the agent's messages
/// until it closes stdin.
async fn serve_empty(connector: &str, why: &str, unanswered: Vec<String>, mut agent: AgentLines) -> Result<()> {
    let mut out = tokio::io::stdout();
    for line in unanswered {
        reply(&mut out, &line, connector, why).await?;
    }
    while let Some(line) = agent.next_line().await? {
        reply(&mut out, &line, connector, why).await?;
    }
    Ok(())
}

/// Answers the agent's message `line` when it's a request.
async fn reply(out: &mut Stdout, line: &str, connector: &str, why: &str) -> Result<()> {
    let Ok(msg) = serde_json::from_str::<Value>(line) else { return Ok(()) };
    if let Some(reply) = answer(&msg, connector, why) {
        write_line(out, &serde_json::to_vec(&reply)?).await?;
    }
    Ok(())
}

/// The reply to `msg` from a connector that isn't running; none for a notification.
fn answer(msg: &Value, connector: &str, why: &str) -> Option<Value> {
    let id = msg.get("id").filter(|id| !id.is_null())?;
    let params = &msg["params"];
    let result = match msg["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"].as_str().unwrap_or(super::PROTOCOL_VERSION),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": connector, "version": env!("CARGO_PKG_VERSION")},
            "instructions": format!("This connector isn't running, so it has no tools in this chat: {why}"),
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": []}),
        method => {
            let error = json!({"code": -32601, "message": format!("unknown method {method}")});
            return Some(json!({"jsonrpc": "2.0", "id": id, "error": error}));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connector_that_didnt_start_answers_with_no_tools() {
        let why = "couldn't start docker: No such file or directory (os error 2)";
        let init =
            json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}});
        let reply = answer(&init, "github", why).expect("a request is answered");
        assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(reply["result"]["serverInfo"]["name"], "github");
        assert!(reply["result"]["instructions"].as_str().unwrap().contains(why));
        let list = answer(&json!({"id": 1, "method": "tools/list"}), "github", why).unwrap();
        assert_eq!(list["result"]["tools"], json!([]));
        assert_eq!(answer(&json!({"id": "p", "method": "ping"}), "github", why).unwrap()["result"], json!({}));
        let call = answer(&json!({"id": 2, "method": "tools/call", "params": {"name": "x"}}), "github", why).unwrap();
        assert_eq!(call["error"]["code"], -32601);
        assert!(answer(&json!({"method": "notifications/initialized"}), "github", why).is_none());
    }
}
