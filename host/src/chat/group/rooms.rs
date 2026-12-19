//! Room turns per group: which one is current, which one runs, per-member flight generations for
//! targeted admin steering, the slot-pool backfill queue for user messages, and the late answers
//! and members' own words waiting for a turn.
//!
//! A member's answer can land after the room turn that asked it stopped waiting (it ran past [`MEMBER_TIMEOUT`]).
//! Who it @-mentions gets a *late* room turn: right away when no room turn runs, or once the running one ends. A
//! message of the user's allows [`MAX_LATE_TURNS`] of them; Stop allows none until the user writes again.
//!
//! A member speaks up by itself when a report of its task or a follow-up it set comes back to the group
//! ([`super::speak`]): its turn starts the same way, right away or after the running one. The user's next message or
//! Stop drops one that hasn't started, handed back for its caller to place elsewhere. In two bots' conversation the
//! user's message drops nothing: a member speaking up finishes, the user's room turn goes next, then what waited.

use super::MEMBER_TIMEOUT;
use super::speak::Speak;
use crate::LockExt;
use crate::store::Lane;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

/// Late room turns per message of the user's, so members handing work back and forth late can't go on forever.
pub(super) const MAX_LATE_TURNS: u32 = 3;

/// Default concurrent member turns allowed in one group room.
pub(super) const DEFAULT_ROOM_CONCURRENCY: usize = 16;

/// A room turn to run.
pub(super) struct Turn {
    pub epoch: u64,
    /// A late turn: the `seq` of the oldest late answer it follows up (`None`: the user's message started it).
    pub late: Option<i64>,
    /// A member speaking up by itself started it.
    pub speak: Option<Speak>,
}

/// An active member turn in the room's slot pool.
#[derive(Clone, Copy, Debug)]
struct MemberFlight {
    flight_gen: u64,
}

/// One queued member ask waiting for a concurrency slot or for that member to finish its active turn.
#[derive(Clone, Debug)]
pub(super) struct MemberAsk {
    pub member: String,
    pub round: usize,
    pub epoch: u64,
    pub flight_gen: u64,
}

/// A user message waiting in the group queue because all slots or all its target members were busy.
#[derive(Clone, Debug)]
pub(super) struct QueuedUser {
    pub entry_id: String,
    pub targets: Vec<String>,
}

/// What the coordinator pops from [`Rooms::take_next_ask`].
pub(super) struct TakenAsk {
    pub ask: MemberAsk,
    /// Queued user entry promoted to `sent` as part of slot-pool backfill, if any.
    pub promoted_entry: Option<String>,
}

#[derive(Default)]
struct Room {
    /// Moves with every full-room turn and with Stop (NOT on targeted admin steer).
    epoch: u64,
    /// Monotonic generation counter for member flights and queued asks.
    next_gen: u64,
    /// Per-member invalidation floor: any ask with `flight_gen < min_gen[member]` is cancelled.
    min_gen: HashMap<String, u64>,
    /// The epoch of the room turn running now.
    running: Option<u64>,
    /// Members currently executing in the slot pool.
    in_flight: HashMap<String, MemberFlight>,
    /// Pending member asks awaiting a slot or idle member.
    pending_asks: VecDeque<MemberAsk>,
    /// User messages queued because the pool or all target members were busy (FIFO).
    queued_user: VecDeque<QueuedUser>,
    /// The oldest late answer (its `seq`) no room turn has followed up yet.
    pending: Option<i64>,
    /// Late room turns since the user's last message.
    late_turns: u32,
    /// Members waiting to speak up by themselves, first come first.
    speaking: VecDeque<Speak>,
    /// The running room turn is a member speaking up by itself.
    speaks: bool,
    /// The user wrote while one ran in a conversation: their room turn goes next.
    user: bool,
    /// Wakes the running pooled coordinator whenever new asks or steers arrive.
    notify: Arc<Notify>,
}

impl Room {
    fn alloc_gen(&mut self) -> u64 {
        self.next_gen = self.next_gen.saturating_add(1);
        self.next_gen
    }

    fn begin(&mut self, late: Option<i64>, speak: Option<Speak>) -> Turn {
        self.epoch += 1;
        self.running = Some(self.epoch);
        self.speaks = speak.is_some();
        Turn { epoch: self.epoch, late, speak }
    }

    fn push_asks(&mut self, targets: &[String], round: usize, front: bool) {
        let epoch = self.epoch;
        if front {
            for target in targets.iter().rev() {
                if self.pending_asks.iter().any(|a| a.member == *target && a.round == round && a.epoch == epoch) {
                    continue;
                }
                let flight_gen = self.alloc_gen();
                self.pending_asks.push_front(MemberAsk { member: target.clone(), round, epoch, flight_gen });
            }
        } else {
            for target in targets {
                if self.pending_asks.iter().any(|a| a.member == *target && a.round == round && a.epoch == epoch) {
                    continue;
                }
                let flight_gen = self.alloc_gen();
                self.pending_asks.push_back(MemberAsk { member: target.clone(), round, epoch, flight_gen });
            }
        }
    }

    /// Cancels only `targets`: bumps their generation floor and drops their pending asks without
    /// touching `room.epoch` or any other member's in-flight turn.
    fn cancel_members(&mut self, targets: &[String]) {
        for target in targets {
            let floor = self.alloc_gen() + 1;
            self.min_gen.insert(target.clone(), floor);
            self.in_flight.remove(target);
            self.pending_asks.retain(|a| a.member != *target);
        }
    }

    /// The late room turn for the pending late answers, while the allowance lasts.
    fn follow_up(&mut self) -> Option<Turn> {
        let late = self.pending.take()?;
        if self.late_turns >= MAX_LATE_TURNS {
            return None;
        }
        self.late_turns += 1;
        Some(self.begin(Some(late), None))
    }

    /// What runs once a room turn ended: the user's (a conversation's), else the late answers' turn, else the next
    /// member that speaks up.
    fn next(&mut self) -> Option<Turn> {
        if std::mem::take(&mut self.user) {
            return Some(self.begin(None, None));
        }
        self.follow_up().or_else(|| {
            let speak = self.speaking.pop_front()?;
            Some(self.begin(None, Some(speak)))
        })
    }

    fn is_member_current(&self, epoch: u64, member: &str, member_gen: u64) -> bool {
        if self.epoch != epoch {
            return false;
        }
        member_gen == 0 || self.min_gen.get(member).is_none_or(|&floor| member_gen >= floor)
    }
}

/// Room turns per group (keyed by its lane's chat).
pub struct Rooms {
    by_chat: Mutex<HashMap<String, Room>>,
    /// How long the room waits on a member: [`MEMBER_TIMEOUT`].
    member_timeout: Mutex<Duration>,
    /// Maximum concurrent member turns per room: [`DEFAULT_ROOM_CONCURRENCY`].
    room_concurrency: Mutex<usize>,
}

impl Default for Rooms {
    fn default() -> Self {
        Self {
            by_chat: Mutex::default(),
            member_timeout: Mutex::new(MEMBER_TIMEOUT),
            room_concurrency: Mutex::new(DEFAULT_ROOM_CONCURRENCY),
        }
    }
}

impl Rooms {
    /// Returns the wakeup handle for `lane`'s running coordinator.
    pub(super) fn notify_handle(&self, lane: &Lane) -> Arc<Notify> {
        self.by_chat.locked().entry(lane.chat.clone()).or_default().notify.clone()
    }

    /// Whether a room turn is currently active for `group_id`.
    pub(super) fn is_running(&self, group_id: &str) -> bool {
        self.by_chat.locked().get(group_id).is_some_and(|r| r.running.is_some())
    }

    /// Current concurrent member-turn ceiling for a group room.
    pub(super) fn room_concurrency(&self) -> usize {
        (*self.room_concurrency.locked()).max(1)
    }

    #[cfg(test)]
    pub(super) fn set_room_concurrency(&self, limit: usize) {
        *self.room_concurrency.locked() = limit.max(1);
    }

    /// Returns `true` when an incoming user message targeting `targets` must enter the queue:
    /// either the group is already at its concurrency `limit`, or every target member is currently busy.
    /// When the room is idle or has a free slot with at least one idle target, returns `false` so
    /// the message dispatches directly into the chat without queueing.
    pub(super) fn should_queue(&self, group_id: &str, targets: &[String], limit: usize) -> bool {
        let rooms = self.by_chat.locked();
        let Some(room) = rooms.get(group_id) else {
            return false;
        };
        if room.running.is_none() {
            return false;
        }
        if room.in_flight.len() >= limit.max(1) {
            return true;
        }
        if targets.is_empty() {
            return false;
        }
        targets.iter().all(|t| room.in_flight.contains_key(t))
    }

    /// Appends a queued user message to `group_id`'s FIFO waiting list.
    pub(super) fn enqueue_user(&self, group_id: &str, entry_id: &str, targets: Vec<String>) {
        let mut rooms = self.by_chat.locked();
        let room = rooms.entry(group_id.to_owned()).or_default();
        if room.queued_user.iter().any(|q| q.entry_id == entry_id) {
            return;
        }
        room.queued_user.push_back(QueuedUser { entry_id: entry_id.to_owned(), targets });
        room.notify.notify_one();
    }

    /// Removes a queued user message (for `unqueue` / `recallQueued`).
    pub(super) fn unqueue_entry(&self, group_id: &str, entry_id: &str) -> bool {
        let mut rooms = self.by_chat.locked();
        let Some(room) = rooms.get_mut(group_id) else {
            return false;
        };
        let before = room.queued_user.len();
        room.queued_user.retain(|q| q.entry_id != entry_id);
        room.queued_user.len() < before
    }

    /// Dispatches `targets` directly into the slot pool without cancelling other members already in flight.
    /// Two-bot conversations (`keep == true`) preserve sequential turn ordering so `Hold` isolation stays intact.
    pub(super) fn dispatch_asks(&self, lane: &Lane, targets: &[String], keep: bool) -> (Option<Turn>, Vec<Speak>) {
        let mut rooms = self.by_chat.locked();
        let room = rooms.entry(lane.chat.clone()).or_default();
        room.pending = None;
        room.late_turns = 0;
        if keep && room.running.is_some() && room.speaks {
            room.user = true;
            return (None, vec![]);
        }
        let dropped = if keep { vec![] } else { room.speaking.drain(..).collect() };
        if keep {
            return (Some(room.begin(None, None)), dropped);
        }
        if room.running.is_some() && !room.speaks {
            room.push_asks(targets, 0, false);
            room.notify.notify_one();
            return (None, dropped);
        }
        let turn = room.begin(None, None);
        room.push_asks(targets, 0, false);
        (Some(turn), dropped)
    }

    /// Adds follow-up round `round` asks (e.g. `@mentions` from a member reply) into the running room's pool.
    pub(super) fn enqueue_round_asks(&self, lane: &Lane, epoch: u64, round: usize, targets: &[String]) {
        let mut rooms = self.by_chat.locked();
        let Some(room) = rooms.get_mut(&lane.chat) else {
            return;
        };
        if room.epoch != epoch || room.running != Some(epoch) {
            return;
        }
        room.push_asks(targets, round, false);
        room.notify.notify_one();
    }

    /// Targeted admin steer: atomically removes `entry_id` from `queued_user`, invalidates ONLY `targets`
    /// (leaving `room.epoch` and non-target members completely untouched), and queues `targets` at the front.
    /// Returns `None` if `entry_id` is no longer waiting in the queue.
    pub(super) fn steer_entry_targeted(
        &self,
        lane: &Lane,
        entry_id: &str,
        targets: &[String],
        keep: bool,
    ) -> Option<(Option<Turn>, Vec<Speak>)> {
        let mut rooms = self.by_chat.locked();
        let room = rooms.entry(lane.chat.clone()).or_default();
        let before = room.queued_user.len();
        room.queued_user.retain(|q| q.entry_id != entry_id);
        if room.queued_user.len() == before {
            return None;
        }
        room.pending = None;
        room.late_turns = 0;
        let dropped = if keep { vec![] } else { room.speaking.drain(..).collect() };
        room.cancel_members(targets);
        if room.running.is_some() && !room.speaks {
            room.push_asks(targets, 0, true);
            room.notify.notify_one();
            return Some((None, dropped));
        }
        let turn = room.begin(None, None);
        room.push_asks(targets, 0, true);
        Some((Some(turn), dropped))
    }

    /// Pops the next runnable member ask while respecting `limit` and per-member serialization.
    /// When no queued ask is runnable and a slot is still free, immediately promotes the first FIFO
    /// `queued_user` entry that has at least one idle target member (slot-pool backfill).
    pub(super) fn take_next_ask(&self, lane: &Lane, epoch: u64, limit: usize) -> Option<TakenAsk> {
        let mut rooms = self.by_chat.locked();
        let room = rooms.get_mut(&lane.chat)?;
        if room.running != Some(epoch) || room.epoch != epoch {
            return None;
        }
        let limit = limit.max(1);
        if room.in_flight.len() >= limit {
            return None;
        }
        if let Some(pos) = room.pending_asks.iter().position(|a| {
            room.is_member_current(a.epoch, &a.member, a.flight_gen) && !room.in_flight.contains_key(&a.member)
        }) {
            let ask = room.pending_asks.remove(pos)?;
            room.in_flight.insert(ask.member.clone(), MemberFlight { flight_gen: ask.flight_gen });
            return Some(TakenAsk { ask, promoted_entry: None });
        }
        // Slot-pool backfill: promote the first queued user message with at least one idle target.
        let pos = room
            .queued_user
            .iter()
            .position(|q| q.targets.is_empty() || q.targets.iter().any(|t| !room.in_flight.contains_key(t)))?;
        let promoted = room.queued_user.remove(pos)?;
        room.push_asks(&promoted.targets, 0, true);
        let ask_pos = room.pending_asks.iter().position(|a| {
            room.is_member_current(a.epoch, &a.member, a.flight_gen) && !room.in_flight.contains_key(&a.member)
        })?;
        let ask = room.pending_asks.remove(ask_pos)?;
        room.in_flight.insert(ask.member.clone(), MemberFlight { flight_gen: ask.flight_gen });
        Some(TakenAsk { ask, promoted_entry: Some(promoted.entry_id) })
    }

    /// Marks `member`'s flight finished if it is still the active flight for `member`.
    pub(super) fn finish_member_flight(&self, lane: &Lane, member: &str, flight_gen: u64) {
        let mut rooms = self.by_chat.locked();
        let Some(room) = rooms.get_mut(&lane.chat) else {
            return;
        };
        if room.in_flight.get(member).is_some_and(|f| f.flight_gen == flight_gen) {
            room.in_flight.remove(member);
        }
    }

    /// Atomically finishes the running pooled coordinator if nothing is in flight and no runnable work remains;
    /// returns `Some(Ok(next_turn))` if a follow-up (late or speak) should run next.
    pub(super) fn try_finish_pool(&self, lane: &Lane, epoch: u64) -> Option<Result<Option<Turn>, ()>> {
        let mut rooms = self.by_chat.locked();
        let room = rooms.get_mut(&lane.chat)?;
        if room.running != Some(epoch) {
            return Some(Ok(None));
        }
        if !room.in_flight.is_empty() || !room.pending_asks.is_empty() || !room.queued_user.is_empty() {
            return None;
        }
        room.running = None;
        Some(Ok(room.next()))
    }

    #[cfg(test)]
    pub(super) fn start(&self, lane: &Lane, keep: bool) -> (Option<Turn>, Vec<Speak>) {
        let mut rooms = self.by_chat.locked();
        let room = rooms.entry(lane.chat.clone()).or_default();
        room.pending = None;
        room.late_turns = 0;
        if keep && room.running.is_some() && room.speaks {
            room.user = true;
            return (None, vec![]);
        }
        let dropped = if keep { vec![] } else { room.speaking.drain(..).collect() };
        (Some(room.begin(None, None)), dropped)
    }

    /// Whether reports of `member`'s tasks wait for their turn in `group`.
    pub fn reports_waiting(&self, group: &str, member: &str) -> bool {
        self.by_chat.locked().get(group).is_some_and(|room| {
            room.speaking.iter().any(|s| s.member == member && matches!(s.why, super::speak::Why::Reports(_)))
        })
    }

    /// A member speaks up in `lane` by itself: its room turn to run now, or `None` when one runs (it follows as that
    /// one ends). Reports waiting for the same member there join one turn.
    pub(super) fn speak(&self, lane: &Lane, speak: Speak) -> Option<Turn> {
        let mut rooms = self.by_chat.locked();
        let room = rooms.entry(lane.chat.clone()).or_default();
        if room.running.is_none() {
            return Some(room.begin(None, Some(speak)));
        }
        let mut speak = speak;
        for waiting in &mut room.speaking {
            speak = waiting.join(speak)?;
        }
        room.speaking.push_back(speak);
        None
    }

    /// A member's answer that @-mentions someone landed at `seq` after its room turn stopped waiting: the late
    /// room turn to run now, or `None` when one runs (it follows the answer up as it ends) or none is allowed.
    pub(super) fn late(&self, lane: &Lane, seq: i64) -> Option<Turn> {
        let mut rooms = self.by_chat.locked();
        let room = rooms.entry(lane.chat.clone()).or_default();
        room.pending = Some(room.pending.map_or(seq, |p| p.min(seq)));
        if room.running.is_some() {
            return None;
        }
        room.follow_up()
    }

    /// `epoch`'s room turn ended: the late room turn that follows up what landed meanwhile, if any.
    pub(super) fn ended(&self, lane: &Lane, epoch: u64) -> Option<Turn> {
        let mut rooms = self.by_chat.locked();
        let room = rooms.get_mut(&lane.chat)?;
        if room.running != Some(epoch) {
            return None;
        }
        room.running = None;
        room.next()
    }

    #[cfg(all(test, unix))]
    pub(crate) fn start_test_epoch(&self, lane: &Lane) -> u64 {
        self.start(lane, false).0.expect("a new group room turn").epoch
    }

    pub fn current(&self, lane: &Lane, epoch: u64) -> bool {
        self.by_chat.locked().get(&lane.chat).is_some_and(|room| room.epoch == epoch)
    }

    /// Checks both the group epoch and the member's own flight generation (targeted admin steer only
    /// invalidates the steered admin's generation, never peer members).
    pub fn is_member_current(&self, lane: &Lane, epoch: u64, member: &str, member_gen: u64) -> bool {
        self.by_chat.locked().get(&lane.chat).is_some_and(|room| room.is_member_current(epoch, member, member_gen))
    }

    /// Stop in `group`: ends its room turn, drains queued user messages, clears in-flight/pending asks,
    /// and prevents late answers until the user writes again; drops members' unstarted words.
    pub(super) fn stop_and_drain(&self, group: &str) -> Option<(Vec<String>, Vec<Speak>)> {
        let mut rooms = self.by_chat.locked();
        let room = rooms.get_mut(group)?;
        room.epoch += 1;
        room.running = None;
        room.in_flight.clear();
        room.pending_asks.clear();
        let drained: Vec<String> = room.queued_user.drain(..).map(|q| q.entry_id).collect();
        room.pending = None;
        room.late_turns = MAX_LATE_TURNS;
        room.user = false;
        room.notify.notify_waiters();
        Some((drained, room.speaking.drain(..).collect()))
    }

    pub(super) fn member_timeout(&self) -> Duration {
        *self.member_timeout.locked()
    }

    #[cfg(test)]
    pub(in crate::chat) fn set_member_timeout(&self, timeout: Duration) {
        *self.member_timeout.locked() = timeout;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Late answers wait for the room turn that runs, start a few late turns per message of the user's at most,
    /// and none after Stop.
    #[test]
    fn late_room_turns_wait_their_turn_and_are_bounded() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let first = rooms.start(&main, false).0.expect("begins");
        assert!(rooms.late(&main, 7).is_none(), "the user's turn runs from the start: a late answer waits for it");
        assert!(rooms.late(&main, 5).is_none());
        assert!(rooms.current(&main, first.epoch), "and doesn't end it");
        let follow_up = rooms.ended(&main, first.epoch).expect("its end follows the late answers up");
        assert_eq!(follow_up.late, Some(5), "from the oldest one");
        assert!(rooms.ended(&main, first.epoch).is_none(), "an old turn ending changes nothing");
        assert!(rooms.ended(&main, follow_up.epoch).is_none(), "nothing landed meanwhile");

        for _ in 1..MAX_LATE_TURNS {
            let late = rooms.late(&main, 9).expect("no turn runs: a late one starts");
            assert!(rooms.ended(&main, late.epoch).is_none());
        }
        assert!(rooms.late(&main, 9).is_none(), "members handing work back and forth late stop here");

        let next = rooms.start(&main, false).0.expect("begins");
        assert!(rooms.ended(&main, next.epoch).is_none());
        let late = rooms.late(&main, 12).expect("the user's next message allows more");
        assert!(rooms.ended(&main, late.epoch).is_none());
        assert!(rooms.stop_and_drain("g").is_some());
        assert!(rooms.late(&main, 13).is_none(), "none after Stop");
        assert!(rooms.stop_and_drain("other").is_none(), "no room turn ran there");
    }

    fn report(member: &str, task: &str) -> Speak {
        let report = serde_json::from_value(
            serde_json::json!({"task": task, "title": "T", "outcome": {"Ok": "done"}, "hops": 0}),
        )
        .unwrap();
        Speak { member: member.into(), why: super::super::speak::Why::Reports(vec![report]) }
    }

    fn tasks(speak: &Speak) -> Vec<String> {
        match &speak.why {
            super::super::speak::Why::Reports(reports) => reports.iter().map(|r| r.task.clone()).collect(),
            super::super::speak::Why::FollowUp(id) | super::super::speak::Why::Request(id) => vec![id.clone()],
            super::super::speak::Why::Reply(_) | super::super::speak::Why::Question { .. } => vec![],
        }
    }

    /// In a conversation the user's message waits for the member that speaks, goes before what waits, and drops
    /// nothing.
    #[test]
    fn a_conversation_puts_the_user_before_what_waits_and_drops_nothing() {
        let rooms = Rooms::default();
        let main = Lane::main("c");
        let request = |id: &str| Speak { member: "b".into(), why: super::super::speak::Why::Request(id.into()) };
        let first = rooms.speak(&main, request("r1")).expect("begins");
        assert!(rooms.speak(&main, request("r2")).is_none());
        let (turn, dropped) = rooms.start(&main, true);
        assert!(turn.is_none() && dropped.is_empty(), "it waits for the one speaking");
        assert!(rooms.current(&main, first.epoch), "and doesn't end it");
        let users = rooms.ended(&main, first.epoch).expect("the user's turn");
        assert!(users.speak.is_none());
        let next = rooms.ended(&main, users.epoch).expect("then the request that waited");
        assert_eq!(next.speak.as_ref().map(tasks), Some(vec!["r2".to_owned()]));
    }

    /// A member speaking up waits for the running room turn; its reports that wait join one turn; the user's next
    /// message drops what hadn't begun, and hands it back.
    #[test]
    fn members_speak_up_after_the_running_turn_and_the_users_message_drops_them() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let now = rooms.speak(&main, report("a", "t1")).expect("no turn runs: it begins");
        assert_eq!(now.speak.as_ref().map(tasks), Some(vec!["t1".to_owned()]));
        assert!(rooms.speak(&main, report("a", "t2")).is_none(), "one runs: it waits");
        assert!(rooms.speak(&main, report("a", "t3")).is_none());
        assert!(rooms.speak(&main, report("b", "t4")).is_none());
        let next = rooms.ended(&main, now.epoch).expect("its end starts the next");
        assert_eq!(next.speak.as_ref().map(tasks), Some(vec!["t2".to_owned(), "t3".to_owned()]), "a's join");
        let (_, dropped) = rooms.start(&main, false);
        assert_eq!(dropped.iter().map(tasks).collect::<Vec<_>>(), [["t4".to_owned()]], "the user's message drops b's");
        assert!(!rooms.current(&main, next.epoch), "and ends the running one");
    }

    /// Slot-pool backfill, idle direct send, and targeted admin steer leave non-admin members intact.
    #[test]
    fn slot_pool_backfill_idle_direct_send_and_targeted_steer() {
        let rooms = Rooms::default();
        let lane = Lane::main("g");
        let (turn, _) = rooms.dispatch_asks(&lane, &["a".into(), "b".into()], false);
        let epoch = turn.expect("starts").epoch;

        // Limit = 2: both a and b launch immediately.
        let ta = rooms.take_next_ask(&lane, epoch, 2).expect("a launches").ask;
        let tb = rooms.take_next_ask(&lane, epoch, 2).expect("b launches").ask;
        assert_eq!((ta.member.as_str(), tb.member.as_str()), ("a", "b"));
        assert!(rooms.should_queue("g", &["c".into()], 2), "full pool queues @c");
        assert!(!rooms.should_queue("g", &["c".into()], 3), "free slot lets idle @c dispatch directly");
        assert!(rooms.should_queue("g", &["a".into()], 3), "busy @a still queues");

        // Enqueue a message for c while pool is full (limit = 2).
        rooms.enqueue_user("g", "q1", vec!["c".into()]);
        assert!(rooms.take_next_ask(&lane, epoch, 2).is_none(), "pool full");

        // As soon as b finishes (even though a is still running), c immediately backfills the freed slot.
        rooms.finish_member_flight(&lane, "b", tb.flight_gen);
        let backfilled = rooms.take_next_ask(&lane, epoch, 2).expect("c backfills immediately");
        assert_eq!(backfilled.ask.member, "c");
        assert_eq!(backfilled.promoted_entry.as_deref(), Some("q1"));
        assert!(rooms.is_member_current(&lane, epoch, "a", ta.flight_gen), "a unaffected");

        // Steer q2 targeting admin a ONLY: a is invalidated while c stays current.
        rooms.enqueue_user("g", "q2", vec!["a".into()]);
        let steered = rooms.steer_entry_targeted(&lane, "q2", &["a".into()], false).expect("steered");
        assert!(steered.0.is_none(), "reuses running pool");
        assert!(!rooms.is_member_current(&lane, epoch, "a", ta.flight_gen), "admin a invalidated");
        assert!(rooms.is_member_current(&lane, epoch, "c", backfilled.ask.flight_gen), "peer c untouched");
        let a2 = rooms.take_next_ask(&lane, epoch, 2).expect("a re-dispatches steered turn").ask;
        assert_eq!(a2.member, "a");
        assert!(rooms.is_member_current(&lane, epoch, "a", a2.flight_gen));
    }
}
