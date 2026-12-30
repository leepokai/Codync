//! Calls: one computer asks another to do something and waits for the answer, which may be large.
//!
//! Beside letters, which go on at once and are answered by another letter, a call keeps its own QUIC stream open
//! on the connection the two computers already share: the request, then the answer as frames (`Started`, any number
//! of `Chunk`s, then `Done` or `Failed`), each within the frame limit, so a large file travels in pieces, checked by
//! a SHA-256 at the end. No outbox: a call to a computer that is away fails at once. The network only carries calls:
//! the app answers them ([`Node::calls`]) and decides what each `op` does and whether the caller may.

use super::{Inner, Node, locked};
use crate::wire::{self, Caller, Request, Response};
use anyhow::{Context, Result, anyhow, bail};
use iroh::EndpointId;
use iroh::endpoint::{RecvStream, SendStream};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::hash_map::Entry;
use std::fmt;
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::{mpsc, watch};

/// Calls waiting for the app to take them.
const QUEUE: usize = 64;
/// How long the called computer has to say it took a call on a new connection.
const START_TIMEOUT: Duration = Duration::from_secs(20);
/// The same on a kept connection: `Started` goes before the app sees the call, so a kept connection silent this long
/// is stale (the other computer stopped or slept without closing it), and the call dials a new one.
const KEPT_START_TIMEOUT: Duration = Duration::from_secs(4);
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// The longest [`Node::call`] takes to find a computer away: a stale kept connection's wait, then one dial. A caller's
/// own limit goes past it, so an away computer reads as away, not as a timeout.
pub const AWAY_WITHIN: Duration =
    OPEN_TIMEOUT.saturating_add(KEPT_START_TIMEOUT).saturating_add(super::conns::CONNECT_TIMEOUT);

/// Counts a call on its connection while it lives, so a connection that seems stale for a letter isn't closed under
/// a call still running on it ([`Inner::forget`]).
struct Live {
    inner: Weak<Inner>,
    conn: usize,
}

impl Live {
    fn new(inner: &Arc<Inner>, conn: usize) -> Self {
        *locked(&inner.live_calls).entry(conn).or_default() += 1;
        Self { inner: Arc::downgrade(inner), conn }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        let Some(inner) = self.inner.upgrade() else { return };
        let mut live = locked(&inner.live_calls);
        if let Some(count) = live.get_mut(&self.conn) {
            *count -= 1;
            if *count == 0 {
                live.remove(&self.conn);
            }
        }
    }
}

/// A call on its way out.
#[derive(Clone, Debug)]
pub struct Call {
    /// Made by the caller, unique per computer: [`Call::new`] makes one. A retry may reuse it.
    pub id: String,
    pub caller: Caller,
    /// What to do, in the app's own words (`grants`, `read`); the network never reads it.
    pub op: String,
    pub args: Value,
}

impl Call {
    pub fn new(caller: Caller, op: impl Into<String>, args: Value) -> Self {
        Self { id: wire::random_hex(12), caller, op: op.into(), args }
    }
}

/// Why a call got no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// The computer didn't answer: it is off, asleep or unreachable.
    Away(String),
    /// The computer runs a version from before calls.
    TooOld(String),
    /// The computer refused the call before taking it: not a member, or it takes no calls.
    Refused(String),
    /// The app there took it and says why it failed.
    Failed(String),
    /// The connection broke while the answer came, or the answer arrived damaged.
    Lost(String),
    /// The answer is larger than the caller would take.
    TooLarge(usize),
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Away(computer) => write!(f, "{computer} is away"),
            Self::TooOld(computer) => write!(f, "Codync on {computer} is too old for this"),
            Self::Refused(reason) | Self::Failed(reason) | Self::Lost(reason) => f.write_str(reason),
            Self::TooLarge(max) => write!(f, "the answer is larger than {max} bytes"),
        }
    }
}

impl std::error::Error for CallError {}

/// One piece of a call's answer.
#[derive(Debug, PartialEq)]
pub enum Frame {
    /// The next bytes of its data.
    Chunk(Vec<u8>),
    /// The end, with the result: nothing follows.
    Done(Value),
}

/// A call this computer made, its answer still coming.
pub struct Calling {
    id: String,
    computer: String,
    peer: EndpointId,
    inner: Weak<Inner>,
    recv: RecvStream,
    seq: u64,
    hash: Sha256,
    ended: bool,
    _live: Live,
}

impl Calling {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The next piece of the answer. After [`Frame::Done`] or an error there is none.
    pub async fn next(&mut self) -> Result<Frame, CallError> {
        if self.ended {
            return Err(CallError::Lost("the call already ended".into()));
        }
        let lost = |e: anyhow::Error| CallError::Lost(format!("lost {} while it answered ({e:#})", self.computer));
        let frame = wire::read_frame(&mut self.recv).await.map_err(lost)?;
        let frame = frame.ok_or_else(|| CallError::Lost(format!("lost {} while it answered", self.computer)));
        let ended = match frame {
            Ok(Response::Chunk { seq, data }) if seq == self.seq => {
                let data = wire::decode_chunk(&data).map_err(lost)?;
                self.seq += 1;
                self.hash.update(&data);
                return Ok(Frame::Chunk(data));
            }
            Ok(Response::Chunk { .. }) => {
                Err(CallError::Lost(format!("{} sent its answer out of order", self.computer)))
            }
            Ok(Response::Done { result, sha256 }) => {
                if wire::hex(&std::mem::take(&mut self.hash).finalize()) == sha256 {
                    Ok(Frame::Done(result))
                } else {
                    Err(CallError::Lost(format!("the answer from {} arrived damaged", self.computer)))
                }
            }
            Ok(Response::Failed { reason }) => Err(CallError::Failed(reason)),
            Ok(_) => Err(CallError::Lost(format!("{} gave an unexpected answer", self.computer))),
            Err(e) => Err(e),
        };
        self.ended = true;
        ended
    }

    /// Reads the whole answer: its result and every chunk's bytes, at most `max` of them.
    pub async fn finish(mut self, max: usize) -> Result<(Value, Vec<u8>), CallError> {
        let mut data = Vec::new();
        loop {
            match self.next().await? {
                Frame::Chunk(bytes) => {
                    if data.len() + bytes.len() > max {
                        self.cancel().await;
                        return Err(CallError::TooLarge(max));
                    }
                    data.extend_from_slice(&bytes);
                }
                Frame::Done(result) => return Ok((result, data)),
            }
        }
    }

    /// Stops the call there, if it still runs. Dropping a `Calling` stops reading, which the other computer also
    /// takes as a cancel the next time it writes.
    pub async fn cancel(mut self) {
        self.ended = true;
        let _ = self.recv.stop(0u32.into());
        if let Some(inner) = self.inner.upgrade() {
            let request = Request::Cancel { id: self.id.clone() };
            if let Err(e) = inner.call(self.peer, &request).await {
                tracing::debug!(error = format!("{e:#}"), "couldn't cancel a call");
            }
        }
    }
}

/// A call another computer made to this one, for the app to answer: send its data with [`IncomingCall::chunk`],
/// then end it with [`IncomingCall::done`] or [`IncomingCall::fail`]. Dropped without either, the caller sees the
/// call lost.
pub struct IncomingCall {
    /// The calling computer's key: who it is, whatever it is called.
    pub peer: EndpointId,
    /// Its name in this network, as the roster has it now: from its key, never from what it says.
    pub computer: String,
    pub id: String,
    /// Who there the call is for: what that computer says.
    pub caller: Caller,
    pub op: String,
    pub args: Value,
    send: SendStream,
    seq: u64,
    hash: Sha256,
    cancel: watch::Receiver<bool>,
    running: Option<(Weak<Inner>, (EndpointId, String))>,
    _live: Live,
}

impl IncomingCall {
    /// Sends the next bytes of the answer, in as many chunks as they need.
    pub async fn chunk(&mut self, data: &[u8]) -> Result<()> {
        for piece in data.chunks(wire::MAX_CHUNK) {
            self.hash.update(piece);
            let frame = Response::Chunk { seq: self.seq, data: wire::encode_chunk(piece) };
            wire::write_frame(&mut self.send, &frame).await.context("the caller stopped listening")?;
            self.seq += 1;
        }
        Ok(())
    }

    /// Ends the call with its result.
    pub async fn done(mut self, result: Value) -> Result<()> {
        let sha256 = wire::hex(&std::mem::take(&mut self.hash).finalize());
        self.end(&Response::Done { result, sha256 }).await
    }

    /// Ends the call without a result: the caller reads `reason`.
    pub async fn fail(mut self, reason: impl Into<String>) -> Result<()> {
        self.end(&Response::Failed { reason: reason.into() }).await
    }

    async fn end(&mut self, frame: &Response) -> Result<()> {
        wire::write_frame(&mut self.send, frame).await.context("the caller stopped listening")?;
        self.send.finish()?;
        Ok(())
    }

    /// Whether the caller cancelled the call itself ([`Calling::cancel`]), not only stopped listening: work it
    /// started may outlive a lost connection, never a cancel.
    pub fn cancel_asked(&self) -> bool {
        *self.cancel.borrow()
    }

    /// Resolves when the caller cancels the call or stops listening (it gave up, or its computer went away).
    pub fn cancelled(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut cancel = self.cancel.clone();
        let stopped = self.send.stopped();
        async move {
            tokio::select! {
                _ = cancel.wait_for(|c| *c) => {}
                _ = stopped => {}
            }
        }
    }
}

impl Drop for IncomingCall {
    fn drop(&mut self) {
        if let Some((inner, key)) = self.running.take()
            && let Some(inner) = inner.upgrade()
        {
            locked(&inner.running).remove(&key);
        }
    }
}

impl Node {
    /// The calls other computers make to this one, for the app to answer and route by `op`. Taken once: until then
    /// calls are refused, and a second taker gets `None`.
    pub fn calls(&self) -> Option<mpsc::Receiver<IncomingCall>> {
        let mut calls = locked(&self.inner.calls);
        if calls.is_some() {
            return None;
        }
        let (tx, rx) = mpsc::channel(QUEUE);
        *calls = Some(tx);
        Some(rx)
    }

    /// Calls `computer` (its name in the network). Fails at once when it is away or refuses; the answer comes from
    /// the returned [`Calling`]. The caller sets its own time limit around it.
    pub async fn call(&self, computer: &str, call: Call) -> Result<Calling, CallError> {
        let peer = self.inner.member(computer).map_err(|e| CallError::Refused(format!("{e:#}")))?;
        if peer == self.id() {
            return Err(CallError::Refused("a computer doesn't call itself".into()));
        }
        wire::check_call(&call.id, &call.caller, &call.op, &call.args)
            .map_err(|e| CallError::Refused(e.to_string()))?;
        let request = Request::Call { id: call.id.clone(), caller: call.caller, op: call.op, args: call.args };
        let kept = self.inner.open(peer).is_some();
        let started = match self.inner.open_call(peer, computer, &request, true).await {
            // A kept connection that no longer answers (the other computer restarted): once more on a new one. A
            // new connection that found no one isn't dialed twice, so an away computer fails within one dial.
            Err(CallError::Away(_)) if kept => self.inner.open_call(peer, computer, &request, false).await,
            other => other,
        };
        match &started {
            Ok(_) => self.inner.reached(peer, true),
            // It may have connected by itself meanwhile.
            Err(CallError::Away(_)) if self.inner.open(peer).is_none() => self.inner.reached(peer, false),
            Err(_) => {}
        }
        let (recv, first, conn) = started?;
        match first {
            Response::Started => {}
            Response::Refused { reason } => return Err(CallError::Refused(reason)),
            _ => return Err(CallError::Lost(format!("{computer} gave an unexpected answer"))),
        }
        Ok(Calling {
            id: call.id,
            computer: computer.to_owned(),
            peer,
            inner: Arc::downgrade(&self.inner),
            recv,
            seq: 0,
            hash: Sha256::new(),
            ended: false,
            _live: Live::new(&self.inner, conn),
        })
    }
}

impl Inner {
    /// Opens the call's stream and reads the first frame: `Started`, or why not.
    async fn open_call(
        self: &Arc<Self>,
        peer: EndpointId,
        computer: &str,
        request: &Request,
        reuse: bool,
    ) -> Result<(RecvStream, Response, usize), CallError> {
        let away = |e: anyhow::Error| {
            tracing::debug!(peer = %peer.fmt_short(), error = format!("{e:#}"), "a call found no one");
            CallError::Away(computer.to_owned())
        };
        let (conn, reused) = match self.open(peer).filter(|_| reuse) {
            Some(conn) => (conn, true),
            None => (self.connect(peer).await.map_err(away)?, false),
        };
        let opened = async {
            let (mut send, recv) = conn.open_bi().await?;
            send.write_all(&serde_json::to_vec(request)?).await?;
            send.finish()?;
            anyhow::Ok(recv)
        };
        let opened = tokio::time::timeout(OPEN_TIMEOUT, opened).await.map_err(|e| anyhow!(e)).and_then(|r| r);
        let mut recv = match opened {
            Ok(recv) => recv,
            Err(e) => {
                self.forget(&conn);
                return Err(away(e));
            }
        };
        let start_timeout = if reused { KEPT_START_TIMEOUT } else { START_TIMEOUT };
        match tokio::time::timeout(start_timeout, wire::read_frame(&mut recv)).await {
            Ok(Ok(Some(first))) => Ok((recv, first, conn.stable_id())),
            // It read the request and closed the stream without a word: a version that doesn't know calls.
            Ok(Ok(None)) => Err(CallError::TooOld(computer.to_owned())),
            Ok(Err(e)) => {
                self.forget(&conn);
                Err(away(e))
            }
            Err(_) => {
                self.forget(&conn);
                Err(away(anyhow!("no answer within {start_timeout:?}")))
            }
        }
    }

    /// A call from `peer`: checked, then handed to the app with the stream its answer goes on.
    pub(super) async fn take_call(
        self: &Arc<Self>,
        peer: EndpointId,
        conn: usize,
        request: Request,
        mut send: SendStream,
    ) -> Result<()> {
        let Request::Call { id, caller, op, args } = request else { bail!("not a call") };
        let (calls, cancel) = match self.call_taker(peer, &id, &caller, &op, &args) {
            Ok(taken) => taken,
            Err(reason) => {
                wire::write_frame(&mut send, &Response::Refused { reason }).await?;
                send.finish()?;
                return Ok(());
            }
        };
        // It answers, so letters that waited for it can go.
        self.clone().flush(peer);
        let key = (peer, id.clone());
        let computer = self.roster().map(|r| r.name(&peer)).unwrap_or_default();
        // Made before anything can fail, so its drop always lets the id go.
        let mut call = IncomingCall {
            peer,
            computer,
            id,
            caller,
            op,
            args,
            send,
            seq: 0,
            hash: Sha256::new(),
            cancel,
            running: Some((Arc::downgrade(self), key)),
            _live: Live::new(self, conn),
        };
        wire::write_frame(&mut call.send, &Response::Started).await?;
        if let Err(mpsc::error::TrySendError::Full(call) | mpsc::error::TrySendError::Closed(call)) =
            calls.try_send(call)
        {
            call.fail("this computer is busy; try again shortly").await?;
        }
        Ok(())
    }

    /// Where a call from `peer` goes and its cancel switch, its id kept as running (checked and kept under one lock,
    /// so two calls with one id can't both be taken), or why it isn't taken. Nothing after it may fail before the
    /// [`IncomingCall`] that lets the id go is made.
    fn call_taker(
        &self,
        peer: EndpointId,
        id: &str,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<(mpsc::Sender<IncomingCall>, watch::Receiver<bool>), String> {
        let roster = self.roster().map_err(|_| "this computer isn't in a network".to_owned())?;
        if roster.is_removed(&peer) {
            return Err("this computer was removed from the network".into());
        }
        if !roster.is_member(&peer) {
            return Err("not a member of this network".into());
        }
        wire::check_call(id, caller, op, args).map_err(|e| e.to_string())?;
        let calls = locked(&self.calls).clone().ok_or_else(|| "this computer doesn't take calls".to_owned())?;
        let mut running = locked(&self.running);
        let Entry::Vacant(free) = running.entry((peer, id.to_owned())) else {
            return Err("a call with this id is already running".into());
        };
        let (cancel_tx, cancel) = watch::channel(false);
        free.insert(cancel_tx);
        Ok((calls, cancel))
    }

    /// Stops `peer`'s call `id`, if it runs.
    pub(super) fn cancel_call(&self, peer: EndpointId, id: &str) {
        if let Some(cancel) = locked(&self.running).get(&(peer, id.to_owned())) {
            cancel.send_replace(true);
        }
    }
}

#[cfg(test)]
mod tests;
