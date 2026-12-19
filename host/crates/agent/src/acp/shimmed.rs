//! An agent a shim holds ([`crate::shim`]): reached on the shim's socket instead of its own stdio, so the app can
//! [`detach`](Acp::detach) and leave it running, and a later app [`attach`](Acp::attach) to it again.

use super::{Acp, Answer, Attached, Incoming, Owner, Pending, STARTED, Sink, Writer, calls, dispatch, exit};
use crate::LockExt;
use crate::events::{Event, TaskChange, TaskKind, Update};
use crate::shim::record;
use crate::shim::{ANSWER, FromShim, ToShim, VERSION, frame, stop_grace};
use anyhow::{Context, Result};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Weak};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::unix::OwnedReadHalf;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

struct Replay {
    ready: oneshot::Sender<()>,
    legacy: bool,
}

/// Inbox messages whose line number is kept, for [`Acp::detach`] to find the first one not handled yet.
const NUMBERED: usize = 65_536;

/// The connection to an agent's shim.
pub(super) struct Link {
    socket: PathBuf,
    numbers: Arc<std::sync::Mutex<Numbers>>,
    reader: std::sync::Mutex<Option<JoinHandle<()>>>,
    /// Set once the shim closed the connection: its agent is gone.
    closed: watch::Receiver<bool>,
    /// Being stopped, or left running: nothing more is done with it here.
    let_go: AtomicBool,
}

impl Link {
    /// Starts letting it go to be stopped; what waits for its shim to end. `None` when already let go.
    pub(super) fn stop(&self) -> Option<impl Future<Output = ()> + Send + 'static> {
        if self.let_go.swap(true, Ordering::SeqCst) {
            return None;
        }
        let mut closed = self.closed.clone();
        // A detach that failed stopped reading: nothing learns when the shim ends then.
        let reading = self.reader.locked().is_some();
        Some(async move {
            if reading {
                let _ = tokio::time::timeout(stop_grace(), closed.wait_for(|closed| *closed)).await;
            }
        })
    }
}

/// The numbers of the lines that put a message in the inbox, as far as the app may not have handled them.
#[derive(Default)]
struct Numbers {
    /// The last line read, or the last one the app before this one handled.
    last: u64,
    /// The last line the shim was told was handled ([`Acp::ack`]).
    acked: u64,
    /// One per inbox message, oldest first: its line's number, or `None` for one sent again (an agent's request
    /// the app before this one never answered, which the shim sends to every app until one does).
    queued: VecDeque<Option<u64>>,
    /// Inbox messages queued since `ReplayEnd` or the last `Hello` of a legacy shim.
    live: usize,
    /// Inbox messages queued after the most recent automatic turn start, even if it has been read.
    after_turn_start: Option<usize>,
}

impl Numbers {
    fn read(&mut self, seq: u64, incoming: Option<Incoming>, inbox: &mpsc::UnboundedSender<Incoming>) {
        self.last = self.last.max(seq);
        let Some(incoming) = incoming else { return };
        let starts_turn = matches!(&incoming, Incoming::Update(Update { event: Event::Task(task), .. })
            if matches!(task.change, TaskChange::Started { kind: TaskKind::Turn, .. }));
        if inbox.send(incoming).is_err() {
            return;
        }
        self.after_turn_start =
            if starts_turn { Some(0) } else { self.after_turn_start.map(|after| after.saturating_add(1)) };
        self.live = self.live.saturating_add(1);
        self.queued.push_back((seq > 0).then_some(seq));
        if self.queued.len() > NUMBERED {
            self.queued.pop_front();
        }
    }

    fn turn_start_prefix(&self, unread: usize) -> usize {
        self.after_turn_start.map_or(0, |after| unread.saturating_sub(after))
    }

    fn replaying(&self, unread: usize) -> bool {
        unread > self.live
    }

    /// The last line handled, with `unread` messages still in the inbox: the line before the first of those.
    fn handled(&self, unread: usize) -> u64 {
        let skip = self.queued.len().saturating_sub(unread);
        self.queued.iter().skip(skip).flatten().next().map_or(self.last, |seq| seq - 1)
    }

    /// The last line handled, as [`handled`](Self::handled), when it moved past what the shim was last told.
    fn advanced(&mut self, unread: usize) -> Option<u64> {
        let handled = self.handled(unread);
        (handled > self.acked).then(|| {
            self.acked = handled;
            handled
        })
    }
}

impl Writer {
    /// Tells a shim to stop its agent, and closes the connection (which would stop it too).
    pub(super) async fn kill_shim(&self) {
        let mut sink = self.0.lock().await;
        if let Some(Sink::Shim(socket)) = sink.as_mut() {
            let _ = socket.write_all(&frame(&ToShim::Kill)).await;
        }
        sink.take();
    }

    /// Tells a shim that every line up to `ack` was handled and the agent stays, then closes the connection.
    async fn detach(&self, ack: u64) -> Result<()> {
        let mut sink = self.0.lock().await;
        let Some(Sink::Shim(socket)) = sink.as_mut() else { anyhow::bail!("not on a shim") };
        socket.write_all(&frame(&ToShim::Detach { ack })).await?;
        socket.flush().await?;
        sink.take();
        Ok(())
    }

    /// Tells a shim that every line up to `ack` was handled, so it holds only what came after.
    async fn ack(&self, ack: u64) {
        let mut sink = self.0.lock().await;
        if let Some(Sink::Shim(socket)) = sink.as_mut() {
            let _ = socket.write_all(&frame(&ToShim::Ack { ack })).await;
        }
    }
}

impl Acp {
    /// [`spawn`](Self::spawn), with the agent held by a shim that `shim` starts, so it can outlive this process
    /// ([`detach`](Self::detach)). Without a working shim it starts as `spawn` starts it.
    pub async fn spawn_shimmed(
        command: &str,
        cwd: &str,
        env: &[(String, String)],
        shim: &crate::shim::Shim,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Incoming>)> {
        anyhow::ensure!(!STARTED.locked().closed, "the host is stopping");
        let spec = crate::shim::Spec { command: command.to_owned(), cwd: cwd.to_owned(), env: env.to_vec() };
        let Some(socket) = crate::shim::start(shim, &spec).await? else {
            return Self::spawn_recorded(command, cwd, env, shim).await;
        };
        match Self::attach(&socket, 0, None).await {
            Ok(attached) => Ok((attached.acp, attached.inbox)),
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "couldn't attach to a new agent's shim");
                crate::shim::kill(&socket).await;
                Self::spawn_recorded(command, cwd, env, shim).await
            }
        }
    }

    /// [`spawn`](Self::spawn), with the agent's processes noted where a shim would note them: the app after one that
    /// was killed stops them all the same ([`crate::shim::kill`]).
    async fn spawn_recorded(
        command: &str,
        cwd: &str,
        env: &[(String, String)],
        shim: &crate::shim::Shim,
    ) -> Result<(Arc<Self>, mpsc::UnboundedReceiver<Incoming>)> {
        let Some(socket) = crate::shim::new_socket(&shim.dir) else { return Self::spawn(command, cwd, env) };
        let record = record::path(&socket);
        let mut env = env.to_vec();
        env.push((record::ENV.to_owned(), record.display().to_string()));
        let (acp, inbox) = Self::spawn(command, cwd, &env)?;
        if let Owner::Local(process) = &acp.owner {
            process.lock().await.keep_record(record);
        }
        Ok((acp, inbox))
    }

    /// The agent the shim on `socket` holds, as an app that handled every line up to `ack` left it. `adopt`: a
    /// request that app sent whose answer is still wanted ([`Attached::answer`]).
    pub async fn attach(socket: &Path, ack: u64, adopt: Option<i64>) -> Result<Attached> {
        Self::attach_inner(socket, ack, adopt, false).await
    }

    /// Wait for a replay boundary even if the shim predates the explicit marker.
    pub async fn attach_with_replay(socket: &Path, ack: u64, adopt: Option<i64>) -> Result<Attached> {
        Self::attach_inner(socket, ack, adopt, true).await
    }

    async fn attach_inner(socket: &Path, ack: u64, adopt: Option<i64>, require_replay: bool) -> Result<Attached> {
        let connected = tokio::time::timeout(ANSWER, tokio::net::UnixStream::connect(socket)).await;
        let stream = connected
            .context("the agent's shim didn't answer")?
            .with_context(|| format!("connecting to {}", socket.display()))?;
        let (read, mut write) = stream.into_split();
        write.write_all(&frame(&ToShim::Attach { version: VERSION, ack })).await?;
        let mut lines = BufReader::new(read).lines();
        let deadline = Instant::now() + ANSWER;
        let hello =
            tokio::time::timeout_at(deadline, lines.next_line()).await.context("the agent's shim didn't answer")??;
        let hello = hello.context("the agent's shim closed the connection")?;
        let FromShim::Hello(hello) = serde_json::from_str(&hello).context("reading the shim's hello")? else {
            anyhow::bail!("the agent's shim didn't say hello");
        };
        anyhow::ensure!(hello.version == VERSION, "the agent's shim speaks version {}", hello.version);
        anyhow::ensure!(hello.complete, "the agent's shim dropped output no one read");
        let legacy = require_replay && !hello.replay_boundary;
        let wait_for_replay = hello.replay_boundary || legacy;
        // A legacy shim may close its write loop after sending its complete final replay.
        if legacy && let Err(error) = write.write_all(&frame(&ToShim::Attach { version: VERSION, ack })).await {
            tracing::debug!(error = format!("{error:#}"), "legacy shim could not accept a second attach");
        }
        let pending = Pending::default();
        let answer = adopt.filter(|id| hello.pending.contains(id)).map(|id| {
            let (tx, rx) = oneshot::channel();
            pending.locked().insert(id, tx);
            Answer { id, pending: pending.clone(), rx: Some(rx), _turn: None }
        });
        let writer = Arc::new(Writer(tokio::sync::Mutex::new(Some(Sink::Shim(write)))));
        let (tx, inbox) = mpsc::unbounded_channel();
        // Every line up to `ack` was handled, until this app reads one.
        let numbers = Arc::new(std::sync::Mutex::new(Numbers { last: ack, acked: ack, ..Numbers::default() }));
        let (closed_tx, closed) = watch::channel(false);
        let (replay_tx, replay_rx) = oneshot::channel();
        let acp = {
            let mut started = STARTED.locked();
            anyhow::ensure!(!started.closed, "the host is stopping");
            let reader = read_shim(
                lines,
                tx,
                pending.clone(),
                Arc::downgrade(&writer),
                Arc::clone(&numbers),
                closed_tx,
                wait_for_replay.then_some(Replay { ready: replay_tx, legacy }),
            );
            let link = Link {
                socket: socket.to_owned(),
                numbers,
                reader: std::sync::Mutex::new(Some(reader)),
                closed,
                let_go: AtomicBool::new(false),
            };
            let acp = Arc::new(Self {
                writer,
                next_id: AtomicI64::new(hello.next_id),
                pending,
                owner: Owner::Shim(link),
                pid: Some(hello.pid),
                held: std::sync::Mutex::default(),
                opening: std::sync::Mutex::default(),
            });
            started.note(&acp);
            acp
        };
        if wait_for_replay {
            tokio::time::timeout_at(deadline, replay_rx)
                .await
                .context("the agent's shim didn't finish replay")?
                .context("the agent's shim closed before finishing replay")?;
        }
        Ok(Attached { acp, inbox, answer })
    }

    /// Whether the attached app still has replayed messages to apply, even if live output is already queued.
    pub fn replaying(&self, inbox: &mpsc::UnboundedReceiver<Incoming>) -> bool {
        let Owner::Shim(link) = &self.owner else { return false };
        link.numbers.locked().replaying(inbox.len())
    }

    /// How many FIFO messages to read from this shim's inbox to reach its latest unread automatic turn start.
    pub fn queued_turn_start_prefix(&self, inbox: &mpsc::UnboundedReceiver<Incoming>) -> usize {
        let Owner::Shim(link) = &self.owner else { return 0 };
        link.numbers.locked().turn_start_prefix(inbox.len())
    }

    /// The socket of the shim that holds it, if one does.
    pub fn socket(&self) -> Option<&Path> {
        match &self.owner {
            Owner::Shim(link) => Some(&link.socket),
            Owner::Local(_) => None,
        }
    }

    /// Leaves the agent running in its shim for a later app to [`attach`](Self::attach) to: stops reading it, and
    /// returns the shim's socket and the last line handled, which `inbox`'s unread messages tell. Its waiting
    /// requests are dropped unanswered here and answered by no one: the agent still waits on them. `waiting`: one of
    /// them a later app takes over, so not left once its answer arrived (the answer isn't held for the next app).
    /// `None`: it has no shim, is being stopped, `waiting` was answered, or the shim couldn't be told;
    /// [`kill`](Self::kill) it then.
    pub async fn detach(
        &self,
        inbox: &mut mpsc::UnboundedReceiver<Incoming>,
        waiting: Option<i64>,
    ) -> Option<(PathBuf, u64)> {
        let Owner::Shim(link) = &self.owner else { return None };
        let answered = || waiting.is_some_and(|id| !self.pending.locked().contains_key(&id));
        if answered() || link.let_go.swap(true, Ordering::SeqCst) {
            return None;
        }
        let reader = link.reader.locked().take();
        if let Some(reader) = reader {
            reader.abort();
            let _ = reader.await;
        }
        let ack = link.numbers.locked().handled(inbox.len());
        // Read before the reader stopped, if not already.
        let detached =
            if answered() { Err(anyhow::anyhow!("its answer arrived")) } else { self.writer.detach(ack).await };
        if let Err(error) = detached {
            tracing::warn!(error = format!("{error:#}"), "couldn't leave an agent to its shim");
            link.let_go.store(false, Ordering::SeqCst);
            return None;
        }
        self.pending.locked().clear();
        Some((link.socket.clone(), ack))
    }

    /// Tells the shim what was handled so far, `inbox`'s unread messages aside, so it lets go of what it holds for a
    /// later app; while it's attached, it holds every line until then.
    pub async fn ack(&self, inbox: &mpsc::UnboundedReceiver<Incoming>) {
        let Owner::Shim(link) = &self.owner else { return };
        // The inbox is counted under the lock: a line the reader queues meanwhile only holds the number back.
        let advanced = {
            let mut numbers = link.numbers.locked();
            numbers.advanced(inbox.len())
        };
        if let Some(ack) = advanced {
            self.writer.ack(ack).await;
        }
    }
}

/// Reads the shim's messages until it closes the connection: what the agent wrote goes where [`dispatch`] sends it.
fn read_shim(
    mut lines: Lines<BufReader<OwnedReadHalf>>,
    inbox: mpsc::UnboundedSender<Incoming>,
    pending: Pending,
    writer: Weak<Writer>,
    numbers: Arc<std::sync::Mutex<Numbers>>,
    closed: watch::Sender<bool>,
    mut replayed: Option<Replay>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut calls = calls::Calls::default();
        let mut tail = VecDeque::<String>::with_capacity(exit::STDERR_TAIL_LINES);
        let mut legacy_repeated = false;
        let mut received_close = false;
        while let Ok(Some(msg)) = lines.next_line().await {
            match serde_json::from_str::<FromShim>(&msg) {
                Ok(FromShim::Line { seq, line }) => {
                    let mut numbers = numbers.locked();
                    if legacy_repeated && (seq == 0 || seq <= numbers.last) {
                        continue;
                    }
                    let incoming = dispatch(&line, &mut calls, &pending, &writer);
                    numbers.read(seq, incoming, &inbox);
                }
                Ok(FromShim::Stderr { line }) => {
                    tracing::debug!(target: "agent", stderr = %line);
                    exit::push_tail(&mut tail, line);
                }
                Ok(FromShim::Closed) => {
                    received_close = true;
                    break;
                }
                Ok(message @ (FromShim::ReplayEnd | FromShim::Hello(_))) => {
                    if let Some(replay) =
                        replayed.take_if(|replay| replay.legacy == matches!(message, FromShim::Hello(_)))
                    {
                        legacy_repeated = replay.legacy;
                        numbers.locked().live = 0;
                        let _ = replay.ready.send(());
                    }
                }
                Err(error) => {
                    tracing::debug!(error = format!("{error:#}"), "ignoring a line that isn't a shim message");
                }
            }
        }
        // The agent is gone: its waiters fail as `FailureKind::Exited`.
        pending.locked().clear();
        let stderr_tail = tail.iter().cloned().collect::<Vec<_>>().join("\n");
        {
            let mut numbers = numbers.locked();
            numbers.read(0, Some(Incoming::Closed { stderr_tail }), &inbox);
            if received_close && let Some(replay) = replayed.take_if(|replay| replay.legacy) {
                numbers.live = 0;
                let _ = replay.ready.send(());
            }
        }
        closed.send_replace(true);
    })
}

#[cfg(test)]
mod tests {
    use super::{Incoming, Numbers, Update, mpsc};
    use serde_json::json;

    fn notification() -> Incoming {
        Incoming::Notification { method: "notice".into(), params: json!({}) }
    }

    #[test]
    fn the_last_line_handled_is_the_one_before_the_first_unread_message() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut numbers = Numbers::default();
        numbers.read(1, Some(notification()), &tx);
        // A response: it reached its waiter, not the inbox.
        numbers.read(2, None, &tx);
        numbers.read(3, Some(notification()), &tx);
        numbers.read(4, Some(notification()), &tx);
        assert_eq!(numbers.handled(0), 4);
        assert_eq!(numbers.handled(1), 3);
        assert_eq!(numbers.handled(2), 2);
        assert_eq!(numbers.handled(3), 0);
    }

    #[test]
    fn an_app_that_attaches_starts_from_what_the_one_before_it_handled() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut numbers = Numbers { last: 57, acked: 57, ..Numbers::default() };
        // The agent's request the last app never answered, sent again: it reads no further.
        numbers.read(0, Some(notification()), &tx);
        assert_eq!(numbers.handled(1), 57);
        assert_eq!(numbers.handled(0), 57);
        assert_eq!(numbers.advanced(0), None, "the shim knows that much already");
        numbers.read(58, Some(notification()), &tx);
        assert_eq!(numbers.advanced(0), Some(58));
    }

    #[test]
    fn a_request_sent_again_doesnt_hold_back_what_was_handled() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut numbers = Numbers::default();
        numbers.read(0, Some(notification()), &tx);
        numbers.read(5, Some(notification()), &tx);
        assert_eq!(numbers.handled(2), 4);
        numbers.read(6, None, &tx);
        assert_eq!(numbers.handled(1), 4);
        assert_eq!(numbers.handled(0), 6);
    }

    #[test]
    fn live_messages_do_not_hold_the_replay_boundary() {
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut numbers = Numbers::default();
        numbers.read(4, Some(notification()), &tx);
        numbers.live = 0;
        numbers.read(5, Some(notification()), &tx);
        assert!(numbers.replaying(2), "the replayed update is still unread");
        assert!(!numbers.replaying(1), "only a live update is unread");
    }

    #[test]
    fn the_latest_turn_start_is_counted_by_inbox_position_without_changing_ack_or_replay() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut numbers = Numbers { last: 3, acked: 3, ..Numbers::default() };
        let task = |event, id| {
            Some(Incoming::Update(Update::parse(&json!({
                "sessionId": "session", "update": {"sessionUpdate": event, "asyncTaskId": id, "taskType": "turn"},
            }))))
        };
        numbers.read(4, task("async_task_spawned", "replayed"), &tx);
        numbers.read(5, None, &tx);
        numbers.read(0, Some(notification()), &tx);
        numbers.live = 0;
        numbers.read(6, task("async_task_spawned", "live"), &tx);
        numbers.read(7, None, &tx);
        numbers.read(8, task("async_task_progress", "live"), &tx);
        numbers.read(0, Some(Incoming::Closed { stderr_tail: String::new() }), &tx);
        assert_eq!(numbers.turn_start_prefix(rx.len()), 3);
        assert!(numbers.replaying(rx.len()));
        assert_eq!(numbers.advanced(rx.len()), None);
        rx.try_recv().unwrap();
        assert_eq!(numbers.turn_start_prefix(rx.len()), 2);
        assert_eq!(numbers.advanced(rx.len()), Some(5));
        rx.try_recv().unwrap();
        assert!(!numbers.replaying(rx.len()));
        assert_eq!(numbers.turn_start_prefix(rx.len()), 1);
        rx.close();
        numbers.read(9, task("async_task_spawned", "not queued"), &tx);
        assert_eq!(numbers.turn_start_prefix(rx.len()), 1);
        rx.try_recv().unwrap();
        assert_eq!(numbers.turn_start_prefix(rx.len()), 0);
        assert_eq!(numbers.advanced(rx.len()), Some(7));
        rx.try_recv().unwrap();
        assert_eq!(numbers.advanced(rx.len()), Some(9));
    }
}
