//! Bots' agents outlive a host restart: each one runs under a shim (`codync_agent::shim`), so a host that stops
//! mid-turn (an update, a restart) leaves the agent working, and the next host takes the turn over where it is
//! (`Actor::adopt_turn`). A record per bot says which shim holds the turn it left.

use crate::LockExt;
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest as _;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

static SHIM: OnceLock<codync_agent::shim::Shim> = OnceLock::new();

/// A record left for a bot whose actor never starts to take it (deleted meanwhile) is let go after this.
const UNCLAIMED: Duration = Duration::from_mins(2);
const RECORD: &str = "agent.kept.";

/// Bots' agents start under shims from now on: the running host only, so tests and one-off commands keep theirs.
pub fn enable() {
    // The test suite's hosts keep their agents as their children (`tests/common`), so a stopped one leaves none behind.
    if !cfg!(unix) || std::env::var_os("CODYNC_AGENT_SHIMS").is_some_and(|v| v == "off") {
        return;
    }
    match std::env::current_exe().and_then(|exe| program(&exe)) {
        Ok(program) => {
            let _ = SHIM.set(codync_agent::shim::Shim { program, args: vec![SUBCOMMAND.into()], dir: dir() });
        }
        Err(error) => tracing::warn!(%error, "agents won't outlive the host: its executable couldn't be copied"),
    }
}

/// The program shims run: a copy of this host's executable in its data folder, so an install that replaces the
/// installed one (or, on Linux, can't write it while it runs) never touches a running shim. The copy before it goes; a
/// shim still running it keeps it readable until it ends.
fn program(exe: &Path) -> std::io::Result<PathBuf> {
    let meta = std::fs::metadata(exe)?;
    let stamp = meta.modified()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let name = format!("codync-host-{}-{stamp}", meta.len());
    let folder = crate::service::data_dir().join("shim");
    std::fs::create_dir_all(&folder)?;
    let copy = folder.join(&name);
    if !copy.exists() {
        // Whole or not at all: a copy cut short is never run.
        let part = folder.join(format!(".{name}.{}", std::process::id()));
        std::fs::copy(exe, &part)?;
        std::fs::rename(&part, &copy)?;
    }
    for old in std::fs::read_dir(&folder)?.flatten().map(|e| e.path()).filter(|p| *p != copy) {
        let _ = std::fs::remove_file(old);
    }
    Ok(copy)
}

/// The hidden `codync-host` subcommand that runs a shim.
pub const SUBCOMMAND: &str = "agent-shim";

/// How bots' agents start under shims, once [`enable`]d.
pub fn shim() -> Option<&'static codync_agent::shim::Shim> {
    SHIM.get()
}

fn enabled() -> bool {
    SHIM.get().is_some()
}

/// Where shims' sockets go: this host's own data folder, so a Dev or sandbox host never takes another's agents. A data
/// folder too deep for a socket path gets a folder of its own in this user's temporary folder instead.
fn dir() -> PathBuf {
    let data = crate::service::data_dir();
    let own = data.join("shims");
    // A socket's name (`<16 hex>.sock`) and its slash, under the length every Unix takes.
    if own.as_os_str().len() + 22 <= 100 {
        return own;
    }
    let digest = sha2::Sha256::digest(data.as_os_str().as_encoded_bytes());
    let name = digest.iter().take(6).fold(String::from("codync-shims-"), |mut name, b| {
        let _ = write!(name, "{b:02x}");
        name
    });
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from).join(name)
}

/// A bot's turn the host left running in its agent's shim as it stopped.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct Kept {
    pub socket: PathBuf,
    /// The last line of the agent's the host handled.
    pub ack: u64,
    /// The turn's `session/prompt`.
    pub prompt: i64,
    pub session: String,
    pub backend: String,
    pub command: String,
    /// The agent's `initialize` answer.
    pub init: Value,
    /// What the turn had shown so far, for what the agent says next to land on it: its tool calls' entries by call
    /// id, its plan's entry, the messages it sent, its last text, and the user's message it answers.
    pub tools: HashMap<String, String>,
    pub plan_entry: Option<String>,
    pub sent: Vec<String>,
    pub last_text: Option<String>,
    pub message: Option<String>,
    /// Codync's MCP servers the session knows by another name (`codync_agent::mcp_names`).
    pub renamed: Option<codync_agent::mcp_names::Renamed>,
}

/// Saves `kept` for `bot`'s next actor.
pub(crate) fn save(store: &Store, bot: &str, kept: &Kept) -> Result<()> {
    store.kv_set(&record(bot), &serde_json::to_string(kept)?)
}

/// The turns the last host left running, until each bot's actor takes its own.
#[derive(Default, Clone)]
pub struct Adoptions(Arc<Mutex<HashMap<String, Kept>>>);

impl Adoptions {
    /// Reads the records the last host left, and stops every shim none of them names. Before any actor starts.
    pub fn restore(&self, hub: &Arc<crate::hub::Hub>) {
        let store = &hub.store;
        let mut kept = HashMap::new();
        for key in store.kv_prefix(RECORD) {
            match key.strip_prefix(RECORD).zip(store.kv_get(&key).and_then(|v| serde_json::from_str::<Kept>(&v).ok())) {
                Some((bot, record)) if enabled() => {
                    kept.insert(bot.to_owned(), record);
                }
                _ => forget(store, &key),
            }
        }
        let named: std::collections::HashSet<PathBuf> = kept.values().map(|k| k.socket.clone()).collect();
        let orphans: Vec<PathBuf> =
            codync_agent::shim::sockets(&dir()).into_iter().filter(|socket| !named.contains(socket)).collect();
        *self.0.locked() = kept;
        let (unclaimed, hub) = (self.clone(), hub.clone());
        tokio::spawn(async move {
            for socket in orphans {
                codync_agent::shim::kill(&socket).await;
            }
            tokio::time::sleep(UNCLAIMED).await;
            let left: Vec<(String, Kept)> = unclaimed.0.locked().drain().collect();
            for (bot, kept) in left {
                forget(&hub.store, &record(&bot));
                codync_agent::shim::kill(&kept.socket).await;
            }
        });
    }

    /// `bot`'s kept turn, once.
    pub(crate) fn take(&self, store: &Store, bot: &str) -> Option<Kept> {
        let kept = self.0.locked().remove(bot)?;
        forget(store, &record(bot));
        Some(kept)
    }
}

/// Whether the last host left `bot`'s turn running, for this one to take over; until its actor does.
pub(crate) fn left_running(store: &Store, bot: &str) -> bool {
    store.kv_get(&record(bot)).is_some()
}

fn record(bot: &str) -> String {
    format!("{RECORD}{bot}")
}

fn forget(store: &Store, key: &str) {
    if let Err(error) = store.kv_delete(key) {
        tracing::warn!(error = format!("{error:#}"), "couldn't clear a kept turn's record");
    }
}

/// Stops every agent a shim keeps (`codync-host uninstall`).
pub async fn stop_all() {
    for socket in codync_agent::shim::sockets(&dir()) {
        codync_agent::shim::kill(&socket).await;
    }
}

/// Stops the agent `kept` names.
pub(crate) async fn stop(kept: &Kept) {
    codync_agent::shim::kill(&kept.socket).await;
}
