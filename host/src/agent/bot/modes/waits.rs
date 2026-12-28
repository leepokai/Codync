//! A mode the user picks while a turn runs: the turn takes it now where its agent can, and where it can't, the bot says
//! which mode the turn still works in until the next one (`Runtime::mode_waits`), so no client shows a mode that isn't
//! in effect. *Stop and apply now* (`apply_mode`) is the way not to wait.

use super::{Pick, pick, turbo_process_wanted};
use crate::agent::fallback::carry::Change;
use crate::analytics::{ApprovalsStage, MidTurn, approvals_sync_failed, mode_switched_in_turn};
use crate::hub::TurnMode;
use crate::store::BotConfig;
use codync_agent::modes::{ASK, BYPASS, Modes, Switch};
use codync_network::Access;
use std::time::Duration;

use super::super::Actor;

/// How long a running turn's switch to a mode the user just picked may hold the actor ([`Actor::mode_changed`]).
pub(in crate::agent::bot) const MID_TURN_SWITCH: Duration = Duration::from_secs(10);

/// Where the bot's mode would have a running session work.
#[derive(Debug, PartialEq, Eq)]
enum Aim {
    /// Where it works already.
    Same,
    /// In this mode of the agent's.
    Mode(String),
    /// Nowhere it can go by itself: only a new process, or no turn at all, fits the bot's mode.
    NextTurn,
}

/// Where `cfg`'s mode would have a session listing `modes` work under ceiling `access`. `flagged`: its process carries
/// Antigravity's Turbo flag, which nothing takes back; `restarts`: the next turn's process will carry it.
fn aim(cfg: &BotConfig, access: Access, flagged: bool, restarts: bool, modes: Option<&Modes>) -> Aim {
    let mode = match pick(cfg, access, flagged, modes) {
        Pick::Turbo => return Aim::Same,
        _ if flagged => return Aim::NextTurn,
        Pick::Own { turbo_unflagged: true, .. } if restarts => return Aim::NextTurn,
        Pick::Own { switch: Switch::Stay, .. } => return Aim::Same,
        Pick::Under(mode) | Pick::Own { switch: Switch::To(mode) | Switch::StandIn(mode), .. } => mode,
        Pick::TurboRefused | Pick::NoneCareful | Pick::Own { switch: Switch::Missing, .. } => return Aim::NextTurn,
    };
    let current = modes.and_then(|m| m.current.as_deref());
    if current == Some(mode.id.as_str()) { Aim::Same } else { Aim::Mode(mode.id.clone()) }
}

/// The mode a session listing `modes` works in. `maybe`: the one a switch the agent never answered may have put it in,
/// said where it is the freer.
fn works_in(flagged: bool, modes: Option<&Modes>, maybe: Option<&str>) -> TurnMode {
    if flagged {
        return TurnMode { id: BYPASS.into(), name: codync_agent::turbo::NAME.into() };
    }
    let mode = modes.and_then(|m| maybe.and_then(|id| m.freer_than_current(id)).or_else(|| m.current_mode()));
    // An agent that lists none asks as its own setup says.
    mode.map_or_else(|| TurnMode { id: ASK.into(), name: "Ask me".into() }, |m| TurnMode { id: m.id, name: m.name })
}

impl Actor {
    /// Whether `session` (the turn's own, when none is named) was put in the bot's mode since the user last picked one.
    pub(in crate::agent::bot) fn mode_is_set(&self, session: Option<&str>) -> bool {
        let session = session.or(self.turn_session.as_deref());
        self.conn.as_ref().zip(session).is_none_or(|(conn, sid)| conn.mode_set.contains(sid))
    }

    /// The user picked another mode: the running turn's session switches now, so what the turn still does is asked
    /// about as the new mode says, and every other live session before its next turn. Not on an agent whose running
    /// turn keeps its mode whatever it answers ([`codync_agent::modes::reaches_running_turn`]), nor across Turbo's
    /// launch flag. A switch that didn't reach the turn (also one that fails, or that the agent doesn't answer within
    /// [`MID_TURN_SWITCH`]: the actor, Stop and the turn's cards included, waits on it no longer) waits for the next
    /// turn, and the bot says so.
    pub(in crate::agent::bot) async fn mode_changed(&mut self) {
        let Some(conn) = self.conn.as_mut() else { return };
        conn.mode_set.clear();
        let Some(sid) = self.turn_session.clone().filter(|_| self.turn.is_some()) else { return };
        let Some(aimed) = self.aimed(&sid) else { return };
        let reaches = codync_agent::modes::reaches_running_turn(&self.cfg.backend);
        if aimed == Aim::Same && reaches && self.hub.runtime(&self.cfg.id).mode_waits.is_some() {
            self.keep_mode(&sid).await;
        }
        let went = if aimed == Aim::NextTurn || (aimed != Aim::Same && !reaches) {
            MidTurn::NextTurn
        } else {
            match tokio::time::timeout(MID_TURN_SWITCH, self.sync_mode(&sid)).await {
                Ok(Ok(())) => MidTurn::Reached,
                Ok(Err(error)) if codync_agent::acp::takes_mode_next_turn(&error) => MidTurn::NextTurn,
                Ok(Err(error)) => {
                    tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't switch the running turn's mode");
                    MidTurn::Failed
                }
                Err(_) => {
                    tracing::warn!(bot = %self.cfg.id, "the agent didn't answer the running turn's switch of mode");
                    MidTurn::Unanswered
                }
            }
        };
        if matches!(went, MidTurn::Failed | MidTurn::Unanswered) {
            approvals_sync_failed(&self.hub, ApprovalsStage::Switch);
        }
        if aimed != Aim::Same {
            mode_switched_in_turn(&self.hub, &self.cfg.backend, went);
        }
        // An agent that didn't answer may work in either mode: the freer one is said.
        let maybe = match (went, aimed) {
            (MidTurn::Unanswered, Aim::Mode(id)) => Some(id),
            _ => None,
        };
        self.note_mode_waits(maybe.as_deref());
    }

    /// The user picked the mode the running turn works in while another waited: the agent is asked for it again, since
    /// the one that waited may be on its way into the turn (Codex's Default, in effect steps after it is asked for).
    async fn keep_mode(&mut self, sid: &str) {
        let Some(conn) = self.conn.as_ref().filter(|conn| !conn.turbo) else { return };
        let Some(modes) = conn.modes.get(sid) else { return };
        let Some(id) = modes.current.clone() else { return };
        let (method, params) = super::mode_request(sid, modes.config_id.as_deref(), &id);
        match tokio::time::timeout(MID_TURN_SWITCH, self.session_request(method, params)).await {
            Ok(Ok(_)) => {}
            // The turn never left the mode: there was nothing to call off.
            Ok(Err(error)) if codync_agent::acp::takes_mode_next_turn(&error) => {}
            Ok(Err(error)) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep the running turn's mode");
                approvals_sync_failed(&self.hub, ApprovalsStage::Switch);
            }
            Err(_) => {
                tracing::warn!(bot = %self.cfg.id, "the agent didn't answer that the running turn keeps its mode");
                approvals_sync_failed(&self.hub, ApprovalsStage::Switch);
            }
        }
    }

    /// Whether the turn's session works in its mode for good ([`codync_agent::modes::fixed_at_first_prompt`]).
    pub(in crate::agent::bot) fn mode_is_fixed(&self) -> bool {
        !self.session_fresh && codync_agent::modes::fixed_at_first_prompt(&self.cfg.backend)
    }

    /// Before a turn: lets its session go when that one works for good in another mode than the turn is to work in, so
    /// the turn opens a new one, which hears the chat so far. A compaction stays: it runs nothing a mode is about.
    /// Whether it was let go.
    pub(in crate::agent::bot) fn leave_fixed_mode(&mut self) -> bool {
        let Some(sid) = self.turn_session.clone().filter(|_| self.mode_is_fixed() && self.compacting.is_none()) else {
            return false;
        };
        if !matches!(self.aimed(&sid), Some(Aim::Mode(_))) {
            return false;
        }
        let slot = self.slot();
        if slot.is_none() {
            self.changed_in_place(Change::Mode);
        }
        self.set_session(slot.as_deref(), None);
        true
    }

    /// Where the bot's mode would have session `sid` work now.
    fn aimed(&self, sid: &str) -> Option<Aim> {
        let conn = self.conn.as_ref()?;
        let access = self.hub.ceilings.access(&self.cfg.id);
        let restarts = turbo_process_wanted(&self.cfg, &self.hub, false);
        Some(aim(&self.cfg, access, conn.turbo, restarts, conn.modes.get(sid)))
    }

    /// Says in the bot's runtime which mode the running turn works in while the bot's own waits for the next one, or
    /// that nothing waits. `maybe`: the mode a switch the agent never answered may have put it in.
    pub(in crate::agent::bot) fn note_mode_waits(&self, maybe: Option<&str>) {
        let turn = self.turn_session.as_deref().filter(|_| self.turn.is_some());
        let waits = turn.zip(self.conn.as_ref()).and_then(|(sid, conn)| {
            let modes = conn.modes.get(sid);
            (self.aimed(sid)? != Aim::Same).then(|| works_in(conn.turbo, modes, maybe))
        });
        self.hub.set_runtime(&self.cfg.id, |r| r.mode_waits = waits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn bot(backend: &str, mode: &str) -> BotConfig {
        serde_json::from_value(json!({"id": "a", "name": "A", "backend": backend, "cwd": "/tmp", "mode": mode}))
            .expect("a bot")
    }

    fn listed(backend: &str, ids: &[&str], current: &str) -> Modes {
        let list: Vec<Value> = ids.iter().map(|id| json!({"id": id, "name": id})).collect();
        let session = json!({"modes": {"currentModeId": current, "availableModes": list}});
        Modes::from_session(&session, backend).expect("modes")
    }

    fn mode(id: &str) -> Aim {
        Aim::Mode(id.into())
    }

    #[test]
    fn a_pick_of_another_mode_is_aimed_at_and_the_one_it_works_in_is_not() {
        let modes = listed("claude", &["default", "auto", BYPASS], "default");
        let aim = |picked, access| aim(&bot("claude", picked), access, false, false, Some(&modes));
        assert_eq!(aim("auto", Access::Allow), mode("auto"));
        assert_eq!(aim("default", Access::Allow), Aim::Same);
        assert_eq!(aim(BYPASS, Access::Ask), Aim::Same, "a ceiling holds the turn where it is, whatever is picked");
        assert_eq!(aim("another-agents", Access::Allow), Aim::NextTurn, "the next turn doesn't start");
    }

    #[test]
    fn turbo_is_crossed_only_by_the_next_turn() {
        let modes = listed("antigravity", &["default", "auto"], "default");
        let aim = |picked, access, flagged, restarts| {
            aim(&bot("antigravity", picked), access, flagged, restarts, Some(&modes))
        };
        assert_eq!(aim(BYPASS, Access::Allow, true, true), Aim::Same);
        // Its flag stays on the process, whatever its session answers.
        assert_eq!(aim("default", Access::Allow, true, false), Aim::NextTurn);
        assert_eq!(aim("auto", Access::Allow, true, false), Aim::NextTurn);
        assert_eq!(works_in(true, Some(&modes), None).id, BYPASS, "the freer one is said");
        assert_eq!(aim(BYPASS, Access::Allow, false, true), Aim::NextTurn);
        assert_eq!(works_in(false, Some(&modes), None).id, "default");
        // No official CLI to carry the flag: its stand-in, which the running turn can take.
        assert_eq!(aim(BYPASS, Access::Allow, false, false), mode("auto"));
    }

    #[test]
    fn a_session_says_the_mode_it_works_in_as_clients_list_it() {
        let codex = listed("codex", &["read-only", "workspace", "custom"], "custom");
        assert_eq!(works_in(false, Some(&codex), None).id, "custom", "one the catalog doesn't offer, by its own id");
        assert_eq!(works_in(false, None, None).id, ASK);
        // One that never answered a switch may work in either: the freer is said.
        assert_eq!(works_in(false, Some(&codex), Some("read-only")).id, "custom");
        let asking = listed("codex", &["read-only", "workspace"], "read-only");
        assert_eq!(works_in(false, Some(&asking), Some("workspace")).id, "workspace");
    }
}
