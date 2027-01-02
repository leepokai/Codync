//! *Compact while idle*: when a conversation its user left is compacted, and from what size on.
//!
//! Its size alone brings it: at the time and from the size the user chose for the bot, or the recommended ones where
//! they chose none. By the recommended size, one that was compacted already waits for [`LARGE`](super::LARGE) tokens of
//! new work, and until then it isn't started over for a cold cache either. A change to the bot brings none: it comes in as
//! its agent reopens the session, by the cache alone ([`CacheTtl::lets_changes_in`]).

use super::{Conversation, HOUR_MS, MINUTE_MS, Threshold};
use crate::cache_ttl::CacheTtl;

/// How long before its cache may expire a conversation is compacted.
const BEFORE_EXPIRY_MS: i64 = 5 * MINUTE_MS;
/// A cache kept less than this expires before compacting ahead of it pays off.
const WORTH_COMPACTING_MS: i64 = 30 * MINUTE_MS;
/// The longest a cache puts off a compaction, or a change that waits for it to go: a longer one is read as this.
const LONGEST_WAIT_MS: i64 = HOUR_MS;

/// The bot's switch, with the time and the size its user chose; none is the recommended one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleCompaction {
    Off,
    On {
        /// Once idle this long (ms).
        after: Option<i64>,
        /// From this much context in use on.
        size: Option<u64>,
    },
}

impl IdleCompaction {
    /// On, at the recommended time and size.
    pub const RECOMMENDED: Self = Self::On { after: None, size: None };

    fn after(self) -> Option<i64> {
        match self {
            Self::On { after, .. } => after,
            Self::Off => None,
        }
    }

    fn size(self) -> Option<u64> {
        match self {
            Self::On { size, .. } => size,
            Self::Off => None,
        }
    }
}

/// When a conversation past its size is compacted while its user is away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// Once idle this long (ms).
    Idle(i64),
    /// As the user comes back, once idle this long: the cache goes too soon to compact ahead of it, and with the cache
    /// gone a summary saves nothing until someone needs the conversation again.
    Return(i64),
    /// Not until turns tell how long the cache lasts, or the user picks a time.
    Unknown,
}

impl When {
    /// The recommended time for a cache that lasts `ttl`: its last few minutes, while the summary still reads it.
    pub fn recommended(ttl: CacheTtl) -> Self {
        match ttl.cold_after {
            _ if ttl.warm_for >= WORTH_COMPACTING_MS => {
                Self::Idle(ttl.warm_for.min(LONGEST_WAIT_MS) - BEFORE_EXPIRY_MS)
            }
            Some(cold) => Self::Return(cold),
            None => Self::Unknown,
        }
    }
}

/// What its size says of compacting a conversation now ([`Idle::due_for_size`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// Its time hasn't come, or it is short of the size.
    No,
    /// Its time has come, but too little was added since the last compaction for another to pay off: that one left
    /// nearly as much. Said once an absence ([`Conversation::little_new`]).
    LittleNew,
    Yes,
}

/// What decides when one conversation is compacted while idle: the switch with its own time and size, and what is known
/// of its cache. When the user has it summarized as it grows ([`Threshold`]) has no say: that is for a conversation in
/// use, whose cache makes a long one cheap to carry on with, and one left until its cache goes is paid for whole again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Idle {
    pub compaction: IdleCompaction,
    pub ttl: CacheTtl,
    /// The recommended size: from where a compaction costs less than reading the conversation again
    /// ([`crate::prompt_caches::Price::pays_from`]).
    pub pays_from: u64,
}

impl Idle {
    /// On at the recommended time and size, for a cache that lasts `ttl` and pays for a compaction from `pays_from` on.
    pub fn recommended(ttl: CacheTtl, pays_from: u64) -> Self {
        Self { compaction: IdleCompaction::RECOMMENDED, ttl, pays_from }
    }

    /// Whether the user chose the time.
    pub fn own_time(&self) -> bool {
        self.compaction.after().is_some()
    }

    /// Whether the user chose the size.
    pub fn own_size(&self) -> bool {
        self.compaction.size().is_some()
    }

    /// When a conversation past its size is compacted: at the user's time, else the recommended one.
    pub fn when(&self) -> When {
        self.compaction.after().map_or_else(|| When::recommended(self.ttl), When::Idle)
    }

    /// What `c`'s size says of compacting it now: the one answer for a chat its user left and for a thread that waits for
    /// its own work. `returning`: its user is back, their message waiting for this. At the recommended time, one whose
    /// cache is surely gone by now (the computer slept, the bot was busy) isn't made up for: the summary would read all
    /// of it at full price.
    pub fn due_for_size(&self, c: &Conversation, returning: bool, now: i64) -> Due {
        let Some(away) = self.away(c, now) else { return Due::No };
        let time_is_up = match self.when() {
            When::Idle(after) => away >= after && (self.own_time() || !self.ttl.cold(away)),
            When::Return(after) => returning && away >= after,
            When::Unknown => false,
        };
        if !time_is_up {
            return Due::No;
        }
        match self.by_size(c, now) {
            Due::LittleNew if c.little_new => Due::No,
            due => due,
        }
    }

    /// What `c`'s size says whatever the time. A size of the user's own is followed as they chose it, and can be less
    /// than a compaction leaves: what the last one left is measured against what is in use now (the loop guard). By the
    /// recommended one, a compacted conversation waits for [`LARGE`](super::LARGE) more than that one left, whoever ran it:
    /// the second frees as much as the first then, and work kept by one summary isn't summarized again for nothing.
    fn by_size(&self, c: &Conversation, now: i64) -> Due {
        if let Some(own) = self.compaction.size() {
            let due = c.used >= Threshold::held(own, c.size) && c.thrashing(c.used, now).is_none();
            return if due { Due::Yes } else { Due::No };
        }
        if c.used < self.pays_from {
            Due::No
        } else if c.little_since_compacted() {
            Due::LittleNew
        } else {
            Due::Yes
        }
    }

    /// Whether `c`'s size alone brings its compaction, once its time has come.
    pub fn large(&self, c: &Conversation, now: i64) -> bool {
        self.by_size(c, now) == Due::Yes
    }

    /// Whether `c` is compacted now for changes its agent can't take as it next starts: at the recommended time whatever
    /// the user chose, in the last minutes of its cache or once that is surely gone, back or not.
    pub fn due_for_changes(&self, c: &Conversation, now: i64) -> bool {
        let Some(after) = self.changes_after() else { return false };
        self.away(c, now).is_some_and(|away| away >= after)
    }

    /// Whether a change may wait for the cache of its conversation to go: on, and that comes within the hour. Where it
    /// doesn't, the change applies now.
    pub fn changes_wait(&self) -> bool {
        self.compaction != IdleCompaction::Off && self.changes_after().is_some_and(|after| after <= LONGEST_WAIT_MS)
    }

    /// How long the chat is idle before its waiting changes are folded in; none where nothing tells when its cache goes.
    fn changes_after(&self) -> Option<i64> {
        match When::recommended(self.ttl) {
            When::Idle(after) | When::Return(after) => Some(after),
            When::Unknown => None,
        }
    }

    /// Whether a cold cache starts `c` over: never where the user chose when it is compacted, which a new conversation
    /// would forestall, nor short of the size they chose. Where they chose none, one left as it is for holding too little
    /// new isn't started over either: the handoff would carry that same summary, and little of what came after it.
    pub(super) fn starts_over_cold(&self, c: &Conversation, large: u64, now: i64) -> bool {
        let enough = self.compaction.size().map_or(!c.little_since_compacted(), |own| c.used >= own);
        !self.own_time() && self.ttl.cold(now - c.last_turn) && c.used >= large && enough
    }

    /// How long `c` has been idle, where it may be compacted at all: on, with a turn behind it, and not tried yet on
    /// the same inputs.
    fn away(&self, c: &Conversation, now: i64) -> Option<i64> {
        (self.compaction != IdleCompaction::Off && c.last_turn != 0 && !c.rebase_tried).then(|| now - c.last_turn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache_ttl::Source;
    use crate::compaction::{DAY_MS, LARGE};

    const HOUR: CacheTtl = CacheTtl { warm_for: HOUR_MS, cold_after: Some(HOUR_MS), source: Source::Usage };
    const FIVE: CacheTtl = CacheTtl { warm_for: 5 * MINUTE_MS, cold_after: Some(5 * MINUTE_MS), source: Source::Usage };
    const CODEX: CacheTtl =
        CacheTtl { warm_for: 30 * MINUTE_MS, cold_after: Some(24 * HOUR_MS), source: Source::Default };

    const NOW: i64 = 100 * DAY_MS;

    fn large() -> Conversation {
        Conversation { used: 120_000, size: 1_000_000, last_turn: NOW, turns_since: 9, ..Conversation::default() }
    }

    fn idle(ttl: CacheTtl) -> Idle {
        Idle::recommended(ttl, LARGE)
    }

    fn own(ttl: CacheTtl, after: Option<i64>, size: Option<u64>) -> Idle {
        Idle { compaction: IdleCompaction::On { after, size }, ..idle(ttl) }
    }

    fn off(ttl: CacheTtl) -> Idle {
        Idle { compaction: IdleCompaction::Off, ..idle(ttl) }
    }

    /// What the size of `c` says once it is idle `minutes` with nobody back yet.
    fn says(idle: &Idle, c: &Conversation, minutes: i64) -> Due {
        idle.due_for_size(c, false, NOW + minutes * MINUTE_MS)
    }

    /// Whether `c` is compacted for its size, idle `minutes` with nobody back yet.
    fn after(idle: &Idle, c: &Conversation, minutes: i64) -> bool {
        says(idle, c, minutes) == Due::Yes
    }

    /// From which minute idle a large conversation is compacted, and from which it isn't any more; none within three
    /// days is never. `returning`: its user is back.
    fn minutes(idle: &Idle, returning: bool) -> Option<(i64, Option<i64>)> {
        let (c, last) = (large(), 3 * 24 * 60);
        let due = |minute: &i64| idle.due_for_size(&c, returning, NOW + minute * MINUTE_MS) == Due::Yes;
        let from = (0..=last).find(due)?;
        Some((from, (from..=last).find(|minute| !due(minute))))
    }

    #[test]
    fn each_cache_has_its_moment_and_one_surely_gone_is_not_made_up_for() {
        let between = |warm: i64, cold: Option<i64>| {
            CacheTtl::between(warm * MINUTE_MS, cold.map(|minutes| minutes * MINUTE_MS), Source::Default)
        };
        let day = 24 * 60;
        // What is known of the cache; with nobody back, the minutes idle between which it is compacted; as they return.
        let (never, always) = (None, None);
        let table = [
            ("an hour", HOUR, Some((55, Some(60))), Some((55, Some(60)))),
            ("five minutes", FIVE, never, Some((5, always))),
            ("30 minutes to a day", CODEX, Some((25, Some(day))), Some((25, Some(day)))),
            ("a day at most", between(5, Some(day)), never, Some((day, always))),
            ("two hours at least", between(120, None), Some((55, always)), Some((55, always))),
            ("a day", between(day, Some(day)), Some((55, Some(day))), Some((55, Some(day)))),
            ("nothing", CacheTtl::unknown(), never, never),
        ];
        for (known, ttl, nobody, back) in table {
            assert_eq!((minutes(&idle(ttl), false), minutes(&idle(ttl), true)), (nobody, back), "{known}");
        }
    }

    #[test]
    fn a_conversation_is_compacted_only_when_large_used_on_and_not_tried_yet() {
        let hour = idle(HOUR);
        assert!(after(&hour, &large(), 56));
        let small = Conversation { used: 60_000, ..large() };
        assert!(!after(&hour, &small, 56), "quick to read again");
        let tried = Conversation { rebase_tried: true, ..large() };
        assert!(!after(&hour, &tried, 56), "once on the same inputs");
        assert!(!after(&hour, &Conversation { last_turn: 0, ..large() }, 56), "no turn yet");
        assert!(!after(&off(HOUR), &large(), 56), "switched off");
    }

    /// `c` with `left` tokens after a compaction, its host's (`by_host`) or its agent's own, and `used` by now.
    fn compacted(by_host: bool, left: u64, used: u64) -> Conversation {
        let mut c = large();
        c.compacted(by_host, NOW - HOUR_MS);
        c.usage(left, 1_000_000);
        c.turn_ended(NOW);
        c.used = used;
        c
    }

    #[test]
    fn one_compacted_before_waits_for_as_much_new_work_whoever_ran_it() {
        let hour = idle(HOUR);
        for by_host in [true, false] {
            let at = |left: u64, used: u64| says(&hour, &compacted(by_host, left, used), 56);
            assert_eq!((at(40_000, 139_999), at(40_000, 140_000)), (Due::LittleNew, Due::Yes), "{by_host}");
            assert_eq!(at(5_000, 99_000), Due::No, "short of the size itself: {by_host}");
            assert_eq!((at(130_000, 229_000), at(130_000, 230_000)), (Due::LittleNew, Due::Yes), "{by_host}");
        }
        let mut often = compacted(true, 30_000, 130_000);
        often.host_compactions = vec![NOW - HOUR_MS; 5];
        assert!(after(&hour, &often, 56), "no count holds it: each had its 100k of new work");
        let c = compacted(true, 40_000, 120_000);
        assert_eq!(says(&hour, &c, 54), Due::No, "not before its time");
        assert_eq!(says(&off(HOUR), &c, 56), Due::No);
        assert!(!hour.large(&c, NOW) && hour.large(&compacted(true, 40_000, 140_000), NOW));
    }

    #[test]
    fn holding_too_little_new_is_said_once_an_absence() {
        let hour = idle(HOUR);
        let mut c = compacted(true, 40_000, 120_000);
        assert_eq!(says(&hour, &c, 56), Due::LittleNew);
        c.little_new = true;
        c.new_input();
        assert_eq!(says(&hour, &c, 57), Due::No, "a message that comes doesn't say it again");
        c.turn_ended(NOW);
        assert_eq!(says(&hour, &c, 56), Due::LittleNew, "the next absence does");
    }

    #[test]
    fn a_time_of_the_users_own_wins_whatever_the_cache() {
        for ttl in [HOUR, FIVE, CODEX, CacheTtl::unknown()] {
            let two_hours = own(ttl, Some(2 * HOUR_MS), None);
            assert_eq!(two_hours.when(), When::Idle(2 * HOUR_MS));
            for returning in [false, true] {
                assert_eq!(minutes(&two_hours, returning), Some((120, None)), "a missed one is made up for: {ttl:?}");
            }
            let c = compacted(true, 40_000, 120_000);
            assert_eq!(says(&two_hours, &c, 120), Due::LittleNew, "their time, and the recommended size: {ttl:?}");
        }
        assert!(after(&own(HOUR, Some(10 * MINUTE_MS), None), &large(), 10), "sooner than recommended too");
    }

    #[test]
    fn the_size_is_the_users_own_else_the_recommended_one() {
        // From how much in use a conversation in a window of `size` is compacted.
        let from = |idle: &Idle, size: u64| {
            let used = |tokens: &u64| after(idle, &Conversation { used: *tokens, size, ..large() }, 56);
            (0..=1_000_000).step_by(10_000).find(used)
        };
        assert_eq!(from(&idle(HOUR), 1_000_000), Some(100_000));
        assert_eq!(from(&own(HOUR, None, Some(150_000)), 1_000_000), Some(150_000));
        assert_eq!(from(&own(HOUR, None, Some(50_000)), 1_000_000), Some(50_000), "smaller than recommended too");
        let own = own(HOUR, None, Some(900_000));
        assert_eq!(from(&own, 200_000), Some(160_000), "held to a smaller window");
        assert_eq!(from(&own, 0), Some(900_000), "as chosen until the window is known");
        let pricey = Idle { pays_from: 130_000, ..idle(HOUR) };
        assert_eq!(from(&pricey, 1_000_000), Some(130_000));
    }

    #[test]
    fn a_compaction_that_would_leave_most_of_it_is_not_run_again() {
        // The last one left 70k: more than the user's own 50k, so past it again right away.
        let mut c = large();
        c.compacted(true, NOW - DAY_MS);
        c.usage(70_000, 1_000_000);
        for _ in 0..9 {
            c.turn_ended(NOW);
        }
        let small = own(HOUR, None, Some(50_000));
        c.used = 80_000;
        assert!(!after(&small, &c, 56), "it would leave 70k of 80k");
        c.used = 200_000;
        assert!(after(&small, &c, 56), "now it frees most of it");
    }

    #[test]
    fn changes_wait_for_the_cache_alone_whatever_the_user_chose_for_the_size() {
        let small = Conversation { used: 30_000, ..large() };
        let due = |idle: &Idle, minutes: i64| idle.due_for_changes(&small, NOW + minutes * MINUTE_MS);
        for hour in [idle(HOUR), own(HOUR, Some(4 * HOUR_MS), Some(500_000))] {
            assert!(!due(&hour, 54) && due(&hour, 55) && due(&hour, 61), "{hour:?}");
        }
        assert!(!due(&idle(FIVE), 4) && due(&idle(FIVE), 5), "a short one: once it is gone");
        assert!(due(&idle(CODEX), 26) && due(&idle(CODEX), 180));
        assert!(!due(&own(CacheTtl::unknown(), Some(10 * MINUTE_MS), None), 30 * 24 * 60), "an unknown one never");
        assert!(!due(&off(HOUR), 56));
        assert!(!idle(HOUR).due_for_changes(&Conversation::default(), NOW), "no turn yet");
    }

    #[test]
    fn a_change_waits_only_where_the_cache_ends_within_the_hour() {
        assert!(idle(HOUR).changes_wait() && idle(CODEX).changes_wait());
        assert!(idle(FIVE).changes_wait(), "until it is gone");
        assert!(!idle(CacheTtl::unknown()).changes_wait(), "nothing says when it goes");
        let at_most_a_day = CacheTtl::between(5 * MINUTE_MS, Some(DAY_MS), Source::Default);
        assert!(!idle(at_most_a_day).changes_wait(), "a tool would wait a day for it");
        assert!(!off(HOUR).changes_wait());
        assert!(!own(CacheTtl::unknown(), Some(10 * MINUTE_MS), None).changes_wait(), "the time is the size's alone");
    }
}
