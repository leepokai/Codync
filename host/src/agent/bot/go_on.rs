//! A running turn stopped to go on: in the permission mode the user just picked (`apply_mode`), or because its agent
//! said nothing for long (`silence`). The stop goes to the agent as a Stop does, but the turn stays open in the chat, and
//! so does a thread's task.

use super::{Actor, Done, NoticeStyle};
use crate::agent::fallback::carry::Cut;
use crate::agent::fallback::reason;
use crate::analytics::ModeApplied;
use crate::prompt::{NoteKind, note};
use codync_agent::acp::StopReason;
use tokio::sync::mpsc;

/// Told to an agent whose turn was stopped to go on in another mode.
// interface-text-ok: the agent reads it
const NEW_MODE_PROMPT: &str = "The user changed the permission mode you work in, and your turn was stopped so that it applies now. They didn't ask you to stop working: continue exactly where you left off and finish what you were doing. A step the stop interrupted may be half done, so check it before you do it again, and don't repeat what already completed.";
/// Told to an agent that was started again because it had said nothing for long.
// interface-text-ok: the agent reads it
const STARTED_AGAIN_PROMPT: &str = "Nothing had come from you for a long time, so the user had you started again. They didn't ask you to stop working: continue exactly where you left off and finish what you were doing. A step that was running may be half done, so check it before you do it again, and don't repeat what already completed.";

/// Said when the agent couldn't go on in another mode.
const NOT_IN_MODE: &str = "The agent couldn't pick its session up again to go on in the new permissions, so it stopped here. Send a message to go on.";
/// Said when the agent, started again, lost the session of a turn that has no messages to give a new one.
const NOT_AGAIN: &str =
    "The agent couldn't pick its session up again after it was started again. Send a message to go on.";

/// The session a turn was to go on in didn't open again: its agent has a new one, which knows nothing of the turn.
#[derive(Debug)]
pub(super) struct SessionLost;

impl std::fmt::Display for SessionLost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the turn's session didn't open again")
    }
}

impl std::error::Error for SessionLost {}

/// What a turn is stopped for that goes on after the stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StoppedTo {
    /// To work in the mode the user picked.
    ApplyMode,
    /// To start its silent agent again.
    StartAgain,
    /// To go on with the bot's next agent, as this one is silent.
    MoveOn,
}

impl Actor {
    /// Whether the running turn is being stopped, by the user or a rewind, and not to go on ([`StoppedTo`]).
    pub(super) fn is_stopped(&self) -> bool {
        (self.stop_requested || self.cancel_deadline.is_some()) && self.stopped_to.is_none()
    }

    /// Has the agent end the running turn, which then goes on ([`Self::ends_as`]). `activity`: what the chat shows
    /// meanwhile.
    pub(super) async fn stop_to(&mut self, what: StoppedTo, activity: &str) {
        self.stopped_to = Some(what);
        self.stop_requested = true;
        self.set_activity(activity);
        // Its mark stays: a host that ends meanwhile leaves the turn to the next one, which goes on with it.
        self.wind_down().await;
    }

    /// The running turn ended with `done`, having said `text` last: how it ends, or `None` once it goes on, as it was
    /// stopped to.
    pub(super) async fn ends_as(
        &mut self,
        done: Done,
        text: &str,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) -> Option<Done> {
        let Some(to) = self.stopped_to.take() else { return Some(done) };
        let over = self.ended_by_itself(to, &done);
        if over || to == StoppedTo::MoveOn {
            self.stop_requested = false;
            self.cancel_deadline = None;
        }
        if over {
            if to == StoppedTo::ApplyMode {
                self.report_applied(ModeApplied::Ended);
            }
            return Some(done);
        }
        match to {
            StoppedTo::ApplyMode => self.go_on_in_mode(text, done_tx).await,
            StoppedTo::StartAgain => self.start_again(text, done_tx).await,
            // It fails, which moves it on (`fall_back`).
            StoppedTo::MoveOn => return Some(Err(super::WentSilent.into())),
        }
        None
    }

    /// Whether the turn that was being stopped had ended before the stop reached its agent, so it ends as any turn does.
    /// So does one stopped for a mode that failed in a way the fallback chain answers; from a silent agent an error is
    /// the stop's own.
    fn ended_by_itself(&self, to: StoppedTo, done: &Done) -> bool {
        self.turn.is_none()
            || self.routine_timed_out
            || match done {
                Ok(result) => StopReason::of(result) != StopReason::Cancelled,
                Err(error) => to == StoppedTo::ApplyMode && reason::of(error).is_some(),
            }
    }

    /// Whether the agent did nothing with the turn's message, having said `text` last: it can go out again as it was.
    pub(super) fn untouched(&self, text: &str) -> bool {
        text.is_empty()
            && self.tools.is_empty()
            && self.last_text.is_none()
            && self.sent.is_empty()
            && !self.joined
            // Stopped before to go on, the turn worked on its message then.
            && self.relay.goes_on.is_none()
    }

    /// The turn goes on in its session where it stopped, as the same turn: its number, its messages and when it began.
    /// `cut`: why it stopped. Where its agent, started again, lost that session, the new one gets the turn's messages with
    /// what was done. Whether it goes on.
    pub(super) async fn go_on(&mut self, cut: Cut, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        let lane = self.lane.clone();
        let (turn_text, turn_all_entries) = (self.turn_text.take(), std::mem::take(&mut self.turn_all_entries));
        let turn_call = self.turn_call.take();
        let was = self.hub.runtime(&self.cfg.id);
        let cut_off = self.kept_turn();
        let before = self.stopped_attempt(cut);
        self.close_attempt(true);
        self.goes_on = self.turn.map(|turn| (turn, cut));
        let prompt = match cut {
            Cut::NewMode => note(NoteKind::NewMode, NEW_MODE_PROMPT),
            Cut::Failed(_) | Cut::Broke => note(NoteKind::StartedAgain, STARTED_AGAIN_PROMPT),
        };
        let started = self.start_turn(lane.clone(), &[], &prompt, true, done_tx).await;
        if started.is_ok() && self.turn.is_none() {
            return false;
        }
        self.relay_restored(&lane, cut_off);
        self.relay.goes_on = Some(cut);
        // For an agent or a new session that takes the turn over: the one it was in has it.
        self.relay.note_stopped(before);
        self.turn_text = turn_text;
        self.turn_all_entries = turn_all_entries;
        self.turn_call = turn_call;
        // Before a start error ends the turn, which reads them.
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.started_at = was.started_at;
            r.message = was.message;
        });
        let Err(error) = started else { return true };
        if error.is::<SessionLost>() && self.resend_attempt(done_tx).await {
            return true;
        }
        self.start_error(error, done_tx).await;
        false
    }

    /// Says in the chat that the turn stopped for `cut` couldn't go on, as its new session knows nothing of it.
    pub(super) fn tell_lost(&self, cut: Cut) {
        let lost = match cut {
            Cut::NewMode => NOT_IN_MODE.to_owned(),
            Cut::Failed(_) => NOT_AGAIN.to_owned(),
            Cut::Broke => super::Broke.to_string(),
        };
        self.notice(&lost, NoticeStyle::Error);
    }
}
