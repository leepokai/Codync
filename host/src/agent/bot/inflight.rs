//! The mark of a running turn in the bot's own chat (`turn.inflight.<bot>`), which a restarted host resumes.

use crate::access::{Level, local_level, stricter};
use crate::chat::team::Hold;
use crate::store::{Store, now_ms};
use codync_network::Access;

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
    /// It handles a message between this computer's own bots and threads, so its own row holds it (`Hold::row`), at
    /// Allow too: the user may have lowered the row by the time the turn resumes ([`Self::under_row_now`]).
    pub(super) own_row: bool,
}

impl Inflight {
    const FOLLOW_UP: &str = "follow_up";
    const HOLD: &str = "hold";
    const ROW: &str = "row";
    /// Words from elsewhere hold it (`Hold::away`): what it may send stays as narrow after a restart.
    const AWAY: &str = "away";

    /// The turn of `bot` that is marked as running, if one is.
    pub(super) fn load(store: &Store, bot: &str) -> Option<Self> {
        Self::parse(&store.kv_get(&key(bot))?)
    }

    /// The turn as the next host resumes it: held as strictly as when it was cut off, and as this computer's own row is
    /// now where that row holds it.
    pub(super) fn under_row_now(self, store: &Store) -> Self {
        if !self.own_row {
            return self;
        }
        let hold = self.hold.unwrap_or(Hold::FREE);
        let hold = hold.with_row(stricter(hold.row, local_level(store).ceiling()));
        Self { hold: hold.access().is_ceiling().then_some(hold), ..self }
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
        let mut own_row = false;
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
                Self::AWAY => {
                    let held = hold.unwrap_or(Hold::FREE);
                    hold = Some(Hold { away: true, ..held });
                }
                Self::ROW if !own_row => {
                    own_row = true;
                    let row = Level::parse(parts.next()?)?.ceiling();
                    if row.is_ceiling() {
                        hold = Some(hold.unwrap_or(Hold::FREE).with_row(row));
                    }
                }
                _ => return None,
            }
        }
        Some(Self { started, follow_up, hold, own_row })
    }

    fn mark(self) -> String {
        use std::fmt::Write;
        let mut out = self.started.to_string();
        if let Some(chain) = self.follow_up {
            let _ = write!(out, " {} {chain}", Self::FOLLOW_UP);
        }
        let hold = self.hold.unwrap_or(Hold::FREE);
        if hold.with_row(Access::Allow) != Hold::FREE {
            let _ = write!(out, " {} {} {}", Self::HOLD, Level::of(hold.said).word(), Level::of(hold.carried).word());
        }
        if self.own_row || hold.row.is_ceiling() {
            let _ = write!(out, " {} {}", Self::ROW, Level::of(hold.row).word());
        }
        if hold.away {
            let _ = write!(out, " {}", Self::AWAY);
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

    #[test]
    fn a_follow_ups_turn_and_a_held_turn_keep_their_state_across_a_restart() {
        let turn = Inflight { started: 1_794_650_400_000, follow_up: Some(7), hold: None, own_row: false };
        assert_eq!(turn.mark(), "1794650400000 follow_up 7");
        assert_eq!(Inflight::parse(&turn.mark()), Some(turn));
        let plain = Inflight { started: 42, follow_up: None, hold: None, own_row: false };
        assert_eq!(Inflight::parse(&plain.mark()), Some(plain));
        let held = Inflight {
            started: 42,
            follow_up: None,
            hold: Some(Hold::thread(Access::Auto, Access::Ask)),
            own_row: false,
        };
        assert_eq!(held.mark(), "42 hold auto ask");
        let row =
            Inflight { started: 42, follow_up: None, hold: Some(Hold::FREE.with_row(Access::Ask)), own_row: true };
        assert_eq!(row.mark(), "42 row ask");
        assert_eq!(Inflight::parse(&row.mark()), Some(row));
        assert_eq!(Inflight::parse("42 row sometimes"), None, "not resumed freer than it was");
        assert_eq!(Inflight::parse(&held.mark()), Some(held));
        let both = Inflight { started: 42, follow_up: Some(2), hold: Some(Hold::message(Access::Ask)), own_row: false };
        assert_eq!(Inflight::parse(&both.mark()), Some(both));
        // Another computer's words: what the turn may send stays as narrow after a restart.
        let away = Inflight { started: 42, follow_up: None, hold: Some(Hold::away(Access::Ask)), own_row: false };
        assert_eq!(away.mark(), "42 hold allow ask away");
        assert_eq!(Inflight::parse(&away.mark()), Some(away));
    }

    /// The user changes this computer's own row between the cut-off turn and the host that resumes it.
    #[test]
    fn a_turn_under_this_computers_own_row_resumes_no_freer_than_the_row_is_now() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let resumed = |mark: &str, row: Level| {
            crate::access::set_local(&store, row).expect("the row is saved");
            store.kv_set(&key("b"), mark).expect("the turn is marked");
            let turn = Inflight::load(&store, "b").expect("a turn is marked").under_row_now(&store);
            turn.hold.map_or(Access::Allow, Hold::access)
        };
        assert_eq!(resumed("42 row auto", Level::Ask), Access::Ask, "lowered since");
        assert_eq!(resumed("42 row allow", Level::Ask), Access::Ask, "lowered since from Allow, the default");
        assert_eq!(resumed("42 row allow", Level::Deny), Access::Ask, "closed since: never unheld");
        assert_eq!(resumed("42 row ask", Level::Allow), Access::Ask, "raised since: not freer than it was");
        assert_eq!(resumed("42 row allow", Level::Allow), Access::Allow);
        assert_eq!(resumed("42", Level::Ask), Access::Allow, "the user's own turn isn't the row's");
        assert_eq!(resumed("42 hold auto allow", Level::Ask), Access::Auto, "nor an outside app's");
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
