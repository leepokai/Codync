//! Whether the relay is still there. A connection that died while the computer slept or changed networks looks open
//! until something is sent and nothing comes back, so every ping must be answered in time, and waking up asks at once.

use std::time::Duration;
use tokio::time::Instant;

/// How often it is looked at: how late a sleep or a missing answer is noticed.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
/// How long the relay has to answer a ping, which it does without waking up.
pub(super) const ANSWER: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Look {
    Fine,
    /// The computer slept since the last look.
    Woke,
    /// The relay didn't answer; `woke`: the ping sent on waking up.
    Dead {
        woke: bool,
    },
}

pub(super) struct Pulse {
    /// The last look, by the wall clock (ms), which goes on while the computer sleeps.
    looked: i64,
    /// When the oldest unanswered ping has waited long enough.
    answer_by: Option<Instant>,
    woke: bool,
}

impl Pulse {
    pub(super) fn new(wall: i64) -> Self {
        Self { looked: wall, answer_by: None, woke: false }
    }

    /// Anything the relay sends answers.
    pub(super) fn heard(&mut self) {
        self.answer_by = None;
        self.woke = false;
    }

    pub(super) fn pinged(&mut self, now: Instant) {
        self.answer_by.get_or_insert(now + ANSWER);
    }

    /// A look at wall time `wall` (ms). Waking up lets go of what went unanswered: the answer had no chance.
    pub(super) fn look(&mut self, wall: i64, now: Instant) -> Look {
        let slept = crate::watchdog::slept(self.looked, wall, LOOK_EVERY);
        self.looked = wall;
        if slept {
            self.answer_by = None;
            self.woke = true;
            return Look::Woke;
        }
        if self.answer_by.is_some_and(|by| now >= by) { Look::Dead { woke: self.woke } } else { Look::Fine }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NIGHT: i64 = 8 * 60 * 60 * 1000;

    #[test]
    fn a_ping_must_be_answered_in_time() {
        let (mut pulse, start) = (Pulse::new(0), Instant::now());
        assert_eq!(pulse.look(0, start), Look::Fine, "nothing asked");
        pulse.pinged(start);
        pulse.pinged(start + ANSWER / 2);
        assert_eq!(pulse.look(0, start + ANSWER / 2), Look::Fine);
        assert_eq!(pulse.look(0, start + ANSWER), Look::Dead { woke: false }, "a second ping doesn't buy time");
        pulse.heard();
        assert_eq!(pulse.look(0, start + ANSWER), Look::Fine);
    }

    #[test]
    fn waking_up_asks_again_and_gives_the_answer_its_whole_time() {
        let (mut pulse, start) = (Pulse::new(0), Instant::now());
        pulse.pinged(start);
        let woke = start + ANSWER * 2;
        assert_eq!(pulse.look(NIGHT, woke), Look::Woke, "what the sleep left unanswered isn't a dead relay");
        pulse.pinged(woke);
        assert_eq!(pulse.look(NIGHT, woke), Look::Fine);
        assert_eq!(pulse.look(NIGHT, woke + ANSWER), Look::Dead { woke: true });
        pulse.heard();
        pulse.pinged(woke + ANSWER);
        assert_eq!(pulse.look(NIGHT, woke + ANSWER * 2), Look::Dead { woke: false }, "answered since the sleep");
    }
}
