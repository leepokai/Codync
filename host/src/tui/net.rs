//! Host API over HTTP: JSON commands and the SSE event stream (same wire as the apps).

pub mod artifacts;
pub mod files;
mod icons;
pub mod old_host;

use futures::StreamExt;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

use super::app::{After, Msg, SendReceipts};
use super::manage::Reply;
use crate::analytics::reported::{App as Reporter, Reported, ThreadRetryBlock, ThreadRetryStage, Track};
use crate::api::{RECALL_QUEUED_FOR_EDIT, SEND_TO_EXPECTED_THREAD, UPLOAD_TO_EXPECTED_THREAD};

pub(super) const UPDATE_FOR_THREAD_WRITE: &str = "Update the host to retry safely. Your draft was kept.";

pub(in crate::tui) enum SendMode {
    Normal,
    ThreadRetry(Option<FreshThreadNonce>),
    ThreadEdit { link: ThreadWrite, fresh: Option<FreshThreadNonce> },
}

static ONE_THREAD_REQUEST: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .retry(reqwest::retry::never())
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(0)
        .build()
        .expect("TLS setup failed: install the ca-certificates package")
});

pub(in crate::tui) struct ThreadWrite {
    pub connection: u64,
    pub receipts: SendReceipts,
}

#[derive(Clone)]
pub(in crate::tui) struct FreshThreadNonce {
    nonce: String,
    connection: u64,
    receipts: SendReceipts,
    used: Arc<AtomicBool>,
}

impl FreshThreadNonce {
    pub(in crate::tui) fn new(connection: u64, receipts: SendReceipts) -> Self {
        Self { nonce: uuid::Uuid::new_v4().to_string(), connection, receipts, used: Arc::default() }
    }

    pub(in crate::tui) fn sent(&self) -> Option<&str> {
        self.used.load(Ordering::Relaxed).then_some(&self.nonce)
    }

    pub(in crate::tui) fn unused_connection(&self) -> Option<u64> {
        self.sent().is_none().then_some(self.connection)
    }

    fn mark_attempt(&self) -> bool {
        self.receipts.start_thread_write(self.connection, || self.used.store(true, Ordering::Relaxed))
    }

    fn mark_not_dispatched(&self) {
        self.used.store(false, Ordering::Relaxed);
    }
}

fn retry_block(method: &str, status: reqwest::StatusCode) -> Option<(ThreadRetryStage, ThreadRetryBlock)> {
    let stage = match method {
        SEND_TO_EXPECTED_THREAD => ThreadRetryStage::Send,
        UPLOAD_TO_EXPECTED_THREAD => ThreadRetryStage::Upload,
        _ => return None,
    };
    let reason = match status {
        reqwest::StatusCode::NOT_FOUND => ThreadRetryBlock::UnsupportedHost,
        reqwest::StatusCode::BAD_REQUEST => ThreadRetryBlock::Refused,
        _ => return None,
    };
    Some((stage, reason))
}

/// Methods that start an agent or download something: they can take minutes.
const SLOW: [&str; 10] = [
    "agentMcp",
    "agentAuth",
    "agentAuthenticate",
    "agentModels",
    "setAgentEnv",
    "installConnector",
    "installSkill",
    "importConnectors",
    // Starts the connector to list its tools: as long as a check (90 s).
    "connectorDetails",
    // Saves the keys, then checks the connector before answering (up to 90 s).
    "credentialUpdateConnector",
];

pub const NOT_INSTALLED: &str = "The Codync host isn't set up on this computer yet.";
/// Opens the message of a host that answers on the port but refuses this user's token file (`token_refused`).
const TOKEN_REFUSED: &str = "The Codync host on this port isn't yours";

/// A host answers on the port but refuses this user's token file: it is another user's or another install's,
/// so installing again here can't help (the new service can't take the port).
pub(in crate::tui) fn token_refused() -> String {
    let file = crate::service::data_dir().join("token");
    format!(
        "{TOKEN_REFUSED}: it refuses your token ({}), so it belongs to another user or install. Start your own on a free port with `codync-host install --port <port>`, then run `codync-host tui --port <port>`.",
        file.display()
    )
}

/// Whether `error` is `call`'s answer from a host that refuses this user's token.
pub fn is_token_refused(error: &str) -> bool {
    error.starts_with(TOKEN_REFUSED)
}

/// How long a command keeps trying while the host can't be reached (it is restarting, say).
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(PartialEq, Eq)]
enum Recovery {
    Current,
    Rebuilding { resume_after: i64 },
    Retaining,
}

#[derive(Clone)]
pub struct Client {
    base: Arc<str>,
    /// `None`: this computer's token file, read on every use so an install mid-session is picked up.
    token: Option<Arc<str>>,
    /// The stream's resume cursor (0 = full catch-up).
    pub rev: Arc<AtomicI64>,
    #[cfg(test)]
    pub(in crate::tui) artifact_export_dir: Option<PathBuf>,
}

impl Client {
    pub fn new(base: &str, token: Option<&str>) -> Self {
        Self {
            base: base.trim_end_matches('/').into(),
            token: token.map(Into::into),
            rev: Arc::default(),
            #[cfg(test)]
            artifact_export_dir: None,
        }
    }

    pub(super) fn stream_covers(&self, rev: i64) -> bool {
        rev <= self.rev.load(Ordering::Relaxed)
    }

    pub fn token(&self) -> Option<String> {
        match &self.token {
            Some(t) => Some(t.to_string()),
            None => std::fs::read_to_string(crate::service::data_dir().join("token"))
                .ok()
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty()),
        }
    }

    pub async fn call(&self, method: &str, body: &Value) -> Result<Value, String> {
        let prepared;
        let body = if method == "setIcon" {
            prepared = icons::prepare(body).await.map_err(|e| format!("{e:#}"))?;
            &prepared
        } else {
            body
        };
        let token = self.token().ok_or(NOT_INSTALLED)?;
        let res = self.post(method, &token, body).await?;
        self.read_reply(method, token, res).await
    }

    async fn read_reply(&self, method: &str, token: String, res: reqwest::Response) -> Result<Value, String> {
        let status = res.status();
        if status == reqwest::StatusCode::UNAUTHORIZED && self.token.is_none() {
            return Err(token_refused());
        }
        if let Some((stage, reason)) = retry_block(method, status) {
            self.report_retry_block(token, stage, reason);
            if reason == ThreadRetryBlock::UnsupportedHost {
                tracing::warn!(reason = "unsupported_host", "thread retry refused");
                return Err(UPDATE_FOR_THREAD_WRITE.into());
            }
        }
        let ok = status.is_success();
        let v: Value = res.json().await.unwrap_or(Value::Null);
        if method == RECALL_QUEUED_FOR_EDIT
            && status == reqwest::StatusCode::NOT_FOUND
            && v["error"] == "unknown method"
        {
            return Err(UPDATE_FOR_THREAD_WRITE.into());
        }
        if ok { Ok(v) } else { Err(v["error"].as_str().unwrap_or("The host refused that.").to_owned()) }
    }

    async fn post(&self, method: &str, token: &str, body: &Value) -> Result<reqwest::Response, String> {
        let started = std::time::Instant::now();
        loop {
            let sent = self.request(crate::http(), method, token, body).send().await;
            match sent {
                Ok(res) => return Ok(res),
                // Nothing was sent, so any command is safe to repeat while the host comes back.
                // `hello` is the probe that says why it can't be reached, so it answers at once.
                Err(e) if e.is_connect() && method != "hello" && started.elapsed() < PATIENCE => {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                Err(e) => return Err(self.post_error(&e)),
            }
        }
    }

    async fn send_thread_replacement(
        &self,
        mut body: Value,
        fresh: &FreshThreadNonce,
        allow_original_retry: bool,
    ) -> Result<Value, String> {
        // No layer may replay a fresh nonce after the connection that justified it goes away.
        let method = SEND_TO_EXPECTED_THREAD;
        let token = self.token().ok_or(NOT_INSTALLED)?;
        let original_nonce = std::mem::replace(&mut body["clientNonce"], fresh.nonce.as_str().into());
        let request =
            self.request(&ONE_THREAD_REQUEST, method, &token, &body).build().map_err(|e| self.post_error(&e))?;
        let res = if fresh.mark_attempt() {
            match ONE_THREAD_REQUEST.execute(request).await {
                Ok(response) => response,
                Err(error) => {
                    if error.is_connect() {
                        // A connect failure on a single attempt did not dispatch the nonce.
                        fresh.mark_not_dispatched();
                        self.report_retry_block(token, ThreadRetryStage::Send, ThreadRetryBlock::ConnectionUnavailable);
                    }
                    return Err(self.post_error(&error));
                }
            }
        } else if allow_original_retry {
            // The proof expired before the nonce was promoted.
            body["clientNonce"] = original_nonce;
            self.post(method, &token, &body).await?
        } else {
            return Err("The host connection changed. Your draft was kept.".into());
        };
        self.read_reply(method, token, res).await
    }

    async fn thread_write(&self, link: &ThreadWrite, method: &str, body: &Value) -> Result<Value, String> {
        let token = self.token().ok_or(NOT_INSTALLED)?;
        let request =
            self.request(&ONE_THREAD_REQUEST, method, &token, body).build().map_err(|e| self.post_error(&e))?;
        if !link.receipts.start_thread_write(link.connection, || {}) {
            return Err("The host connection changed. Your draft was kept.".into());
        }
        let res = ONE_THREAD_REQUEST.execute(request).await.map_err(|e| self.post_error(&e))?;
        self.read_reply(method, token, res).await
    }

    pub(super) fn spawn_thread_recall(&self, link: ThreadWrite, body: Value, after: After, tx: UnboundedSender<Msg>) {
        let client = self.clone();
        tokio::spawn(async move {
            let reply = client.thread_write(&link, RECALL_QUEUED_FOR_EDIT, &body).await;
            let _ = tx.send(Msg::Reply(after, reply));
        });
    }

    fn request(&self, http: &reqwest::Client, method: &str, token: &str, body: &Value) -> reqwest::RequestBuilder {
        http.post(format!("{}/api/{method}", self.base))
            .bearer_auth(token)
            .json(body)
            .timeout(Duration::from_secs(if SLOW.contains(&method) { 11 * 60 } else { 60 }))
    }

    fn post_error(&self, error: &reqwest::Error) -> String {
        if error.is_timeout() {
            "The host took too long to answer.".to_owned()
        } else {
            format!("Can't reach codync-host at {}. Is it running?", self.base)
        }
    }

    fn report_retry_block(&self, token: String, stage: ThreadRetryStage, reason: ThreadRetryBlock) {
        let client = self.clone();
        let body = Track::body(Reporter::Tui, Reported::ThreadRetryBlocked { stage, reason });
        tokio::spawn(async move {
            match client.post("track", &token, &body).await {
                Ok(res) if res.status().is_success() => {}
                Ok(res) => tracing::debug!(status = %res.status(), "host declined thread retry analytics"),
                Err(_) => tracing::debug!("couldn't reach the host for thread retry analytics"),
            }
        });
    }

    /// Sends a panic of this terminal UI to the host (`reportError`) before the process ends:
    /// from a thread and runtime of its own, since the panicking thread may be driving this one.
    pub fn report_panic(&self, info: &std::panic::PanicHookInfo<'_>) {
        use crate::analytics::errors::{Process, Report};
        let (Some(token), Ok(body)) = (self.token(), serde_json::to_value(Report::panic(info, Process::Tui))) else {
            return;
        };
        let url = format!("{}/api/reportError", self.base);
        let _ = std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
            let sent =
                reqwest::Client::new().post(url).bearer_auth(token).json(&body).timeout(Duration::from_secs(3)).send();
            let _ = rt.block_on(sent);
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

    pub(super) fn spawn_bot_snapshot(&self, id: String, host: String, after: After, tx: UnboundedSender<Msg>) {
        let client = self.clone();
        tokio::spawn(async move {
            let read = async {
                match client.call("getBot", &json!({"botId": id})).await {
                    Ok(mut v) if v["hostId"].as_str() == Some(&host) => v
                        .get_mut("bot")
                        .map(Value::take)
                        .ok_or_else(|| "The host did not send a bot snapshot.".to_owned()),
                    Ok(_) => Err("The host changed.".to_owned()),
                    Err(error) if error == "unknown method" => client.legacy_bot_snapshot(&id, &host).await,
                    Err(error) => Err(error),
                }
            };
            let result = tokio::time::timeout(Duration::from_secs(10), read)
                .await
                .unwrap_or_else(|_| Err("The host took too long to answer.".to_owned()));
            let _ = tx.send(Msg::Reply(after, result.map(|bot| json!({"bot": bot}))));
        });
    }

    async fn legacy_bot_snapshot(&self, id: &str, host: &str) -> Result<Value, String> {
        const INCOMPLETE: &str = "The host did not send a complete bot snapshot.";
        let token = self.token().ok_or(NOT_INSTALLED)?;
        let response = crate::http()
            .get(format!("{}/events?since=0&client=tui", self.base))
            .bearer_auth(token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| e.to_string())?;
        let mut events = std::pin::pin!(sse_values(response));
        let Some(Ok(hello)) = events.next().await else { return Err("The host did not send a snapshot.".to_owned()) };
        if hello["type"] != "hello" || hello["hostId"].as_str() != Some(host) {
            return Err("The host changed.".to_owned());
        }
        let mut remaining = hello["catchUp"].as_u64();
        while remaining != Some(0) {
            let Some(event) = events.next().await else { return Err(INCOMPLETE.to_owned()) };
            let mut event = event.map_err(|e| e.to_string())?;
            match event["type"].as_str() {
                None | Some("hello" | "resync") => return Err(INCOMPLETE.to_owned()),
                Some("bot") => {
                    let found = event["bot"]["id"].as_str().ok_or(INCOMPLETE)?;
                    if found == id && event["bot"]["deleted"] != true {
                        return Ok(event["bot"].take());
                    }
                }
                _ => {}
            }
            remaining = remaining.map(|count| count - 1);
        }
        Ok(Value::Null)
    }

    /// Uploads `files` in 384 KiB chunks (under the channel's message limit, like the apps), then sends
    /// `body` with them attached; a `taskId` in it puts them in that task's thread. The reply comes back as `Msg::Reply(after, …)`.
    pub(super) fn spawn_send(
        &self,
        mode: SendMode,
        mut body: Value,
        files: Vec<PathBuf>,
        after: After,
        tx: UnboundedSender<Msg>,
    ) -> tokio::task::AbortHandle {
        use base64::Engine as _;
        const CHUNK: usize = 384 * 1024;
        const MAX: u64 = 100 * 1024 * 1024;
        let c = self.clone();
        let (send_method, upload_method) = match &mode {
            SendMode::ThreadRetry(_) | SendMode::ThreadEdit { .. } => {
                (SEND_TO_EXPECTED_THREAD, UPLOAD_TO_EXPECTED_THREAD)
            }
            SendMode::Normal => ("send", "upload"),
        };
        tokio::spawn(async move {
            let upload = async {
                let mut ids = Vec::new();
                for path in &files {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let data = tokio::fs::read(path).await.map_err(|e| format!("Can't read {name}: {e}"))?;
                    if data.len() as u64 > MAX {
                        return Err(format!("{name} is over 100 MB."));
                    }
                    let id = uuid::Uuid::new_v4().to_string();
                    let mut offset = 0;
                    loop {
                        let end = (offset + CHUNK).min(data.len());
                        let chunk = base64::engine::general_purpose::STANDARD.encode(&data[offset..end]);
                        let done = end == data.len();
                        let mut part = json!({"botId": body["botId"], "taskId": body["taskId"], "uploadId": id,
                                             "name": name, "offset": offset, "data": chunk, "done": done});
                        if let Some(thread) = body.get("expectedThreadId") {
                            part["expectedThreadId"] = thread.clone();
                        }
                        match &mode {
                            SendMode::ThreadEdit { link, .. } => c.thread_write(link, upload_method, &part).await?,
                            _ => c.call(upload_method, &part).await?,
                        };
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
                if !all.is_empty() {
                    body["attachments"] = all.into();
                }
                match &mode {
                    SendMode::ThreadRetry(Some(fresh)) => c.send_thread_replacement(body, fresh, true).await,
                    SendMode::ThreadEdit { fresh: Some(fresh), .. } => {
                        c.send_thread_replacement(body, fresh, false).await
                    }
                    SendMode::ThreadEdit { link, .. } => c.thread_write(link, send_method, &body).await,
                    _ => c.call(send_method, &body).await,
                }
            };
            let _ = tx.send(Msg::Reply(after, upload.await));
        })
        .abort_handle()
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
            let Some(token) = c.token() else { return };
            let res = crate::http().get(format!("{}/term/{id}", c.base)).bearer_auth(token).send().await;
            let Ok(res) = res.and_then(reqwest::Response::error_for_status) else {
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
                let dir = dirs::download_dir().or_else(dirs::home_dir).ok_or("No Downloads folder")?;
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
                    tokio::fs::write(&path, data).await.map_err(|e| format!("Can't save {name}: {e}"))?;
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
            let mut host_id: Option<String> = None;
            // Restore detection still needs a revision while the resume cursor is zero.
            let mut mirror_rev = 0;
            let mut send_receipts = SendReceipts::default();
            let mut recovery = Recovery::Current;
            let rewind = |recovery: &mut Recovery,
                          mirror_rev: &mut i64,
                          send_receipts: &mut SendReceipts,
                          connection,
                          resume_after| {
                *recovery = Recovery::Rebuilding { resume_after };
                *mirror_rev = resume_after;
                send_receipts.invalidate_mirror();
                *send_receipts = SendReceipts::for_connection(connection);
                c.rev.store(0, Ordering::Relaxed);
                tx.send(Msg::Rewind(send_receipts.clone())).is_ok()
            };
            'connect: loop {
                let since = c.rev.load(Ordering::Relaxed);
                // This request can only judge RPC revisions accepted before it began.
                let (connection, rpc_revs) = send_receipts.begin_request();
                let without_library = since.max(mirror_rev).max(rpc_revs.other);
                let before_request = without_library.max(rpc_revs.library);
                let url = format!("{}/events?since={since}&client=tui", c.base);
                let response = match c.token() {
                    Some(token) => crate::http().get(url).bearer_auth(token).send().await.ok(),
                    None => None,
                };
                if response.as_ref().is_some_and(|res| artifacts::access_refused(res.status()))
                    && tx.send(Msg::ArtifactAccessRefused).is_err()
                {
                    return;
                }
                if let Some(res) = response.filter(|res| res.status().is_success()) {
                    if tx.send(Msg::Online).is_err()
                        || tx.send(Msg::Connected { since, connection, send_receipts: send_receipts.clone() }).is_err()
                    {
                        return;
                    }
                    if recovery == Recovery::Retaining && tx.send(Msg::ReplayStarted).is_err() {
                        return;
                    }
                    let mut catch_up_left: Option<u64> = None;
                    let mut hello_rev = None;
                    let mut confirming_replay = recovery != Recovery::Current;
                    let mut unreadable = false;
                    let mut events = std::pin::pin!(sse_values(res));
                    while let Some(v) = events.next().await {
                        let v = match v {
                            Ok(v) => v,
                            // A dropped connection reconnects from the last rev, like the stream ending.
                            Err(SseError::Read(_)) => break,
                            Err(SseError::Json(_)) => {
                                // Never skip what we can't read: start over from scratch.
                                unreadable = true;
                                break;
                            }
                        };
                        let rev = v["rev"].as_i64();
                        let live_revision = match v["type"].as_str() {
                            Some("resync") => break,
                            Some("hello") => {
                                let id = v["hostId"].as_str();
                                let same_host = id.is_some() && id == host_id.as_deref();
                                let restored = same_host && rev.is_some_and(|rev| rev < before_request);
                                let replaced = id.is_some() && host_id.is_some() && !same_host;
                                if let Some(id) = id.filter(|_| !same_host) {
                                    host_id = Some(id.to_owned());
                                    mirror_rev = 0;
                                }
                                if restored || replaced {
                                    if restored && rev.is_some_and(|rev| rev >= without_library) {
                                        let body = Track::body(Reporter::Tui, Reported::TuiLibraryRestoreDetected);
                                        c.spawn_call("track", body, After::Tracked, tx.clone());
                                    }
                                    // This hello preceded the next full snapshot, so it can bound a later resume.
                                    let resume_after = if since > 0 { rev.unwrap_or_default() } else { 0 };
                                    if !rewind(
                                        &mut recovery,
                                        &mut mirror_rev,
                                        &mut send_receipts,
                                        connection,
                                        resume_after,
                                    ) {
                                        return;
                                    }
                                    if since > 0 {
                                        continue 'connect;
                                    }
                                    confirming_replay = true;
                                }
                                hello_rev = rev;
                                catch_up_left = v["catchUp"].as_u64();
                                false
                            }
                            _ => {
                                if recovery != Recovery::Current
                                    && let Some(rev) = rev
                                {
                                    mirror_rev = mirror_rev.max(rev);
                                }
                                let live = rev.is_some_and(|r| {
                                    r > 0
                                        && catch_up_left
                                            .map_or_else(|| hello_rev.is_some_and(|h| r > h), |left| left == 0)
                                });
                                if let Some(left) = &mut catch_up_left {
                                    *left = left.saturating_sub(1);
                                }
                                live
                            }
                        };
                        let replay_complete = confirming_replay && (catch_up_left == Some(0) || live_revision);
                        let commit_before_live = replay_complete && live_revision && recovery == Recovery::Retaining;
                        if replay_complete {
                            confirming_replay = false;
                            mirror_rev = mirror_rev.max(hello_rev.unwrap_or_default());
                            if !live_revision {
                                if let Recovery::Rebuilding { resume_after } = recovery {
                                    c.rev.fetch_max(resume_after, Ordering::Relaxed);
                                }
                                recovery = Recovery::Retaining;
                            }
                        }
                        // Snapshot revisions can run ahead of buffered live events.
                        if live_revision {
                            recovery = Recovery::Current;
                        }
                        if recovery == Recovery::Current
                            && let Some(rev) = rev
                        {
                            c.rev.fetch_max(rev, Ordering::Relaxed);
                        }
                        if commit_before_live && tx.send(Msg::ReplayComplete).is_err() {
                            return;
                        }
                        if tx.send(Msg::Event(v)).is_err() {
                            return;
                        }
                        if replay_complete && !commit_before_live && tx.send(Msg::ReplayComplete).is_err() {
                            return;
                        }
                    }
                    let incomplete = since == 0
                        && recovery != Recovery::Retaining
                        && (matches!(recovery, Recovery::Rebuilding { .. })
                            || catch_up_left.is_some_and(|left| left > 0));
                    if (unreadable || incomplete)
                        && !rewind(&mut recovery, &mut mirror_rev, &mut send_receipts, connection, 0)
                    {
                        return;
                    }
                }
                send_receipts.invalidate_connection();
                if tx.send(Msg::Disconnected { since: c.rev.load(Ordering::Relaxed) }).is_err() {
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
    #[test]
    fn a_thread_retry_block_is_distinct_from_an_unrelated_write_failure() {
        use super::{ThreadRetryBlock, ThreadRetryStage, retry_block};
        use reqwest::StatusCode;

        assert_eq!(
            retry_block(super::UPLOAD_TO_EXPECTED_THREAD, StatusCode::BAD_REQUEST),
            Some((ThreadRetryStage::Upload, ThreadRetryBlock::Refused))
        );
        assert_eq!(retry_block("upload", StatusCode::BAD_REQUEST), None);
        assert_eq!(retry_block(super::UPLOAD_TO_EXPECTED_THREAD, StatusCode::UNAUTHORIZED), None);
        assert_eq!(retry_block(super::SEND_TO_EXPECTED_THREAD, StatusCode::INTERNAL_SERVER_ERROR), None);
    }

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
    async fn a_fresh_thread_retry_does_not_replay_on_a_replacement_connection() {
        use super::{After, Client, FreshThreadNonce, Msg, SendMode, SendReceipts, json};
        use std::time::Duration;
        use tokio::{net::TcpSocket, sync::mpsc, time::timeout};

        let socket = TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap(); // Bound, but not listening yet.
        let client = Client::new(&format!("http://{}", socket.local_addr().unwrap()), Some("t"));
        let receipts = SendReceipts::default();
        let connection = receipts.thread_read_connection().unwrap();
        let fresh = FreshThreadNonce::new(connection, receipts.clone());
        let original = json!({"botId": "bot", "taskId": "task", "expectedThreadId": "thread",
                              "text": "retry this", "clientNonce": "original", "attachments": ["saved-file"]});
        let (tx, mut replies) = mpsc::unbounded_channel();
        client.spawn_send(
            SendMode::ThreadRetry(Some(fresh.clone())),
            original.clone(),
            vec![],
            After::Nothing,
            tx.clone(),
        );

        let first = timeout(Duration::from_secs(3), replies.recv()).await;
        receipts.invalidate_mirror();
        let listener = socket.listen(16).unwrap();
        let (seen, mut requests) = mpsc::unbounded_channel();
        let (recorded, mut reports) = mpsc::unbounded_channel();
        let router = axum::Router::new()
            .route(
                "/api/sendToExpectedThread",
                axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| async move {
                    seen.send(body).unwrap();
                    axum::Json(json!({}))
                }),
            )
            .route(
                "/api/track",
                axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| async move {
                    recorded.send(body).unwrap();
                    axum::Json(json!({}))
                }),
            );
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        // The old retry loop reaches the replacement host and replies with success here.
        let reply = match first {
            Ok(reply) => reply,
            Err(_) => timeout(Duration::from_secs(3), replies.recv()).await.unwrap(),
        };
        assert!(matches!(reply, Some(Msg::Reply(After::Nothing, Err(error))) if error.starts_with("Can't reach")));
        assert!(fresh.sent().is_none(), "a refused connection did not dispatch the fresh nonce");
        assert!(matches!(requests.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
        assert_eq!(
            timeout(Duration::from_secs(3), reports.recv()).await.unwrap(),
            Some(
                json!({"event": "thread_retry_blocked", "app": "tui", "stage": "send", "reason": "connection_unavailable"})
            )
        );

        client.spawn_send(SendMode::ThreadRetry(None), original.clone(), vec![], After::Nothing, tx);
        assert_eq!(timeout(Duration::from_secs(3), requests.recv()).await.unwrap(), Some(original));
        assert!(matches!(
            timeout(Duration::from_secs(3), replies.recv()).await.unwrap(),
            Some(Msg::Reply(After::Nothing, Ok(_)))
        ));
    }

    #[tokio::test]
    async fn an_interrupted_thread_retry_keeps_its_possibly_dispatched_nonce() {
        use super::{After, Client, FreshThreadNonce, SendMode, SendReceipts, json};
        use std::time::Duration;
        use tokio::{net::TcpListener, sync::mpsc, time::timeout};

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(&format!("http://{}", listener.local_addr().unwrap()), Some("t"));
        let (seen, mut requests) = mpsc::unbounded_channel();
        let router = axum::Router::new().route(
            "/api/sendToExpectedThread",
            axum::routing::post(move |axum::Json(body): axum::Json<serde_json::Value>| async move {
                seen.send(body).unwrap();
                std::future::pending::<axum::Json<serde_json::Value>>().await
            }),
        );
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let receipts = SendReceipts::default();
        let fresh = FreshThreadNonce::new(receipts.thread_read_connection().unwrap(), receipts.clone());
        let mut body = json!({"botId": "bot", "taskId": "task", "expectedThreadId": "thread",
                              "text": "retry this", "clientNonce": "original", "attachments": ["saved-file"]});
        let (tx, mut replies) = mpsc::unbounded_channel();
        let task =
            client.spawn_send(SendMode::ThreadRetry(Some(fresh.clone())), body.clone(), vec![], After::Nothing, tx);
        body["clientNonce"] = fresh.nonce.as_str().into();
        assert_eq!(timeout(Duration::from_secs(3), requests.recv()).await.unwrap(), Some(body));

        receipts.invalidate_mirror();
        task.abort();
        assert!(timeout(Duration::from_secs(3), replies.recv()).await.unwrap().is_none());
        assert_eq!(fresh.sent(), Some(fresh.nonce.as_str()));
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
        assert!(super::is_token_refused(&from_file), "{from_file}");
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
