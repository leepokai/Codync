//! Whether the computer slept since the last look at the clocks, or was only too busy to look.
//!
//! The wall clock goes on while the computer sleeps, or its virtual machine is paused. [`Instant`], by which the
//! connections time out, stops with it on macOS and Linux, so what only the wall clock counted is sleep, and the
//! connections don't know of it. On Windows [`Instant`] runs on too: there a sleep reads as a late look, and the
//! connections time out by themselves.

use std::time::{Duration, Instant, SystemTime};

/// How often it looks.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(5);
/// The longest a connection between two computers lasts while nothing comes over it (QUIC's idle timeout).
pub const SILENCE: Duration = Duration::from_secs(30);

/// Both clocks at one moment.
#[derive(Clone, Copy)]
pub(super) struct Clocks {
    pub(super) wall: SystemTime,
    pub(super) awake: Instant,
}

/// What a look at the clocks finds.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Look {
    OnTime,
    /// It came much later than planned, and the connections' own clock ran on: the computer was too busy, or Windows
    /// slept. Those that still look open are good.
    Late,
    /// The computer slept this long, and the connections' clock stood still: they look open, though the other computers
    /// gave them up.
    Woke(Duration),
}

impl Clocks {
    pub(super) fn now() -> Self {
        Self { wall: SystemTime::now(), awake: Instant::now() }
    }

    /// What this look finds, planned [`LOOK_EVERY`] after the one at `before`.
    pub(super) fn look(self, before: Self) -> Look {
        let awake = self.awake.duration_since(before.awake);
        // Zero when the wall clock was set back.
        let slept = self.wall.duration_since(before.wall).unwrap_or_default().saturating_sub(awake);
        if slept > LOOK_EVERY {
            Look::Woke(slept)
        } else if awake > 2 * LOOK_EVERY {
            Look::Late
        } else {
            Look::OnTime
        }
    }
}

/// This computer woke from sleep and let the connections it kept to the others go ([`Node::woke`](super::Node::woke)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Woke {
    /// How long it slept: under [`SILENCE`], the connections could have outlived it.
    pub slept: Duration,
    /// The connections it let go.
    pub connections: usize,
    /// The calls under way on them, either way, now lost.
    pub calls: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_time_the_connections_dont_know_of_is_sleep() {
        let before = Clocks::now();
        let look = |wall, awake| Clocks { wall: before.wall + wall, awake: before.awake + awake }.look(before);
        let (moment, minute, night) = (Duration::from_secs(2), Duration::from_mins(1), Duration::from_hours(8));
        assert_eq!(look(LOOK_EVERY + moment, LOOK_EVERY + moment), Look::OnTime, "a little late");
        assert_eq!(look(LOOK_EVERY + night, LOOK_EVERY), Look::Woke(night));
        assert_eq!(look(minute, minute), Look::Late, "too busy for a minute");
        assert_eq!(look(night, night), Look::Late, "a night on Windows, where both run on");
        let set_back = Clocks { wall: before.wall - night, awake: before.awake + LOOK_EVERY };
        assert_eq!(set_back.look(before), Look::OnTime, "the wall clock was set back");
    }
}
