//! A remote connector behind a local stdio MCP server, with the sign-in the host gives it.

use crate::LockExt;
use crate::market::health::State;
use anyhow::Result;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

/// `codync-host mcp remote`: a stdio MCP server that forwards every message to a remote
/// connector with the headers and fresh sign-in token the host gives it. Speaks streamable
/// HTTP, and falls back to the older HTTP+SSE transport when the server doesn't.
pub async fn serve_remote(connector: String, port: u16) -> Result<()> {
    let token = super::local_token();
    let mut listing =
        super::listed::Recorder::new(super::listed::Listed::Connector { id: connector.clone() }, port, token.trim());
    let remote = Remote::new(port, token.trim().to_owned(), connector);
    // Both transports answer through one writer: the SSE one answers from its own stream.
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        let mut out = tokio::io::stdout();
        while let Some(reply) = rx.recv().await {
            listing.reply(&reply);
            let mut line = serde_json::to_vec(&reply)?;
            line.push(b'\n');
            out.write_all(&line).await?;
            out.flush().await?;
        }
        anyhow::Ok(())
    });
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let mut session: Option<String> = None;
    // The POST endpoint of a server on the older SSE transport, and the task reading its stream.
    let mut legacy: Option<Endpoint> = None;
    let mut stream: Option<tokio::task::JoinHandle<()>> = None;
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let replies = match &legacy {
            Some(endpoint) => remote.post_legacy(endpoint, &msg).await,
            None => match remote.forward(&msg, &mut session).await {
                Ok(Some(replies)) => Ok(replies),
                Ok(None) => match remote.open_legacy(tx.clone()).await {
                    Ok((endpoint, reader)) => {
                        let replies = remote.post_legacy(&endpoint, &msg).await;
                        legacy = Some(endpoint);
                        stream = Some(reader);
                        replies
                    }
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            },
        };
        remote.report(&replies).await;
        let replies = replies.unwrap_or_else(|e| match msg.get("id").filter(|id| !id.is_null()) {
            // Only requests get an answer; a failed notification is dropped.
            Some(id) => {
                vec![json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32603, "message": format!("{e:#}")}})]
            }
            None => vec![],
        });
        for reply in replies {
            tx.send(reply)?;
        }
    }
    // The agent is gone: stop reading the stream, then write what's left.
    if let Some(reader) = stream {
        reader.abort();
        let _ = reader.await;
    }
    drop(tx);
    writer.await??;
    Ok(())
}

struct Remote {
    port: u16,
    token: String,
    connector: String,
    // Sessions and legacy posting endpoints belong to the first connection this proxy used: the one the agent
    // initialized against.
    endpoint: std::sync::Mutex<Option<Connection>>,
    /// What the host last said it has recorded about this connection (`market::health`).
    heard: std::sync::Mutex<Heard>,
}

/// The host's recorded health of the connection, and that connection's revision, from its latest target.
#[derive(Default)]
struct Heard {
    state: Option<State>,
    revision: String,
    /// How many times the host cleared this connector's outcome when the target was read.
    epoch: Option<u64>,
}

/// What the server did with a message, in words the agent reads; `connectorHealth` reads only its kind and status.
#[derive(Debug)]
enum Upstream {
    Answered { at: String, status: reqwest::StatusCode },
    Unreachable { at: String, error: String },
}

impl std::fmt::Display for Upstream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Answered { at, status } => write!(f, "{at} answered {status}"),
            Self::Unreachable { at, error } => write!(f, "can't reach {at}: {error}"),
        }
    }
}

impl std::error::Error for Upstream {}

fn answered(at: &str, status: reqwest::StatusCode) -> anyhow::Error {
    Upstream::Answered { at: at.to_owned(), status }.into()
}

fn unreachable(at: &str, error: &reqwest::Error) -> anyhow::Error {
    Upstream::Unreachable { at: at.to_owned(), error: error.to_string() }.into()
}

/// What a message's outcome says about the connection; none when it says nothing about the server (the host
/// couldn't be asked, the user edited the connection, an answer that didn't parse).
fn outcome(result: &Result<Vec<Value>>) -> Option<(State, Option<u16>)> {
    let error = match result {
        Ok(_) => return Some((State::Ok, None)),
        Err(error) => error.downcast_ref::<Upstream>()?,
    };
    Some(match error {
        Upstream::Answered { status, .. } if matches!(status.as_u16(), 401 | 403) => {
            (State::Rejected, Some(status.as_u16()))
        }
        Upstream::Answered { status, .. } => (State::Failed, Some(status.as_u16())),
        Upstream::Unreachable { .. } => (State::Failed, None),
    })
}

/// The connector's saved URL and connection revision, from the host's target.
#[derive(PartialEq)]
struct Connection {
    url: String,
    revision: String,
}

/// Where messages go on the older transport: a URL, or, on a Codync Cloud computer, a path under each exchange's
/// fresh grant from its keeper (the host's `base`), whose grants don't outlive a long session.
enum Endpoint {
    Url(String),
    UnderGrant(String),
}

impl Endpoint {
    /// The endpoint the server named (`path`) on the stream opened at `url`.
    fn named(url: &str, base: Option<&str>, path: &str) -> Result<Self> {
        let joined = reqwest::Url::parse(url)?.join(path)?.to_string();
        Ok(match base {
            // The keeper sends a grant to the connector's origin: an absolute path goes right under the grant.
            Some(_) if path.starts_with('/') && !path.starts_with("//") => Self::UnderGrant(path.to_owned()),
            Some(base) => {
                joined.strip_prefix(base).map_or_else(|| Self::Url(joined.clone()), |p| Self::UnderGrant(p.to_owned()))
            }
            None => Self::Url(joined),
        })
    }

    fn url(&self, base: Option<&str>) -> Result<String> {
        match (self, base) {
            (Self::Url(url), _) => Ok(url.clone()),
            (Self::UnderGrant(path), Some(base)) => Ok(format!("{base}{path}")),
            (Self::UnderGrant(_), None) => anyhow::bail!("the Codync host no longer gives this connector a grant"),
        }
    }
}

/// Where to send, as the host says now.
struct Target {
    url: String,
    headers: reqwest::header::HeaderMap,
    /// On a cloud computer: the keeper's grant the URL is under.
    base: Option<String>,
    tool_timeout_sec: Option<u64>,
    /// The user edited the connection since this proxy first used it (`Edited::Adopt` only).
    moved: bool,
}

/// What a request the edited connection can't carry answers: the bot's agent starts again for its next turn
/// (`Cmd::RefreshTools`), with a proxy on the new settings.
const SETTINGS_CHANGED: &str =
    "The connector connection settings changed. Its tools reconnect with the new settings from the next turn.";

/// What a request does when the user edited the connector's connection since this proxy first used it.
#[derive(Clone, Copy, PartialEq)]
enum Edited {
    /// Streamable HTTP asks the host where to send every time: it goes there, without the old server's session (a
    /// server that needs one refuses it until the agent starts again for its next turn).
    Adopt,
    /// The older transport posts to an endpoint the old server named: never with the new credentials.
    Refuse,
}

impl Remote {
    fn new(port: u16, token: String, connector: String) -> Self {
        Self {
            port,
            token,
            connector,
            endpoint: std::sync::Mutex::new(None),
            heard: std::sync::Mutex::new(Heard::default()),
        }
    }

    /// Tells the host how the server answered when that isn't what it has recorded (`connectorHealth`). Awaited
    /// before the reply goes out, so a check that stops this proxy right after (`connectorVerify`) still records it;
    /// only a change waits, which is rare.
    async fn report(&self, result: &Result<Vec<Value>>) {
        let Some((state, status)) = outcome(result) else { return };
        let (revision, epoch) = {
            let mut heard = self.heard.locked();
            if heard.state.unwrap_or(State::Ok) == state {
                return;
            }
            heard.state = Some(state);
            (heard.revision.clone(), heard.epoch)
        };
        let body =
            json!({"id": self.connector, "authRevision": revision, "epoch": epoch, "state": state, "status": status});
        let sent = crate::http()
            .post(format!("http://127.0.0.1:{}/api/connectorHealth", self.port))
            .bearer_auth(&self.token)
            .json(&body)
            .timeout(Duration::from_secs(10))
            .send()
            .await;
        if let Err(e) = sent {
            eprintln!("couldn't tell the Codync host how the connector answered: {e}");
        }
    }

    /// The connector's URL and headers, with a fresh sign-in token (`stale` forces a refresh).
    async fn target(&self, stale: bool, edited: Edited) -> Result<Target> {
        let res = crate::http()
            .post(format!("http://127.0.0.1:{}/api/connectorTarget", self.port))
            .bearer_auth(&self.token)
            .json(&json!({"id": self.connector, "stale": stale}))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("can't reach the Codync host: {e}"))?;
        let ok = res.status().is_success();
        let target: Value = res.json().await?;
        if !ok {
            anyhow::bail!("{}", target["error"].as_str().unwrap_or("the Codync host refused"));
        }
        let text = |key: &str| {
            target[key].as_str().map(str::to_owned).ok_or_else(|| anyhow::anyhow!("the Codync host sent no {key}"))
        };
        let connection = Connection { url: text("connectorUrl")?, revision: text("authRevision")? };
        let moved = {
            let mut first = self.endpoint.locked();
            let moved = first.as_ref().is_some_and(|first| *first != connection);
            if moved && edited == Edited::Refuse {
                anyhow::bail!(SETTINGS_CHANGED);
            }
            first.get_or_insert(connection);
            moved
        };
        let mut headers = reqwest::header::HeaderMap::new();
        for (k, v) in target["headers"].as_object().into_iter().flatten() {
            headers.insert(
                reqwest::header::HeaderName::from_bytes(k.as_bytes())?,
                reqwest::header::HeaderValue::from_str(v.as_str().unwrap_or_default())?,
            );
        }
        *self.heard.locked() = Heard {
            state: serde_json::from_value(target["health"].clone()).ok(),
            revision: target["authRevision"].as_str().unwrap_or_default().to_owned(),
            epoch: target["healthEpoch"].as_u64(),
        };
        let base = target["base"].as_str().map(str::to_owned);
        let tool_timeout_sec = codync_agent::mcp_timeout::seconds(&target["toolTimeoutSec"]);
        Ok(Target {
            url: target["url"].as_str().unwrap_or_default().to_owned(),
            headers,
            base,
            tool_timeout_sec,
            moved,
        })
    }

    /// Sends one message over streamable HTTP; returns what the server answered (JSON, or
    /// the events of an SSE stream). None: the server doesn't speak streamable HTTP.
    async fn forward(&self, msg: &Value, session: &mut Option<String>) -> Result<Option<Vec<Value>>> {
        for stale in [false, true] {
            let Target { url, headers, tool_timeout_sec, moved, .. } = self.target(stale, Edited::Adopt).await?;
            if moved {
                // ponytail: the new server never saw this agent's `initialize`, so one that needs a session refuses
                // (below) for the rest of the turn; replay the agent's own one here if that proves too blunt.
                *session = None;
            }
            let mut timeout = Duration::from_mins(10);
            // A longer tool budget extends this POST, including reading its result. Other messages keep their budget.
            if msg["method"] == "tools/call" {
                timeout = timeout.max(Duration::from_secs(tool_timeout_sec.unwrap_or_default()));
            }
            let mut req = crate::http()
                .post(&url)
                .headers(headers)
                .header("accept", "application/json, text/event-stream")
                .json(msg)
                .timeout(timeout);
            if let Some(s) = session.as_deref() {
                req = req.header("mcp-session-id", s);
            }
            let res = req.send().await.map_err(|e| unreachable(&url, &e))?;
            if res.status() == reqwest::StatusCode::UNAUTHORIZED && !stale {
                continue;
            }
            if res.status() == reqwest::StatusCode::NOT_FOUND && session.is_some() && !stale {
                // The server forgot our session; start over without it.
                *session = None;
                continue;
            }
            // The spec's test for an older server: its first POST fails with one of these. After an edit, it is
            // the new server asking for a session this agent never opened there.
            if session.is_none() && matches!(res.status().as_u16(), 400 | 404 | 405) {
                if moved {
                    anyhow::bail!(SETTINGS_CHANGED);
                }
                return Ok(None);
            }
            if let Some(s) = res.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()) {
                *session = Some(s.to_owned());
            }
            if !res.status().is_success() {
                return Err(answered(&url, res.status()));
            }
            if !is_sse(&res) {
                return Ok(Some(json_replies(&res.bytes().await?)?));
            }
            // Read events until the answer to this request arrives (servers may keep the stream open).
            let id = msg.get("id").filter(|id| !id.is_null());
            let mut got = vec![];
            let mut events = Events::new(res);
            while let Some(event) = events.next().await? {
                if let Some(v) = sse_data(&event) {
                    let done = id.is_some_and(|id| v.get("id") == Some(id) && v.get("method").is_none());
                    got.push(v);
                    if done {
                        break;
                    }
                }
            }
            return Ok(Some(got));
        }
        anyhow::bail!("{} still refuses the sign-in; sign in again in Marketplace", self.connector)
    }

    /// Opens the older transport's event stream, which carries every answer from now on
    /// (sent to `tx`); returns the URL messages are posted to and the task reading the stream.
    async fn open_legacy(&self, tx: mpsc::UnboundedSender<Value>) -> Result<(Endpoint, tokio::task::JoinHandle<()>)> {
        for stale in [false, true] {
            let Target { url, headers, base, .. } = self.target(stale, Edited::Adopt).await?;
            let res = crate::http()
                .get(&url)
                .headers(headers)
                .header("accept", "text/event-stream")
                .send()
                .await
                .map_err(|e| unreachable(&url, &e))?;
            if res.status() == reqwest::StatusCode::UNAUTHORIZED && !stale {
                continue;
            }
            if !res.status().is_success() {
                return Err(answered(&url, res.status()));
            }
            if !is_sse(&res) {
                anyhow::bail!("{url} speaks neither streamable HTTP nor SSE ({})", res.status());
            }
            let mut events = Events::new(res);
            let endpoint = loop {
                let event =
                    events.next().await?.ok_or_else(|| anyhow::anyhow!("{url} closed before naming its endpoint"))?;
                if event.lines().any(|l| l.trim() == "event: endpoint" || l.trim() == "event:endpoint") {
                    break Endpoint::named(&url, base.as_deref(), sse_text(&event).trim())?;
                }
            };
            let connector = self.connector.clone();
            let reader = tokio::spawn(async move {
                while let Ok(Some(event)) = events.next().await {
                    if let Some(v) = sse_data(&event)
                        && tx.send(v).is_err()
                    {
                        return;
                    }
                }
                // ponytail: the session lives on this stream, so losing it ends the proxy and the
                // agent sees the server exit. Reconnect and re-initialize if that proves too blunt.
                eprintln!("{connector}: the server closed its event stream");
                std::process::exit(1);
            });
            return Ok((endpoint, reader));
        }
        anyhow::bail!("{} still refuses the sign-in; sign in again in Marketplace", self.connector)
    }

    /// Posts one message on the older transport. Answers normally arrive on the stream;
    /// a server that answers in the body is heard too.
    async fn post_legacy(&self, endpoint: &Endpoint, msg: &Value) -> Result<Vec<Value>> {
        for stale in [false, true] {
            let Target { headers, base, .. } = self.target(stale, Edited::Refuse).await?;
            let endpoint = endpoint.url(base.as_deref())?;
            let res = crate::http()
                .post(&endpoint)
                .headers(headers)
                .json(msg)
                .timeout(Duration::from_mins(1))
                .send()
                .await
                .map_err(|e| unreachable(&endpoint, &e))?;
            if res.status() == reqwest::StatusCode::UNAUTHORIZED && !stale {
                continue;
            }
            if !res.status().is_success() {
                return Err(answered(&endpoint, res.status()));
            }
            let body = res.bytes().await?;
            return Ok(json_replies(&body).unwrap_or_default());
        }
        anyhow::bail!("{} still refuses the sign-in; sign in again in Marketplace", self.connector)
    }
}

fn is_sse(res: &reqwest::Response) -> bool {
    res.headers().get("content-type").and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("text/event-stream"))
}

/// A JSON body as messages (one, or a batch); an empty body is none.
fn json_replies(body: &[u8]) -> Result<Vec<Value>> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(vec![]);
    }
    Ok(match serde_json::from_slice::<Value>(body)? {
        Value::Array(all) => all,
        one => vec![one],
    })
}

/// The raw events of an SSE response, one at a time.
struct Events {
    res: reqwest::Response,
    buf: String,
}

impl Events {
    fn new(res: reqwest::Response) -> Self {
        Self { res, buf: String::new() }
    }

    async fn next(&mut self) -> Result<Option<String>> {
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                return Ok(Some(self.buf.drain(..end + 2).collect()));
            }
            match self.res.chunk().await? {
                Some(chunk) => self.buf.push_str(&String::from_utf8_lossy(&chunk).replace("\r\n", "\n")),
                None => return Ok(None),
            }
        }
    }
}

/// One SSE event's `data:` lines, joined.
fn sse_text(event: &str) -> String {
    event
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .map(|d| d.strip_prefix(' ').unwrap_or(d))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The JSON in one SSE event's `data:` lines.
fn sse_data(event: &str) -> Option<Value> {
    serde_json::from_str(&sse_text(event)).ok()
}

#[cfg(test)]
#[path = "remote_update_tests.rs"]
mod update_tests;

#[cfg(test)]
#[path = "remote_health_tests.rs"]
mod health_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_endpoints_follow_each_grant() {
        let at = |base: Option<&str>, path: &str| {
            Endpoint::named("http://127.0.0.1:1/t/old/sse", base, path)
                .unwrap()
                .url(Some("http://127.0.0.1:1/t/new"))
                .unwrap()
        };
        let grant = Some("http://127.0.0.1:1/t/old");
        assert_eq!(at(grant, "/messages?sessionId=1"), "http://127.0.0.1:1/t/new/messages?sessionId=1");
        assert_eq!(at(grant, "messages?sessionId=1"), "http://127.0.0.1:1/t/new/messages?sessionId=1");
        assert_eq!(at(None, "/messages"), "http://127.0.0.1:1/messages", "any other computer: as the server named it");
    }

    #[test]
    fn a_refused_key_is_told_apart_from_other_failures() {
        let status = |code| Err(answered("https://example.com/mcp", reqwest::StatusCode::from_u16(code).unwrap()));
        assert_eq!(outcome(&status(401)), Some((State::Rejected, Some(401))));
        assert_eq!(outcome(&status(403)), Some((State::Rejected, Some(403))));
        assert_eq!(outcome(&status(502)), Some((State::Failed, Some(502))));
        assert_eq!(outcome(&Ok(vec![])), Some((State::Ok, None)));
        assert_eq!(outcome(&Err(anyhow::anyhow!(SETTINGS_CHANGED))), None, "says nothing about the server");
    }

    #[test]
    fn reads_sse_events() {
        assert_eq!(sse_data("event: message\ndata: {\"id\":1}\n\n").unwrap()["id"], 1);
        assert_eq!(sse_data("data:{\"a\":\ndata: 2}\n\n").unwrap()["a"], 2);
        assert!(sse_data(": ping\n\n").is_none());
    }
}

#[cfg(test)]
#[cfg(unix)]
#[path = "remote_managed_tests.rs"]
mod managed_tests;
