//! Letters for computers that are away or put them off: kept, and sent once they take them. The same retry
//! pass opens a connection to each member this computer has none open to.

use super::sleep::{Clocks, LOOK_EVERY, Look};
use super::{HEARD_MAX, Inner, locked, remember};
use crate::wire::{Envelope, Request, Response};
use anyhow::{Result, bail};
use iroh::EndpointId;
use std::collections::HashSet;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

/// A letter for a computer that is away, or puts it off, waits this long, then goes.
pub const LETTER_WAITS: Duration = Duration::from_hours(24);
const MAX_WAITING: usize = 200;
const RETRY_EVERY: Duration = Duration::from_secs(30);
const RESYNC_EVERY: Duration = Duration::from_hours(6);

pub(super) struct Queued {
    to: EndpointId,
    envelope: Envelope,
    since: Instant,
}

/// How a letter that waited went ([`Node::went`](super::Node::went)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Went {
    Taken,
    Refused(String),
    /// That computer didn't take it within a day, so it never got it.
    Expired,
}

impl Inner {
    /// Whether no more letters fit in the outbox.
    pub(super) fn full(&self) -> bool {
        locked(&self.outbox).len() >= MAX_WAITING
    }

    pub(super) fn queue(&self, to: EndpointId, envelope: Envelope) -> Result<()> {
        let mut outbox = locked(&self.outbox);
        if outbox.len() >= MAX_WAITING {
            bail!("too many letters already wait to go to other computers; try again later");
        }
        outbox.push(Queued { to, envelope, since: Instant::now() });
        Ok(())
    }

    /// How letter `id` went, told once; `None` while it still waits, or once it was taken back.
    pub(super) fn went(&self, id: &str) -> Option<Went> {
        let mut went = locked(&self.went);
        let at = went.iter().position(|(letter, _)| letter == id)?;
        went.remove(at).map(|(_, how)| how)
    }

    /// Sends what waited for `id`, in order, now that it answered.
    pub(super) fn flush(self: Arc<Self>, id: EndpointId) {
        if !self.waits_for(id) {
            return;
        }
        tokio::spawn(async move {
            let lane = self.lane(id);
            let _in_order = lane.lock().await;
            self.drain(id).await;
        });
    }

    /// The lock held while the letters waiting for `id` go, so two flushes never send them at once.
    pub(super) fn lane(&self, id: EndpointId) -> Arc<tokio::sync::Mutex<()>> {
        locked(&self.lanes).entry(id).or_default().clone()
    }

    /// Whether letters wait for `id`.
    pub(super) fn waits_for(&self, id: EndpointId) -> bool {
        locked(&self.outbox).iter().any(|q| q.to == id)
    }

    /// Whether letters wait for `id` that `envelope` goes after ([`Node::send`](super::Node::send)): those that carry a
    /// level as it does, or none as it does. A computer from before levels travelled takes none that carries one
    /// ([`Request::DeliverHeld`]), so such a letter never stands before the others.
    pub(super) fn waits_before(&self, id: EndpointId, envelope: &Envelope) -> bool {
        let held = envelope.level.is_ceiling();
        locked(&self.outbox).iter().any(|q| q.to == id && q.envelope.level.is_ceiling() == held)
    }

    /// Sends the letters waiting for `id`, oldest first, each kept until it went (a newer one queues behind it);
    /// called with its [`Inner::lane`] held. Stops when that computer is away again; past one that carries a level, those
    /// that carry none still go ([`Inner::waits_before`]), and past one it puts off, the answers that end a request,
    /// which it doesn't count.
    pub(super) async fn drain(self: &Arc<Self>, id: EndpointId) {
        let mut held_wait = false;
        let mut computer_busy = false;
        let mut put_off = HashSet::new();
        loop {
            let goes = |e: &Envelope| {
                !(put_off.contains(&e.id) || held_wait && e.level.is_ceiling() || computer_busy && !e.ends_request())
            };
            let next =
                locked(&self.outbox).iter().find(|q| q.to == id && goes(&q.envelope)).map(|q| q.envelope.clone());
            let Some(envelope) = next else { return };
            let letter = envelope.id.clone();
            let held = envelope.level.is_ceiling();
            let how = match self.deliver(id, envelope).await {
                Ok(Response::Refused { reason }) => {
                    tracing::warn!(id = %letter, reason, "a waiting letter was refused");
                    Went::Refused(reason)
                }
                // That computer may only be too old for a letter that carries a level.
                Err(_) if held => {
                    held_wait = true;
                    continue;
                }
                // Its budget is used up, or it is still starting: it waits for the next answer.
                Ok(Response::Later { reason }) => {
                    // A pair at capacity holds only this answer. Try it once per drain, and keep
                    // any earlier computer-wide hold even when a later answer hits its pair limit.
                    computer_busy |= reason != super::PAIR_BUSY;
                    put_off.insert(letter);
                    continue;
                }
                Err(_) => return,
                Ok(_) => Went::Taken,
            };
            let mut outbox = locked(&self.outbox);
            let at = outbox.iter().position(|q| q.to == id && q.envelope.id == letter);
            // Taken back while it went: nobody waits to hear how.
            if let Some(at) = at {
                outbox.remove(at);
                remember(&mut locked(&self.went), (letter, how), HEARD_MAX);
            }
        }
    }

    /// Sends `envelope` to `id` now, and keeps why that computer puts it off ([`Node::puts_off`](super::Node::puts_off)).
    pub(super) async fn deliver(self: &Arc<Self>, id: EndpointId, envelope: Envelope) -> Result<Response> {
        let response = self.call(id, &Request::deliver(envelope)).await;
        match &response {
            Ok(Response::Later { reason }) => drop(locked(&self.put_off).insert(id, reason.clone())),
            // Away. One it took says nothing of those that still wait.
            Err(_) => drop(locked(&self.put_off).remove(&id)),
            Ok(_) => {}
        }
        response
    }

    /// Takes letter `id` out of the outbox; false when it isn't there.
    pub(super) fn unqueue(&self, id: &str) -> bool {
        let mut outbox = locked(&self.outbox);
        let before = outbox.len();
        outbox.retain(|q| q.envelope.id != id);
        outbox.len() < before
    }

    /// Lets the letters go that waited `keep` or longer.
    fn give_up(&self, keep: Duration) {
        for old in locked(&self.outbox).extract_if(.., |q| q.since.elapsed() >= keep) {
            remember(&mut locked(&self.went), (old.envelope.id, Went::Expired), HEARD_MAX);
        }
    }

    /// Says hello to every computer letters wait for and every one with no open connection: one
    /// that gets through opens a connection and flushes that computer's letters.
    pub(super) async fn retry(self: &Arc<Self>) {
        self.give_up(LETTER_WAITS);
        let mut due: HashSet<EndpointId> = locked(&self.outbox).iter().map(|q| q.to).collect();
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
/// while it waits on a computer that is away is noticed too. A look that only came late asks as
/// often, and leaves the connections and the calls on them alone ([`Look::Late`]).
pub(super) async fn retry_loop(inner: Weak<Inner>, clocks: impl Fn() -> Clocks) {
    let mut synced = Instant::now();
    let mut tried = Instant::now();
    let mut trying: Option<JoinHandle<()>> = None;
    let mut back: Option<Instant> = None;
    loop {
        let before = clocks();
        tokio::time::sleep(LOOK_EVERY).await;
        let Some(inner) = inner.upgrade() else { return };
        let look = clocks().look(before);
        if let Look::Woke(slept) = look {
            tracing::info!(seconds = slept.as_secs(), "the computer woke up: connecting to the others again");
            inner.let_go(slept);
            // What it asked before the sleep runs out by itself; it asks anew now.
            trying = None;
        }
        if look != Look::OnTime {
            back = Some(Instant::now());
        }
        if trying.as_ref().is_some_and(|asking| !asking.is_finished())
            || tried.elapsed() < RETRY_EVERY && back.is_none_or(|at| at.elapsed() >= RETRY_EVERY)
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

#[cfg(test)]
mod tests {
    use super::super::Node;
    use super::super::testing::{agent, until};
    use super::*;
    use crate::types::{Address, Connector, Letter, Message, Refused, Sent};
    use crate::wire;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::sync::mpsc::Receiver;

    /// A computer that was starting took nothing; once it takes letters, the next one waits for those before it.
    #[tokio::test]
    async fn a_letter_never_overtakes_the_ones_still_waiting_for_its_computer() {
        let root = std::env::temp_dir().join(format!("codync-network-order-{}", wire::random_hex(8)));
        let (desk, mut inbox) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("a network");
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        laptop.set_agents([agent("lead")]);
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        let to = Address { agent: "reviewer".into(), computer: "desk".into() };
        // The desk hasn't offered its agents yet: the first letter waits at the laptop.
        assert_eq!(laptop.send(Letter::new("lead", to.clone(), "first")).await.expect("kept"), Sent::Queued);
        // It takes letters now, before anything made the laptop send what waited.
        *locked(&desk.inner.agents) = vec![agent("reviewer")];
        desk.inner.ready.store(true, Ordering::Release);
        laptop.send(Letter::new("lead", to, "second")).await.expect("sent or kept");
        let mut bodies = vec![];
        for _ in 0..2 {
            let taken = tokio::time::timeout(Duration::from_secs(10), inbox.recv()).await;
            bodies.push(taken.expect("a letter in time").expect("the inbox is open").body);
        }
        assert_eq!(bodies, ["first", "second"]);
        for node in [&desk, &laptop] {
            node.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// A letter that had to wait says once how it went, however long that took.
    #[tokio::test]
    async fn a_letter_that_waited_says_how_it_went() {
        let (root, desk, laptop, _inbox) = a_desk_with_a_letter_waiting("went").await;
        let first = locked(&laptop.inner.outbox).first().map(|q| q.envelope.id.clone()).expect("it waits");
        assert_eq!(laptop.went(&first), None, "it still waits");
        laptop.inner.drain(desk.id()).await;
        assert_eq!(laptop.went(&first), Some(Went::Taken));
        assert_eq!(laptop.went(&first), None, "told once");

        let late = Letter::new("lead", reviewer(), "late").seal(wire::now_ms());
        let id = late.id.clone();
        laptop.inner.queue(desk.id(), late).expect("room");
        laptop.inner.give_up(Duration::ZERO);
        assert_eq!(laptop.went(&id), Some(Went::Expired));
        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    /// A letter that waited behind others for a computer that answers again is still refused to its sender, not dropped.
    #[tokio::test]
    async fn a_letter_behind_waiting_ones_still_hears_its_refusal() {
        let root = std::env::temp_dir().join(format!("codync-network-refused-{}", wire::random_hex(8)));
        let (desk, _inbox) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("a network");
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        laptop.set_agents([agent("lead")]);
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        let to = |agent: &str| Address { agent: agent.into(), computer: "desk".into() };
        assert_eq!(laptop.send(Letter::new("lead", to("reviewer"), "first")).await.expect("kept"), Sent::Queued);
        *locked(&desk.inner.agents) = vec![agent("reviewer")];
        desk.inner.ready.store(true, Ordering::Release);
        let refused = laptop.send(Letter::new("lead", to("nobody"), "second")).await;
        let error = refused.expect_err("the desk has no agent called nobody");
        assert!(error.is::<Refused>(), "{error:#}");
        assert!(!laptop.inner.waits_for(desk.id()), "the first one went");
        for node in [&desk, &laptop] {
            node.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// A laptop with one letter waiting for a desk that is starting, and a desk that takes letters from then on.
    async fn a_desk_with_a_letter_waiting(name: &str) -> (std::path::PathBuf, Node, Arc<Node>, Receiver<Message>) {
        let root = std::env::temp_dir().join(format!("codync-network-{name}-{}", wire::random_hex(8)));
        let (desk, inbox) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("a network");
        let (laptop, _) = Node::start(&root.join("laptop"), &Connector::Private).await.expect("laptop starts");
        laptop.set_agents([agent("lead")]);
        laptop.join(&desk.invite().expect("an invite"), "laptop").await.expect("joined");
        let first = Letter::new("lead", reviewer(), "first");
        assert_eq!(laptop.send(first).await.expect("kept"), Sent::Queued);
        *locked(&desk.inner.agents) = vec![agent("reviewer")];
        desk.inner.ready.store(true, Ordering::Release);
        (root, desk, Arc::new(laptop), inbox)
    }

    fn reviewer() -> Address {
        Address { agent: "reviewer".into(), computer: "desk".into() }
    }

    /// Sends `letter` from the laptop once something else holds the desk's lane, and waits until it waits its turn.
    async fn send_behind(
        laptop: &Arc<Node>,
        lane: &Arc<tokio::sync::Mutex<()>>,
        letter: Letter,
    ) -> JoinHandle<Result<Sent>> {
        let users = Arc::strong_count(lane);
        let laptop = laptop.clone();
        let sending = tokio::spawn(async move { laptop.send(letter).await });
        until("it waits for the lane", || Arc::strong_count(lane) > users).await;
        sending
    }

    /// A letter that carries a level can't go to a computer from before levels travelled, for as long as it waits: those
    /// that carry none still go past it, a new one and one that already waited.
    #[tokio::test]
    async fn a_letter_that_carries_a_level_never_holds_up_the_others() {
        let (root, desk, laptop, mut inbox) = a_desk_with_a_letter_waiting("level").await;
        // No frame takes it, so it fails each time, as at a computer that can't read it.
        let body = "x".repeat(2 * wire::MAX_FRAME);
        let held = Letter::new("lead", reviewer(), body).level(crate::Access::Ask).seal(wire::now_ms());
        locked(&laptop.inner.outbox).insert(0, Queued { to: desk.id(), envelope: held, since: Instant::now() });
        // "first" waits behind it; "second" is sent after both.
        assert_eq!(laptop.send(Letter::new("lead", reviewer(), "second")).await.expect("sent"), Sent::Delivered);
        assert_eq!(laptop.send(Letter::new("lead", reviewer(), "third")).await.expect("sent"), Sent::Delivered);
        let mut bodies = vec![];
        for _ in 0..3 {
            let taken = tokio::time::timeout(Duration::from_secs(10), inbox.recv()).await;
            bodies.push(taken.expect("a letter in time").expect("the inbox is open").body);
        }
        assert_eq!(bodies, ["first", "second", "third"]);
        assert!(laptop.inner.waits_for(desk.id()), "the one that carries a level still waits");
        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    /// Stop while a letter waits its turn behind older ones takes it back: it never reaches the other computer.
    #[tokio::test]
    async fn a_letter_taken_back_while_it_waits_its_turn_never_goes() {
        let (root, desk, laptop, mut inbox) = a_desk_with_a_letter_waiting("taken-back").await;
        let lane = laptop.inner.lane(desk.id());
        let held = lane.clone().lock_owned().await;
        let stopped = Letter::new("lead", reviewer(), "stopped");
        let id = stopped.id.clone();
        let sending = send_behind(&laptop, &lane, stopped).await;
        assert!(laptop.forget(&id), "it still waits, so it can be taken back");
        drop(held);
        assert_eq!(sending.await.expect("the send ends").expect("no error"), Sent::Queued);
        laptop.send(Letter::new("lead", reviewer(), "later")).await.expect("sent");
        let mut bodies = vec![];
        for _ in 0..2 {
            let taken = tokio::time::timeout(Duration::from_secs(10), inbox.recv()).await;
            bodies.push(taken.expect("a letter in time").expect("the inbox is open").body);
        }
        assert_eq!(bodies, ["first", "later"]);
        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    /// A full outbox doesn't refuse a letter for a computer that answers again: the older ones go first, making room.
    #[tokio::test]
    async fn a_full_outbox_makes_room_for_a_computer_that_answers_again() {
        let (root, desk, laptop, _inbox) = a_desk_with_a_letter_waiting("full").await;
        while locked(&laptop.inner.outbox).len() < MAX_WAITING {
            let envelope = Letter::new("lead", reviewer(), "older").seal(wire::now_ms());
            laptop.inner.queue(desk.id(), envelope).expect("room");
        }
        let sent = laptop.send(Letter::new("lead", reviewer(), "newest")).await;
        assert_eq!(sent.expect("room was made"), Sent::Delivered);
        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    /// Once the older letters went, a newer one still waits for a letter that was waiting its turn before it.
    #[tokio::test]
    async fn a_newer_letter_never_overtakes_one_waiting_its_turn() {
        let (root, desk, laptop, mut inbox) = a_desk_with_a_letter_waiting("turns").await;
        let lane = laptop.inner.lane(desk.id());
        let held = lane.clone().lock_owned().await;
        let second = send_behind(&laptop, &lane, Letter::new("lead", reviewer(), "second")).await;
        // What held the lane sends the older letter; the second still waits its turn.
        laptop.inner.drain(desk.id()).await;
        let third = tokio::spawn({
            let laptop = laptop.clone();
            async move { laptop.send(Letter::new("lead", reviewer(), "third")).await }
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        drop(held);
        for sending in [second, third] {
            assert_eq!(sending.await.expect("the send ends").expect("no error"), Sent::Delivered);
        }
        let mut bodies = vec![];
        for _ in 0..3 {
            let taken = tokio::time::timeout(Duration::from_secs(10), inbox.recv()).await;
            bodies.push(taken.expect("a letter in time").expect("the inbox is open").body);
        }
        assert_eq!(bodies, ["first", "second", "third"]);
        desk.shutdown().await;
        laptop.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }

    /// A desk, a server and a laptop in one network; the laptop keeps a connection to each of the others.
    async fn three(name: &str) -> (std::path::PathBuf, [Node; 3]) {
        let root = std::env::temp_dir().join(format!("codync-network-{name}-{}", wire::random_hex(8)));
        let start =
            async |name: &str| Node::start(&root.join(name), &Connector::Private).await.expect("a computer starts").0;
        let (desk, server, laptop) = (start("desk").await, start("server").await, start("laptop").await);
        desk.create("desk").expect("a network");
        for (node, name) in [(&server, "server"), (&laptop, "laptop")] {
            node.join(&desk.invite().expect("an invite"), name).await.expect("joined");
        }
        // The server hears of the laptop from the desk, then takes its hello.
        for node in [&desk, &laptop] {
            node.peers().await.expect("each other one answers");
        }
        for other in [&desk, &server] {
            assert!(laptop.inner.open(other.id()).is_some(), "a connection to each");
        }
        (root, [desk, server, laptop])
    }

    /// The clocks of a laptop that slept for the hours each of them counted.
    fn clocks(wall: Arc<AtomicU64>, awake: Arc<AtomicU64>) -> impl Fn() -> Clocks {
        let slept = |hours: &AtomicU64| Duration::from_hours(hours.load(Ordering::Relaxed));
        move || {
            let now = Clocks::now();
            Clocks { wall: now.wall + slept(&wall), awake: now.awake + slept(&awake) }
        }
    }

    /// Both clocks count a sleep on Windows, as they do the time a computer was too busy to look. What still works stays,
    /// and a connection that timed out is opened again at the next look, not half a minute later.
    #[tokio::test]
    async fn a_look_that_only_came_late_keeps_what_works_and_asks_the_others_at_once() {
        let (root, [desk, server, laptop]) = three("late").await;
        let kept = laptop.inner.open(desk.id()).expect("a connection").stable_id();
        laptop.inner.open(server.id()).expect("a connection").close(0u32.into(), b"timed out");

        let naps = Arc::new(AtomicU64::new(0));
        let looks = tokio::spawn(retry_loop(Arc::downgrade(&laptop.inner), clocks(naps.clone(), naps.clone())));
        tokio::task::yield_now().await;
        naps.store(1, Ordering::Relaxed);
        until("it reaches the server again", || laptop.inner.open(server.id()).is_some()).await;
        assert_eq!(laptop.inner.open(desk.id()).map(|conn| conn.stable_id()), Some(kept));

        looks.abort();
        for node in [desk, server, laptop] {
            node.shutdown().await;
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_sleep_while_it_still_asks_a_computer_that_is_away_is_noticed() {
        let (root, [desk, away, laptop]) = three("nap").await;
        let away_id = away.id();
        away.shutdown().await;
        laptop.inner.let_go(Duration::ZERO);
        // Connecting to it takes as long as the test.
        let dialing = locked(&laptop.inner.dialing).entry(away_id).or_default().clone();
        let dial = dialing.lock().await;

        let naps = Arc::new(AtomicU64::new(0));
        let looks = tokio::spawn(retry_loop(Arc::downgrade(&laptop.inner), clocks(naps.clone(), Arc::default())));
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
