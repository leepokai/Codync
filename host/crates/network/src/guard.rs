//! Keeps agents from talking too much. Every message can wake an agent and cost a turn, so the
//! receiving computer enforces budgets, whatever the sender's agents were told:
//!
//! - a chain of handoffs (A asks B, B's answer makes A ask C, …) ends after the handoff limit
//!   ([`DEFAULT_MAX_HOPS`] until the user picks another);
//! - each pair of agents gets a small burst, then one message every [`REFILL`];
//! - a pair repeating itself word for word within [`REPEAT_WINDOW`] is refused.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

/// The handoff limit a computer uses until the user picks one.
pub const DEFAULT_MAX_HOPS: u8 = 50;
/// The smallest handoff limit the user may pick.
pub const MIN_MAX_HOPS: u8 = 1;
/// The largest handoff limit the user may pick.
pub const MAX_MAX_HOPS: u8 = 100;
const BURST: f64 = 5.0;
pub const REFILL: Duration = Duration::from_mins(2);
pub const REPEAT_WINDOW: Duration = Duration::from_mins(10);

/// One budget per (sending computer, sending agent, receiving agent).
pub struct Guard {
    pairs: HashMap<String, Pair>,
    /// The handoff limit this computer enforces, on letters it sends and on letters it takes.
    max_hops: u8,
}

impl Default for Guard {
    fn default() -> Self {
        Self { pairs: HashMap::new(), max_hops: DEFAULT_MAX_HOPS }
    }
}

struct Pair {
    tokens: f64,
    at: Instant,
    /// What it said last, and when.
    last: Option<(u64, Instant)>,
}

/// What a message says, for spotting repeats.
pub fn digest(parts: &[&str]) -> u64 {
    let mut hasher = DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// A chain of handoffs ends after `limit`, on the sending computer and the receiving one.
pub fn check_hops(hops: u8, limit: u8) -> Result<(), String> {
    if hops > limit {
        return Err(format!("this chain already had {limit} handoffs; ask your user before going on"));
    }
    Ok(())
}

impl Guard {
    /// The user's handoff limit, clamped to the range a setting may hold.
    pub fn set_max_hops(&mut self, limit: u8) {
        self.max_hops = limit.clamp(MIN_MAX_HOPS, MAX_MAX_HOPS);
    }

    pub fn max_hops(&self) -> u8 {
        self.max_hops
    }

    pub fn check_hops(&self, hops: u8) -> Result<(), String> {
        check_hops(hops, self.max_hops)
    }

    pub fn admit(&mut self, pair: String, hops: u8, said: u64, now: Instant) -> Result<(), String> {
        self.check_hops(hops)?;
        // A pair quiet for this long says nothing a new one wouldn't.
        let forget = REFILL.mul_f64(BURST).max(REPEAT_WINDOW);
        self.pairs.retain(|_, p| now.duration_since(p.at) < forget);
        let p = self.pairs.entry(pair).or_insert(Pair { tokens: BURST, at: now, last: None });
        if let Some((last, at)) = p.last
            && last == said
            && now.duration_since(at) < REPEAT_WINDOW
        {
            let ago = now.duration_since(at).as_secs();
            return Err(format!("the same message arrived {ago}s ago; it isn't delivered twice"));
        }
        let refilled = now.duration_since(p.at).as_secs_f64() / REFILL.as_secs_f64();
        p.tokens = (p.tokens + refilled).min(BURST);
        p.at = now;
        if p.tokens < 1.0 {
            let wait = REFILL.mul_f64(1.0 - p.tokens).as_secs();
            return Err(format!("too many messages between these two agents; slow down (next one in {wait}s)"));
        }
        p.tokens -= 1.0;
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
            guard.admit("a>b".into(), 0, n, t).unwrap();
        }
        assert!(guard.admit("a>b".into(), 0, 9, t).unwrap_err().contains("slow down"));
        // Another pair has its own budget.
        guard.admit("a>c".into(), 0, 1, t).unwrap();
        // One refill later, exactly one more.
        guard.admit("a>b".into(), 0, 10, t + REFILL).unwrap();
        assert!(guard.admit("a>b".into(), 0, 11, t + REFILL).is_err());
    }

    #[test]
    fn a_repeat_is_refused_until_the_window_passes() {
        let mut guard = Guard::default();
        let t = Instant::now();
        let said = digest(&["review src/auth.rs"]);
        guard.admit("a>b".into(), 0, said, t).unwrap();
        assert!(guard.admit("a>b".into(), 0, said, t).unwrap_err().contains("isn't delivered twice"));
        // Something else is fine, and so is the same thing to another agent.
        guard.admit("a>c".into(), 0, said, t).unwrap();
        guard.admit("a>b".into(), 0, digest(&["and src/db.rs"]), t).unwrap();
        guard.admit("a>b".into(), 0, said, t + REPEAT_WINDOW).unwrap();
    }

    #[test]
    fn long_chains_stop() {
        let mut guard = Guard::default();
        let t = Instant::now();
        assert_eq!(guard.max_hops(), DEFAULT_MAX_HOPS);
        guard.admit("a>b".into(), DEFAULT_MAX_HOPS, 1, t).unwrap();
        let error = guard.admit("a>b".into(), DEFAULT_MAX_HOPS + 1, 2, t).unwrap_err();
        assert!(error.contains(&DEFAULT_MAX_HOPS.to_string()), "{error}");
    }

    #[test]
    fn a_set_limit_is_enforced_on_both_sides_of_the_check() {
        let mut guard = Guard::default();
        let t = Instant::now();
        guard.set_max_hops(8);
        assert_eq!(guard.max_hops(), 8);
        for hops in 1..=8 {
            guard.admit(format!("a{hops}>b"), hops, u64::from(hops), t).unwrap();
        }
        let error = guard.admit("a>b".into(), 9, 99, t).unwrap_err();
        assert!(error.contains('8'), "{error}");
        guard.set_max_hops(20);
        guard.admit("c>d".into(), 20, 100, t).unwrap();
        assert!(guard.admit("c>d".into(), 21, 101, t).unwrap_err().contains("20"));
        check_hops(20, guard.max_hops()).unwrap();
        assert!(check_hops(21, guard.max_hops()).unwrap_err().contains("20"));
        guard.set_max_hops(0);
        assert_eq!(guard.max_hops(), MIN_MAX_HOPS, "out-of-range values clamp");
        guard.set_max_hops(200);
        assert_eq!(guard.max_hops(), MAX_MAX_HOPS);
    }

    #[test]
    fn quiet_pairs_are_forgotten() {
        let mut guard = Guard::default();
        let t = Instant::now();
        guard.admit("a>b".into(), 0, 1, t).unwrap();
        guard.admit("c>d".into(), 0, 1, t + REPEAT_WINDOW).unwrap();
        assert_eq!(guard.pairs.len(), 1);
    }
}
