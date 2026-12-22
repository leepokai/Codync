//! *Compact while idle*: when a conversation its user left is compacted, and from what size on.
//!
//! Two things bring it, each by its own clock. The conversation's size: at the time and from the size the user chose for
//! the bot, or the recommended ones where they chose none. And the changes waiting to be folded into its opening: by
//! its cache alone, so a time the user chose never holds a change back.

use super::{Conversation, HOUR_MS, MINUTE_MS, Threshold};
use crate::cache_ttl::CacheTtl;

/// How long before its cache may expire a conversation is compacted.
const BEFORE_EXPIRY_MS: i64 = 5 * MINUTE_MS;
/// A cache kept less than this expires before compacting ahead of it pays off.
const WORTH_COMPACTING_MS: i64 = 30 * MINUTE_MS;
/// The longest a cache puts off a compaction, or a change that waits for one: a longer one is read as this.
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

/// Whose choice the size of an idle compaction is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SizeFrom {
    /// The user's, for this.
    Own,
    /// The user's *Summarize long chats* ([`Threshold`]): nothing summarizes the conversation sooner than they asked.
    Summarize,
    Recommended,
}

impl SizeFrom {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Own => "own",
            Self::Summarize => "summarize",
            Self::Recommended => "recommended",
        }
    }
}

/// What decides when one conversation is compacted while idle: the bot's settings, and what is known of its cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Idle {
    pub compaction: IdleCompaction,
    pub threshold: Threshold,
    pub ttl: CacheTtl,
    /// The recommended size: from where a compaction costs less than reading the conversation again
    /// ([`crate::prompt_caches::Price::pays_from`]).
    pub pays_from: u64,
}

impl Idle {
    /// The recommended settings for a cache that lasts `ttl`, with *Summarize long chats* at `threshold`.
    #[cfg(test)]
    pub(super) fn recommended(threshold: Threshold, ttl: CacheTtl) -> Self {
        Self { compaction: IdleCompaction::RECOMMENDED, threshold, ttl, pays_from: super::LARGE }
    }

    /// Whether the user chose the time.
    pub fn own_time(&self) -> bool {
        self.compaction.after().is_some()
    }

    /// When a conversation past [`Self::size`] is compacted: at the user's time, else the recommended one.
    pub fn when(&self) -> When {
        self.compaction.after().map_or_else(|| When::recommended(self.ttl), When::Idle)
    }

    /// The context use in a window of `window` tokens (0: not known yet) from which it is compacted, and whose choice
    /// that is: the user's for this, else a *Summarize long chats* size past the recommended one, else that.
    pub fn size(&self, window: u64) -> (u64, SizeFrom) {
        if let Some(own) = self.compaction.size() {
            return (Threshold::held(own, window), SizeFrom::Own);
        }
        let summarized = match self.threshold {
            Threshold::Tokens(n) => Threshold::held(n, window),
            Threshold::NearLimit => self.threshold.trigger(window).unwrap_or(0),
            Threshold::Early | Threshold::Off => 0,
        };
        if summarized > self.pays_from {
            (summarized, SizeFrom::Summarize)
        } else {
            (self.pays_from, SizeFrom::Recommended)
        }
    }

    /// Whether `c` is compacted for its size alone now. `returning`: its user is back, their message waiting for this.
    pub fn due_for_size(&self, c: &Conversation, returning: bool, now: i64) -> bool {
        let Some(away) = self.away(c, now) else { return false };
        let time_is_up = match self.when() {
            When::Idle(after) => away >= after,
            When::Return(after) => returning && away >= after,
            When::Unknown => false,
        };
        time_is_up && self.large(c, now)
    }

    /// Whether `c` is compacted now if changes wait to be folded into its opening: its cache is about to expire (past
    /// its lower bound, read at most an hour, less five minutes, for a cache kept at least half an hour) or gone (past
    /// its upper bound). An unknown cache never is.
    pub fn due_for_changes(&self, c: &Conversation, now: i64) -> bool {
        let expiring = |away| matches!(When::recommended(self.ttl), When::Idle(after) if away >= after);
        self.away(c, now).is_some_and(|away| self.ttl.cold(away) || expiring(away))
    }

    /// Whether a change may wait for a compaction to fold it in: on, and the cache ends within the hour, as far as it
    /// is waited for. Where it doesn't, the change applies now.
    pub fn folds_changes(&self) -> bool {
        self.compaction != IdleCompaction::Off
            && match When::recommended(self.ttl) {
                When::Idle(_) => true,
                When::Return(after) => after <= LONGEST_WAIT_MS,
                When::Unknown => false,
            }
    }

    /// Whether `c` is past the size, and compacting it again would help (the loop guard). A size of the user's own can
    /// be less than a compaction leaves, so what the last one left is measured against what is in use now.
    pub fn large(&self, c: &Conversation, now: i64) -> bool {
        let (size, from) = self.size(c.size);
        let trigger = match (from, self.threshold) {
            (SizeFrom::Own, _) => Some(c.used),
            (_, Threshold::Off) => Threshold::Early.trigger(c.size),
            (_, threshold) => threshold.trigger(c.size),
        };
        c.used >= size && trigger.is_some_and(|trigger| c.thrashing(trigger, now).is_none())
    }

    /// Whether a cold cache starts `c` over: never where the user chose when it is compacted, which a new conversation
    /// would forestall, nor short of the size they chose.
    pub(super) fn starts_over_cold(&self, c: &Conversation, large: u64, now: i64) -> bool {
        !self.own_time() && self.ttl.cold(now - c.last_turn) && c.used >= large.max(self.compaction.size().unwrap_or(0))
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
    use crate::compaction::DAY_MS;

    const HOUR: CacheTtl = CacheTtl { warm_for: HOUR_MS, cold_after: Some(HOUR_MS), source: Source::Usage };
    const FIVE: CacheTtl = CacheTtl { warm_for: 5 * MINUTE_MS, cold_after: Some(5 * MINUTE_MS), source: Source::Usage };
    const CODEX: CacheTtl =
        CacheTtl { warm_for: 30 * MINUTE_MS, cold_after: Some(24 * HOUR_MS), source: Source::Default };

    const NOW: i64 = 100 * DAY_MS;

    fn large() -> Conversation {
        Conversation { used: 120_000, size: 1_000_000, last_turn: NOW, turns_since: 9, ..Conversation::default() }
    }

    fn idle(ttl: CacheTtl) -> Idle {
        Idle::recommended(Threshold::Off, ttl)
    }

    fn own(ttl: CacheTtl, after: Option<i64>, size: Option<u64>) -> Idle {
        Idle { compaction: IdleCompaction::On { after, size }, ..idle(ttl) }
    }

    fn off(ttl: CacheTtl) -> Idle {
        Idle { compaction: IdleCompaction::Off, ..idle(ttl) }
    }

    /// Whether `c` is compacted for its size, idle `minutes` with nobody back yet.
    fn after(idle: &Idle, c: &Conversation, minutes: i64) -> bool {
        idle.due_for_size(c, false, NOW + minutes * MINUTE_MS)
    }

    #[test]
    fn a_large_conversation_is_compacted_in_the_last_minutes_of_its_cache_or_once_that_was_missed() {
        let hour = idle(HOUR);
        assert_eq!(hour.when(), When::Idle(55 * MINUTE_MS));
        assert!(!after(&hour, &large(), 54) && after(&hour, &large(), 55));
        assert!(after(&hour, &large(), 9 * 60), "a computer asleep through it: made up for");
        let codex = idle(CODEX);
        assert_eq!(codex.when(), When::Idle(25 * MINUTE_MS), "before its minimum ends");
        assert!(after(&codex, &large(), 180), "past it, not yet surely gone");
        let small = Conversation { used: 60_000, ..large() };
        assert!(!after(&hour, &small, 56), "quick to read again");
        let tried = Conversation { rebase_tried: true, ..large() };
        assert!(!after(&hour, &tried, 56), "once on the same inputs");
        assert!(!after(&hour, &Conversation { last_turn: 0, ..large() }, 56), "no turn yet");
        assert!(!after(&off(HOUR), &large(), 56), "switched off");
    }

    #[test]
    fn a_long_cache_is_waited_for_an_hour_at_most() {
        let day = CacheTtl::between(DAY_MS, Some(DAY_MS), Source::Observed);
        assert_eq!(idle(day).when(), When::Idle(55 * MINUTE_MS));
    }

    #[test]
    fn a_short_cache_is_compacted_as_the_user_comes_back_and_an_unknown_one_never() {
        let five = idle(FIVE);
        assert_eq!(five.when(), When::Return(5 * MINUTE_MS));
        let back = |minutes: i64| five.due_for_size(&large(), true, NOW + minutes * MINUTE_MS);
        assert!(!back(4), "still cached");
        assert!(back(5) && !after(&five, &large(), 5), "with its message waiting, not before");
        assert!(!after(&five, &large(), 24 * 60));
        let unknown = idle(CacheTtl::unknown());
        assert_eq!(unknown.when(), When::Unknown);
        assert!(!unknown.due_for_size(&large(), true, NOW + 30 * DAY_MS), "nothing says it went");
    }

    #[test]
    fn a_time_of_the_users_own_wins_whatever_the_cache() {
        for ttl in [HOUR, FIVE, CODEX, CacheTtl::unknown()] {
            let two_hours = own(ttl, Some(2 * HOUR_MS), None);
            assert_eq!(two_hours.when(), When::Idle(2 * HOUR_MS));
            assert!(!after(&two_hours, &large(), 119) && after(&two_hours, &large(), 120), "{ttl:?}");
            assert!(!two_hours.due_for_size(&large(), true, NOW + 90 * MINUTE_MS), "nor as a message comes: {ttl:?}");
            assert!(two_hours.due_for_size(&large(), true, NOW + 5 * HOUR_MS), "a missed one goes first: {ttl:?}");
        }
        assert!(after(&own(HOUR, Some(10 * MINUTE_MS), None), &large(), 10), "sooner than recommended too");
    }

    #[test]
    fn the_size_is_the_users_own_then_summarize_long_chats_then_the_recommended_one() {
        let at = |threshold: Threshold, size: Option<u64>| {
            let compaction = IdleCompaction::On { after: None, size };
            Idle { compaction, threshold, ..idle(HOUR) }.size(1_000_000)
        };
        assert_eq!(at(Threshold::Off, None), (100_000, SizeFrom::Recommended));
        assert_eq!(at(Threshold::Early, None), (100_000, SizeFrom::Recommended));
        assert_eq!(at(Threshold::Tokens(400_000), None), (400_000, SizeFrom::Summarize));
        assert_eq!(at(Threshold::NearLimit, None), (960_000, SizeFrom::Summarize));
        assert_eq!(at(Threshold::Tokens(60_000), None), (100_000, SizeFrom::Recommended), "never short of it");
        assert_eq!(at(Threshold::Tokens(400_000), Some(150_000)), (150_000, SizeFrom::Own));
        assert_eq!(at(Threshold::Off, Some(50_000)), (50_000, SizeFrom::Own), "smaller than recommended too");
        let own = own(HOUR, None, Some(900_000));
        assert_eq!(own.size(200_000), (160_000, SizeFrom::Own), "held to a smaller window");
        assert_eq!(own.size(0), (900_000, SizeFrom::Own), "as chosen until the window is known");
        let pricey = Idle { pays_from: 130_000, ..idle(HOUR) };
        assert_eq!(pricey.size(1_000_000), (130_000, SizeFrom::Recommended));
        assert!(!after(&pricey, &large(), 56), "120k is short of it");
    }

    #[test]
    fn a_size_of_the_users_own_decides_when_the_conversation_is_large() {
        let c = Conversation { used: 60_000, ..large() };
        let small = own(HOUR, None, Some(50_000));
        assert!(after(&small, &c, 56) && !after(&idle(HOUR), &c, 56));
        assert!(!after(&small, &Conversation { used: 40_000, ..c.clone() }, 56));
        assert!(!after(&own(HOUR, None, Some(200_000)), &large(), 56), "120k is short of it");
        let summarize = Idle { threshold: Threshold::Tokens(400_000), ..idle(HOUR) };
        assert!(!after(&summarize, &large(), 56), "nor sooner than Summarize long chats");
        assert!(after(&Idle { compaction: small.compaction, ..summarize }, &large(), 56), "unless they chose it here");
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
        assert!(idle(HOUR).folds_changes() && idle(CODEX).folds_changes());
        assert!(idle(FIVE).folds_changes(), "folded in once it is gone");
        assert!(!idle(CacheTtl::unknown()).folds_changes(), "nothing says when it goes");
        let at_most_a_day = CacheTtl::between(5 * MINUTE_MS, Some(DAY_MS), Source::Default);
        assert!(!idle(at_most_a_day).folds_changes(), "a tool would wait a day for it");
        assert!(!off(HOUR).folds_changes());
        assert!(!own(CacheTtl::unknown(), Some(10 * MINUTE_MS), None).folds_changes(), "the time is the size's alone");
    }
}
