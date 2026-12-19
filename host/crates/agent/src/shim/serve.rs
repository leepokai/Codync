//! The shim process: starts the agent, holds its stdio and process tree, and serves one app at a time on its socket.

use super::record::{self, Role};
use super::{ANSWER, FIRST_ATTACH, FromShim, Hello, Spec, ToShim, VERSION, frame};
use crate::acp::calls::Calls;
use crate::acp::exit;
use crate::process::Process;
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio::time::Instant;

/// Lines held for an attached app: enough for a detach to find every line its app hasn't handled yet.
const HELD_ATTACHED: usize = 65_536;
/// Bytes held while no app is attached; past it the oldest go, and the next app is told (`complete: false`).
const HELD_DETACHED_BYTES: usize = 64 << 20;

/// Runs the shim: reads its [`Spec`] on stdin, starts the agent, binds `socket`, prints `ready` (or `error: …`) on
/// stdout and serves until the agent ends or is stopped.
pub async fn serve(socket: PathBuf) -> Result<()> {
    let mut spec = String::new();
    BufReader::new(tokio::io::stdin()).read_line(&mut spec).await.context("reading the agent's spec")?;
    let spec: Spec = serde_json::from_str(&spec).context("reading the agent's spec")?;
    let mut stdout = tokio::io::stdout();
    let started = start(&spec, &socket);
    let reply = match &started {
        Ok(_) => "ready\n".to_owned(),
        Err(e) => format!("error: {}\n", format!("{e:#}").replace('\n', " ")),
    };
    stdout.write_all(reply.as_bytes()).await?;
    stdout.flush().await?;
    let (agent, listener) = started?;
    agent.run(listener).await;
    Ok(())
}

/// Starts the agent as [`Acp::spawn`](crate::acp::Acp::spawn) does, and binds `socket`.
pub(super) fn start(spec: &Spec, socket: &Path) -> Result<(Agent, UnixListener)> {
    use std::os::unix::fs::PermissionsExt;
    let mut command = crate::acp::agent_command(&spec.command, &spec.cwd, &spec.env);
    let record = record::path(socket);
    command.env(record::ENV, &record);
    let mut child = command.spawn().with_context(|| format!("starting `{}`", spec.command))?;
    let stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    let pid = child.id().unwrap_or_default();
    let mut process = Process::new(child)?;
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).with_context(|| format!("binding {}", socket.display()))?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))?;
    record::note(&record, Role::Shim, std::process::id());
    process.keep_record(record);
    let process = Arc::new(Mutex::new(process));
    let (ended, leader_ended) = oneshot::channel();
    Process::monitor(&process, ended);
    let agent = Agent {
        pid,
        process,
        stdin: Some(write_stdin(stdin)),
        stdout: BufReader::new(stdout).lines(),
        stderr: BufReader::new(stderr).lines(),
        leader_ended,
        log: Log::default(),
        socket: socket.to_owned(),
    };
    Ok((agent, listener))
}

pub(super) struct Agent {
    pid: u32,
    process: Arc<Mutex<Process>>,
    /// Lines for the agent's stdin, written on a task of their own: an agent slow to read never holds up what it writes.
    /// `None` closes it.
    stdin: Option<mpsc::UnboundedSender<String>>,
    stdout: Lines<BufReader<ChildStdout>>,
    stderr: Lines<BufReader<ChildStderr>>,
    leader_ended: oneshot::Receiver<()>,
    log: Log,
    /// Removed once it is done: a socket left behind is one no shim serves.
    socket: PathBuf,
}

/// What the agent and the app said, as far as a later app needs it.
#[derive(Default)]
struct Log {
    /// The last line's number.
    seq: u64,
    /// The last line an app said it handled.
    acked: u64,
    /// Lines the app hasn't confirmed reading, oldest first.
    held: VecDeque<(u64, String)>,
    held_bytes: usize,
    /// The last line dropped unread to bound memory.
    dropped: u64,
    /// The agent's requests no app answered yet, by id: their line and its number.
    asked: HashMap<String, (u64, String)>,
    /// The app's requests, by id: the number of the line answering it, once the agent did.
    pending: HashMap<i64, Option<u64>>,
    next_id: i64,
    tail: VecDeque<String>,
    /// What the agent said about its tool calls, put back into the lines that leave it out: an app that attaches
    /// later never read the earlier ones.
    calls: Calls,
}

impl Log {
    /// Notes a line of the agent's; returns its number and the line as held, said whole (`calls`).
    fn agent_line(&mut self, mut line: String, attached: bool) -> (u64, String) {
        self.seq += 1;
        if let Ok(mut msg) = serde_json::from_str::<Value>(&line) {
            if self.fill(&mut msg) {
                line = msg.to_string();
            }
            match (msg.get("method").is_some(), msg.get("id").filter(|id| !id.is_null())) {
                (true, Some(id)) => {
                    self.asked.insert(id.to_string(), (self.seq, line.clone()));
                }
                (false, Some(id)) => {
                    if let Some(answer) = id.as_i64().and_then(|id| self.pending.get_mut(&id)) {
                        *answer = Some(self.seq);
                    }
                }
                _ => {}
            }
        }
        self.held_bytes += line.len();
        self.held.push_back((self.seq, line.clone()));
        while self.held.len() > HELD_ATTACHED || (!attached && self.held_bytes > HELD_DETACHED_BYTES) {
            let Some((seq, line)) = self.held.pop_front() else { break };
            self.held_bytes -= line.len();
            self.dropped = seq;
        }
        (self.seq, line)
    }

    /// A tool call's update or a permission request gets back what the agent said of its call before; whether it was one.
    fn fill(&mut self, msg: &mut Value) -> bool {
        match msg["method"].as_str() {
            Some(crate::acp::PERMISSION) => self.calls.permission(&mut msg["params"]),
            Some("session/update")
                if matches!(
                    msg["params"]["update"]["sessionUpdate"].as_str(),
                    Some("tool_call" | "tool_call_update")
                ) =>
            {
                self.calls.update(&mut msg["params"]);
            }
            _ => return false,
        }
        true
    }

    /// Notes a line of the app's.
    fn app_line(&mut self, line: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(line) else { return };
        let Some(id) = msg.get("id").filter(|id| !id.is_null()) else { return };
        if msg.get("method").is_some() {
            if let Some(id) = id.as_i64() {
                self.pending.insert(id, None);
                self.next_id = self.next_id.max(id + 1);
            }
        } else if let Some((seq, _)) = self.asked.remove(&id.to_string()) {
            // Already answered: never replay it from `held` if the app crashes before acknowledging `seq`.
            self.drop_held(seq);
        }
    }

    /// Removes a single held line by its number (an agent request already answered before its number was acknowledged).
    fn drop_held(&mut self, seq: u64) {
        if let Some(pos) = self.held.iter().position(|(s, _)| *s == seq)
            && let Some((_, line)) = self.held.remove(pos)
        {
            self.held_bytes = self.held_bytes.saturating_sub(line.len());
        }
    }

    /// The app has read every line up to `ack` (an app never unreads one: an older `ack` changes nothing).
    fn ack(&mut self, ack: u64) {
        self.acked = self.acked.max(ack);
        let ack = self.acked;
        while self.held.front().is_some_and(|(seq, _)| *seq <= ack) {
            if let Some((_, line)) = self.held.pop_front() {
                self.held_bytes -= line.len();
            }
        }
        self.pending.retain(|_, answer| answer.is_none_or(|seq| seq > ack));
    }

    fn stderr(&mut self, line: String) {
        exit::push_tail(&mut self.tail, line);
    }

    /// What an app that attaches is sent, after [`ack`](Self::ack) noted what it read; `acked`: what the apps
    /// before it had said they handled.
    fn replay(&self, pid: u32, acked: u64) -> Vec<FromShim> {
        let ack = self.acked;
        let hello = Hello {
            version: VERSION,
            pid,
            next_id: self.next_id.max(1),
            pending: self.pending.keys().copied().collect(),
            complete: self.dropped <= ack,
            replay_boundary: true,
            acked: Some(acked),
        };
        let mut out = vec![FromShim::Hello(hello)];
        // Requests the last app read but never answered: the agent still waits on them.
        let mut asked: Vec<_> = self.asked.values().filter(|(seq, _)| *seq <= ack).collect();
        asked.sort_by_key(|(seq, _)| *seq);
        out.extend(asked.into_iter().map(|(_, line)| FromShim::Line { seq: 0, line: line.clone() }));
        out.extend(self.tail.iter().map(|line| FromShim::Stderr { line: line.clone() }));
        out.extend(self.held.iter().map(|(seq, line)| FromShim::Line { seq: *seq, line: line.clone() }));
        out.push(FromShim::ReplayEnd);
        out
    }
}

/// The app on the socket.
struct App {
    lines: Lines<BufReader<OwnedReadHalf>>,
    writer: OwnedWriteHalf,
    /// It sent `Attach`: the agent's lines go to it.
    attached: bool,
}

impl App {
    fn new(stream: UnixStream) -> Self {
        let (read, writer) = stream.into_split();
        Self { lines: BufReader::new(read).lines(), writer, attached: false }
    }

    async fn send(&mut self, msg: &FromShim) -> bool {
        self.writer.write_all(&frame(msg)).await.is_ok()
    }
}

/// What ends the shim.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    /// Stop the agent.
    Stop,
    /// The agent is gone.
    Gone,
}

impl Agent {
    pub(super) async fn run(mut self, listener: UnixListener) {
        let mut app: Option<App> = None;
        // No app yet: the one that started it attaches right away.
        let mut alone_until = Some(Instant::now() + FIRST_ATTACH);
        let mut leader_done = false;
        let mut stdout_done = false;
        let mut stderr_done = false;
        // The leader exited: what it wrote last is read until then (#466).
        let mut closing_at: Option<Instant> = None;
        let end = loop {
            // Once stdout ends, what it wrote on stderr on its way out is read for a moment too (`Acp::spawn` does the same).
            let closed = (stdout_done && stderr_done) || closing_at.is_some_and(|at| Instant::now() >= at);
            if closed {
                break End::Gone;
            }
            tokio::select! {
                line = self.stdout.next_line(), if !stdout_done => {
                    if let Ok(Some(line)) = line {
                        let attached = app.as_ref().is_some_and(|a| a.attached);
                        let (seq, line) = self.log.agent_line(line, attached);
                        if let Some(a) = app.as_mut().filter(|a| a.attached)
                            && !a.send(&FromShim::Line { seq, line }).await
                        {
                            if !self.app_left(app.take()).await { break End::Stop }
                            alone_until = Some(Instant::now() + super::unattended());
                        }
                    } else {
                        stdout_done = true;
                        closing_at.get_or_insert_with(|| Instant::now() + exit::STDERR_FLUSH);
                    }
                },
                line = self.stderr.next_line(), if !stderr_done => match line {
                    Ok(Some(line)) => {
                        self.log.stderr(line.clone());
                        if let Some(a) = app.as_mut().filter(|a| a.attached) {
                            let _ = a.send(&FromShim::Stderr { line }).await;
                        }
                    }
                    _ => stderr_done = true,
                },
                _ = &mut self.leader_ended, if !leader_done => {
                    leader_done = true;
                    closing_at = Some(Instant::now() + exit::STDERR_FLUSH);
                },
                () = sleep_until(closing_at), if closing_at.is_some() => {},
                accepted = listener.accept() => {
                    if let Ok((stream, _)) = accepted {
                        // A newer app replaces the one before it.
                        app = Some(App::new(stream));
                    }
                },
                frame = next_frame(app.as_mut()), if app.is_some() => match frame {
                    Some(ToShim::Attach { ack, .. }) => {
                        let Some(a) = app.as_mut() else { continue };
                        let acked = self.log.acked;
                        self.log.ack(ack);
                        a.attached = true;
                        alone_until = None;
                        for msg in self.log.replay(self.pid, acked) {
                            if !a.send(&msg).await { break }
                        }
                    }
                    Some(ToShim::Line { line }) => {
                        self.log.app_line(&line);
                        if self.stdin.as_ref().is_some_and(|stdin| stdin.send(line).is_err()) {
                            self.stdin = None;
                        }
                    }
                    Some(ToShim::Ack { ack } | ToShim::Detach { ack }) => self.log.ack(ack),
                    Some(ToShim::Kill) => break End::Stop,
                    None => {
                        if !self.app_left(app.take()).await { break End::Stop }
                        alone_until = Some(Instant::now() + super::unattended());
                    }
                },
                () = sleep_until(alone_until), if app.is_none() && alone_until.is_some() => break End::Stop,
            }
        };
        self.finish(end, app, listener).await;
    }

    /// The app's connection ended, or broke as the shim wrote to it: whether the agent stays. It does, for the next
    /// app (decision 1 of docs/plans/host-handoff-state.md), unless what the app still sent asks to stop it; a write that
    /// failed as the app closed may have come before its last messages, still unread.
    async fn app_left(&mut self, app: Option<App>) -> bool {
        let Some(mut app) = app else { return true };
        let rest = async {
            while let Some(frame) = next_frame(Some(&mut app)).await {
                match frame {
                    ToShim::Ack { ack } | ToShim::Detach { ack } => self.log.ack(ack),
                    ToShim::Kill => return false,
                    _ => {}
                }
            }
            true
        };
        tokio::time::timeout(ANSWER, rest).await.unwrap_or(true)
    }

    /// Stops the agent, or tells an app how it ended.
    async fn finish(mut self, end: End, mut app: Option<App>, listener: UnixListener) {
        // Held until the end: an app that asked to stop it learns it stopped when its connection closes.
        let attached = app.as_ref().is_some_and(|a| a.attached);
        if end == End::Stop || attached {
            // No new app finds it from here; one already connected still gets its answer.
            let _ = std::fs::remove_file(&self.socket);
        }
        // Closing stdin first lets it exit by itself (Claude Code mid OAuth refresh keeps its login).
        self.stdin = None;
        {
            let mut process = self.process.lock().await;
            match end {
                End::Stop if process.begin_stop() => process.stop_within(crate::acp::EXIT_GRACE).await,
                End::Stop => {}
                // What an adapter that died left is over too before an app learns it is gone, and starts another.
                End::Gone => process.kill().await,
            }
        }
        match (end, app.as_mut().filter(|a| a.attached)) {
            (End::Stop, _) => {}
            (End::Gone, Some(a)) => {
                let _ = a.send(&FromShim::Closed).await;
            }
            // Ended with no app attached: the next one that attaches before long still learns how.
            // An app that connected but hasn't attached yet is served first.
            (End::Gone, None) => {
                Self::linger(listener, app.take(), &mut self.log, self.pid).await;
                let _ = std::fs::remove_file(&self.socket);
            }
        }
    }

    /// Serves one last app that attaches within [`super::UNATTENDED`] what the agent said before it ended.
    async fn linger(listener: UnixListener, mut waiting: Option<App>, log: &mut Log, pid: u32) {
        let attach = async {
            loop {
                let mut app = match waiting.take() {
                    Some(app) => app,
                    None => match listener.accept().await {
                        Ok((stream, _)) => App::new(stream),
                        Err(_) => return,
                    },
                };
                match next_frame(Some(&mut app)).await {
                    Some(ToShim::Attach { ack, .. }) => {
                        let acked = log.acked;
                        log.ack(ack);
                        for msg in log.replay(pid, acked).iter().chain([&FromShim::Closed]) {
                            if !app.send(msg).await {
                                break;
                            }
                        }
                        return;
                    }
                    Some(ToShim::Kill) => return,
                    _ => {}
                }
            }
        };
        let _ = tokio::time::timeout(super::unattended(), attach).await;
    }
}

/// Writes each line sent to the agent's stdin, until the sender is dropped or the agent stops reading; then closes it.
fn write_stdin(mut stdin: ChildStdin) -> mpsc::UnboundedSender<String> {
    let (tx, mut lines) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(line) = lines.recv().await {
            let written = async {
                stdin.write_all(line.as_bytes()).await?;
                stdin.write_all(b"\n").await?;
                stdin.flush().await
            };
            if written.await.is_err() {
                break;
            }
        }
    });
    tx
}

/// The app's next message; `None` once its connection ends. A line that isn't one is skipped.
async fn next_frame(app: Option<&mut App>) -> Option<ToShim> {
    let app = app?;
    loop {
        let line = app.lines.next_line().await.ok()??;
        match serde_json::from_str(&line) {
            Ok(msg) => return Some(msg),
            Err(error) => tracing::debug!(error = format!("{error:#}"), "ignoring a line that isn't a shim message"),
        }
    }
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::{FromShim, Log};
    use serde_json::{Value, json};

    #[test]
    fn a_request_sent_again_says_what_its_call_said_before_and_an_older_ack_keeps_it() {
        let mut log = Log::default();
        let started = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s",
            "update": {"sessionUpdate": "tool_call", "toolCallId": "w", "kind": "edit"}}});
        log.agent_line(started.to_string(), true);
        let asked = json!({"jsonrpc": "2.0", "id": 9, "method": crate::acp::PERMISSION, "params": {"sessionId": "s",
            "toolCall": {"toolCallId": "w", "title": "Write /a"}}});
        log.agent_line(asked.to_string(), true);
        log.ack(2);
        // An app that never handled what the one before it did changes nothing.
        log.ack(0);
        let replay = log.replay(1, 2);
        assert!(matches!(replay.last(), Some(FromShim::ReplayEnd)));
        let again: Vec<Value> = replay
            .into_iter()
            .filter_map(|msg| match msg {
                FromShim::Line { seq: 0, line } => serde_json::from_str(&line).ok(),
                _ => None,
            })
            .collect();
        assert_eq!(again.len(), 1, "{again:?}");
        assert_eq!(again[0]["params"]["toolCall"]["kind"], "edit");
    }

    /// An agent request the app already answered isn't replayed when the next app attaches with an earlier `ack`.
    #[test]
    fn an_answered_request_is_not_replayed_when_the_app_reattaches_before_its_ack() {
        let mut log = Log::default();
        let update = json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s", "update": {}}});
        log.agent_line(update.to_string(), true);
        let asked = json!({"jsonrpc": "2.0", "id": 9, "method": crate::acp::PERMISSION, "params": {"sessionId": "s"}});
        log.agent_line(asked.to_string(), true);
        log.agent_line(update.to_string(), true);
        log.app_line(&json!({"jsonrpc": "2.0", "id": 9, "result": {"outcome": {"outcome": "selected"}}}).to_string());
        log.ack(1);
        let seqs: Vec<u64> = log
            .replay(1, 1)
            .into_iter()
            .filter_map(|msg| match msg {
                FromShim::Line { seq, .. } => Some(seq),
                _ => None,
            })
            .collect();
        assert_eq!(seqs, [3], "only the unanswered update replays, never the answered request");
    }
}
