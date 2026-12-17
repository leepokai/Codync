//! Pause transitions and the admission points a pause has to close.
//!
//! A bot's `paused` flag is saved in its config, but saving it is not enough: routine triggers, another bot's request
//! and a turn's first prompt can all be inside setup when the user pauses. This gate gives every pause/resume one
//! ordered transaction, and makes the prompt write wait for that transaction while an admitted prompt lets the
//! transition wait for the write it already accepted. In-memory by design: a request or a mailbox command does not
//! outlive the host process.

use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex, MutexGuard};

use crate::LockExt;
use std::time::{Duration, Instant};

/// A pipe that stays full must not hold its bot's actor or pause transaction forever.
pub const PROMPT_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Pause {
    /// One update at a time, held from the config's pause flag through its effects.
    transition: Mutex<()>,
    state: Mutex<State>,
    wake: Condvar,
    /// A pause that stopped saving: a prompt waiting for its outcome wakes here and reads the gate.
    resolved: tokio::sync::Notify,
}

#[derive(Default)]
struct State {
    /// Bots whose pause transaction has closed admission.
    blocked: HashSet<String>,
    /// Bots whose pause is still saving: admission is closed, but the flag isn't stored yet and a refused
    /// save reopens the gate, so this is not yet a pause the bot has.
    pending: HashSet<String>,
    /// How many pauses each bot has committed. A request made before one is refused even after a resume.
    epochs: HashMap<String, u64>,
    /// Prompt writes admitted before a pause: the transition waits for them to reach the agent.
    writing: HashMap<String, usize>,
}

impl State {
    fn record_pause(&mut self, bot: &str) {
        *self.epochs.entry(bot.to_owned()).or_default() += 1;
    }
}

/// Admission closed for a pending save. A refused save restores the gate while the transition is still held.
pub(super) struct PendingPause<'a> {
    pause: &'a Pause,
    bot: &'a str,
    reopen: bool,
}

impl PendingPause<'_> {
    /// The save landed: the bot has this pause. `Drop` ends the transaction either way, so the pending mark
    /// and the waiters' wake are its. The mark goes in the same lock as the record, so no reader sees the bot
    /// closed but not yet paused.
    pub(super) fn commit(mut self) {
        {
            let mut state = self.pause.state.locked();
            state.pending.remove(self.bot);
            state.record_pause(self.bot);
        }
        self.reopen = false;
    }
}

impl Drop for PendingPause<'_> {
    /// Ends the transaction: committed, or refused by its save, which opens admission again. A prompt waiting
    /// on `Pause::settled` wakes here and reads the gate as it now is.
    fn drop(&mut self) {
        {
            let mut state = self.pause.state.locked();
            state.pending.remove(self.bot);
            if self.reopen {
                state.blocked.remove(self.bot);
            }
        }
        self.pause.resolved.notify_waiters();
    }
}

/// A single read of the committed epoch and the admission gate, which also closes during a pending save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generation {
    pub epoch: u64,
    pub blocked: bool,
}

/// A prompt write admitted before a pause. Dropped once the write has reached the agent (or failed).
pub struct Admission<'a> {
    pause: &'a Pause,
    bot: String,
}

impl Pause {
    /// The exclusive pause transaction. Hold it from the pause flag's save through every effect that must not
    /// interleave with a resume, and through routine work that must not slip between a pause and its cleanup.
    pub fn transition(&self) -> MutexGuard<'_, ()> {
        self.transition.locked()
    }

    /// Closes admission and records a pause already saved on creation or before startup.
    pub fn block(&self, bot: &str) {
        let mut state = self.state.locked();
        state.record_pause(bot);
        self.close_and_drain(bot, state);
    }

    pub(super) fn prepare_pause<'a>(&'a self, bot: &'a str) -> PendingPause<'a> {
        self.state.locked().pending.insert(bot.to_owned());
        let reopen = self.close_and_drain(bot, self.state.locked());
        PendingPause { pause: self, bot, reopen }
    }

    /// Returns whether this call closed an open gate. Admitted writers have the same deadline to reach the agent.
    fn close_and_drain(&self, bot: &str, mut state: MutexGuard<'_, State>) -> bool {
        let newly_closed = state.blocked.insert(bot.to_owned());
        let deadline = Instant::now() + PROMPT_WRITE_TIMEOUT;
        while state.writing.get(bot).is_some_and(|writing| *writing > 0) {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                tracing::error!(%bot, "a prompt write stayed admitted past its deadline; continuing the pause");
                break;
            }
            let (waiting, timeout) =
                self.wake.wait_timeout(state, remaining).unwrap_or_else(std::sync::PoisonError::into_inner);
            state = waiting;
            if timeout.timed_out() && state.writing.get(bot).is_some_and(|writing| *writing > 0) {
                tracing::error!(%bot, "a prompt write stayed admitted past its deadline; continuing the pause");
                break;
            }
        }
        newly_closed
    }

    /// Opens prompt writes again after a refused save or a resume's cleanup.
    pub fn unblock(&self, bot: &str) {
        self.state.locked().blocked.remove(bot);
    }

    /// Whether the transition for `bot` has closed its admission.
    pub fn blocked(&self, bot: &str) -> bool {
        self.state.locked().blocked.contains(bot)
    }

    /// The last committed pause generation for `bot`.
    pub fn epoch(&self, bot: &str) -> u64 {
        self.generation(bot).epoch
    }

    /// The generation and whether admission is closed, from one lock. A resume does not move the
    /// generation, so the two together are what a message or a notice has to remember: the epoch
    /// alone cannot tell "arrived during this pause" from "arrived after its resume".
    pub fn generation(&self, bot: &str) -> Generation {
        let state = self.state.locked();
        Generation { epoch: state.epochs.get(bot).copied().unwrap_or(0), blocked: state.blocked.contains(bot) }
    }

    /// [`Self::generation`] for a message's arrival, read once: `blocked` means a pause the bot *has*, not one whose
    /// save has only closed admission so far. A message that arrives during that save arrived before the pause it may
    /// become, so it is not refused as if it had reached a paused bot; one that arrives at a committed pause says so
    /// here, and one sent after the resume that follows still says so (a resume does not move the generation).
    pub fn arrival(&self, bot: &str) -> Generation {
        let state = self.state.locked();
        Generation {
            epoch: state.epochs.get(bot).copied().unwrap_or(0),
            blocked: state.blocked.contains(bot) && !state.pending.contains(bot),
        }
    }

    /// [`Self::generation`] for a message the last host left queued, handed to its bot again at startup: one that
    /// reached a paused bot was cancelled then, not left queued, so it arrived with admission open. It is not read
    /// against the pause this host reclosed before its actor ran (`Hub::start`), which would cancel it instead of
    /// holding it for the resume.
    pub fn restored(&self, bot: &str) -> Generation {
        Generation { epoch: self.epoch(bot), blocked: false }
    }

    /// Waits, up to the prompt-write deadline, for a pause that is still saving to commit or be refused.
    /// Admission is closed while it saves; a refused save reopens it and leaves the bot unpaused, so a turn
    /// must not be refused (or read as paused) for a pause the bot never got.
    pub async fn settled(&self, bot: &str) {
        let deadline = Instant::now() + PROMPT_WRITE_TIMEOUT;
        loop {
            let wait = self.resolved.notified();
            tokio::pin!(wait);
            wait.as_mut().enable();
            if !self.pending(bot) {
                return;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                tracing::error!(%bot, "a pause stayed unsaved past its deadline; admitting against the closed gate");
                return;
            }
            if tokio::time::timeout(left, wait).await.is_err() {
                return;
            }
        }
    }

    /// Whether a pause of `bot` is still saving (admission closed, flag not stored).
    fn pending(&self, bot: &str) -> bool {
        self.state.locked().pending.contains(bot)
    }

    /// Admits a prompt on the current committed epoch while the gate is open. A saved pause followed by a resume
    /// during setup still invalidates the prompt. The ticket makes a pause wait until the write reaches the agent.
    pub fn admit_prompt(&self, bot: &str, epoch: u64) -> Option<Admission<'_>> {
        let mut state = self.state.locked();
        if state.blocked.contains(bot) || state.epochs.get(bot).copied().unwrap_or(0) != epoch {
            return None;
        }
        *state.writing.entry(bot.to_owned()).or_default() += 1;
        Some(Admission { pause: self, bot: bot.to_owned() })
    }
}

impl Drop for Admission<'_> {
    fn drop(&mut self) {
        let mut state = self.pause.state.locked();
        if let Some(writing) = state.writing.get_mut(&self.bot) {
            *writing = writing.saturating_sub(1);
            if *writing == 0 {
                state.writing.remove(&self.bot);
            }
        }
        self.pause.wake.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn only_a_saved_pause_advances_the_generation() {
        let pause = Pause::default();
        let open = Generation { epoch: 0, blocked: false };
        let saving = pause.prepare_pause("bot");
        assert_eq!(pause.generation("bot"), Generation { blocked: true, ..open });
        drop(saving);
        assert_eq!(pause.generation("bot"), open);

        pause.prepare_pause("bot").commit();
        let saved = Generation { epoch: 1, blocked: true };
        assert_eq!(pause.generation("bot"), saved);
        drop(pause.prepare_pause("bot"));
        assert_eq!(pause.generation("bot"), saved, "discard preserves a previously closed gate");
        pause.unblock("bot");
        assert_eq!(pause.generation("bot"), Generation { blocked: false, ..saved });
        assert!(pause.admit_prompt("bot", 1).is_some());
    }

    #[test]
    fn a_pause_waits_for_an_admitted_prompt_and_closes_new_ones() {
        let pause = std::sync::Arc::new(Pause::default());
        let admitted = pause.admit_prompt("bot", pause.epoch("bot")).unwrap();
        let (done, waited) = mpsc::channel();
        let pausing = pause.clone();
        std::thread::spawn(move || {
            pausing.block("bot");
            done.send(()).unwrap();
        });
        assert!(waited.recv_timeout(Duration::from_millis(100)).is_err(), "the pause returned before the prompt write");
        assert!(
            pause.admit_prompt("bot", pause.epoch("bot")).is_none(),
            "a second prompt was admitted during the pause"
        );
        drop(admitted);
        waited.recv_timeout(Duration::from_secs(1)).expect("the pause finished after the prompt write");
        assert!(pause.blocked("bot"));
        pause.unblock("bot");
        assert!(pause.admit_prompt("bot", pause.epoch("bot")).is_some(), "a turn started after the resume is admitted");
        assert!(
            pause.admit_prompt("bot", 0).is_none(),
            "a turn whose setup began before the pause is not admitted after the resume"
        );
    }

    #[test]
    fn pause_and_resume_effects_cannot_interleave() {
        let pause = std::sync::Arc::new(Pause::default());
        let (started, running) = mpsc::channel();
        let (release, held) = mpsc::channel();
        let first = pause.clone();
        std::thread::spawn(move || {
            let _transition = first.transition();
            started.send(()).unwrap();
            held.recv().unwrap();
        });
        running.recv().unwrap();
        let (acquired, waiting) = mpsc::channel();
        let second = pause.clone();
        std::thread::spawn(move || {
            let _transition = second.transition();
            acquired.send(()).unwrap();
        });
        assert!(
            waiting.recv_timeout(Duration::from_millis(100)).is_err(),
            "a second pause/resume effect began while the first was still running"
        );
        release.send(()).unwrap();
        waiting.recv_timeout(Duration::from_secs(1)).expect("the second transition ran after the first");
    }

    /// A refused save reopens admission without advancing the generation, so a prompt waiting for it
    /// settles free to go.
    #[tokio::test]
    async fn a_refused_pause_settles_with_admission_open_again() {
        let pause = std::sync::Arc::new(Pause::default());
        let saving = pause.prepare_pause("bot");
        let waiter = tokio::spawn({
            let pause = pause.clone();
            async move { pause.settled("bot").await }
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!waiter.is_finished(), "a pause that was still saving settled early");
        drop(saving);
        tokio::time::timeout(Duration::from_secs(1), waiter).await.expect("a refused pause settles").unwrap();
        assert!(!pause.blocked("bot"));
        assert_eq!(pause.epoch("bot"), 0, "a refused save advanced the generation");
    }

    /// A committed pause settles with the gate still closed, so the prompt that waited is refused.
    #[tokio::test]
    async fn a_committed_pause_settles_with_admission_closed() {
        let pause = std::sync::Arc::new(Pause::default());
        let saving = pause.prepare_pause("bot");
        let waiter = tokio::spawn({
            let pause = pause.clone();
            async move { pause.settled("bot").await }
        });
        tokio::time::sleep(Duration::from_millis(30)).await;
        saving.commit();
        tokio::time::timeout(Duration::from_secs(1), waiter).await.expect("a committed pause settles").unwrap();
        assert!(pause.blocked("bot"));
        assert_eq!(pause.epoch("bot"), 1);
    }

    /// A message the last host left queued arrived with admission open, so the pause this host reclosed before its
    /// actor ran is not an arrival at a paused bot.
    #[test]
    fn a_message_left_queued_restores_as_arrived_with_admission_open() {
        let pause = Pause::default();
        pause.block("bot");
        let arrived = pause.restored("bot");
        assert!(!arrived.blocked, "a message left queued was restored as arriving at a paused bot");
        assert_eq!(arrived.epoch, pause.epoch("bot"), "the restored message was read against another generation");
        assert!(pause.admit_prompt("bot", arrived.epoch).is_none(), "the closed gate admitted the restored message");
    }

    #[test]
    fn a_pause_advances_the_generation_even_when_it_was_already_blocked() {
        let pause = Pause::default();
        assert_eq!(pause.epoch("bot"), 0);
        pause.block("bot");
        assert_eq!(pause.epoch("bot"), 1);
        pause.unblock("bot");
        pause.block("bot");
        assert_eq!(pause.epoch("bot"), 2);
    }
}
