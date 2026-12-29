//! A mode picked while a turn runs. Codex changes one thing of a running turn: who reviews its approvals
//! (`turn/settings/update`, experimental, from 0.170), which is all that Default and Auto review differ in. Its next step
//! takes the new reviewer; the step under way keeps the one it began with, and so may a subagent. Codex says neither
//! when a step begins nor who reviews it, so a turn switched to asking the user is said to do so only once it ended.

use super::Session;
use crate::acp::MODE_NEXT_TURN;
use crate::native::codex::config::{ASKS_USER, Preset};
use crate::native::serve::RpcError;
use serde_json::json;

impl Session {
    /// Puts the running turn in `mode` where Codex can. An error of kind [`MODE_NEXT_TURN`] when it is surely in it only
    /// at the next turn.
    pub(super) async fn set_mode_mid_turn(&self, mode: &str) -> Result<(), RpcError> {
        let next_turn = |why: &str| RpcError::kind(MODE_NEXT_TURN, format!("the running turn keeps its mode: {why}"));
        let from = self.config.lock().await.mode;
        let Some((from, to)) = from.zip(Preset::by_id(mode)).filter(|(from, to)| from.differs_in_reviewer_only(*to))
        else {
            return Err(next_turn("Codex changes only who reviews its approvals"));
        };
        let Some(turn) = self.turn.lock().await.clone() else { return Err(next_turn("it is starting")) };
        let update = json!({"threadId": self.id, "turnId": turn, "approvalsReviewer": to.reviewer});
        match self.acp.request("turn/settings/update", update).await {
            Ok(answer) if answer["status"] == "applied" => {}
            Ok(_) => return Err(next_turn("it has ended")),
            Err(e) => {
                tracing::debug!(target: "agent", error = format!("{e:#}"), "changing the running turn's reviewer");
                return Err(next_turn("this Codex can't change it"));
            }
        }
        if from.reviewer != to.reviewer && to.reviewer == ASKS_USER {
            return Err(next_turn("the step under way is still reviewed by Codex"));
        }
        self.enter_mode(mode).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_default_and_auto_review_differ_in_the_reviewer_alone() {
        let preset = |id: &str| Preset::by_id(id).expect("a preset");
        let ids = ["read-only", "workspace", "agent", "agent-full-access"];
        let pairs = ids.iter().flat_map(|a| ids.iter().map(move |b| (*a, *b))).filter(|(a, b)| a != b);
        let alone: Vec<_> = pairs.filter(|(a, b)| preset(a).differs_in_reviewer_only(preset(b))).collect();
        assert_eq!(alone, [("workspace", "agent"), ("agent", "workspace")]);
    }
}
