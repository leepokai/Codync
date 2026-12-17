//! Letters for computers that are away: kept, and sent once they answer again. The same retry
//! pass opens a connection to each member this computer has none open to.

use super::{Inner, locked};
use crate::wire::{Envelope, Request, Response};
use anyhow::{Result, bail};
use iroh::EndpointId;
use std::collections::HashSet;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime};
use tokio::task::JoinHandle;

/// A letter for a computer that is away waits this long, then goes.
const KEEP_FOR: Duration = Duration::from_hours(24);
const MAX_WAITING: usize = 200;
const RETRY_EVERY: Duration = Duration::from_secs(30);
/// How often it checks whether the computer slept.
const LOOK_EVERY: Duration = Duration::from_secs(5);
const RESYNC_EVERY: Duration = Duration::from_hours(6);

pub(super) struct Queued {
    to: EndpointId,
    envelope: Envelope,
    since: Instant,
}

impl Inner {
    pub(super) fn queue(&self, to: EndpointId, envelope: Envelope) -> Result<()> {
        let mut outbox = locked(&self.outbox);
        if outbox.len() >= MAX_WAITING {
            bail!("too many letters are waiting for computers that are away");
        }
        outbox.push(Queued { to, envelope, since: Instant::now() });
        Ok(())
    }

    /// Sends what waited for `id`, in order, now that it answered.
    pub(super) fn flush(self: Arc<Self>, id: EndpointId) {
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
                        // ponytail: dropped with a log line; a delivery-report channel when the host needs it.
                        tracing::warn!(id = %q.envelope.id, reason, "a waiting letter was refused");
                    }
                    // Still starting there, or away again: it waits for the next answer.
                    Ok(Response::Later { .. }) | Err(_) => {
                        let mut outbox = locked(&self.outbox);
                        outbox.push(q);
                        outbox.extend(left);
                        return;
                    }
                    Ok(_) => {}
                }
            }
        });
    }

    /// Says hello to every computer letters wait for and every one with no open connection: one
    /// that gets through opens a connection and flushes that computer's letters.
    pub(super) async fn retry(self: &Arc<Self>) {
        let mut due: HashSet<EndpointId> = {
            let mut outbox = locked(&self.outbox);
            outbox.retain(|q| q.since.elapsed() < KEEP_FOR);
            outbox.iter().map(|q| q.to).collect()
        };
        due.extend(self.unconnected());
        self.hello_each(due).await;
    }
}

/// Letters for computers that were away go out when those answer; this asks them now and then,
/// and every computer this one has no open connection to, so a computer whose firewall lets in
/// only what it started opens one the others then write over. And every few hours it compares
/// rosters with everyone, so a removal reaches a computer nobody happened to write to.
///
/// Waking from sleep lets the kept connections go (the other computers gave them up meanwhile,
/// and a letter would wait on one until it timed out) and asks at every look for a while, since
/// the network takes a few seconds to come back. The asking runs beside the looks, so a sleep
/// while it waits on a computer that is away is noticed too. `clock` is the wall clock.
pub(super) async fn retry_loop(inner: Weak<Inner>, clock: impl Fn() -> SystemTime) {
    let mut synced = Instant::now();
    let mut tried = Instant::now();
    let mut trying: Option<JoinHandle<()>> = None;
    let mut woke: Option<Instant> = None;
    loop {
        let looked = clock();
        tokio::time::sleep(LOOK_EVERY).await;
        let Some(inner) = inner.upgrade() else { return };
        if slept(looked, clock()) {
            tracing::info!("the computer woke up: connecting to the others again");
            inner.let_go();
            woke = Some(Instant::now());
            // What it asked before the sleep runs out by itself; it asks anew now.
            trying = None;
        }
        if trying.as_ref().is_some_and(|asking| !asking.is_finished())
            || tried.elapsed() < RETRY_EVERY && woke.is_none_or(|at| at.elapsed() >= RETRY_EVERY)
        {
            continue;
        }
        if synced.elapsed() >= RESYNC_EVERY {
            synced = Instant::now();
            inner.clone().hello_all();
        }
        tried = Instant::now();
        trying = Some(tokio::spawn(async move { inner.retry().await }));
    }
}

/// Whether the wall clock went on much longer than a look takes: timers stop while the computer sleeps.
fn slept(before: SystemTime, now: SystemTime) -> bool {
    now.duration_since(before).is_ok_and(|passed| passed > 2 * LOOK_EVERY)
}

#[cfg(test)]
mod tests {
    use super::super::Node;
    use super::super::testing::until;
    use super::*;
    use crate::types::Connector;
    use crate::wire;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn a_look_that_comes_much_later_than_planned_means_the_computer_slept() {
        let before = SystemTime::now();
        assert!(!slept(before, before + LOOK_EVERY + Duration::from_secs(2)), "a look a little late");
        assert!(slept(before, before + Duration::from_hours(8)));
        assert!(!slept(before, before - Duration::from_hours(1)), "the clock was set back");
    }

    #[tokio::test]
    async fn a_sleep_while_it_still_asks_a_computer_that_is_away_is_noticed() {
        let root = std::env::temp_dir().join(format!("codync-network-nap-{}", wire::random_hex(8)));
        let (desk, _) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("a network");
        let (away, _) = Node::start(&root.join("away"), &Connector::Private).await.expect("away starts");
        away.join(&desk.invite().expect("an invite"), "away").await.expect("joined");
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        laptop.peers().await.expect("the laptop knows both");
        let away_id = away.id();
        assert!(laptop.inner.others().contains(&away_id));
        away.shutdown().await;
        laptop.inner.let_go();
        // Connecting to it takes as long as the test.
        let dialing = locked(&laptop.inner.dialing).entry(away_id).or_default().clone();
        let dial = dialing.lock().await;

        let naps = Arc::new(AtomicU64::new(0));
        let clock = {
            let naps = naps.clone();
            move || SystemTime::now() + Duration::from_hours(naps.load(Ordering::Relaxed))
        };
        let looks = tokio::spawn(retry_loop(Arc::downgrade(&laptop.inner), clock));
        tokio::task::yield_now().await;
        naps.store(1, Ordering::Relaxed);
        // The map, this test and the retry that waits for it hold it.
        let asks = || Arc::strong_count(&dialing) == 3 && laptop.inner.open(desk.id()).is_some();
        until("it asks the computer that is away", asks).await;
        // Under the away computer's id, so no other connection takes its place.
        let kept = laptop.inner.open(desk.id()).expect("a connection");
        locked(&laptop.inner.conns).insert(away_id, kept);

        naps.store(2, Ordering::Relaxed);
        until("the kept connections to go", || !locked(&laptop.inner.conns).contains_key(&away_id)).await;

        looks.abort();
        drop(dial);
        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
