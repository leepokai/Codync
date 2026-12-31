//! *Stop and apply now*: a mode the user picked that the running turn couldn't take (`modes::waits`) is put in effect by
//! stopping the turn and going on with the same work in it (`go_on`), with no message of the user's.

use super::go_on::StoppedTo;
use super::{Actor, Done};
use crate::agent::fallback::carry::Cut;
use crate::analytics::{ModeApplied, mode_applied_now};
use tokio::sync::mpsc;

impl Actor {
    /// Stops the running turn to go on in the bot's mode ([`Self::go_on_in_mode`]), when that mode waits for the next
    /// turn. A turn already being stopped ends as it was asked to, and a compaction runs nothing a mode is about.
    pub(super) async fn apply_mode_now(&mut self) {
        let waits = self.turn.is_some() && self.hub.runtime(&self.cfg.id).mode_waits.is_some();
        if !waits || self.stop_requested || self.compacting.is_some() {
            return;
        }
        self.stop_to(StoppedTo::ApplyMode, "Stopping to apply the new permissions…").await;
    }

    /// The turn [`Self::apply_mode_now`] stopped, having said `text` last, goes on in the bot's mode.
    pub(super) async fn go_on_in_mode(&mut self, text: &str, done_tx: &mpsc::UnboundedSender<Done>) {
        if let Some(conn) = self.conn.as_mut() {
            conn.stopped_last = true;
        }
        let untouched = self.untouched(text);
        // What joined the turn and the agent never got to waits as its own message again.
        self.requeue_unheard();
        let went = if untouched && self.resend_attempt(done_tx).await {
            ModeApplied::Resent
        } else if self.mode_is_fixed() && self.hand_to_new_session(Cut::NewMode, done_tx).await {
            ModeApplied::HandedOver
        } else if self.go_on(Cut::NewMode, done_tx).await {
            ModeApplied::Continued
        } else {
            ModeApplied::Failed
        };
        self.report_applied(went);
    }

    pub(super) fn report_applied(&self, went: ModeApplied) {
        mode_applied_now(&self.hub, &self.cfg.backend, self.cfg.chat_kind(), went);
    }
}
