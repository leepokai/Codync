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
pub(super) const MAX_TOTAL_REPLIES_PER_USER_TURN: usize = 15;
/// A burst limit: no more than this many group replies in a sliding minute.
pub(super) const SLIDING_WINDOW_SECS: u64 = 60;
pub(super) const MAX_WINDOW_REPLIES: usize = 12;

/// Why automatic room replies were fused. All reasons share one client-safe Info notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FuseReason {
    TotalReplies,
    Window,
    PingPong,
}

impl FuseReason {
    /// `PostHog`'s public category for the fuse: no text, bot id or display name.
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::TotalReplies => "total_replies",
            Self::Window => "window",
            Self::PingPong => "ping_pong",
        }
    }
}

/// What a room turn may do after checking the user's budget and the fuse state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gate {
    Allow,
    Stale,
    Fused(FuseReason),
}

impl Gate {
    /// The reason a fuse tripped, for the one user notice and the content-free event.
    pub(super) fn reason(self) -> Option<FuseReason> {
        match self {
            Self::Fused(reason) => Some(reason),
            _ => None,
        }
    }
}

/// The user-authored exchange whose reply budget a main turn and all its late turns share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget(pub(super) u64);

/// A room turn to run.
pub(super) struct Turn {
    pub epoch: u64,
    /// The user-authored exchange this turn belongs to.
    pub budget: Budget,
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
    /// When each recent group reply was produced, for the sliding-window limit. Unanswered user turns keep it.
    reply_times: VecDeque<Instant>,
    /// Each author's previous fingerprint and mentions, to compare a reply with that author's last turn.
    last_replies: HashMap<String, (String, Vec<String>)>,
    /// The two authors of the most recent reply and its single @-mention: a closed A↔B route, independent of the
    /// full group roster (a silent third member must not hide a loop).
    last_pair: Option<(String, String)>,
    /// Replies from the newest user message use this stable budget; room epochs move with every follow-up turn.
    user_budget: u64,
    /// Once fused, no automatic reply runs until the user writes again.
    fused: Option<FuseReason>,
    /// The one pause notice and event per user exchange, even when several late replies land after it.
    fuse_announced: bool,
    /// Whether the busy-members notice has gone out in this user turn.
    busy_noticed: bool,
}

impl Room {
    fn begin(&mut self, late: Option<i64>, budget: Budget) -> Turn {
        self.epoch += 1;
        self.running = Some(self.epoch);
        Turn { epoch: self.epoch, budget, late }
    }

    /// The late room turn for the pending late answers, while the allowance lasts.
    fn follow_up(&mut self, budget: Budget) -> Option<Turn> {
        let late = self.pending.take()?;
        if self.late_turns >= MAX_LATE_TURNS || self.fused.is_some() {
            return None;
        }
        self.late_turns += 1;
        Some(self.begin(Some(late), budget))
    }

    /// Prunes timestamps older than the sliding minute. Kept across user messages so rapid turns cannot multiply
    /// the burst allowance.
    fn prune(&mut self, now: Instant) {
        while self
            .reply_times
            .front()
            .is_some_and(|at| now.duration_since(*at) >= Duration::from_secs(SLIDING_WINDOW_SECS))
        {
            self.reply_times.pop_front();
        }
    }

    /// Whether another automatic reply fits the budget and the fuse is still open.
    fn admit(&mut self) -> Gate {
        if let Some(reason) = self.fused {
            return Gate::Fused(reason);
        }
        self.prune(Instant::now());
        let reason = if self.reply_times.len() >= MAX_WINDOW_REPLIES {
            Some(FuseReason::Window)
        } else if self.total_replies >= MAX_TOTAL_REPLIES_PER_USER_TURN {
            Some(FuseReason::TotalReplies)
        } else {
            None
        };
        if let Some(reason) = reason {
            self.fused = Some(reason);
            return Gate::Fused(reason);
        }
        Gate::Allow
    }

    /// Counts one group reply and checks the ping-pong guard. `closed_pair`: this author and its single
    /// @-mention are the same pair as the previous reply, and the author repeats its own earlier content/route.
    /// The boolean says this reply—not an earlier one—tripped the fuse.
    fn replied(&mut self, now: Instant, closed_pair: bool, repeated: bool) -> (Gate, bool) {
        let already_fused = self.fused.is_some();
        self.total_replies += 1;
        self.reply_times.push_back(now);
        if closed_pair && repeated {
            self.fused = Some(FuseReason::PingPong);
            return (Gate::Fused(FuseReason::PingPong), !already_fused);
        }
        (Gate::Allow, false)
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
    /// spawned, so a late answer landing meanwhile waits for it instead of replacing it. The sliding minute is
    /// deliberately kept: several user messages in a minute still share one burst allowance.
    pub(super) fn start(&self, lane: &Lane) -> Turn {
        let mut rooms = self.rooms.locked();
        let room = rooms.entry(lane.chat.clone()).or_default();
        room.prune(Instant::now());
        room.pending = None;
        room.late_turns = 0;
        room.total_replies = 0;
        room.last_replies.clear();
        room.last_pair = None;
        room.user_budget += 1;
        room.fused = None;
        room.fuse_announced = false;
        room.busy_noticed = false;
        let budget = Budget(room.user_budget);
        room.begin(None, budget)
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
    pub(super) fn late(&self, lane: &Lane, seq: i64, budget: Budget) -> Option<Turn> {
        let mut rooms = self.rooms.locked();
        let room = rooms.entry(lane.chat.clone()).or_default();
        if room.fused.is_some() || room.user_budget != budget.0 {
            return None;
        }
        room.pending = Some(room.pending.map_or(seq, |p| p.min(seq)));
        if room.running.is_some() {
            return None;
        }
        room.follow_up(budget)
    }

    /// `epoch`'s room turn ended: the late room turn that follows up what landed meanwhile, if any.
    pub(super) fn ended(&self, lane: &Lane, epoch: u64, budget: Budget) -> Option<Turn> {
        let mut rooms = self.rooms.locked();
        let room = rooms.get_mut(&lane.chat)?;
        if room.running != Some(epoch) || room.user_budget != budget.0 {
            return None;
        }
        room.running = None;
        room.follow_up(budget)
    }

    /// Records a reply and checks the ping-pong guard. A stale `budget` (a reply from before the user's newest
    /// message) is ignored, so it cannot consume the fresh turn's budget or seed its loop history. The guard
    /// looks at the last two replies' route, not at the group's whole roster: a silent third member cannot hide
    /// an A↔B loop. A real increment never fuses.
    pub(super) fn replied(
        &self,
        lane: &Lane,
        budget: Budget,
        from: &str,
        text: &str,
        mentions: &[String],
    ) -> (Gate, bool) {
        self.replied_at(lane, budget, from, text, mentions, Instant::now())
    }

    fn replied_at(
        &self,
        lane: &Lane,
        budget: Budget,
        from: &str,
        text: &str,
        mentions: &[String],
        now: Instant,
    ) -> (Gate, bool) {
        let mut rooms = self.rooms.locked();
        let Some(room) = rooms.get_mut(&lane.chat) else { return (Gate::Stale, false) };
        if room.user_budget != budget.0 {
            return (Gate::Stale, false);
        }
        if let Some(reason) = room.fused {
            return (Gate::Fused(reason), false);
        }
        let fingerprint = fingerprint(text);
        let repeated =
            room.last_replies.get(from).is_some_and(|last| last.0 == fingerprint && last.1 == mentions.to_vec());
        let closed_pair = mentions.len() == 1
            && room.last_pair.as_ref().is_some_and(|(author, named)| *author == mentions[0] && named == from);
        room.last_replies.insert(from.to_owned(), (fingerprint, mentions.to_vec()));
        // Several @-mentions bring a third bot into the work: they cannot form a closed A↔B pair.
        room.last_pair = if mentions.len() == 1 { Some((from.to_owned(), mentions[0].clone())) } else { None };
        room.replied(now, closed_pair, repeated)
    }

    /// Whether this pause still owes the user one notice and one content-free event. Late replies that arrive
    /// after a fuse must not report it again.
    pub(super) fn announce_fuse(&self, lane: &Lane, reason: FuseReason) -> bool {
        let mut rooms = self.rooms.locked();
        let Some(room) = rooms.get_mut(&lane.chat) else { return false };
        if room.fuse_announced || room.fused != Some(reason) {
            return false;
        }
        room.fuse_announced = true;
        true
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
        room.fuse_announced = true; // Stop is the user's own action, not a watchdog pause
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

    /// Counts a reply directly for the sliding-window tests.
    #[cfg(test)]
    fn count(&self, lane: &Lane, budget: Budget, at: Instant) {
        let mut rooms = self.rooms.locked();
        if let Some(room) = rooms.get_mut(&lane.chat)
            && room.user_budget == budget.0
        {
            let _ = room.replied(at, false, false);
        }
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
    fn budget_fuses_replies_across_late_turns() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let turn = rooms.start(&main);
        let now = Instant::now().checked_sub(Duration::from_secs(SLIDING_WINDOW_SECS + 1)).unwrap();
        for _ in 0..MAX_TOTAL_REPLIES_PER_USER_TURN {
            assert_eq!(rooms.admit(&main, turn.epoch), Gate::Allow);
            let (gate, announced) = rooms.replied_at(&main, turn.budget, "a", "a fresh increment", &[], now);
            assert_eq!(gate, Gate::Allow);
            assert!(!announced);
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
    fn the_sliding_minute_fuses_before_the_per_message_budget() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let first = rooms.start(&main);
        let now = Instant::now();
        for _ in 0..MAX_WINDOW_REPLIES {
            rooms.count(&main, first.budget, now);
        }
        let second = rooms.start(&main);
        assert_eq!(
            rooms.admit(&main, second.epoch),
            Gate::Fused(FuseReason::Window),
            "the minute's window survives a new user message"
        );
        assert!(rooms.frozen("g"));
    }

    #[test]
    fn a_stale_reply_does_not_touch_a_fresh_budget() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let old = rooms.start(&main);
        let (gate, announced) = rooms.replied(&main, old.budget, "a", "old", &[]);
        assert_eq!(gate, Gate::Allow);
        assert!(!announced);
        let fresh = rooms.start(&main);
        let (gate, announced) = rooms.replied(&main, old.budget, "a", "old", &[]);
        assert_eq!(gate, Gate::Stale);
        assert!(!announced);
        assert_eq!(rooms.admit(&main, fresh.epoch), Gate::Allow, "the fresh budget is untouched");
    }

    #[test]
    fn a_closed_mention_loop_with_new_content_is_allowed() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let turn = rooms.start(&main);
        let a = "a".to_owned();
        let b = "b".to_owned();
        let now = Instant::now().checked_sub(Duration::from_secs(SLIDING_WINDOW_SECS + 1)).unwrap();
        for content in ["plan 1", "plan 2", "plan 3", "plan 4", "plan 5", "plan 6"] {
            let (from, mentions) = if content.ends_with('1') || content.ends_with('3') || content.ends_with('5') {
                ("a", std::slice::from_ref(&b))
            } else {
                ("b", std::slice::from_ref(&a))
            };
            let (gate, announced) = rooms.replied_at(&main, turn.budget, from, content, mentions, now);
            assert_eq!(gate, Gate::Allow);
            assert!(!announced);
        }
        assert!(!rooms.frozen("g"), "a closed route alone is not a ping-pong: content kept incrementing");
    }

    #[test]
    fn a_repeated_closed_mention_loop_is_fused_with_a_notice() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let turn = rooms.start(&main);
        let a = "a".to_owned();
        let b = "b".to_owned();
        let now = Instant::now().checked_sub(Duration::from_secs(SLIDING_WINDOW_SECS + 1)).unwrap();
        rooms.replied_at(&main, turn.budget, "c", "unrelated", &[], now);
        let (gate, announced) =
            rooms.replied_at(&main, turn.budget, "a", "  same   text  ", std::slice::from_ref(&b), now);
        assert_eq!(gate, Gate::Allow);
        assert!(!announced);
        let (gate, announced) = rooms.replied_at(&main, turn.budget, "b", "same text", std::slice::from_ref(&a), now);
        assert_eq!(gate, Gate::Allow);
        assert!(!announced);
        let (gate, announced) = rooms.replied_at(&main, turn.budget, "a", "same text", std::slice::from_ref(&b), now);
        assert_eq!(gate, Gate::Fused(FuseReason::PingPong), "A↔B repeats after an unrelated reply");
        assert!(announced);
        assert!(announced, "the first fuse must be reported once");
        assert!(rooms.frozen("g"));
    }

    #[test]
    fn a_late_follow_up_reply_still_counts_towards_the_budget() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let user = rooms.start(&main);
        assert!(rooms.late(&main, 7, user.budget).is_none(), "the late answer waits for the main turn to end");
        let follow_up = rooms.ended(&main, user.epoch, user.budget).expect("a late turn needs a pending answer");
        assert_ne!(follow_up.epoch, user.epoch, "a follow-up moves the room epoch");
        let (gate, announced) = rooms.replied(&main, follow_up.budget, "a", "late answer", &[]);
        assert_eq!(gate, Gate::Allow, "follow-up epoch moved but the user budget did not");
        assert!(!announced);
        assert!(!rooms.frozen("g"), "one reply is far below the fuse");
    }

    #[test]
    fn a_multi_mention_reply_does_not_keep_a_closed_pair() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let user = rooms.start(&main);
        let many = vec!["b".to_owned(), "c".to_owned()];
        let (gate, announced) = rooms.replied(&main, user.budget, "a", "please review", &many);
        assert_eq!(gate, Gate::Allow);
        assert!(!announced);
        let (gate, announced) = rooms.replied(&main, user.budget, "b", "please review", &["a".to_owned()]);
        assert_eq!(gate, Gate::Allow, "a's previous reply named two bots, so no A↔B pair exists");
        assert!(!announced);
    }

    #[test]
    fn a_pause_is_announced_once_even_when_more_late_replies_arrive() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        let user = rooms.start(&main);
        let a = "a".to_owned();
        let b = "b".to_owned();
        let now = Instant::now().checked_sub(Duration::from_secs(SLIDING_WINDOW_SECS + 1)).unwrap();
        rooms.replied_at(&main, user.budget, "c", "unrelated", &[], now);
        let (gate, announced) = rooms.replied_at(&main, user.budget, "a", "same text", std::slice::from_ref(&b), now);
        assert_eq!(gate, Gate::Allow);
        assert!(!announced);
        let (gate, announced) = rooms.replied_at(&main, user.budget, "b", "same text", std::slice::from_ref(&a), now);
        assert_eq!(gate, Gate::Allow);
        assert!(!announced);
        let (gate, announced) = rooms.replied_at(&main, user.budget, "a", "same text", std::slice::from_ref(&b), now);
        assert_eq!(gate, Gate::Fused(FuseReason::PingPong));
        assert!(announced);
        assert!(rooms.announce_fuse(&main, FuseReason::PingPong), "first caller announces the pause");
        assert!(!rooms.announce_fuse(&main, FuseReason::PingPong), "later replies do not re-announce it");
        let (gate, announced) = rooms.replied(&main, user.budget, "b", "another late reply", &[]);
        assert_eq!(gate, Gate::Fused(FuseReason::PingPong));
        assert!(!announced, "a late reply after the pause must not announce it again");
    }

    #[test]
    fn busy_notices_are_coalesced_once_per_user_turn() {
        let rooms = Rooms::default();
        let main = Lane::main("g");
        rooms.start(&main);
        assert_eq!(
            rooms.notice_busy(&main, &["Alice".to_owned()]).as_deref(),
            Some("Alice is busy in another chat and will answer here when it's done.")
        );
        assert_eq!(
            rooms.notice_busy(&main, &["Alice".to_owned(), "Bob".to_owned()]).as_deref(),
            None,
            "one notice covers every busy member of this user turn"
        );
        rooms.start(&main);
        assert_eq!(
            rooms.notice_busy(&main, &["Alice".to_owned(), "Bob".to_owned()]).as_deref(),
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
        assert!(
            rooms.late(&main, 7, first.budget).is_none(),
            "the user's turn runs from the start: a late answer waits for it"
        );
        assert!(rooms.late(&main, 5, first.budget).is_none());
        assert!(rooms.current(&main, first.epoch), "and doesn't end it");
        let follow_up = rooms.ended(&main, first.epoch, first.budget).expect("its end follows the late answers up");
        assert_eq!(follow_up.late, Some(5), "from the oldest one");
        assert!(rooms.ended(&main, first.epoch, first.budget).is_none(), "an old turn ending changes nothing");
        assert!(rooms.ended(&main, follow_up.epoch, follow_up.budget).is_none(), "nothing landed meanwhile");

        for seq in 10..9 + MAX_LATE_TURNS {
            let late = rooms.late(&main, i64::from(seq), first.budget).expect("no turn runs: a late one starts");
            assert!(rooms.ended(&main, late.epoch, late.budget).is_none(), "nothing landed meanwhile");
        }
        assert!(rooms.late(&main, 20, first.budget).is_none(), "members handing work back and forth late stop here");

        let next = rooms.start(&main);
        assert!(!rooms.frozen("g"), "a new message clears the freeze");
        assert!(rooms.ended(&main, next.epoch, next.budget).is_none());
        let late = rooms.late(&main, 12, next.budget).expect("the user's next message allows more");
        assert!(rooms.ended(&main, late.epoch, late.budget).is_none());
        assert!(rooms.stop("g"));
        assert!(rooms.frozen("g"), "Stop freezes automatic replies until the user writes again");
        assert!(rooms.late(&main, 13, next.budget).is_none(), "none after Stop");
        assert!(!rooms.stop("other"), "no room turn ran there");
    }
}
