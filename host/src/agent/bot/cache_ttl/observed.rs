//! What a turn after a pause showed of its cache: whether the context its session had was still there to read.
//!
//! Only the turn's first call shows it, as each later one reads what the one before it wrote, and few agents tell their
//! calls apart: a turn's `usage` counts all of them, the last one alone, or the session so far (as ACP's schema words
//! it). So a turn is read only for what holds whichever way its agent counts.

use codync_agent::events::ModelCall;
use codync_mem::cache_ttl::Seen;
use codync_mem::compaction::LARGE;
use serde_json::Value;

/// The least context whose cache is the chat's own to tell of: a smaller one is mostly what its bot's other chats send
/// too (instructions and tools), and keep in the cache for it.
const OWN: u64 = LARGE / 2;

/// A turn of a session, as far as its cache goes.
#[derive(Clone, Copy)]
pub(in crate::agent::bot) struct Turn<'a> {
    /// Its answer's `usage`.
    pub(in crate::agent::bot) usage: &'a Value,
    /// Its first model call, from an agent that tells each.
    pub(in crate::agent::bot) first_call: Option<ModelCall>,
    /// How long after the session's last turn it began (ms); none on the session's first, and on the first after a
    /// compaction, whose own call read what the cache had since.
    pub(in crate::agent::bot) pause_ms: Option<i64>,
    /// The context in use before it and after it, in tokens (0: the agent didn't say).
    pub(in crate::agent::bot) before: u64,
    pub(in crate::agent::bot) after: u64,
    /// Whether it used a tool, which takes a second call.
    pub(in crate::agent::bot) tools: bool,
    /// How often the session's conversation was compacted by now.
    pub(in crate::agent::bot) compactions: u32,
}

/// The tokens a turn says it sent, and what the cache gave and took of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Counts {
    sent: u64,
    read: u64,
    written: u64,
    /// Whether they surely take in the turn's first call.
    first: bool,
}

impl Counts {
    /// `turn`'s; none where its agent has no cache figures, as no figure is no cold read, and where it sent nothing:
    /// it was stopped before its first answer.
    pub(super) fn of(turn: &Turn) -> Option<Self> {
        Self::told(turn).filter(|counts| counts.sent > 0)
    }

    fn told(turn: &Turn) -> Option<Self> {
        if let Some(ModelCall { input, cached_read: read, cached_write: written, .. }) = turn.first_call {
            return Some(Self { sent: input.max(read + written), read, written, first: true });
        }
        let count = |key: &str| turn.usage[key].as_u64();
        let read = count("cachedReadTokens")?;
        let written = count("cachedWriteTokens").unwrap_or(0);
        let (input, cached) = (count("inputTokens").unwrap_or(0), read + written);
        // Some count the cached tokens within the input, others beside it: the total says which.
        let beside = count("totalTokens").is_none_or(|total| {
            let sent = total.saturating_sub(count("outputTokens").unwrap_or(0));
            sent >= input + cached.div_ceil(2)
        });
        let sent = if beside { input + cached } else { input.max(cached) };
        // One call was the first; of several, more than one call's worth is there only where all were counted.
        let first = !turn.tools || (turn.after > 0 && sent * 2 >= turn.after * 3);
        Some(Self { sent, read, written, first })
    }

    /// Whether the cache gave or took any of them, so that the agent does count it: some say zero without knowing.
    pub(super) fn cached(self) -> bool {
        self.read + self.written > 0
    }

    /// What they show of the cache `turn`'s session had. `same_prefix`: it sent what the last one did ahead of the
    /// conversation, as a changed one is written in full whatever is left. `counted`: its agent counts the cache.
    pub(super) fn show(self, turn: &Turn, same_prefix: bool, counted: bool) -> Option<Seen> {
        if !self.first {
            return None;
        }
        // Whatever was sent uncached, over all its calls, is at most a quarter of what was there and sent again: the
        // first call read the rest of it, more than other chats keep for it.
        let there = turn.before.min(self.sent);
        if there >= OWN && (self.sent - self.read) * 4 <= there {
            return Some(Seen::Kept);
        }
        (self.read == 0 && same_prefix && counted).then_some(Seen::Gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// After a pause, in a chat that had 80K in use.
    fn turn(usage: &Value) -> Turn<'_> {
        Turn { usage, first_call: None, pause_ms: Some(1), before: 80_000, after: 82_000, tools: false, compactions: 0 }
    }

    fn shown(turn: &Turn) -> Option<Seen> {
        let counts = Counts::of(turn)?;
        counts.show(turn, true, counts.cached())
    }

    /// `input` beside what was read and written.
    fn usage(input: u64, read: u64, written: u64) -> Value {
        json!({"inputTokens": input, "cachedReadTokens": read, "cachedWriteTokens": written, "outputTokens": 500,
            "totalTokens": input + read + written + 500})
    }

    #[test]
    fn a_turn_of_one_call_shows_whether_the_context_was_still_there() {
        assert_eq!(shown(&turn(&usage(1_000, 80_000, 1_000))), Some(Seen::Kept));
        assert_eq!(shown(&turn(&usage(2, 0, 82_000))), Some(Seen::Gone));
    }

    #[test]
    fn what_other_chats_keep_for_it_is_no_cache_of_its_own() {
        let had = |before: u64, usage: &Value| shown(&Turn { before, ..turn(usage) });
        assert_eq!(had(80_000, &usage(2_000, 9_800, 70_200)), None, "only the instructions and tools were left");
        assert_eq!(had(80_000, &usage(2_000, 50_000, 30_000)), None, "a bot with many tools");
        assert_eq!(had(30_000, &usage(1_000, 29_000, 1_000)), None, "a chat that is little else yet");
        // Its agent dropped old results in between, so it sent less than was there.
        assert_eq!(had(200_000, &usage(20_000, 40_000, 20_000)), None);
    }

    #[test]
    fn a_turn_of_many_calls_is_judged_by_what_it_sent_uncached() {
        let many = |usage: &Value| shown(&Turn { tools: true, ..turn(usage) });
        assert_eq!(many(&usage(4_000, 390_000, 12_000)), Some(Seen::Kept), "less than the context was sent again");
        // The first of its five calls sent the whole context again, and the four after it read that.
        assert_eq!(many(&usage(2_000, 320_000, 82_000)), None);
        // An agent that counts the last call alone: it read what the first one may have written.
        assert_eq!(many(&usage(1_000, 81_000, 0)), None);
        assert_eq!(many(&usage(82_000, 0, 0)), None);
    }

    #[test]
    fn an_agent_that_counts_the_session_so_far_shows_nothing_by_it() {
        // Three turns of one call each on a cache that held: the context itself was sent uncached once.
        assert_eq!(shown(&turn(&usage(3_000, 160_000, 82_000))), None);
        let first = |read: u64, written: u64| {
            let first_call =
                Some(ModelCall { input: 82_000, cached_read: read, cached_write: written, cached_for: None });
            shown(&Turn { first_call, tools: true, ..turn(&usage(3_000, 160_000, 82_000)) })
        };
        assert_eq!(first(80_000, 2_000), Some(Seen::Kept), "unless it tells its calls apart");
        assert_eq!(first(0, 82_000), Some(Seen::Gone));
    }

    #[test]
    fn cached_tokens_count_once_whether_within_the_input_or_beside_it() {
        let within =
            json!({"inputTokens": 82_000, "cachedReadTokens": 80_000, "outputTokens": 500, "totalTokens": 82_500});
        let beside = usage(2_000, 80_000, 0);
        for usage in [&within, &beside] {
            let counts = Counts::of(&turn(usage)).expect("cache figures");
            assert_eq!((counts.sent, counts.read), (82_000, 80_000));
        }
    }

    #[test]
    fn what_proves_nothing_shows_nothing() {
        let none = json!({"inputTokens": 82_000, "totalTokens": 82_500});
        assert_eq!(shown(&turn(&none)), None, "no cache figures");
        assert_eq!(shown(&turn(&usage(82_000, 0, 0))), None, "zeros from an agent that never counted the cache");
        assert_eq!(Counts::of(&turn(&usage(0, 0, 0))), None, "stopped before its agent's first answer");
        let cold = usage(2, 0, 82_000);
        let counts = Counts::of(&turn(&cold)).expect("cache figures");
        assert_eq!(counts.show(&turn(&cold), false, true), None, "another prefix is written whatever was left");
        let unsaid = Turn { before: 0, after: 0, ..turn(&none) };
        assert_eq!(
            shown(&Turn { usage: &usage(1_000, 80_000, 1_000), ..unsaid }),
            None,
            "how much was there isn't known"
        );
    }
}
