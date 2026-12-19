//! Room turns per group: which one is current, which one runs, and the late answers and members' own words waiting
//! for one.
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
use std::sync::Mutex;
use std::time::Duration;

/// Late room turns per message of the user's, so members handing work back and forth late can't go on forever.
pub(super) const MAX_LATE_TURNS: u32 = 3;

/// A room turn to run.
pub(super) struct Turn {
    pub epoch: u64,
    /// A late turn: the `seq` of the oldest late answer it follows up (`None`: the user's message started it).
    pub late: Option<i64>,
    /// A member speaking up by itself started it.
    pub speak: Option<Speak>,
}

#[derive(Default)]
struct Room {
    /// Moves with every room turn and with Stop: a turn whose epoch isn't current ends before its next speaker.
    epoch: u64,
    /// The epoch of the room turn running now.
    running: Option<u64>,
    /// The oldest late answer (its `seq`) no room turn has followed up yet.
    pending: Option<i64>,
    completion_reply_id: Option<String>,
    /// Late room turns since the user's last message.
    late_turns: u32,
    /// Members waiting to speak up by themselves, first come first.
    speaking: VecDeque<Speak>,
    /// The running room turn is a member speaking up by itself.
    speaks: bool,
    /// The user wrote while one ran in a conversation: their room turn goes next.
    user: bool,
}

impl Room {
    fn begin(&mut self, late: Option<i64>, speak: Option<Speak>) -> Turn {
        self.epoch += 1;
        self.running = Some(self.epoch);
        self.speaks = speak.is_some();
        Turn { epoch: self.epoch, late, speak }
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
}

/// Room turns per group (keyed by its lane's chat).
pub struct Rooms {
    rooms: Mutex<HashMap<String, Room>>,
    /// How long the room waits on a member: [`MEMBER_TIMEOUT`].
    member_timeout: Mutex<Duration>,
}

impl Default for Rooms {
    fn default() -> Self {
        Self { rooms: Mutex::default(), member_timeout: Mutex::new(MEMBER_TIMEOUT) }
    }
}

impl Rooms {
    /// The user wrote in `lane`: its room turn, which ends the one running there, and the members' words that hadn't
    /// started, which it drops. Marked running before it is spawned, so a late answer landing meanwhile waits for it
    /// instead of replacing it.
    /// `keep` (a conversation): nothing is dropped, and while a member speaks up the user's turn waits for it
    /// (`None`).
    pub(super) fn start(&self, lane: &Lane, keep: bool) -> (Option<Turn>, Vec<Speak>) {
        let mut rooms = self.rooms.locked();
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
        self.rooms.locked().get(group).is_some_and(|room| {
            room.speaking.iter().any(|s| s.member == member && matches!(s.why, super::speak::Why::Reports(_)))
        })
    }

    /// A member speaks up in `lane` by itself: its room turn to run now, or `None` when one runs (it follows as that
    /// one ends). Reports waiting for the same member there join one turn.
    pub(super) fn speak(&self, lane: &Lane, speak: Speak) -> Option<Turn> {
        let mut rooms = self.rooms.locked();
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
        let mut rooms = self.rooms.locked();
        let room = rooms.entry(lane.chat.clone()).or_default();
        room.pending = Some(room.pending.map_or(seq, |p| p.min(seq)));
        if room.running.is_some() {
            return None;
        }
        room.follow_up()
    }

    /// `epoch`'s room turn ended: the late room turn that follows up what landed meanwhile, if any.
    pub(super) fn ended(&self, lane: &Lane, epoch: u64) -> Option<Turn> {
        let mut rooms = self.rooms.locked();
        let room = rooms.get_mut(&lane.chat)?;
        if room.running != Some(epoch) {
            return None;
        }
        room.running = None;
        room.next()
    }

    pub(super) fn record_completion(&self, lane: &Lane, epoch: u64, reply_id: &str) -> bool {
        let mut rooms = self.rooms.locked();
        let Some(room) = rooms.get_mut(&lane.chat).filter(|room| room.epoch == epoch && room.running == Some(epoch))
        else {
            return false;
        };
        if room.completion_reply_id.as_deref() == Some(reply_id) {
            return false;
        }
        room.completion_reply_id = Some(reply_id.to_owned());
        true
    }

    pub(crate) fn completion_reply_id(&self, group: &str) -> Option<String> {
        self.rooms.locked().get(group).and_then(|room| room.completion_reply_id.clone())
    }

    #[cfg(all(test, unix))]
    pub(crate) fn start_test_epoch(&self, lane: &Lane) -> u64 {
        self.start(lane, false).0.expect("a new group room turn").epoch
    }

    pub fn current(&self, lane: &Lane, epoch: u64) -> bool {
        self.rooms.locked().get(&lane.chat).is_some_and(|room| room.epoch == epoch)
    }

    /// Stop in `group`: ends its room turn, and late answers start none until the user writes again; the members'
    /// words that hadn't started are dropped and handed back. `None` when no room turn ever ran there.
    pub(super) fn stop(&self, group: &str) -> Option<Vec<Speak>> {
        let mut rooms = self.rooms.locked();
        let room = rooms.get_mut(group)?;
        room.epoch += 1;
        room.pending = None;
        room.late_turns = MAX_LATE_TURNS;
        room.user = false;
        Some(room.speaking.drain(..).collect())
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

    #[test]
    fn only_the_current_room_turn_can_publish_its_reply() {
        let rooms = Rooms::default();
        let lane = Lane::main("g");
        let (first, _) = rooms.start(&lane, false);
        let first = first.expect("a new room turn");
        let (second, _) = rooms.start(&lane, false);
        let second = second.expect("a new room turn");
        assert!(!rooms.record_completion(&lane, first.epoch, "superseded"));
        assert_eq!(rooms.completion_reply_id("g"), None);
        assert!(rooms.record_completion(&lane, second.epoch, "current"));
        assert!(!rooms.record_completion(&lane, second.epoch, "current"));
        assert!(rooms.stop("g").is_some());
        assert!(!rooms.record_completion(&lane, second.epoch, "stopped"));
        assert_eq!(rooms.completion_reply_id("g").as_deref(), Some("current"));
    }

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
        assert!(rooms.stop("g").is_some());
        assert!(rooms.late(&main, 13).is_none(), "none after Stop");
        assert!(rooms.stop("other").is_none(), "no room turn ran there");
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
}
