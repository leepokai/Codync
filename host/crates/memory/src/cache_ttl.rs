//! How long a provider keeps one session's prompt cached, as two bounds rather than one guess: until `warm_for` past
//! the session's last model call the cache is certainly there, and after `cold_after` it is certainly gone. An exact
//! signal (a turn's own usage saying what TTL it wrote) makes them equal; a provider's documented default is a lower
//! bound only; learning from turns tightens both ([cache
//! lifetime](../../../../docs/features/context-and-memory/cache-lifetime.md)). Whatever must never throw a warm cache
//! away (a cold rebase, a rollover for a cold cache) reads the upper bound; whatever must act before the cache goes
//! (idle compaction, how long an agent waits for it) reads the lower one.

use serde::{Deserialize, Serialize};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;

/// Where a session's TTL comes from, the most exact first: a source is asked only where none before it says one
/// ([`CacheTtl::or_better`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The turn's own usage says what it wrote (Claude Code's `cache_creation` by TTL).
    Usage,
    /// The account's state says (Claude Code's `isUsingOverage`: credits get five minutes).
    Limits,
    /// What the agent was started with (its environment or config).
    Setting,
    /// Learned from turns after a pause.
    Observed,
    /// What was found of the provider's cache for the agent's sign-in and model ([`crate::prompt_caches`]).
    Default,
    /// Nothing known: a lower bound of five minutes, no upper bound.
    Unknown,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::Limits => "limits",
            Self::Setting => "setting",
            Self::Default => "default",
            Self::Observed => "observed",
            Self::Unknown => "unknown",
        }
    }
}

/// What a turn after a pause showed of the cache its session had before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Most of the context was still there to read.
    Kept,
    /// Nothing of it was, and nothing but the pause explains that.
    Gone,
}

/// One session's cache TTL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheTtl {
    /// The cache is certainly still there this long after the last call (ms).
    pub warm_for: i64,
    /// And certainly gone this long after it (ms); none where no source bounds it.
    pub cold_after: Option<i64>,
    pub source: Source,
}

impl CacheTtl {
    pub const FIVE_MINUTES: i64 = 5 * MINUTE_MS;
    pub const ONE_HOUR: i64 = HOUR_MS;
    pub const ONE_DAY: i64 = 24 * HOUR_MS;

    /// A TTL `ms` long, as `source` says it exactly.
    pub fn exact(ms: i64, source: Source) -> Self {
        Self { warm_for: ms, cold_after: Some(ms), source }
    }

    /// At least `warm_for`, at most `cold_after`: a provider's documented minimum and longest.
    pub fn between(warm_for: i64, cold_after: Option<i64>, source: Source) -> Self {
        Self { warm_for, cold_after: cold_after.map(|c| c.max(warm_for)), source }
    }

    /// Nothing known: five minutes is the least any provider keeps a cache, and nothing says when it goes.
    pub fn unknown() -> Self {
        Self::between(Self::FIVE_MINUTES, None, Source::Unknown)
    }

    /// Whether its lower bound is one an agent may wait on: exact, or learned from turns, not a guess.
    pub fn known(self) -> bool {
        self.source != Source::Unknown && (self.cold_after == Some(self.warm_for) || self.source == Source::Observed)
    }

    /// Certainly still warm `away_ms` after the last call.
    pub fn warm(self, away_ms: i64) -> bool {
        away_ms < self.warm_for
    }

    /// Certainly gone `away_ms` after the last call; never where nothing bounds it.
    pub fn cold(self, away_ms: i64) -> bool {
        self.cold_after.is_some_and(|cold| away_ms >= cold)
    }

    /// Whether a change that breaks the cache may come in `away_ms` after the last call, having waited for it: once it is
    /// surely gone, where that is within the hour, else once it isn't surely there any more, an hour at the most. Codex's
    /// is said to last from 30 minutes to a day: a tool given to it would wait the day.
    pub fn lets_changes_in(self, away_ms: i64) -> bool {
        let gone = self.cold_after.filter(|cold| *cold <= Self::ONE_HOUR);
        away_ms >= gone.unwrap_or(self.warm_for.min(Self::ONE_HOUR))
    }

    /// What a turn that came `gap_ms` after the last call tells (`seen`) of a cache so far taken to last this: one
    /// still there lasts at least that long, one gone at most. None where a better source already said it, or the cache
    /// went sooner than it surely lasts: something else ended it then.
    pub fn observed(self, gap_ms: i64, seen: Seen) -> Option<Self> {
        if gap_ms <= 0 || self.source < Source::Observed {
            return None;
        }
        match seen {
            Seen::Kept => {
                let warm_for = self.warm_for.max(gap_ms);
                let cold_after = self.cold_after.map(|c| c.max(warm_for));
                Some(Self { warm_for, cold_after, source: Source::Observed })
            }
            Seen::Gone => (gap_ms > self.warm_for).then(|| {
                let cold_after = self.cold_after.map_or(gap_ms, |c| c.min(gap_ms));
                Self { cold_after: Some(cold_after), source: Source::Observed, ..self }
            }),
        }
    }

    /// What a turn's usage says it wrote, by TTL (Claude Code's `ephemeral_5m_input_tokens` and
    /// `ephemeral_1h_input_tokens`): an hour when anything went to the hour bucket (its subagents, compaction and
    /// titles write five-minute entries), else five minutes when anything went there; none when it wrote nothing.
    pub fn written(five_minutes: u64, one_hour: u64) -> Option<Self> {
        match (five_minutes, one_hour) {
            (_, h) if h > 0 => Some(Self::exact(Self::ONE_HOUR, Source::Usage)),
            (m, _) if m > 0 => Some(Self::exact(Self::FIVE_MINUTES, Source::Usage)),
            _ => None,
        }
    }

    /// Keeps the better of two readings: the one from the better source, or, from the same, the newer.
    #[must_use]
    pub fn or_better(self, newer: Self) -> Self {
        if newer.source <= self.source { newer } else { self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = MINUTE_MS;

    #[test]
    fn usage_is_exact_and_the_hour_bucket_decides() {
        assert_eq!(CacheTtl::written(300, 40_000), Some(CacheTtl::exact(HOUR_MS, Source::Usage)));
        assert_eq!(CacheTtl::written(300, 0), Some(CacheTtl::exact(5 * MIN, Source::Usage)));
        assert_eq!(CacheTtl::written(0, 0), None, "nothing written says nothing");
        let exact = CacheTtl::exact(HOUR_MS, Source::Usage);
        assert!(exact.known() && exact.warm(59 * MIN) && exact.cold(HOUR_MS));
        assert_eq!(exact.observed(30 * MIN, Seen::Gone), None, "usage isn't second-guessed");
        let set = CacheTtl::exact(HOUR_MS, Source::Setting);
        assert_eq!(set.observed(3 * HOUR_MS, Seen::Kept), None, "nor what the agent was started with");
    }

    #[test]
    fn a_lower_bound_waits_for_turns_and_never_calls_an_unbounded_cache_cold() {
        let codex = CacheTtl::between(30 * MIN, Some(CacheTtl::ONE_DAY), Source::Default);
        assert!(!codex.known(), "a provider's minimum is not what an agent waits on");
        assert!(codex.warm(29 * MIN) && !codex.warm(31 * MIN));
        assert!(!codex.cold(23 * HOUR_MS) && codex.cold(CacheTtl::ONE_DAY));
        let read = codex.observed(107 * MIN, Seen::Kept).expect("a read after a gap");
        assert_eq!((read.warm_for, read.source), (107 * MIN, Source::Observed), "raises it");
        assert!(read.known());
        let unknown = CacheTtl::unknown();
        assert!(!unknown.cold(30 * CacheTtl::ONE_DAY), "unknown stays unknown");
    }

    #[test]
    fn a_cold_read_bounds_it_past_the_time_it_surely_lasts() {
        let deepseek = CacheTtl::unknown();
        assert_eq!(deepseek.observed(4 * MIN, Seen::Gone), None, "too soon to be the time's doing");
        let cold = deepseek.observed(3 * HOUR_MS, Seen::Gone).expect("a cold read");
        assert_eq!(cold.cold_after, Some(3 * HOUR_MS));
        assert!(cold.cold(3 * HOUR_MS));
        let later = cold.observed(4 * HOUR_MS, Seen::Gone).expect("another");
        assert_eq!(later.cold_after, Some(3 * HOUR_MS), "the least gap stays");
    }

    #[test]
    fn a_change_waits_for_the_end_of_the_cache_an_hour_at_most() {
        let day = CacheTtl::ONE_DAY;
        // What is known of the cache, in minutes; and after how many a change may come in.
        let table = [
            ((60, Some(60)), 60),
            ((5, Some(5)), 5),
            ((5, Some(45)), 45),
            ((30, Some(day / MIN)), 30),
            ((120, None), 60),
            ((day / MIN, Some(day / MIN)), 60),
        ];
        for ((warm, cold), after) in table {
            let ttl = CacheTtl::between(warm * MIN, cold.map(|minutes| minutes * MIN), Source::Default);
            assert!(!ttl.lets_changes_in(after * MIN - 1) && ttl.lets_changes_in(after * MIN), "{ttl:?}");
        }
    }

    #[test]
    fn the_better_source_wins_and_the_same_one_updates() {
        let of = |source| CacheTtl::exact(HOUR_MS, source);
        let best_first =
            [Source::Usage, Source::Limits, Source::Setting, Source::Observed, Source::Default, Source::Unknown];
        for (better, worse) in best_first.iter().zip(&best_first[1..]) {
            assert_eq!(of(*better).or_better(of(*worse)), of(*better));
            assert_eq!(of(*worse).or_better(of(*better)), of(*better));
        }
        let five = CacheTtl::exact(5 * MIN, Source::Usage);
        assert_eq!(of(Source::Usage).or_better(five), five, "the newer usage");
    }
}
