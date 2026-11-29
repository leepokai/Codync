//! Room turns per group: which one is current, which one runs, and the late answers waiting for one.
//!
//! A member's answer can land after the room turn that asked it stopped waiting (it was busy elsewhere, or ran
//! past [`MEMBER_TIMEOUT`]). Who it @-mentions gets a *late* room turn: right away when no room turn runs, or
//! once the running one ends. A message of the user's allows [`MAX_LATE_TURNS`] of them; Stop allows none
//! until the user writes again.

use super::MEMBER_TIMEOUT;
use crate::LockExt;
use crate::store::Lane;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Late room turns per message of the user's, so members handing work back and forth late can't go on forever.
pub(super) const MAX_LATE_TURNS: u32 = 3;
/// Replies to one message of the user's, across its main room turn and every late turn it spawns.
pub(super) const MAX_TOTAL_REPLIES_PER_USER_TURN: usize = 12;
/// A burst limit: no more than this many group replies in a sliding minute.
pub(super) const SLIDING_WINDOW_SECS: u64 = 60;
pub(super) const MAX_WINDOW_REPLIES: usize = 15;

/// Why automatic room replies were fused. All reasons share one client-safe Info notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FuseReason {
    TotalReplies,
    Window,
    PingPong,
}

/// What a room turn may do after checking the user's budget and the fuse state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gate {
    Allow,
    Stale,
    Fused(FuseReason),
}

/// A room turn to run.
pub(super) struct Turn {
    pub epoch: u64,
    /// A late turn: the `seq` of the oldest late answer it follows up (`None`: the user's message started it).
    pub late: Option<i64>,
}

#[derive(Default)]
struct Room {
    /// Moves with every room turn and with Stop: a turn whose epoch isn't current ends before its next speaker.
    epoch: u64,
    /// The epoch of the room turn running now.
    running: Option<u64>,
    /// The oldest late answer (its `seq`) no room turn has followed up yet.
    pending: Option<i64>,
    /// Late room turns since the user's last message.
    late_turns: u32,
    /// Replies across the user's message, its main turn and all its late turns.
    total_replies: usize,
    /// When each recent group reply was produced, for the sliding-window limit.
    reply_times: VecDeque<Instant>,
    /// Each author's previous fingerprint and mentions, to compare a reply with that author's last turn.
    last_replies: HashMap<String, (String, Vec<String>)>,
    /// Once fused, no automatic reply runs until the user writes again.
    fused: Option<FuseReason>,
    /// Whether the busy-members notice has gone out in this user turn.
    busy_noticed: bool,
}

impl Room {
    fn begin(&mut self, late: Option<i64>) -> Turn {
        self.epoch += 1;
        self.running = Some(self.epoch);
        Turn { epoch: self.epoch, late }
    }

    /// The late room turn for the pending late answers, while the allowance lasts.
    fn follow_up(&mut self) -> Option<Turn> {
        let late = self.pending.take()?;
        if self.late_turns >= MAX_LATE_TURNS || self.fused.is_some() {
            return None;
        }
        self.late_turns += 1;
        Some(self.begin(Some(late)))
    }

    /// Whether another automatic reply fits the budget and the fuse is still open.
    fn admit(&mut self) -> Gate {
        if let Some(reason) = self.fused {
            return Gate::Fused(reason);
        }
        let now = Instant::now();
        while self
            .reply_times
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(SLIDING_WINDOW_SECS))
        {
            self.reply_times.pop_front();
        }
        if self.total_replies >= MAX_TOTAL_REPLIES_PER_USER_TURN {
            self.fused = Some(FuseReason::TotalReplies);
            return Gate::Fused(FuseReason::TotalReplies);
        }
        if self.reply_times.len() >= MAX_WINDOW_REPLIES {
            self.fused = Some(FuseReason::Window);
            return Gate::Fused(FuseReason::Window);
        }
        Gate::Allow
    }

    /// Counts one group reply and checks the ping-pong guard against the two previous replies.
    /// `route_closed`: both bots repeatedly @-mentioned only each other; `repeated`: no content increment.
    fn replied(&mut self, now: Instant, route_closed: bool, repeated: bool) -> Gate {
        self.total_replies += 1;
        self.reply_times.push_back(now);
        if route_closed && repeated {
            self.fused = Some(FuseReason::PingPong);
            return Gate::Fused(FuseReason::PingPong);
        }
        Gate::Allow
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
    /// The user wrote in `lane`: its room turn, which ends the one running there. Marked running before it is
    /// spawned, so a late answer landing meanwhile waits for it instead of replacing it.
    pub(super) fn start(&self, lane: &Lane) -> Turn {
        let mut rooms = self.rooms.locked();
        let room = rooms.entry(lane.chat.clone()).or_default();
        room.pending = None;
        room.late_turns = 0;
        room.total_replies = 0;
        room.reply_times.clear();
        room.last_replies.clear();
        room.fused = None;
        room.busy_noticed = false;
        room.begin(None)
    }

    /// Whether a room turn whose epoch is still current may ask another member. Every caller—main turns and
    /// late turns alike—goes through here, so the budget cannot be bypassed by a derived turn.
    pub(super) fn admit(&self, lane: &Lane, epoch: u64) -> Gate {
        let mut rooms = self.rooms.locked();
        let Some(room) = rooms.get_mut(&lane.chat) else { return Gate::Stale };
        if room.running != Some(epoch) {
            return Gate::Stale;
        }
        room.admit()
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
        room.follow_up()
    }

    /// Records a reply and checks the ping-pong guard. An unchanged fingerprint across two turns of the same
    /// pair, with only those two members in the route, trips the fuse; a real increment never does.
    pub(super) fn replied(&self, lane: &Lane, from: &str, text: &str, mentions: &[String], route_closed: bool) -> Gate {
        let mut rooms = self.rooms.locked();
        let Some(room) = rooms.get_mut(&lane.chat) else { return Gate::Stale };
        let fingerprint = fingerprint(text);
        let repeated =
            room.last_replies.get(from).is_some_and(|last| last.0 == fingerprint && last.1 == mentions.to_vec());
        room.last_replies.insert(from.to_owned(), (fingerprint, mentions.to_vec()));
        room.replied(Instant::now(), route_closed, repeated)
    }

    /// One normalised Info notice when several members are busy elsewhere in the same room turn.
    pub(super) fn notice_busy(&self, lane: &Lane, names: &[String]) -> Option<String> {
        if names.is_empty() {
            return None;
        }
        let mut rooms = self.rooms.locked();
        let room = rooms.get_mut(&lane.chat)?;
        if room.busy_noticed {
            return None;
        }
        room.busy_noticed = true;
        Some(if names.len() == 1 {
            format!("{} is busy in another chat and will answer here when it's done.", names[0])
        } else {
            format!("{} members are busy in another chat and will answer here when they're done.", names.len())
        })
    }

    pub fn current(&self, lane: &Lane, epoch: u64) -> bool {
        self.rooms.locked().get(&lane.chat).is_some_and(|room| room.epoch == epoch)
    }

    /// Stop in `group`: ends its room turn, and late answers start none until the user writes again. `false`
    /// when no room turn ever ran there.
    pub(super) fn stop(&self, group: &str) -> bool {
        let mut rooms = self.rooms.locked();
        let Some(room) = rooms.get_mut(group) else { return false };
        room.epoch += 1;
        room.pending = None;
        room.late_turns = MAX_LATE_TURNS;
        room.running = None;
        room.fused = Some(FuseReason::TotalReplies); // a distinct frozen reason, only cleared by the user
        true
    }

    pub(super) fn member_timeout(&self) -> Duration {
        *self.member_timeout.locked()
    }

    #[cfg(test)]
    pub(super) fn set_member_timeout(&self, timeout: Duration) {
        *self.member_timeout.locked() = timeout;
    }

    /// A room turn is running in `lane`'s group.
    #[cfg(test)]
    pub(super) fn running(&self, lane: &Lane) -> bool {
        self.rooms.locked().get(&lane.chat).is_some_and(|room| room.running.is_some())
    }

    /// Whether automatic replies were frozen, either by Stop or by a fuse.
    #[cfg(test)]
    pub(super) fn frozen(&self, group: &str) -> bool {
        self.rooms.locked().get(group).is_some_and(|room| room.fused.is_some())
    }

    /// A late answer in `lane`'s group waits for the running room turn to end.
    #[cfg(test)]
    pub(super) fn pending(&self, lane: &Lane) -> bool {
        self.rooms.locked().get(&lane.chat).is_some_and(|room| room.pending.is_some())
    }
}

/// A normalised fingerprint: the same content in different whitespace is still a repeat.
fn fingerprint(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_fuses_repeated_replies_across_late_turns() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let turn = rooms.start(&main);
        for _ in 0..MAX_TOTAL_REPLIES_PER_USER_TURN {
            assert_eq!(rooms.admit(&main, turn.epoch), Gate::Allow);
            assert_eq!(rooms.replied(&main, "a", "a fresh increment", &[], false), Gate::Allow);
        }
        assert_eq!(
            rooms.admit(&main, turn.epoch),
            Gate::Fused(FuseReason::TotalReplies),
            "the per-user-message budget spans the main turn and its late turns"
        );
        assert!(rooms.frozen("g"), "a fused room waits for the user");
        let next = rooms.start(&main);
        assert!(!rooms.frozen("g"), "the user's next message resets the budget");
        assert_eq!(rooms.admit(&main, next.epoch), Gate::Allow);
    }

    #[test]
    fn a_closed_mention_loop_with_new_content_is_allowed() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        rooms.start(&main);
        let a = "a".to_owned();
        let b = "b".to_owned();
        assert_eq!(rooms.replied(&main, "a", "plan 1", std::slice::from_ref(&b), true), Gate::Allow);
        assert_eq!(rooms.replied(&main, "b", "plan 2", std::slice::from_ref(&a), true), Gate::Allow);
        assert_eq!(rooms.replied(&main, "a", "plan 3", std::slice::from_ref(&b), true), Gate::Allow);
        assert_eq!(rooms.replied(&main, "b", "plan 4", std::slice::from_ref(&a), true), Gate::Allow);
        assert!(!rooms.frozen("g"));
    }

    #[test]
    fn a_repeated_closed_mention_loop_is_fused() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        rooms.start(&main);
        let a = "a".to_owned();
        let b = "b".to_owned();
        assert_eq!(rooms.replied(&main, "a", "  same   text  ", std::slice::from_ref(&b), true), Gate::Allow);
        assert_eq!(rooms.replied(&main, "b", "same text", std::slice::from_ref(&a), true), Gate::Allow);
        assert_eq!(
            rooms.replied(&main, "a", "SAME TEXT", &[b], true),
            Gate::Fused(FuseReason::PingPong),
            "the same bot repeats itself inside a closed two-bot route"
        );
        assert!(rooms.frozen("g"));
    }

    #[test]
    fn busy_notices_are_coalesced_once_per_user_turn() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        rooms.start(&main);
        assert_eq!(
            rooms.notice_busy(&main, &["a".to_owned()]).as_deref(),
            Some("a is busy in another chat and will answer here when it's done.")
        );
        assert_eq!(
            rooms.notice_busy(&main, &["a".to_owned(), "b".to_owned()]).as_deref(),
            None,
            "one notice covers every busy member of this user turn"
        );
        rooms.start(&main);
        assert_eq!(
            rooms.notice_busy(&main, &["a".to_owned(), "b".to_owned()]).as_deref(),
            Some("2 members are busy in another chat and will answer here when they're done.")
        );
    }

    /// Late answers wait for the room turn that runs, start a few late turns per message of the user's at most,
    /// and none after Stop.
    #[test]
    fn late_room_turns_wait_their_turn_and_are_bounded() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let first = rooms.start(&main);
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

        let next = rooms.start(&main);
        assert!(!rooms.frozen("g"), "a new message clears the freeze");
        assert!(rooms.ended(&main, next.epoch).is_none());
        let late = rooms.late(&main, 12).expect("the user's next message allows more");
        assert!(rooms.ended(&main, late.epoch).is_none());
        assert!(rooms.stop("g"));
        assert!(rooms.frozen("g"), "Stop freezes automatic replies until the user writes again");
        assert!(rooms.late(&main, 13).is_none(), "none after Stop");
        assert!(!rooms.stop("other"), "no room turn ran there");
    }
}
