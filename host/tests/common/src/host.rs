//! A real host on disposable data, and what the end-to-end tests ask of it.

use serde_json::{Value, json};
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
    process::Child,
    time::{Duration, Instant},
};

pub struct Host {
    child: Child,
    /// The host's `CODYNC_HOME`.
    pub home: PathBuf,
    /// `http://127.0.0.1:<port>`.
    pub base: String,
    pub token: String,
    /// What [`Self::start_with`] set on top of the test host's own, kept by [`Self::restart`].
    env: Vec<(String, OsString)>,
}

impl Drop for Host {
    fn drop(&mut self) {
        // A host whose agents run under shims leaves them running however it stops: killed, then its shims told to stop
        // theirs, it leaves none behind.
        if self.shims() {
            self.crash();
            stop_shims(&self.home);
        } else {
            super::stop(&mut self.child);
        }
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

/// Where a host on `home` keeps its shims' sockets: as the host works it out (`agent::shim::sockets_dir`).
pub fn shims_dir(home: &std::path::Path) -> PathBuf {
    use sha2::Digest as _;
    let own = home.join("shims");
    if own.as_os_str().len() + 1 + 16 + ".sock".len() <= 100 {
        return own;
    }
    let digest = sha2::Sha256::digest(home.as_os_str().as_encoded_bytes());
    let name = digest.iter().take(6).fold(String::new(), |name, b| name + &format!("{b:02x}"));
    std::env::var_os("XDG_RUNTIME_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("codync-shims-{name}"))
}

/// Tells every shim of a host on `home` to stop its agent, and waits until each is gone. Windows has no shims.
#[cfg(not(unix))]
pub fn stop_shims(_home: &std::path::Path) {}

/// Tells every shim of a host on `home` to stop its agent, and waits until each is gone.
#[cfg(unix)]
pub fn stop_shims(home: &std::path::Path) {
    use std::io::{BufRead, Write};
    let Ok(entries) = std::fs::read_dir(shims_dir(home)) else { return };
    for socket in entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "sock")) {
        let Ok(mut stream) = std::os::unix::net::UnixStream::connect(&socket) else { continue };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let _ = stream.write_all(b"{\"t\":\"kill\"}\n");
        // The shim closes the connection once its agent is gone.
        for _ in std::io::BufReader::new(stream).lines() {}
    }
}

impl Host {
    pub async fn start() -> Self {
        Self::start_with(&[]).await
    }

    /// [`Self::start`] with `env` on top of the test host's own.
    pub async fn start_with(env: &[(&str, &OsStr)]) -> Self {
        Self::start_in(std::env::temp_dir().join(format!("codync-memory-e2e-{}", uuid::Uuid::new_v4())), env).await
    }

    /// [`Self::start_with`] on data folder `home`, made and removed with the host: outside the temporary folders for a
    /// bot whose own folder the OS sandbox must hold.
    pub async fn start_in(home: PathBuf, env: &[(&str, &OsStr)]) -> Self {
        let (child, base) = super::serve_with(&home, env).await;
        let token = std::fs::read_to_string(home.join("token"))
            .expect("a host that answers has written its token")
            .trim()
            .to_owned();
        let env = env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        Self { child, home, base, token, env }
    }

    /// Whether its bots' agents run under shims.
    pub fn shims(&self) -> bool {
        self.env.iter().any(|(k, v)| k == "CODYNC_AGENT_SHIMS" && v == "on")
    }

    /// The host's process id.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// How the host process ended, if it has.
    pub fn exited(&mut self) -> Option<std::process::ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// Kills the host outright, as a crash would. `restart` starts it again.
    pub fn crash(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Stops the host, lets `between` change its files, and starts it again on the same data and env.
    pub async fn restart(&mut self, between: impl FnOnce(&std::path::Path)) {
        self.restart_on(between, None).await;
    }

    /// [`Self::restart`] with `env` on top of what it started with.
    pub async fn restart_with(&mut self, env: &[(&str, &OsStr)]) {
        self.env.extend(env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
        self.restart(|_| {}).await;
    }

    /// [`Self::restart`] on the same port, as an installed host comes back: what a kept agent's Codync servers
    /// (`codync-host mcp … --port`) call still reaches it. Only where that matters: another test may take the port.
    pub async fn restart_on_same_port(&mut self, between: impl FnOnce(&std::path::Path)) {
        let port = self.base.rsplit(':').next().and_then(|port| port.parse().ok());
        self.restart_on(between, port).await;
    }

    async fn restart_on(&mut self, between: impl FnOnce(&std::path::Path), port: Option<u16>) {
        super::stop(&mut self.child);
        between(&self.home);
        let env: Vec<(&str, &OsStr)> = self.env.iter().map(|(k, v)| (k.as_str(), v.as_os_str())).collect();
        let (child, base) = super::serve_on(&self.home, &env, port).await;
        self.child = child;
        self.base = base;
    }

    pub async fn post(&self, method: &str, body: &Value) -> (bool, Value) {
        let response = reqwest::Client::new()
            .post(format!("{}/api/{method}", self.base))
            .bearer_auth(&self.token)
            .json(body)
            .timeout(Duration::from_mins(2))
            .send()
            .await
            .expect("the test host answers its API");
        let ok = response.status().is_success();
        (ok, response.json().await.expect("the host answers in JSON"))
    }

    pub async fn call(&self, method: &str, body: Value) -> Value {
        let (ok, body) = self.post(method, &body).await;
        assert!(ok, "{method}: {body}");
        body
    }

    /// A call that must be refused: its error text.
    pub async fn refused(&self, method: &str, body: Value) -> String {
        let (ok, body) = self.post(method, &body).await;
        assert!(!ok, "{method} should have been refused: {body}");
        body["error"].as_str().unwrap_or_default().to_owned()
    }

    pub async fn bot(&self, name: &str, mode: &str) -> String {
        let bot = json!({"name": name, "backend": "custom", "command": "unused", "connectors": [], "mode": mode});
        self.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot answers the new bot").to_owned()
    }

    /// The event stream (its catch-up, then live events), each event as it arrives.
    pub async fn events(&self) -> tokio::sync::mpsc::UnboundedReceiver<Value> {
        use futures::StreamExt as _;
        let response = reqwest::Client::new()
            .get(format!("{}/events?client=test", self.base))
            .bearer_auth(&self.token)
            .send()
            .await
            .expect("open the event stream");
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            let (mut body, mut buf) = (response.bytes_stream(), String::new());
            while let Some(Ok(chunk)) = body.next().await {
                buf.push_str(&String::from_utf8_lossy(&chunk));
                while let Some(i) = buf.find('\n') {
                    let line: String = buf.drain(..=i).collect();
                    if let Some(data) = line.trim_end().strip_prefix("data:")
                        && let Ok(event) = serde_json::from_str(data.trim_start())
                        && tx.send(event).is_err()
                    {
                        return;
                    }
                }
            }
        });
        rx
    }

    /// What a client holds after catching up (see `common::snapshot`).
    pub async fn snapshot(&self) -> Value {
        super::snapshot(&self.base, &self.token).await
    }

    pub async fn memory(&self, bot: &str) -> Value {
        self.call("memory", json!({"botId": bot})).await
    }

    pub async fn tool(&self, bot: &str, name: &str, arguments: Value) -> Value {
        self.call("memoryCall", json!({"botId": bot, "name": name, "arguments": arguments})).await
    }

    pub async fn tool_refused(&self, bot: &str, name: &str, arguments: Value) -> String {
        self.refused("memoryCall", json!({"botId": bot, "name": name, "arguments": arguments})).await
    }

    /// A memory layer's folder: a bot's own, or the shared one (`None`).
    pub fn memory_folder(&self, bot: Option<&str>) -> PathBuf {
        bot.map_or_else(|| self.home.join("shared-memory"), |bot| self.home.join("bots").join(bot).join("bot-memory"))
    }

    /// Writes a memory file the way an editor would, already settled, so the host's next scan takes it.
    pub fn write_memory(&self, bot: Option<&str>, name: &str, content: &str) {
        let dir = self.memory_folder(bot);
        std::fs::create_dir_all(&dir).expect("create the memory folder");
        let path = dir.join(name);
        std::fs::write(&path, content).expect("write the memory file");
        let file = std::fs::File::options().write(true).open(&path).expect("open the memory file just written");
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(5)).expect("date the memory file");
    }

    /// A bot running `tests/fixtures/<fixture>` with `args`.
    pub async fn fixture_bot(&self, name: &str, fixture: &str, args: &str) -> String {
        let command = super::fixture_command(fixture, args);
        let bot = json!({"name": name, "backend": "custom", "command": command, "connectors": [], "notify": false});
        self.call("createBot", bot).await["bot"]["id"].as_str().expect("createBot answers the new bot").to_owned()
    }

    /// A bot running `tests/fixtures/team_agent.py` that can work at every level: its agent lists a mode for each.
    pub async fn able_bot(&self, name: &str) -> String {
        let bot = self.fixture_bot(name, "team_agent.py", "").await;
        let modes = [json!({"id": "bypassPermissions", "name": "Bypass"}), json!({"id": "default", "name": "Default"})];
        let listed = json!({"modes": {"currentModeId": "bypassPermissions", "availableModes": modes}});
        std::fs::write(self.workspace(&bot).join("modes.json"), listed.to_string()).expect("write the agent's modes");
        bot
    }

    /// The bot every new host makes by itself, in the background. A test that counts the bots, or has one change the
    /// team, waits for it first: made while a card waits, it turns the change down.
    pub async fn lead(&self) -> String {
        let mut lead = None;
        super::eventually("the host made its lead bot", Duration::from_secs(60), async || {
            let sync = self.snapshot().await;
            let bots = sync["bots"].as_array().expect("the bots are a list");
            lead = bots.iter().find(|b| b["lead"] == true).and_then(|b| b["id"].as_str()).map(str::to_owned);
            lead.is_some()
        })
        .await;
        lead.expect("waited for above")
    }

    /// That bot, put on `tests/fixtures/<fixture>` with `args`. A test whose host keeps its own clock
    /// (`CODYNC_BUILT_IN_SCHEDULES=on`) does this first, or that bot's check-in could start a real agent.
    pub async fn scripted_lead(&self, fixture: &str, args: &str) -> String {
        let lead = self.lead().await;
        let command = super::fixture_command(fixture, args);
        self.call("updateBot", json!({"id": lead, "backend": "custom", "command": command})).await;
        lead
    }

    /// Waits until a task in `bot`'s box is as `is` says (`what`, in words).
    pub async fn task(&self, bot: &str, what: &str, is: impl Fn(&Value) -> bool) {
        super::eventually(what, Duration::from_secs(30), async || {
            super::bot(&self.snapshot().await, bot)["work"].as_array().is_some_and(|tasks| tasks.iter().any(&is))
        })
        .await;
    }

    /// Sends `text` and waits for the bot's reply, and for its turn to be over: the reply shows a little before the
    /// turn's end is saved, and a host stopped in between resumes the turn.
    pub async fn reply(&self, bot: &str, text: &str) {
        let finals = |history: &Value| {
            history["entries"]
                .as_array()
                .expect("history lists entries")
                .iter()
                .filter(|e| e["kind"] == "agent" && e["data"]["final"] == true)
                .count()
        };
        let before = finals(&self.call("history", json!({"botId": bot})).await);
        let nonce = uuid::Uuid::new_v4().to_string();
        self.call("send", json!({"botId": bot, "text": text, "clientNonce": nonce})).await;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let history = self.call("history", json!({"botId": bot})).await;
            if finals(&history) > before && super::bot(&self.snapshot().await, bot)["status"] != "working" {
                return;
            }
            assert!(Instant::now() < deadline, "{bot} didn't answer {text:?}: {history}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// `bot`'s folder, where its fixture agent runs.
    pub fn workspace(&self, bot: &str) -> PathBuf {
        self.home.join("bots").join(bot).join("workspace")
    }

    /// The JSON lines a fixture agent logged to `file` in a bot's workspace (none before it started).
    pub fn log(&self, bot: &str, file: &str) -> Vec<Value> {
        super::json_lines(&self.workspace(bot).join(file))
    }

    /// The requests a fixture agent (`instructions_agent.py`, `steer_agent.py`) logged in a bot's workspace.
    pub fn requests(&self, bot: &str, method: &str) -> Vec<Value> {
        self.log(bot, "requests.jsonl").into_iter().filter(|r| r["method"] == method).collect()
    }

    /// The text of every prompt a bot's agent got, oldest first.
    pub fn prompts(&self, bot: &str) -> Vec<String> {
        self.requests(bot, "session/prompt")
            .iter()
            .map(|r| r["params"]["prompt"][0]["text"].as_str().expect("a prompt starts with text").to_owned())
            .collect()
    }
}
