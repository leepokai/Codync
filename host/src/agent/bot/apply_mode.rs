//! *Stop and apply now*: a mode the user picked that the running turn couldn't take (`modes::waits`) is put in effect by
//! stopping the turn and going on with the same work in it, with no message of the user's. The stop goes to the agent as
//! a Stop does, but the turn stays open in the chat, and so does a thread's task.

use super::{Actor, Done};
use crate::analytics::{ModeApplied, mode_applied_now};
use crate::prompt::{NoteKind, note};
use codync_agent::acp::StopReason;
use tokio::sync::mpsc;

/// Told to an agent whose turn was stopped to go on in another mode.
// interface-text-ok: the agent reads it
const NEW_MODE_PROMPT: &str = "The user changed the permission mode you work in, and your turn was stopped so that it applies now. They didn't ask you to stop working: continue exactly where you left off and finish what you were doing. A step the stop interrupted may be half done, so check it before you do it again, and don't repeat what already completed.";

/// Said when the agent couldn't go on.
const LOST: &str = "The agent couldn't pick its session up again to go on in the new permissions, so it stopped here. Send a message to go on.";

impl Actor {
    /// Stops the running turn to go on in the bot's mode ([`Self::go_on_in_mode`]), when that mode waits for the next
    /// turn. A turn already being stopped ends as it was asked to, and a compaction runs nothing a mode is about.
    pub(super) async fn apply_mode_now(&mut self) {
        let waits = self.turn.is_some() && self.hub.runtime(&self.cfg.id).mode_waits.is_some();
        if !waits || self.stop_requested || self.compacting.is_some() {
            return;
        }
        self.stopped_for_mode = true;
        self.stop_requested = true;
        self.set_activity("Stopping to apply the new permissions…");
        // Its mark stays: a host that ends meanwhile leaves the turn to the next one, which goes on in the new mode.
        self.wind_down().await;
    }

    /// The turn [`Self::apply_mode_now`] stopped ended with `done`, having said `text` last: it goes on in the bot's
    /// mode. Not when it had ended by itself before the stop reached it, or failed in a way the fallback chain answers:
    /// it ends as any turn does then. Whether it goes on.
    pub(super) async fn go_on_in_mode(
        &mut self,
        done: &Done,
        text: &str,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) -> bool {
        let over = match done {
            Ok(result) => StopReason::of(result) != StopReason::Cancelled,
            Err(error) => crate::agent::fallback::reason::of(error).is_some(),
        };
        if over || self.turn.is_none() || self.routine_timed_out {
            self.stop_requested = false;
            self.cancel_deadline = None;
            self.report_applied(ModeApplied::Ended);
            return false;
        }
        if let Some(conn) = self.conn.as_mut() {
            conn.stopped_last = true;
        }
        let untouched = text.is_empty()
            && self.tools.is_empty()
            && self.last_text.is_none()
            && self.sent.is_empty()
            && !self.joined
            // Stopped for a mode before, the turn worked on its message then.
            && !self.relay.goes_on;
        // What joined the turn and the agent never got to waits as its own message again.
        self.requeue_unheard();
        if untouched && self.resend_attempt(done_tx).await {
            self.report_applied(ModeApplied::Resent);
            return true;
        }
        if self.mode_is_fixed() && self.hand_to_new_session(done_tx).await {
            self.report_applied(ModeApplied::HandedOver);
            return true;
        }
        let went = self.go_on(done_tx).await;
        self.report_applied(went);
        true
    }

    /// The turn goes on in its session where it stopped, as the same turn: its number, its messages and when it began.
    pub(super) async fn go_on(&mut self, done_tx: &mpsc::UnboundedSender<Done>) -> ModeApplied {
        let lane = self.lane.clone();
        let (turn_text, turn_all_entries) = (self.turn_text.take(), std::mem::take(&mut self.turn_all_entries));
        let turn_call = self.turn_call.take();
        let was = self.hub.runtime(&self.cfg.id);
        let cut_off = self.kept_turn();
        let before = self.stopped_for_new_mode();
        self.close_attempt(true);
        self.goes_on = self.turn;
        let started =
            self.start_turn(lane.clone(), &[], &note(NoteKind::NewMode, NEW_MODE_PROMPT), true, done_tx).await;
        if started.is_ok() && self.turn.is_none() {
            return ModeApplied::Failed;
        }
        self.relay_restored(&lane, cut_off);
        self.relay.goes_on = true;
        // For an agent that takes the turn over later: this one's session has it.
        self.relay.note_stopped(before);
        self.turn_text = turn_text;
        self.turn_all_entries = turn_all_entries;
        self.turn_call = turn_call;
        // Before a start error ends the turn, which reads them.
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.started_at = was.started_at;
            r.message = was.message;
        });
        let Err(error) = started else { return ModeApplied::Continued };
        self.start_error(error, done_tx).await;
        ModeApplied::Failed
    }

    /// Says in the chat that the turn couldn't go on, as its new session knows nothing of it.
    pub(super) fn tell_lost(&self) {
        self.notice(LOST, super::NoticeStyle::Error);
    }

    fn report_applied(&self, went: ModeApplied) {
        mode_applied_now(&self.hub, &self.cfg.backend, self.cfg.chat_kind(), went);
    }
}
