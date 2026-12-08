//! Letters for computers that are away: kept, and sent once they answer again. The same retry
//! pass opens a connection to each member this computer has none open to.

use super::{Inner, locked};
use crate::wire::{Envelope, Request, Response};
use anyhow::{Result, bail};
use iroh::EndpointId;
use std::collections::HashSet;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

/// A letter for a computer that is away waits this long, then goes.
const KEEP_FOR: Duration = Duration::from_hours(24);
const MAX_WAITING: usize = 200;
const RETRY_EVERY: Duration = Duration::from_secs(30);
const RESYNC_EVERY: Duration = Duration::from_hours(6);
const BACKOFF_STEPS: [Duration; 5] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_mins(1),
];
const JITTER_FRACTION: f64 = 0.20;

#[derive(Clone, Copy, Debug)]
pub(super) struct BackoffState {
    failures: u32,
    next_retry_at: Instant,
}

pub(super) fn compute_backoff_delay(failures: u32, jitter_unit: f64) -> Duration {
    let idx = usize::try_from(failures).unwrap_or(usize::MAX).min(BACKOFF_STEPS.len() - 1);
    let base_ms = BACKOFF_STEPS[idx].as_secs_f64() * 1000.0;
    let clamped = jitter_unit.clamp(-1.0, 1.0);
    let jittered_ms = (base_ms * (1.0 + JITTER_FRACTION * clamped)).round().max(1.0);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "bounded positive milliseconds")]
    let ms = jittered_ms as u64;
    Duration::from_millis(ms)
}

fn random_jitter_unit() -> f64 {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    let raw = u64::from_le_bytes(bytes);
    (raw as f64 / (u64::MAX as f64 / 2.0)) - 1.0
}

pub(super) struct Queued {
    to: EndpointId,
    envelope: Envelope,
    since: Instant,
}

impl Inner {
    pub(super) fn notify_retry(&self) {
        self.retry_notify.notify_one();
    }

    pub(super) fn backoff_reset(&self, id: EndpointId) {
        locked(&self.peer_backoff).remove(&id);
    }

    pub(super) fn backoff_record_failure(&self, id: EndpointId) -> Duration {
        self.backoff_record_failure_with(id, Instant::now(), random_jitter_unit())
    }

    fn backoff_record_failure_with(&self, id: EndpointId, now: Instant, jitter_unit: f64) -> Duration {
        let mut map = locked(&self.peer_backoff);
        let failures = map.get(&id).map_or(0, |s| s.failures);
        let delay = compute_backoff_delay(failures, jitter_unit);
        map.insert(id, BackoffState { failures: failures.saturating_add(1), next_retry_at: now + delay });
        delay
    }

    pub(super) fn backoff_due(&self, id: EndpointId, now: Instant) -> bool {
        locked(&self.peer_backoff).get(&id).is_none_or(|s| s.next_retry_at <= now)
    }

    pub(super) fn deliver_backoff_reset(&self, id: EndpointId) {
        locked(&self.deliver_backoff).remove(&id);
    }

    pub(super) fn deliver_backoff_record(&self, id: EndpointId) -> Duration {
        self.deliver_backoff_record_with(id, Instant::now(), random_jitter_unit())
    }

    fn deliver_backoff_record_with(&self, id: EndpointId, now: Instant, jitter_unit: f64) -> Duration {
        let mut map = locked(&self.deliver_backoff);
        let failures = map.get(&id).map_or(0, |s| s.failures);
        let delay = compute_backoff_delay(failures, jitter_unit);
        map.insert(id, BackoffState { failures: failures.saturating_add(1), next_retry_at: now + delay });
        delay
    }

    pub(super) fn deliver_due(&self, id: EndpointId, now: Instant) -> bool {
        locked(&self.deliver_backoff).get(&id).is_none_or(|s| s.next_retry_at <= now)
    }

    fn peer_retry_at(&self, id: EndpointId) -> Option<Instant> {
        let peer_at = locked(&self.peer_backoff).get(&id).map(|s| s.next_retry_at);
        let deliver_at = locked(&self.deliver_backoff).get(&id).map(|s| s.next_retry_at);
        match (peer_at, deliver_at) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    fn retry_due(&self, id: EndpointId, now: Instant) -> bool {
        self.peer_retry_at(id).is_none_or(|at| at <= now)
    }

    fn due_peers(&self) -> HashSet<EndpointId> {
        let mut due: HashSet<EndpointId> = {
            let mut outbox = locked(&self.outbox);
            outbox.retain(|q| q.since.elapsed() < KEEP_FOR);
            outbox.iter().map(|q| q.to).collect()
        };
        due.extend(self.unconnected());
        due
    }

    pub(super) fn next_retry_wait(&self) -> Duration {
        let now = Instant::now();
        let due = self.due_peers();
        if due.is_empty() {
            return RETRY_EVERY;
        }
        let mut earliest: Option<Instant> = None;
        for id in &due {
            match self.peer_retry_at(*id) {
                None => return Duration::ZERO,
                Some(next_at) if next_at <= now => return Duration::ZERO,
                Some(next_at) => {
                    earliest = Some(earliest.map_or(next_at, |e| e.min(next_at)));
                }
            }
        }
        earliest.map_or(RETRY_EVERY, |at| at.saturating_duration_since(now).min(RETRY_EVERY))
    }

    pub(super) fn queue(&self, to: EndpointId, envelope: Envelope) -> Result<()> {
        let mut outbox = locked(&self.outbox);
        if outbox.len() >= MAX_WAITING {
            bail!("too many letters are waiting for computers that are away");
        }
        outbox.push(Queued { to, envelope, since: Instant::now() });
        drop(outbox);
        self.notify_retry();
        Ok(())
    }

    /// Sends what waited for `id`, in order, now that it answered.
    pub(super) fn flush(self: Arc<Self>, id: EndpointId) {
        if !self.deliver_due(id, Instant::now()) {
            return;
        }
        let waiting: Vec<Queued> = {
            let mut outbox = locked(&self.outbox);
            let (theirs, rest) = std::mem::take(&mut *outbox).into_iter().partition(|q| q.to == id);
            *outbox = rest;
            theirs
        };
        if waiting.is_empty() {
            return;
        }
        tokio::spawn(async move {
            let mut left = waiting.into_iter();
            while let Some(q) = left.next() {
                match self.call(id, &Request::Deliver { envelope: q.envelope.clone() }).await {
                    Ok(Response::Refused { reason }) => {
                        self.deliver_backoff_reset(id);
                        // ponytail: dropped with a log line; a delivery-report channel when the host needs it.
                        tracing::warn!(id = %q.envelope.id, reason, "a waiting letter was refused");
                    }
                    // Still starting there: back off `Deliver` independently of `Hello`.
                    Ok(Response::Later { .. }) => {
                        self.deliver_backoff_record(id);
                        let mut outbox = locked(&self.outbox);
                        outbox.push(q);
                        outbox.extend(left);
                        drop(outbox);
                        self.notify_retry();
                        return;
                    }
                    // Away again: keep backoff active so retry_loop cannot spin.
                    Err(_) => {
                        if self.backoff_due(id, Instant::now()) {
                            self.backoff_record_failure(id);
                        }
                        let mut outbox = locked(&self.outbox);
                        outbox.push(q);
                        outbox.extend(left);
                        drop(outbox);
                        self.notify_retry();
                        return;
                    }
                    Ok(_) => {
                        self.deliver_backoff_reset(id);
                    }
                }
            }
        });
    }

    /// Says hello to every computer letters wait for and every one with no open connection whose
    /// backoff has elapsed: one that gets through opens a connection and flushes that computer's
    /// letters.
    pub(super) async fn retry(self: &Arc<Self>) {
        let now = Instant::now();
        let due: Vec<EndpointId> = self.due_peers().into_iter().filter(|id| self.retry_due(*id, now)).collect();
        if !due.is_empty() {
            self.hello_each(due).await;
        }
    }
}

/// Letters for computers that were away go out when those answer; this asks them on an
/// event-driven schedule with per-peer exponential backoff and ±20% jitter, and every computer
/// this one has no open connection to, so a computer whose firewall lets in only what it started
/// opens one the others then write over.
pub(super) async fn retry_loop(inner: Weak<Inner>) {
    let mut synced = Instant::now();
    loop {
        let Some((notify, wait_for)) = inner.upgrade().map(|i| (i.retry_notify.clone(), i.next_retry_wait())) else {
            return;
        };
        if !wait_for.is_zero() {
            tokio::select! {
                () = tokio::time::sleep(wait_for) => {}
                () = notify.notified() => {}
            }
        }
        let Some(inner) = inner.upgrade() else { return };
        if synced.elapsed() >= RESYNC_EVERY {
            synced = Instant::now();
            inner.clone().hello_all();
        }
        inner.retry().await;
        // Avoid tight loops if a peer remained immediately due without a backoff transition.
        if inner.next_retry_wait().is_zero() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Node;
    use super::*;
    use crate::types::Connector;

    #[test]
    fn backoff_schedule_respects_steps_and_jitter_bounds() {
        let expected_secs = [2.0_f64, 5.0, 15.0, 30.0, 60.0, 60.0, 60.0];
        for (failures, &base) in expected_secs.iter().enumerate() {
            let f = u32::try_from(failures).unwrap();
            let low = compute_backoff_delay(f, -1.0);
            let mid = compute_backoff_delay(f, 0.0);
            let high = compute_backoff_delay(f, 1.0);
            assert_eq!(low, Duration::from_secs_f64(base * 0.8));
            assert_eq!(mid, Duration::from_secs_f64(base));
            assert_eq!(high, Duration::from_secs_f64(base * 1.2));
        }
    }

    #[tokio::test]
    async fn backoff_resets_on_success_and_notify_wakes_immediately() {
        let root = std::env::temp_dir().join(format!("codync-network-backoff-{}", crate::wire::random_hex(8)));
        let (node, _) = Node::start(&root, &Connector::Private).await.expect("node starts");
        node.create("desk").expect("network");
        let peer = iroh::SecretKey::generate().public();
        let now = Instant::now();
        let d0 = node.inner.backoff_record_failure_with(peer, now, 0.0);
        let d1 = node.inner.backoff_record_failure_with(peer, now, 0.0);
        assert_eq!(d0, Duration::from_secs(2));
        assert_eq!(d1, Duration::from_secs(5));
        assert!(!node.inner.backoff_due(peer, now + Duration::from_secs(1)));
        node.inner.backoff_reset(peer);
        assert!(node.inner.backoff_due(peer, now));

        // retry_loop is idle on its 30s timer (`due_peers` empty); queuing for an unreachable
        // peer must wake retry_loop immediately via notify_retry rather than waiting 30s.
        let unreachable_peer = iroh::SecretKey::generate().public();
        let env = Envelope {
            id: "env-wake-1".into(),
            from: "a@desk".parse().unwrap(),
            to: "b@other".parse().unwrap(),
            body: "hi".into(),
            sent_at: crate::wire::now_ms(),
            wake: true,
            reply_to: None,
            hops: 0,
            meta: None,
        };
        node.inner.queue(unreachable_peer, env).expect("queued");
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if locked(&node.inner.peer_backoff).contains_key(&unreachable_peer) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("notify_retry wakes retry_loop immediately");

        node.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn deliver_later_backoff_survives_hello_and_delivers_once_ready() {
        use super::super::testing::{agent, until};
        use crate::types::{Letter, Sent};
        let root = std::env::temp_dir().join(format!("codync-network-deliver-backoff-{}", crate::wire::random_hex(8)));
        let (desk, _) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("network");
        desk.set_agents([agent("lead")]);
        let (laptop, mut inbox) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        // Laptop joins before offering agents (`ready == false`), so Deliver returns Response::Later.
        laptop.join(&desk.invite().expect("invite"), "laptop").await.expect("joined");
        desk.peers().await.expect("desk hears laptop");

        let sent =
            desk.send(Letter::new("lead", "coder@laptop".parse().unwrap(), "wait for ready")).await.expect("queued");
        assert_eq!(sent, Sent::Queued);
        assert!(locked(&desk.inner.deliver_backoff).contains_key(&laptop.id()));
        assert!(
            desk.inner.next_retry_wait() > Duration::from_millis(500),
            "Response::Later must back off retry_loop instead of spinning"
        );

        // Hello succeeding must NOT clear deliver_backoff.
        desk.inner.hello(laptop.id()).await.expect("hello succeeds");
        assert!(
            locked(&desk.inner.deliver_backoff).contains_key(&laptop.id()),
            "Hello success must not clear deliver_backoff"
        );
        assert!(
            desk.inner.next_retry_wait() > Duration::from_millis(500),
            "next_retry_wait must stay backed off after Hello"
        );

        // Once laptop becomes ready and deliver_backoff expires, retry delivers the letter and clears deliver_backoff.
        laptop.set_agents([agent("coder")]);
        locked(&desk.inner.deliver_backoff).insert(
            laptop.id(),
            BackoffState { failures: 1, next_retry_at: Instant::now().checked_sub(Duration::from_secs(1)).unwrap() },
        );
        desk.inner.notify_retry();
        let msg =
            tokio::time::timeout(Duration::from_secs(5), inbox.recv()).await.expect("delivered").expect("message");
        assert_eq!(msg.body, "wait for ready");
        until("deliver_backoff cleared after delivery", || {
            !locked(&desk.inner.deliver_backoff).contains_key(&laptop.id())
        })
        .await;

        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
