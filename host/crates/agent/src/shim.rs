//! Keeps an agent running while the app that drives it restarts, as containerd's shim keeps a container through a
//! daemon restart. A small process of its own (the shim, [`serve`]) holds the agent's stdio and its process tree,
//! numbers each line the agent writes and keeps what the app hasn't read yet, on a Unix socket the app attaches to
//! ([`Acp::attach`](crate::acp::Acp::attach)).
//!
//! However its connection ends (`Detach`, or the app crashed, hung or was killed), the agent keeps running, and the
//! shim waits [`UNATTENDED`] for an app to attach again, then stops it: an app that crashed comes back to the same
//! work. Only `Kill` stops it at once; an app that lets its agent go without detaching sends one
//! ([`Acp`](crate::acp::Acp)'s link does as it is dropped).

// Windows has no shim: only its public face ([`kill`], [`serve`], [`sockets`]) is there, for apps to call alike.
#![cfg_attr(not(unix), expect(dead_code, unused_imports, reason = "Windows build: only the Unix shim uses them"))]

#[cfg(unix)]
pub(crate) mod record;
#[cfg(unix)]
mod serve;

#[cfg(unix)]
pub use serve::serve;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// The shim protocol's version: an app attaches only to a shim that speaks its own.
pub(crate) const VERSION: u32 = 1;
/// How long a shim with no app waits for one to attach again before it stops its agent.
pub const UNATTENDED: Duration = Duration::from_mins(10);

/// [`UNATTENDED`], or in a debug build the seconds `CODYNC_SHIM_UNATTENDED_SECS` says, for the end-to-end tests.
pub(crate) fn unattended() -> Duration {
    let secs = std::env::var("CODYNC_SHIM_UNATTENDED_SECS").ok().and_then(|secs| secs.parse().ok());
    secs.filter(|_| cfg!(debug_assertions)).map_or(UNATTENDED, Duration::from_secs)
}
/// How long a shim waits for the app that started it to attach the first time.
const FIRST_ATTACH: Duration = Duration::from_secs(30);
/// How long the app waits for a shim to start its agent, or to answer on its socket.
pub(crate) const ANSWER: Duration = Duration::from_secs(15);
/// The extension of the record beside a socket ([`record`]).
const RECORD: &str = "pids";
/// The longest socket path every Unix takes (macOS's `sun_path` holds 104 bytes with its terminator).
const MAX_SOCKET_PATH: usize = 100;
/// A socket's name in its folder: 16 hex digits and `.sock`.
const SOCKET_NAME_LEN: usize = 16 + ".sock".len();

/// How the app starts shims: a program and arguments that end up in [`serve`] (the app's own executable, a
/// subcommand of its own), and the folder their sockets go in.
#[derive(Clone, Debug)]
pub struct Shim {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub dir: PathBuf,
}

/// What [`kill`] found still running of an agent once its shim was gone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Left {
    /// Agents that had outlived their shim.
    pub found: usize,
    /// Those of them that couldn't be ended.
    pub running: usize,
}

/// What the shim starts, sent on its stdin so the environment (keys) stays off its command line.
#[derive(Serialize, Deserialize)]
pub(crate) struct Spec {
    pub command: String,
    pub cwd: String,
    pub env: Vec<(String, String)>,
}

/// From the app to the shim.
#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum ToShim {
    /// The first message on a connection: the app has read every line up to `ack`.
    Attach { version: u32, ack: u64 },
    /// A line for the agent's stdin.
    Line { line: String },
    /// The app has read every line up to `ack`: the shim holds only what came after.
    Ack { ack: u64 },
    /// The app has read every line up to `ack` and leaves: the agent keeps running.
    Detach { ack: u64 },
    /// Stop the agent and everything it started.
    Kill,
}

/// From the shim to the app.
#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum FromShim {
    Hello(Hello),
    /// A line the agent wrote on stdout; `seq` 0 for a request of the agent's sent again because no one answered it.
    Line {
        seq: u64,
        line: String,
    },
    Stderr {
        line: String,
    },
    /// All held output has been sent; what follows is live.
    ReplayEnd,
    /// The agent's process ended: nothing follows.
    Closed,
}

/// The shim's answer to `Attach`.
#[derive(Serialize, Deserialize, Debug)]
pub(crate) struct Hello {
    pub version: u32,
    pub pid: u32,
    /// The next JSON-RPC id the app may use: higher than any it sent.
    pub next_id: i64,
    /// The app's requests whose answer it hasn't read: unanswered, or answered after `ack`.
    pub pending: Vec<i64>,
    /// Every line after `ack` is still held (none was dropped to bound memory).
    pub complete: bool,
    /// The shim delimits the replay with `ReplayEnd`.
    #[serde(default)]
    pub replay_boundary: bool,
    /// The last line an app before this one said it handled; none from a shim older than this field.
    #[serde(default)]
    pub acked: Option<u64>,
}

/// One message as a line.
pub(crate) fn frame(msg: &impl Serialize) -> Vec<u8> {
    let mut line = serde_json::to_vec(msg).expect("protocol messages serialize");
    line.push(b'\n');
    line
}

/// Whether `dir` is short enough for the sockets shims make in it.
pub fn fits(dir: &Path) -> bool {
    dir.as_os_str().len() + 1 + SOCKET_NAME_LEN <= MAX_SOCKET_PATH
}

/// A new socket path in `dir`; `None` when it would be too long to bind.
#[cfg(unix)]
pub(crate) fn new_socket(dir: &Path) -> Option<PathBuf> {
    let name = uuid::Uuid::new_v4().simple().to_string();
    fits(dir).then(|| dir.join(format!("{}.sock", &name[..16])))
}

/// How long stopping an agent through its shim may take: the agent's own grace, its tree's unwinding, what its adapter
/// left, the shim's answer.
#[cfg(unix)]
pub(crate) fn stop_grace() -> Duration {
    crate::acp::EXIT_GRACE + crate::process::UNWIND + record::ENDING + ANSWER
}

/// The shims' sockets in `dir`, with those of shims that are gone, or going, and left a record of their agent's
/// processes.
pub fn sockets(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let sockets: BTreeSet<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter_map(|path| match path.extension()?.to_str()? {
            "sock" => Some(path),
            RECORD => Some(path.with_extension("sock")),
            _ => None,
        })
        .collect();
    sockets.into_iter().collect()
}

/// Stops the agent behind `socket` and waits until nothing of it runs: its shim, then whatever a shim or an adapter
/// that was killed left of it. A socket no shim answers is removed.
#[cfg(unix)]
pub async fn kill(socket: &Path) -> Left {
    let stopped = async {
        let mut stream = tokio::net::UnixStream::connect(socket).await?;
        stream.write_all(&frame(&ToShim::Kill)).await?;
        // The shim closes the connection once its agent is gone.
        let mut lines = BufReader::new(stream).lines();
        while lines.next_line().await?.is_some() {}
        anyhow::Ok(())
    };
    // A shim that took no app may still be stopping the agent.
    let mut grace = stop_grace();
    match tokio::time::timeout(grace, stopped).await {
        Ok(Ok(())) => {}
        Ok(Err(_)) => {
            let _ = std::fs::remove_file(socket);
        }
        Err(_) => {
            tracing::warn!(socket = %socket.display(), "an agent's shim didn't stop in time");
            grace = Duration::ZERO;
        }
    }
    record::end(&record::path(socket), grace).await
}

/// Starts a shim that starts the agent in `spec` and listens on a new socket in `shim.dir`, which it returns once the
/// agent runs. `Ok(None)`: no shim could start (logged); the caller starts the agent itself.
#[cfg(unix)]
pub(crate) async fn start(shim: &Shim, spec: &Spec) -> Result<Option<PathBuf>> {
    let Some(socket) = new_socket(&shim.dir) else {
        tracing::warn!(dir = %shim.dir.display(), "the shim folder's path is too long for a socket");
        return Ok(None);
    };
    match launch(shim, spec, &socket).await {
        Ok(Launched::Ready) => Ok(Some(socket)),
        Ok(Launched::AgentFailed(reason)) => Err(anyhow::anyhow!(reason)),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't start an agent's shim");
            let _ = std::fs::remove_file(&socket);
            Ok(None)
        }
    }
}

#[cfg(unix)]
enum Launched {
    Ready,
    /// The shim ran but the agent didn't start: why.
    AgentFailed(String),
}

#[cfg(unix)]
async fn launch(shim: &Shim, spec: &Spec, socket: &Path) -> Result<Launched> {
    create_private_dir(&shim.dir)?;
    let mut command = scoped(&shim.program);
    command.args(&shim.args).arg(socket).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // A session of its own: the app's service manager stopping the app's process group leaves it running.
    crate::process::own_tree(&mut command);
    let mut child = command.spawn().with_context(|| format!("starting {}", shim.program.display()))?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    stdin.write_all(&frame(spec)).await?;
    drop(stdin);
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut lines = BufReader::new(stdout).lines();
    let first = tokio::time::timeout(ANSWER, lines.next_line()).await;
    if first.is_err() {
        // The app starts the agent itself now: a shim that answers late would start a second one.
        let _ = child.start_kill();
    }
    // Reaped here while the app runs; after that, by whoever adopts it.
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    let first = first.context("the shim didn't answer")??;
    match first.as_deref() {
        Some("ready") => Ok(Launched::Ready),
        Some(line) if line.starts_with("error: ") => Ok(Launched::AgentFailed(line["error: ".len()..].to_owned())),
        _ => anyhow::bail!("the shim ended before its agent started"),
    }
}

/// The shim's command: on a Linux host run by systemd, in a scope of its own, as stopping the host's service ends
/// everything in its cgroup, a process in a session of its own too.
#[cfg(unix)]
fn scoped(program: &Path) -> tokio::process::Command {
    #[cfg(target_os = "linux")]
    if std::env::var_os("INVOCATION_ID").is_some()
        && let Some(run) = crate::backends::which("systemd-run")
    {
        let mut command = tokio::process::Command::new(run);
        command.args(["--user", "--scope", "--quiet", "--collect", "--"]).arg(program);
        return command;
    }
    tokio::process::Command::new(program)
}

/// `dir`, made if needed, readable by this user only: a socket in it drives an agent.
#[cfg(unix)]
fn create_private_dir(dir: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

/// Windows has no shim: an app's agents end with it there.
#[cfg(not(unix))]
#[expect(clippy::unused_async, reason = "Windows stub: keeps the Unix shim's async signature")]
pub async fn kill(_socket: &Path) -> Left {
    Left::default()
}

/// Windows has no shim.
#[cfg(not(unix))]
#[expect(clippy::unused_async, reason = "Windows stub: keeps the Unix shim's async signature")]
pub async fn serve(_socket: PathBuf) -> Result<()> {
    anyhow::bail!("agent shims run on macOS and Linux")
}

#[cfg(all(test, unix))]
mod tests;
