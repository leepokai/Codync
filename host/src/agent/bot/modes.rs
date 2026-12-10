//! Keeps each live session in the bot's mode (`BotConfig::mode`, see `codync_agent::modes`): set once per session,
//! again after the user picks another, a running turn's session at once (none: the mode the session opened in), and
//! again after the session is loaded again in the same process, which opens in the agent's own mode. The
//! agent may leave it during the session (Plan, once the plan is approved; Auto, on a model without it), and that
//! stands until the next session.
//! Asked for Auto, an agent without it keeps its own mode (one no freer than Auto) and Codync asks about whatever it
//! asks. An agent that lacks the bot's mode runs in its freest mode that is no freer than it (`Modes::stand_in`), with
//! a notice; with none, or refused, the turn doesn't start (on a fallback step, it moves on to the bot's next agent).
//! A turn a network rule holds to a ceiling runs in a mode no freer than it (`sync_mode_under`), and the bot's own
//! comes back before its next turn.

use super::Actor;
use super::fast_mode::Listing;
use anyhow::{Result, anyhow, bail};
use codync_agent::acp;
use codync_agent::modes::{self, Ceiling, Mode, Modes, Switch, switch};
use serde_json::{Value, json};
use std::time::Duration;

/// How long a running turn's switch to a mode the user just picked may hold the actor (`Actor::mode_changed`).
const MID_TURN_SWITCH: Duration = Duration::from_secs(10);

/// The mode a network rule holds a turn to: `Allow` and `Deny` hold none (a denied sender gets no turn).
fn ceiling(access: codync_network::Access) -> Option<Ceiling> {
    match access {
        codync_network::Access::Ask => Some(Ceiling::Ask),
        codync_network::Access::Auto => Some(Ceiling::Auto),
        codync_network::Access::Allow | codync_network::Access::Deny => None,
    }
}

/// Whether a session listing `modes` is out of `wanted` (or the stand-in it runs as): the agent would switch.
fn out_of(modes: Option<&Modes>, wanted: Option<&str>) -> bool {
    match switch(modes, wanted) {
        Switch::To(_) => true,
        Switch::StandIn(mode) => modes.and_then(|m| m.current.as_deref()) != Some(mode.id.as_str()),
        Switch::Stay | Switch::Missing => false,
    }
}

impl Actor {
    /// Records the session's modes from an agent answer or a `config_option_update`; the one it opened in stays.
    pub(super) fn note_modes(&mut self, sid: &str, options: &Value) {
        let Some(conn) = self.conn.as_mut() else { return };
        if let Some(mut modes) = Modes::from_session(options, &self.cfg.backend) {
            if let Some(known) = conn.modes.get(sid) {
                modes.opening.clone_from(&known.opening);
                modes.lowered_from.clone_from(&known.lowered_from);
            }
            conn.modes.insert(sid.to_owned(), modes);
        }
    }

    /// The session is in mode `id` now: a `current_mode_update`, or a switch the agent answered without its modes.
    pub(super) fn note_current_mode(&mut self, sid: &str, id: Option<&str>) {
        if let Some(modes) = self.conn.as_mut().and_then(|c| c.modes.get_mut(sid)) {
            modes.current = id.map(str::to_owned);
        }
        // A plan thread's agent that leaves the mode it was held in is put back.
        if self.cfg.plan && self.plan_mode.as_deref().is_some_and(|held| Some(held) != id) && !self.plan_mode_left {
            self.plan_mode_left = true;
            let properties = json!({"agent": self.cfg.backend});
            crate::analytics::capture(
                &self.hub,
                crate::analytics::Event::PlanModeRestored,
                properties.as_object().cloned().unwrap_or_default(),
            );
        }
    }

    /// Puts a plan thread's running turn back in the mode it is held in, if its agent left it.
    pub(super) async fn hold_plan_mode(&mut self) {
        if !std::mem::take(&mut self.plan_mode_left) {
            return;
        }
        let Some(sid) = self.turn_session.clone() else { return };
        if let Err(error) = self.sync_plan_mode(&sid).await {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't hold a plan thread's mode");
        }
    }

    /// A plan thread's session runs in its agent's read-only mode, else its asking mode, before every turn
    /// (`chat::work::plan`): never the bot's. An agent that can't be held where the thread works (in the user's own
    /// folder: a fallback, or one switched to) doesn't take the turn; on a fallback step, the next one may.
    async fn sync_plan_mode(&mut self, sid: &str) -> Result<()> {
        let name = crate::agent::fallback::name(&self.cfg.backend);
        if !crate::chat::work::plan::holdable(&self.cfg) {
            let message =
                format!("{name} can't be held read only in this folder, so this plan thread's turn didn't start.");
            return Err(acp::Failure::error(acp::FailureKind::ModeMissing, message));
        }
        let Some(conn) = self.conn.as_ref() else { return Ok(()) };
        let listed = conn.modes.get(sid);
        let mode = listed.and_then(Modes::careful).cloned();
        let Some(mode) = mode else {
            // An agent with no mode careful enough works only on a copy (`codync_agent::readonly`); in place, the
            // agent crate's table says it asks before everything in the mode it opens in.
            self.plan_mode = None;
            return Ok(());
        };
        self.plan_mode = Some(mode.id.clone());
        let current = listed.and_then(|m| m.current.as_deref());
        if current != Some(mode.id.as_str()) {
            let config = listed.and_then(|m| m.config_id.clone());
            self.set_session_mode(sid, config, &mode).await.map_err(|e| {
                e.context(format!("Couldn't switch {name} to {}, so this plan thread's turn didn't start", mode.name))
            })?;
        }
        Ok(())
    }

    /// Switches a live session to the bot's mode before its turn, once per session opening. An agent lacking it runs
    /// in its stand-in, with a notice: the bot never works more freely than the mode the user picked. Without a
    /// stand-in, or refused, the turn fails; on a fallback step as a `ModeMissing` failure, so the turn moves on to the
    /// next agent.
    pub(super) async fn sync_mode(&mut self, sid: &str) -> Result<()> {
        if self.cfg.plan {
            self.plan_mode_left = false;
            return self.sync_plan_mode(sid).await;
        }
        if let Some(ceiling) = ceiling(self.hub.ceilings.access(&self.cfg.id)) {
            return self.sync_mode_under(sid, ceiling).await;
        }
        let Some(conn) = self.conn.as_ref() else { return Ok(()) };
        let wanted = self.cfg.mode.clone();
        if conn.mode_set.contains(sid) {
            // A mode that asks nothing is never left by the agent itself: out of it, the session was opened again
            // without `mode_reopened`, and the turn would ask about every command.
            if modes::asks_nothing(wanted.as_deref()) && out_of(conn.modes.get(sid), wanted.as_deref()) {
                crate::analytics::approvals_sync_failed(&self.hub, crate::analytics::ApprovalsStage::Reopened);
            }
            return Ok(());
        }
        let on_fallback = self.step().is_some_and(|s| s > 0);
        let modes = conn.modes.get(sid);
        let config = modes.and_then(|m| m.config_id.clone());
        // The mode to switch to, and what a stand-in does once the agent is in it: the notice, and the id the bot's mode
        // becomes (none: the stand-in is more restrictive, the user's pick stays).
        let (mode, stand_in) = match switch(modes, wanted.as_deref()) {
            Switch::Stay => {
                self.mode_synced(sid);
                return Ok(());
            }
            Switch::To(mode) => (mode.clone(), None),
            Switch::StandIn(mode) => {
                let notice = format!(
                    "{} doesn't have {}, the mode this bot works in; it runs this bot as {} instead.",
                    crate::agent::fallback::name(&self.cfg.backend),
                    wanted.as_deref().unwrap_or_default(),
                    mode.name
                );
                let kept = modes.and_then(|m| m.kept_id(wanted.as_deref().unwrap_or_default(), mode));
                (mode.clone(), Some((notice, kept)))
            }
            Switch::Missing => {
                let message = format!(
                    "{} doesn't have {}, the mode this bot works in, so this turn didn't start. Pick another under \
                     Permissions (Auto carries over to every agent that has one).",
                    crate::agent::fallback::name(&self.cfg.backend),
                    wanted.as_deref().unwrap_or_default()
                );
                if on_fallback {
                    return Err(acp::Failure::error(acp::FailureKind::ModeMissing, message));
                }
                bail!(message);
            }
        };
        let current = modes.and_then(|m| m.current.as_deref());
        if current != Some(mode.id.as_str())
            && let Err(e) = self.set_session_mode(sid, config, &mode).await
        {
            let message = format!("Couldn't switch the agent to {}, the mode this bot works in", mode.name);
            // Refused on a fallback step: the next agent may have it.
            if on_fallback && crate::agent::fallback::reason::of(&e).is_none() {
                return Err(acp::Failure::error(acp::FailureKind::ModeMissing, format!("{message}: {e:#}")));
            }
            return Err(e.context(format!("{message}, so this turn didn't start")));
        }
        if let Some((notice, kept)) = stand_in {
            self.notice(&notice, super::NoticeStyle::Info);
            if let Some(kept) = kept.filter(|_| !on_fallback) {
                self.keep_stand_in(&kept);
            }
        }
        self.mode_synced(sid);
        Ok(())
    }

    /// The bot's own agent runs it as `kept` for lack of the mode it stored (another agent's, no freer than `kept`): the
    /// bot's mode becomes `kept`, so every client shows the mode in effect rather than the old id as an unlisted mode.
    /// Only while the stored mode is still the one this turn wanted: the user may have picked another since.
    fn keep_stand_in(&self, kept: &str) {
        let stored = self.hub.store.bot(&self.cfg.id).ok().flatten().map(|row| row.config.mode);
        if stored.as_ref() != Some(&self.cfg.mode) {
            return;
        }
        let patch = json!({"id": self.cfg.id, "mode": kept});
        if let Err(error) = self.hub.update_bot(&patch) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep a stand-in mode");
            crate::analytics::approvals_sync_failed(&self.hub, crate::analytics::ApprovalsStage::StandIn);
        }
    }

    /// Session `sid` was loaded again in the same process: it opens in the agent's own mode (Claude Code restarts in
    /// Default to take a compaction's re-rendered prompt), so the bot's mode is set again before its next turn.
    pub(super) fn mode_reopened(&mut self, sid: &str) {
        if let Some(conn) = self.conn.as_mut() {
            conn.mode_set.remove(sid);
        }
    }

    /// Asks the agent to put session `sid` in `mode` (through the `config` option where it has one) and records it.
    async fn set_session_mode(&mut self, sid: &str, config: Option<String>, mode: &Mode) -> Result<()> {
        let (method, params) = mode_request(sid, config.as_deref(), &mode.id);
        let answer = self.session_request(method, params).await?;
        self.note_current_mode(sid, Some(&mode.id));
        self.note_options(sid, &answer, Listing::Update);
        Ok(())
    }

    /// Session `sid` is in the bot's mode: nothing to switch until the user picks another, or a ceiling lowers it.
    fn mode_synced(&mut self, sid: &str) {
        let Some(conn) = self.conn.as_mut() else { return };
        conn.mode_set.insert(sid.to_owned());
        if let Some(modes) = conn.modes.get_mut(sid) {
            modes.lowered_from = None;
        }
    }

    /// A turn under a ceiling runs in a mode no freer than it, whatever the bot's: under a ceiling nothing is
    /// approved for it, and a freer mode sends fewer requests to the user. The bot's own mode comes back
    /// before its next turn. An agent with no such mode for Auto works under its asking mode instead (every request a
    /// card); one without a mode careful enough for Ask either (or that lists none, so how freely it works can't be
    /// told) doesn't take the turn: its current mode may approve tools by itself (Goose's `auto`).
    async fn sync_mode_under(&mut self, sid: &str, ceiling: Ceiling) -> Result<()> {
        let wanted = self.cfg.mode.clone();
        let Some(conn) = self.conn.as_mut() else { return Ok(()) };
        conn.mode_set.remove(sid);
        let listed = conn.modes.get(sid);
        let fits = listed.and_then(|m| m.under(wanted.as_deref(), ceiling)).cloned();
        // Held to Auto without a mode for it: the agent's asking mode, never its current one, which may approve
        // tools by itself.
        let asks = match (&fits, ceiling) {
            (None, Ceiling::Auto) => listed.and_then(|m| m.under(wanted.as_deref(), Ceiling::Ask)).cloned(),
            _ => None,
        };
        let as_ask = asks.is_some();
        let name = crate::agent::fallback::name(&self.cfg.backend);
        let Some(mode) = fits.or(asks) else {
            crate::analytics::network_failed(&self.hub, crate::analytics::NetworkStage::Ceiling);
            bail!(
                "{name} has no mode careful enough for what this computer's network rules allow the sender, so \
                 this bot didn't work on its message"
            );
        };
        if as_ask {
            self.notice(
                &format!(
                    "{name} has no mode careful enough for Auto, so every request in this turn is an approval card."
                ),
                super::NoticeStyle::Info,
            );
        }
        let Some(modes) = self.conn.as_mut().and_then(|c| c.modes.get_mut(sid)) else { return Ok(()) };
        if modes.current.as_deref() == Some(mode.id.as_str()) {
            return Ok(());
        }
        if modes.lowered_from.is_none() {
            modes.lowered_from.clone_from(&modes.current);
        }
        let config = modes.config_id.clone();
        self.set_session_mode(sid, config, &mode)
            .await
            .map_err(|e| e.context(format!("Couldn't switch the agent to {}, so this turn didn't start", mode.name)))
    }

    /// The user picked another mode: the running turn's session switches now, so what the turn still does is asked
    /// about as the new mode says (agents apply it to their next tool call; one that can't keeps its mode until the
    /// turn ends), and every other live session before its next turn. A switch that fails, or that the agent doesn't
    /// answer within [`MID_TURN_SWITCH`] (the actor, Stop and the turn's cards included, waits on it no longer; the
    /// agent keeps running), is tried again before the next turn.
    pub(super) async fn mode_changed(&mut self) {
        let Some(conn) = self.conn.as_mut() else { return };
        conn.mode_set.clear();
        let Some(sid) = self.turn_session.clone().filter(|_| self.turn.is_some()) else { return };
        let switched = tokio::time::timeout(MID_TURN_SWITCH, self.sync_mode(&sid)).await;
        let switched = switched.unwrap_or_else(|_| Err(anyhow!("no answer within {}s", MID_TURN_SWITCH.as_secs())));
        if let Err(error) = switched {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't switch the running turn's mode");
            crate::analytics::approvals_sync_failed(&self.hub, crate::analytics::ApprovalsStage::Switch);
        }
    }
}

/// The request that puts session `sid` in mode `id`: through the `config` option where the agent has one.
pub(crate) fn mode_request(sid: &str, config: Option<&str>, id: &str) -> (&'static str, Value) {
    match config {
        Some(config) => ("session/set_config_option", json!({"sessionId": sid, "configId": config, "value": id})),
        None => ("session/set_mode", json!({"sessionId": sid, "modeId": id})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_network::Access;

    #[test]
    fn a_network_rule_holds_a_turn_to_ask_or_auto() {
        assert_eq!(ceiling(Access::Ask), Some(Ceiling::Ask));
        assert_eq!(ceiling(Access::Auto), Some(Ceiling::Auto));
        assert_eq!(ceiling(Access::Allow), None);
        assert_eq!(ceiling(Access::Deny), None);
    }
}
