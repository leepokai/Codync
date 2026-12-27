//! A mode picked while a turn runs. Codex changes one thing of a running turn: who reviews its approvals
//! (`turn/settings/update`, experimental, from 0.170), which is all that Default and Auto review differ in. Its next step
//! takes the new reviewer; the step under way keeps the old one, and so may a subagent. So the turn is in a mode where
//! the user is asked only once nothing of it can still be reviewed for them, and any other mode waits for the next turn.

use super::Session;
use crate::acp::MODE_NEXT_TURN;
use crate::native::codex::config::Preset;
use crate::native::serve::RpcError;
use serde_json::{Value, json};

/// What the running turn's reviewer hangs on. A step is one answer of the model's with the tools it calls.
#[derive(Default)]
pub(super) struct MidTurn {
    /// The model's answer in the step under way is complete, so the next one is a later step's.
    answered: bool,
    /// Another thread, a subagent's, worked during this turn.
    helped: bool,
    asking: Option<Asking>,
}

/// The turn was switched from a mode where Codex reviews to one where the user is asked.
struct Asking {
    from: &'static str,
    to: &'static str,
    /// How many more answers of the model's until one is surely of a step that took the new reviewer.
    answers: u8,
    in_effect: bool,
}

impl MidTurn {
    /// Codex took the switch from `from` to `to`: whether the turn is in `to` at once.
    fn switched(&mut self, from: Preset, to: Preset) -> bool {
        let stricter = from.reviewer != to.reviewer && to.reviewer == "user";
        let answers = if self.answered { 1 } else { 2 };
        self.asking = stricter.then_some(Asking { from: from.id, to: to.id, answers, in_effect: false });
        !stricter
    }

    /// Codex said `method` of the turn's `own` thread or another's, and `answered`: the thread's tokens grew. The mode
    /// the turn is in from now on, where that changes it.
    pub(super) fn saw(&mut self, method: &str, own: bool, answered: bool) -> Option<&'static str> {
        if !own {
            self.helped = true;
            // It may have begun with the reviewer the turn had.
            let asking = self.asking.as_mut().filter(|a| a.in_effect)?;
            asking.in_effect = false;
            return Some(asking.from);
        }
        if method == "item/started" {
            self.answered = false;
        }
        if !answered {
            return None;
        }
        self.answered = true;
        let asking = self.asking.as_mut()?;
        asking.answers = asking.answers.saturating_sub(1);
        if asking.answers > 0 || asking.in_effect || self.helped {
            return None;
        }
        asking.in_effect = true;
        Some(asking.to)
    }
}

impl Session {
    /// Puts the running turn in `mode` where Codex can; an error of kind [`MODE_NEXT_TURN`] when only the next turn
    /// will be, or this one later (`current_mode_update` says so then).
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
        if self.mid_turn.lock().await.switched(from, to) {
            return self.enter_mode(mode).await;
        }
        Err(next_turn("the step under way is still reviewed by Codex"))
    }

    /// Notes what Codex said for [`MidTurn`], and tells the client when it changes the turn's mode. `answered`: the
    /// thread's tokens grew.
    pub(super) async fn note_step(&self, line: &Value, answered: bool) {
        let own = line["params"]["threadId"].as_str().is_none_or(|thread| thread == self.id);
        let mode = self.mid_turn.lock().await.saw(line["method"].as_str().unwrap_or_default(), own, answered);
        if let Some(mode) = mode
            && let Err(e) = self.enter_mode(mode).await
        {
            tracing::warn!(target: "agent", error = e.message, "telling the client the turn's mode");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(id: &str) -> Preset {
        Preset::by_id(id).expect("a preset")
    }

    /// A turn in Auto review switched to Default after `before`: the mode it says it is in at each of `after`. `item`
    /// begins an item, `answer` ends the model's answer, `helper` is a subagent at work.
    fn told(before: &[&str], after: &[&str]) -> Vec<Option<&'static str>> {
        let mut turn = MidTurn::default();
        let mut saw = |turn: &mut MidTurn, what: &str| turn.saw("item/started", what != "helper", what == "answer");
        for what in before {
            saw(&mut turn, what);
        }
        assert!(!turn.switched(preset("agent"), preset("workspace")), "the step under way is still Codex's to review");
        after.iter().map(|what| saw(&mut turn, what)).collect()
    }

    #[test]
    fn asking_the_user_is_in_effect_once_a_later_step_answered() {
        assert_eq!(told(&["item", "answer"], &["item", "answer"]), [None, Some("workspace")], "a command ran");
        assert_eq!(
            told(&["item"], &["answer", "item", "answer"]),
            [None, None, Some("workspace")],
            "the model was still answering, so its first answer is of the old step"
        );
        assert_eq!(told(&[], &["answer", "answer", "answer"]), [None, Some("workspace"), None], "said once");
    }

    #[test]
    fn a_subagent_keeps_the_turn_from_being_said_to_ask() {
        assert_eq!(told(&["helper", "answer"], &["answer", "answer"]), [None, None]);
        assert_eq!(
            told(&["answer"], &["answer", "helper", "helper", "answer"]),
            [Some("workspace"), Some("agent"), None, None],
            "one that comes after takes it back"
        );
    }

    #[test]
    fn auto_review_is_in_effect_at_once_and_ends_a_switch_away_from_it() {
        let mut turn = MidTurn::default();
        assert!(turn.switched(preset("workspace"), preset("agent")));
        assert!(!turn.switched(preset("agent"), preset("workspace")));
        assert!(turn.switched(preset("agent"), preset("agent")), "picked back before it took");
        assert_eq!([(); 3].map(|()| turn.saw("", true, true)), [None; 3]);
    }

    #[test]
    fn only_default_and_auto_review_differ_in_the_reviewer_alone() {
        let ids = ["read-only", "workspace", "agent", "agent-full-access"];
        let pairs = ids.iter().flat_map(|a| ids.iter().map(move |b| (*a, *b))).filter(|(a, b)| a != b);
        let alone: Vec<_> = pairs.filter(|(a, b)| preset(a).differs_in_reviewer_only(preset(b))).collect();
        assert_eq!(alone, [("workspace", "agent"), ("agent", "workspace")]);
    }
}
