//! The mark of a running turn in the bot's own chat (`turn.inflight.<bot>`), which a restarted host resumes.

use crate::access::Level;
use crate::chat::team::Hold;
use crate::store::{Store, now_ms};

/// What the mark holds: when the turn started, for a follow-up's turn its place in its chain, and for a held turn
/// its ceiling so a restart resumes it under the same hold (`docs/plans/trust-domains.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Inflight {
    pub(super) started: i64,
    /// A follow-up's turn: how many follow-ups led to it.
    pub(super) follow_up: Option<u32>,
    /// The hold of a turn held by its thread's level or a message's (`None` when unheld): its messages' part, since
    /// the thread's own level is worked out again (`hold_to_ceiling`).
    pub(super) hold: Option<Hold>,
}

impl Inflight {
    const FOLLOW_UP: &str = "follow_up";
    const HOLD: &str = "hold";
    const ROW: &str = "row";

    /// The turn of `bot` that is marked as running, if one is.
    pub(super) fn load(store: &Store, bot: &str) -> Option<Self> {
        Self::parse(&store.kv_get(&key(bot))?)
    }

    /// The kv row that marks `turn` as the one `bot` is running; `None` when it is over.
    pub(super) fn row(bot: &str, turn: Option<Self>) -> (String, String) {
        (key(bot), turn.map(Self::mark).unwrap_or_default())
    }

    fn parse(mark: &str) -> Option<Self> {
        let mut parts = mark.split(' ');
        let started = parts.next()?.parse().ok()?;
        let mut follow_up = None;
        let mut hold = None;
        while let Some(tag) = parts.next() {
            match tag {
                Self::FOLLOW_UP if follow_up.is_none() => {
                    follow_up = Some(parts.next()?.parse().ok()?);
                }
                Self::HOLD if hold.is_none() => {
                    let said = Level::parse(parts.next()?)?.ceiling();
                    let carried = Level::parse(parts.next()?)?.ceiling();
                    hold = Some(Hold::thread(said, carried));
                }
                Self::ROW => {
                    hold = Some(hold?.with_row(Level::parse(parts.next()?)?.ceiling()));
                }
                _ => return None,
            }
        }
        Some(Self { started, follow_up, hold })
    }

    fn mark(self) -> String {
        use std::fmt::Write;
        let mut out = self.started.to_string();
        if let Some(chain) = self.follow_up {
            let _ = write!(out, " {} {chain}", Self::FOLLOW_UP);
        }
        if let Some(hold) = self.hold.filter(|h| *h != Hold::FREE) {
            let _ = write!(out, " {} {} {}", Self::HOLD, Level::of(hold.said).word(), Level::of(hold.carried).word());
            if hold.row != codync_network::Access::Allow {
                let _ = write!(out, " {} {}", Self::ROW, Level::of(hold.row).word());
            }
        }
        out
    }
}

/// Whether `bot`'s actor resumes a turn when it starts: the previous host process never finished one (crash, update,
/// restart), and it isn't stale: an hour-old turn is more likely unwanted than awaited (gawkbot's rule), unless its
/// agent is still working on it (`agent::shim`).
pub(crate) fn resumable(store: &Store, bot: &str) -> bool {
    Inflight::load(store, bot)
        .is_some_and(|turn| now_ms() - turn.started < STALE_RESUME_MS || crate::agent::shim::left_running(store, bot))
}

/// Unmarks `bot`'s running turn: the next actor doesn't resume it.
pub(crate) fn forget_running_turn(store: &Store, bot: &str) -> anyhow::Result<()> {
    store.kv_delete(&key(bot))
}

/// A cut-off turn older than this isn't resumed.
const STALE_RESUME_MS: i64 = 60 * 60 * 1000;

fn key(bot: &str) -> String {
    format!("turn.inflight.{bot}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_network::Access;

    #[test]
    fn a_follow_ups_turn_and_a_held_turn_keep_their_state_across_a_restart() {
        let turn = Inflight { started: 1_794_650_400_000, follow_up: Some(7), hold: None };
        assert_eq!(turn.mark(), "1794650400000 follow_up 7");
        assert_eq!(Inflight::parse(&turn.mark()), Some(turn));
        let plain = Inflight { started: 42, follow_up: None, hold: None };
        assert_eq!(Inflight::parse(&plain.mark()), Some(plain));
        let held = Inflight { started: 42, follow_up: None, hold: Some(Hold::thread(Access::Auto, Access::Ask)) };
        assert_eq!(held.mark(), "42 hold auto ask");
        let row = Inflight { started: 42, follow_up: None, hold: Some(Hold::FREE.with_row(Access::Ask)) };
        assert_eq!(row.mark(), "42 hold allow allow row ask");
        assert_eq!(Inflight::parse(&row.mark()), Some(row));
        assert_eq!(Inflight::parse("42 hold allow allow row sometimes"), None, "not resumed freer than it was");
        assert_eq!(Inflight::parse(&held.mark()), Some(held));
        let both = Inflight { started: 42, follow_up: Some(2), hold: Some(Hold::message(Access::Ask)) };
        assert_eq!(Inflight::parse(&both.mark()), Some(both));
    }

    #[test]
    fn what_is_no_mark_resumes_nothing() {
        assert_eq!(Inflight::parse(""), None, "no turn is running");
        assert_eq!(Inflight::parse("42 something"), None);
        assert_eq!(Inflight::parse("42 follow_up"), None, "a follow-up's mark says its place in the chain");
        assert_eq!(Inflight::parse("42 follow_up soon"), None);
        assert_eq!(Inflight::parse("42 hold ask"), None, "hold needs both own and carried levels");
        assert_eq!(Inflight::parse("42 hold ask bogus"), None);
    }
}
