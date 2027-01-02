//! Keeps agents from talking too much. Every message can wake an agent and cost a turn, so the
//! receiving computer enforces budgets, whatever the sender's agents were told:
//!
//! - each pair of agents gets a small burst, then one message every [`REFILL`];
//! - each other computer gets a larger one over all its agents, whose names are its own word, then one message every
//!   [`COMPUTER_REFILL`]; what comes past it waits at the sender;
//! - a pair repeating itself word for word within [`REPEAT_WINDOW`] is refused.

use iroh::EndpointId;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

const BURST: f64 = 5.0;
pub const REFILL: Duration = Duration::from_mins(2);
pub const REPEAT_WINDOW: Duration = Duration::from_mins(10);
/// Twenty pairs' bursts at once, then what eight busy pairs may say.
const COMPUTER_BURST: f64 = 100.0;
pub const COMPUTER_REFILL: Duration = Duration::from_secs(15);

/// One budget per (sending computer, sending agent, receiving agent), and one per sending computer.
#[derive(Default)]
pub struct Guard {
    pairs: HashMap<String, Pair>,
    computers: HashMap<EndpointId, Bucket>,
}

struct Pair {
    bucket: Bucket,
    /// What it said last, and when.
    last: Option<(u64, Instant)>,
}

/// Messages someone may still send: `tokens` at `at`, one more every `refill`, `burst` at most.
struct Bucket {
    burst: f64,
    refill: Duration,
    tokens: f64,
    at: Instant,
}

impl Bucket {
    fn new(burst: f64, refill: Duration, now: Instant) -> Self {
        Self { burst, refill, tokens: burst, at: now }
    }

    /// Up to `now`: whether a message may go, else in how many seconds the next one may.
    fn ready(&mut self, now: Instant) -> Result<(), u64> {
        let refilled = now.duration_since(self.at).as_secs_f64() / self.refill.as_secs_f64();
        self.tokens = (self.tokens + refilled).min(self.burst);
        self.at = now;
        if self.tokens < 1.0 { Err(self.refill.mul_f64(1.0 - self.tokens).as_secs()) } else { Ok(()) }
    }
}

/// What a message says, for spotting repeats.
pub fn digest(parts: &[&str]) -> u64 {
    let mut hasher = DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

#[derive(Debug)]
pub enum PairLimit {
    Repeat(u64),
    Busy(u64),
}

impl std::fmt::Display for PairLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Repeat(ago) => write!(f, "the same message arrived {ago}s ago; it isn't delivered twice"),
            Self::Busy(wait) => {
                write!(f, "too many messages between these two agents; slow down (next one in {wait}s)")
            }
        }
    }
}

impl Guard {
    /// Whether `computer` may send another message now, whichever of its agents it says it is from.
    pub fn room(&mut self, computer: EndpointId, now: Instant) -> Result<(), String> {
        let bucket = self.computers.entry(computer);
        let bucket = bucket.or_insert_with(|| Bucket::new(COMPUTER_BURST, COMPUTER_REFILL, now));
        bucket
            .ready(now)
            .map_err(|wait| format!("too many messages from your computer; slow down (next one in {wait}s)"))
    }

    /// Counts a message of `computer` that got in. One its pair's budget refused costs it nothing, so two agents that go
    /// round in circles don't hold up its others.
    pub fn took(&mut self, computer: EndpointId) {
        if let Some(bucket) = self.computers.get_mut(&computer) {
            bucket.tokens -= 1.0;
        }
    }

    pub fn admit(&mut self, pair: String, said: u64, now: Instant) -> Result<(), PairLimit> {
        // A pair quiet for this long says nothing a new one wouldn't.
        let forget = REFILL.mul_f64(BURST).max(REPEAT_WINDOW);
        self.pairs.retain(|_, p| now.duration_since(p.bucket.at) < forget);
        let new = || Pair { bucket: Bucket::new(BURST, REFILL, now), last: None };
        let p = self.pairs.entry(pair).or_insert_with(new);
        if let Some((last, at)) = p.last
            && last == said
            && now.duration_since(at) < REPEAT_WINDOW
        {
            let ago = now.duration_since(at).as_secs();
            return Err(PairLimit::Repeat(ago));
        }
        if let Err(wait) = p.bucket.ready(now) {
            return Err(PairLimit::Busy(wait));
        }
        p.bucket.tokens -= 1.0;
        p.last = Some((said, now));
        Ok(())
    }

    /// The last message couldn't be delivered: saying it again isn't a repeat.
    pub fn forget(&mut self, pair: &str) {
        if let Some(p) = self.pairs.get_mut(pair) {
            p.last = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_then_one_per_refill() {
        let mut guard = Guard::default();
        let t = Instant::now();
        for n in 0..5 {
            guard.admit("a>b".into(), n, t).unwrap();
        }
        assert!(guard.admit("a>b".into(), 9, t).unwrap_err().to_string().contains("slow down"));
        // Another pair has its own budget.
        guard.admit("a>c".into(), 1, t).unwrap();
        // One refill later, exactly one more.
        guard.admit("a>b".into(), 10, t + REFILL).unwrap();
        assert!(guard.admit("a>b".into(), 11, t + REFILL).is_err());
    }

    #[test]
    fn a_repeat_is_refused_until_the_window_passes() {
        let mut guard = Guard::default();
        let t = Instant::now();
        let said = digest(&["review src/auth.rs"]);
        guard.admit("a>b".into(), said, t).unwrap();
        assert!(guard.admit("a>b".into(), said, t).unwrap_err().to_string().contains("isn't delivered twice"));
        // Something else is fine, and so is the same thing to another agent.
        guard.admit("a>c".into(), said, t).unwrap();
        guard.admit("a>b".into(), digest(&["and src/db.rs"]), t).unwrap();
        guard.admit("a>b".into(), said, t + REPEAT_WINDOW).unwrap();
    }

    #[test]
    fn quiet_pairs_are_forgotten() {
        let mut guard = Guard::default();
        let t = Instant::now();
        guard.admit("a>b".into(), 1, t).unwrap();
        guard.admit("c>d".into(), 1, t + REPEAT_WINDOW).unwrap();
        assert_eq!(guard.pairs.len(), 1);
    }
}
