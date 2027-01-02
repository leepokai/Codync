//! Host API over HTTP: JSON commands and the SSE event stream (same wire as the apps).

pub mod artifacts;
pub mod files;
mod icons;
pub mod old_host;

use futures::StreamExt;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

use super::app::{After, Msg};
use super::l10n::{fill, tr};
use super::manage::Reply;
use crate::local_api::{Key, Unreached};

/// Methods that start an agent or download something: they can take minutes.
const SLOW: [&str; 11] = [
    "agentMcp",
    "agentAuth",
    "agentAuthenticate",
    "agentModels",
    "setAgentEnv",
    "installConnector",
    "installSkill",
    "importConnectors",
    // A check starts the connector to list its tools (up to 90 s), and so does its page.
    "connectorVerify",
    "connectorDetails",
    // Saves the keys, then checks the connector before answering (up to 90 s).
    "credentialUpdateConnector",
];

pub const NOT_INSTALLED: &str = "The Codync host isn't set up on this computer yet.";
/// What another user's program on the port means, whether or not a host of this user's ran here before.
const ANOTHER_USERS: &str = "Another user's program has this port, such as a Codync host of theirs. Start your own on a free port with `codync-host install --port <port>`, then run `codync-host tui --port <port>`.";
/// What a host that answers on the port but refuses this user's token file means (`token_refused`).
const TOKEN_REFUSED: &str = "The Codync host on this port isn't yours: it refuses your token ({path}), so it belongs to another user or install. Start your own on a free port with `codync-host install --port <port>`, then run `codync-host tui --port <port>`.";

/// A host answers on the port but refuses this user's token file: it is another user's or another install's,
/// so installing again here can't help (the new service can't take the port).
pub(in crate::tui) fn token_refused() -> String {
    let file = crate::service::data_dir().join("token").display().to_string();
    fill(TOKEN_REFUSED, &[("path", &file)])
}

/// Whether `call` failed with `error` because the port is somebody else's: another user's program has it, or a host that
/// refuses this user's token.
pub fn is_port_taken(error: &str) -> bool {
    error == ANOTHER_USERS || TOKEN_REFUSED.split_once('{').is_some_and(|(start, _)| error.starts_with(start))
}

/// How long a command keeps trying while the host can't be reached (it is restarting, say).
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub struct Client {
    base: Arc<str>,
    /// The key given for `base`. `None`: this computer's, read on every use so an install mid-session is picked up.
    given: Option<Key>,
    /// Highest rev seen; the stream reconnects from here (0 = full catch-up).
    pub rev: Arc<AtomicI64>,
    /// A test's host, asked in place of one over the network.
    #[cfg(test)]
    played: Option<Arc<Played>>,
}

/// What a played host answers a method called with a body.
#[cfg(test)]
type Played = dyn Fn(&str, &Value) -> Result<Value, String> + Send + Sync;

impl Client {
    pub fn new(base: &str, token: Option<&str>) -> Self {
        Self {
            base: base.trim_end_matches('/').into(),
            given: token.map(Key::given),
            rev: Arc::default(),
            #[cfg(test)]
            played: None,
        }
    }

    #[cfg(test)]
    pub fn played(host: impl Fn(&str, &Value) -> Result<Value, String> + Send + Sync + 'static) -> Self {
        Self { played: Some(Arc::new(host)), ..Self::new("", None) }
    }

    fn key(&self) -> Option<Key> {
        self.given.clone().or_else(Key::own)
    }

    pub async fn call(&self, method: &str, body: &Value) -> Result<Value, String> {
        #[cfg(test)]
        if let Some(host) = &self.played {
            return host(method, body);
        }
        let prepared;
        let body = if method == "setIcon" {
            prepared = icons::prepare(body).await.map_err(|e| format!("{e:#}"))?;
            &prepared
        } else {
            body
        };
        let key = match &self.given {
            Some(key) => key.clone(),
            None => Key::own_for(&self.base).await.map_err(|e| match e {
                Unreached::NotYours(_) => ANOTHER_USERS,
                _ => NOT_INSTALLED,
            })?,
        };
        let started = std::time::Instant::now();
        let res = loop {
            let call = crate::http()
                .post(format!("{}/api/{method}", self.base))
                .json(body)
                .timeout(Duration::from_secs(if SLOW.contains(&method) { 11 * 60 } else { 60 }));
            match key.send(call).await {
                Ok(res) => break res,
                // Nothing was sent, so any command is safe to repeat while the host comes back.
                // `hello` is the probe that says why it can't be reached, so it answers at once.
                Err(Unreached::NotListening(_)) if method != "hello" && started.elapsed() < PATIENCE => {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                Err(Unreached::TimedOut) => {
                    return Err("The computer didn't respond in time. Check the result before retrying.".to_owned());
                }
                Err(Unreached::NotYours(_)) if self.given.is_none() => return Err(ANOTHER_USERS.to_owned()),
                Err(_) => {
                    return Err(fill(&tr("Can't reach {address}."), &[("address", &self.base)]));
                }
            }
        };
        let status = res.status();
        if status == reqwest::StatusCode::UNAUTHORIZED && self.given.is_none() {
            return Err(token_refused());
        }
        let ok = status.is_success();
        let v: Value = res.json().await.unwrap_or(Value::Null);
        if ok { Ok(v) } else { Err(v["error"].as_str().unwrap_or("Refused.").to_owned()) }
    }

    /// Sends a panic of this terminal UI to the host (`reportError`) before the process ends:
    /// from a thread and runtime of its own, since the panicking thread may be driving this one.
    pub fn report_panic(&self, info: &std::panic::PanicHookInfo<'_>) {
        use crate::analytics::errors::{Process, Report};
        let (Some(key), Ok(body)) = (self.key(), serde_json::to_value(Report::panic(info, Process::Tui))) else {
            return;
        };
        let url = format!("{}/api/reportError", self.base);
        let _ = std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
            let call = reqwest::Client::new().post(url).json(&body).timeout(Duration::from_secs(3));
            let _ = rt.block_on(key.send_apart(call));
        })
        .join();
    }

    /// Runs a command in the background; the reply comes back as `Msg::Reply`.
    pub fn spawn_call(&self, method: &'static str, body: Value, after: After, tx: UnboundedSender<Msg>) {
        let c = self.clone();
        tokio::spawn(async move {
            let r = c.call(method, &body).await;
            let _ = tx.send(Msg::Reply(after, r));
        });
    }

    /// Uploads `files` in 384 KiB chunks (under the channel's message limit, like the apps), then sends
    /// `body` with them attached; a `taskId` in it puts them in that task's thread. The reply comes back as `Msg::Reply(after, …)`.
    pub fn spawn_send_files(&self, mut body: Value, files: Vec<PathBuf>, after: After, tx: UnboundedSender<Msg>) {
        use base64::Engine as _;
        const CHUNK: usize = 384 * 1024;
        const MAX: u64 = 100 * 1024 * 1024;
        let c = self.clone();
        tokio::spawn(async move {
            let upload = async {
                let mut ids = Vec::new();
                for path in &files {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let data = tokio::fs::read(path).await.map_err(|e| {
                        format!("{} {name}: {e}", tr("The selected file is no longer available. Choose it again."))
                    })?;
                    if data.len() as u64 > MAX {
                        return Err(fill(&tr("{name} is larger than 100 MB."), &[("name", &name)]));
                    }
                    let id = uuid::Uuid::new_v4().to_string();
                    let mut offset = 0;
                    loop {
                        let end = (offset + CHUNK).min(data.len());
                        let chunk = base64::engine::general_purpose::STANDARD.encode(&data[offset..end]);
                        let done = end == data.len();
                        c.call(
                            "upload",
                            &json!({"botId": body["botId"], "taskId": body["taskId"], "uploadId": id, "name": name,
                                    "offset": offset, "data": chunk, "done": done}),
                        )
                        .await?;
                        if done {
                            break;
                        }
                        offset = end;
                    }
                    ids.push(id);
                }
                // After those already on the computer (a recalled message's), sent again by id.
                let mut all = body["attachments"].as_array().cloned().unwrap_or_default();
                all.extend(ids.into_iter().map(Value::from));
                body["attachments"] = all.into();
                c.call("send", &body).await
            };
            let _ = tx.send(Msg::Reply(after, upload.await));
        });
    }

    /// Streams a setup terminal's output (scrollback first) until it exits; returns where its
    /// keys go, sent in order with whatever piled up meanwhile.
    pub fn spawn_term(&self, id: String, tx: UnboundedSender<Msg>) -> UnboundedSender<Vec<u8>> {
        let (keys, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
        let c = self.clone();
        let term = id.clone();
        tokio::spawn(async move {
            use base64::Engine as _;
            while let Some(mut bytes) = rx.recv().await {
                while let Ok(more) = rx.try_recv() {
                    bytes.extend(more);
                }
                let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
                let _ = c.call("termInput", &json!({"term": term, "data": data})).await;
            }
        });
        let c = self.clone();
        tokio::spawn(async move {
            let Some(key) = c.key() else { return };
            let res = key.send(crate::http().get(format!("{}/term/{id}", c.base))).await;
            let Some(res) = res.ok().filter(|res| res.status().is_success()) else {
                let _ = tx.send(Msg::Term(id, json!({"type": "exit", "code": -1})));
                return;
            };
            let mut events = std::pin::pin!(sse_values(res));
            while let Some(v) = events.next().await {
                if let Ok(v) = v
                    && tx.send(Msg::Term(id.clone(), v)).is_err()
                {
                    return;
                }
            }
        });
        keys
    }

    /// Saves sent files (`(upload id, name)`) to Downloads, 384 KiB at a time.
    pub fn spawn_download(&self, bot: String, files: Vec<(String, String)>, tx: UnboundedSender<Msg>) {
        use base64::Engine as _;
        let c = self.clone();
        tokio::spawn(async move {
            let save = async {
                let dir = dirs::download_dir().or_else(dirs::home_dir).ok_or("Couldn't prepare the download.")?;
                let mut paths = vec![];
                for (id, name) in files {
                    let mut data = Vec::new();
                    loop {
                        let r =
                            c.call("readUpload", &json!({"botId": bot, "uploadId": id, "offset": data.len()})).await?;
                        let chunk = base64::engine::general_purpose::STANDARD
                            .decode(r["data"].as_str().unwrap_or_default())
                            .map_err(|e| e.to_string())?;
                        data.extend_from_slice(&chunk);
                        if chunk.is_empty() || data.len() as u64 >= r["size"].as_u64().unwrap_or(0) {
                            break;
                        }
                    }
                    let path = free_path(&dir, &name);
                    tokio::fs::write(&path, data)
                        .await
                        .map_err(|e| format!("{} {name}: {e}", tr("Couldn't save the file to Downloads.")))?;
                    paths.push(path.to_string_lossy().into_owned());
                }
                Ok(json!({"paths": paths}))
            };
            let _ = tx.send(Msg::Reply(After::Sheet(Reply::Downloaded), save.await));
        });
    }

    /// Streams host events forever, reconnecting with `since = last rev`.
    pub fn spawn_stream(&self, tx: UnboundedSender<Msg>) {
        let c = self.clone();
        tokio::spawn(async move {
            loop {
                let since = c.rev.load(Ordering::Relaxed);
                let url = format!("{}/events?since={since}&client=tui", c.base);
                if let Some(key) = c.key()
                    && let Ok(res) = key.send(crate::http().get(url)).await
                    && res.status().is_success()
                {
                    if tx.send(Msg::Online(true)).is_err() || tx.send(Msg::Connected { since }).is_err() {
                        return;
                    }
                    let mut events = std::pin::pin!(sse_values(res));
                    while let Some(v) = events.next().await {
                        let v = match v {
                            Ok(v) => v,
                            // A dropped connection reconnects from the last rev, like the stream ending.
                            Err(SseError::Read(_)) => break,
                            Err(SseError::Json(_)) => {
                                // Never skip what we can't read: start over from scratch.
                                c.rev.store(0, Ordering::Relaxed);
                                let _ = tx.send(Msg::Rewind);
                                break;
                            }
                        };
                        if v["type"] == "resync" {
                            break;
                        }
                        if let Some(rev) = v["rev"].as_i64() {
                            c.rev.fetch_max(rev, Ordering::Relaxed);
                        }
                        if tx.send(Msg::Event(v)).is_err() {
                            return;
                        }
                    }
                }
                if tx.send(Msg::Online(false)).is_err() {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        });
    }
}

/// Why an event stream gave something other than an event.
pub enum SseError {
    /// The connection failed; the stream ends after it.
    Read(reqwest::Error),
    /// An event that isn't JSON.
    Json(serde_json::Error),
}

impl std::fmt::Display for SseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read(e) => write!(f, "{e}"),
            // interface-text-ok: `codync-host send` prints it, and the command line speaks English
            Self::Json(e) => write!(f, "an event that isn't JSON ({e})"),
        }
    }
}

/// The JSON of each `data:` line of a server-sent event stream until it ends.
pub fn sse_values(res: reqwest::Response) -> impl futures::Stream<Item = Result<Value, SseError>> {
    let body = Box::pin(res.bytes_stream());
    let lines = futures::stream::unfold(Some((body, Vec::new())), |state| async move {
        let (mut body, mut buf) = state?;
        loop {
            if let Some(i) = buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = buf.drain(..=i).collect();
                return Some((Ok(line), Some((body, buf))));
            }
            match body.next().await? {
                Ok(chunk) => buf.extend_from_slice(&chunk),
                Err(e) => return Some((Err(SseError::Read(e)), None)),
            }
        }
    });
    lines.filter_map(|line| async move {
        let line = match line {
            Ok(line) => line,
            Err(e) => return Some(Err(e)),
        };
        let line = String::from_utf8_lossy(&line);
        line.trim_end()
            .strip_prefix("data:")
            .map(|data| serde_json::from_str(data.trim_start()).map_err(SseError::Json))
    })
}

/// `dir/name`, or `name (2)` … when that's taken. The name is only its last part (no `../`).
fn free_path(dir: &std::path::Path, name: &str) -> PathBuf {
    // Only the last plain component: a drive prefix ("C:x") or parent can't escape `dir`.
    let name = std::path::Path::new(name)
        .components()
        .rev()
        .find_map(|c| match c {
            std::path::Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
            _ => None,
        })
        .unwrap_or_else(|| "file".into());
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    (1..10_000)
        .map(|i| dir.join(if i == 1 { name.clone() } else { format!("{stem} ({i}){ext}") }))
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(&name))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn call_waits_for_a_restarting_host() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // A free port with nothing listening yet: the host is restarting.
        let addr = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let client = super::Client::new(&format!("http://{addr}"), Some("t"));
        let call = tokio::spawn(async move { client.call("stop", &serde_json::json!({})).await });
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        assert!(!call.is_finished());
        let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
        let (mut socket, _) = listener.accept().await.unwrap();
        let _ = socket.read(&mut [0; 4096]).await.unwrap();
        socket.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}").await.unwrap();
        assert_eq!(call.await.unwrap(), Ok(serde_json::json!({})));
    }

    #[tokio::test]
    async fn a_refused_token_file_names_the_way_out() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let _ = socket.read(&mut [0; 4096]).await;
                let body = br#"{"error":"invalid token"}"#;
                // Said, as each connection answers once: the next call would else take this one from the pool as it ends.
                let head =
                    format!("HTTP/1.1 401 Unauthorized\r\nconnection: close\r\ncontent-length: {}\r\n\r\n", body.len());
                let _ = socket.write_all(&[head.as_bytes(), body].concat()).await;
            }
        });
        let dir = crate::service::data_dir();
        std::fs::create_dir_all(&dir).unwrap();
        if !dir.join("token").exists() {
            std::fs::write(dir.join("token"), "not-the-hosts").unwrap();
        }
        let from_file = super::Client::new(&base, None).call("hello", &serde_json::json!({})).await.unwrap_err();
        assert!(super::is_port_taken(&from_file), "{from_file}");
        assert!(from_file.contains("--port"), "{from_file}");
        // A token given on the command line keeps the host's own answer.
        let given = super::Client::new(&base, Some("t")).call("hello", &serde_json::json!({})).await;
        assert_eq!(given, Err("invalid token".to_owned()));
    }

    #[test]
    fn saved_files_never_overwrite_or_escape() {
        let dir = std::env::temp_dir().join(format!("codync-dl-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(super::free_path(&dir, "../a.txt"), dir.join("a.txt"));
        assert_eq!(super::free_path(&dir, "/etc/b.txt"), dir.join("b.txt"));
        std::fs::write(dir.join("a.txt"), "").unwrap();
        assert_eq!(super::free_path(&dir, "a.txt"), dir.join("a (2).txt"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
