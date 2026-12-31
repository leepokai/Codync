//! Keeps each live session in the bot's mode (`BotConfig::mode`, see `codync_agent::modes`): set once per session, and
//! again after the user picks another, a running turn's session at once (none: the mode the session opened in). The
//! agent may leave it during the session (Plan, once the plan is approved; Auto, on a model without it), and that
//! stands until the next session.
//! Asked for Auto, an agent without it keeps its own mode (one no freer than Auto) and Codync asks about whatever it
//! asks. An agent that lacks the bot's mode runs in its freest mode that is no freer than it (`Modes::stand_in`), with
//! a notice; with none, or refused, the turn doesn't start (on a fallback step, it moves on to the bot's next agent).
//! A turn a network rule holds to a ceiling runs in a mode no freer than it (`sync_mode_under`), and the bot's own
//! comes back before its next turn. Antigravity's Turbo is a launch flag and a process boundary: it never becomes
//! an ACP mode.

mod pick;
mod waits;

pub(crate) use pick::{Pick, pick};

use super::fast_mode::Listing;
use super::{Actor, Conn};
use crate::access::Level;
use crate::analytics::{TurboLaunch, TurboRefusal, TurboWork, turbo_launch};
use crate::chat::team::Hold;
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Result, bail};
use codync_agent::acp;
use codync_agent::backends::{Server, antigravity};
use codync_agent::modes::{Ceiling, Mode, Modes, Switch, switch};
use codync_agent::registry::Cmd;
use codync_network::Access;
use serde_json::{Value, json};

/// Display only. Never write this projection into the user's choice. The session takes
/// precedence over the saved id. A cached catalog cannot confirm a live permission.
pub(crate) fn running_mode(hub: &Hub, on: &BotConfig) -> Option<String> {
    // The host still answers the agent's requests when its approval override is active.
    if hub.ceilings.approves_agent_requests(on) {
        return on.mode.clone();
    }
    // A mode picked while a turn runs that the turn didn't take: it still works in the one before.
    hub.runtime(&on.id)
        .mode_waits
        .map(|mode| mode.id)
        .or_else(|| hub.ceilings.current_mode(on))
        .or_else(|| on.mode.clone())
}

/// What the clients get beside [`running_mode`] while the running turn works in another mode than the bot's: the agent's
/// name for that one, and the mode that waits (`next`, a catalog id; none: the agent's default). `null` when nothing
/// waits.
pub(crate) fn mode_waits(hub: &Hub, on: &BotConfig) -> Value {
    let waits = hub.runtime(&on.id).mode_waits;
    waits.map(|mode| json!({"name": mode.name, "next": configured_mode(&hub.store, on)})).into()
}

/// The stand-in a pending turn would request from this agent.
pub(crate) fn configured_mode(store: &crate::store::Store, on: &BotConfig) -> Option<String> {
    let wanted = on.mode.as_deref()?;
    let list = crate::agent::auth::kept_models(store, &on.backend, on.login_profile.as_deref()).unwrap_or_default();
    codync_agent::modes::in_effect(&list["modes"], &on.backend, Some(wanted))
}

/// Whether the bot's own setup still permits a Turbo process. A ceiling set by the next queued turn is as much a
/// boundary as the bot's mode: the flag can only run while this computer allows automatic approval for this bot.
pub(super) fn turbo_process_allowed(cfg: &BotConfig, hub: &Hub) -> bool {
    turbo_allowed_under(cfg, hub.ceilings.access(&cfg.id))
}

/// [`turbo_process_allowed`], under ceiling `access`.
fn turbo_allowed_under(cfg: &BotConfig, access: Access) -> bool {
    !cfg.plan
        && codync_agent::turbo::is_mode(&cfg.backend, cfg.mode.as_deref())
        && cfg.command.as_deref().is_none_or(|command| command.trim().is_empty())
        && crate::chat::team::access_allows_automatic_approval(access)
}

/// Adds Turbo's launch flag to `cmd` when it starts the official CLI (`server`) and the bot may run a Turbo process under
/// ceiling `access`: the registry fallback has no such flag, and a custom command is the user's own. Whether it did, for
/// [`turbo_launched`].
pub(crate) fn add_turbo_flag(cfg: &BotConfig, access: Access, server: Server, cmd: &mut Cmd) -> bool {
    let turbo = server == Server::Cli && turbo_allowed_under(cfg, access);
    if turbo {
        if !cmd.args.is_empty() {
            cmd.args.push(' ');
        }
        cmd.args.push_str(codync_agent::turbo::SKIP_PERMISSIONS);
    }
    turbo
}

/// Marks the agent a launch `started` with whether Codync gave it Turbo's flag (`turbo`, as [`add_turbo_flag`] said),
/// reports how a launch with it went, and hands `started` on. Said, not read off the command: a sandbox's helper quotes
/// it, and a flag in the user's own command is theirs to keep.
pub(crate) fn turbo_launched(hub: &Hub, work: TurboWork, turbo: bool, mut started: Result<Conn>) -> Result<Conn> {
    let outcome = match &mut started {
        Ok(conn) => {
            conn.turbo = turbo;
            TurboLaunch::Started
        }
        Err(error) => TurboLaunch::Failed(error),
    };
    if turbo {
        turbo_launch(hub, work, outcome);
    }
    started
}

/// Whether the official `agy` CLI can serve `login_profile`, without spawning a process to check auth.
/// Rejects when `agy` is missing/too old, a file-backed profile holds only the registry build's token, or the
/// last observed launch for that login fell back to the registry build (until a CLI token appears or sign-in refreshes).
pub(crate) fn antigravity_cli_usable(store: &crate::store::Store, login_profile: Option<&str>) -> bool {
    if antigravity::cli().is_err() {
        return false;
    }
    let profile = login_profile.filter(|s| !s.is_empty());
    let Ok(env) = crate::agent::login_profiles::account_env(store, "antigravity", profile) else {
        return false;
    };
    if antigravity::registry_only_profile(&env) {
        return false;
    }
    if let Some((Server::Registry, fallback)) = antigravity::observed_server(profile) {
        let upgraded =
            fallback == Some(antigravity::Fallback::SignedInWithRegistry) && antigravity::cli_signed_in_profile(&env);
        if !upgraded {
            return false;
        }
    }
    true
}

/// Whether a running or new process should carry Turbo's launch flag. A process that already has it keeps it while
/// the mode and ceiling still allow it; one without it only asks for a restart when the official CLI can actually
/// serve its login, so a registry fallback under an Allow turn doesn't restart on every turn.
pub(super) fn turbo_process_wanted(cfg: &BotConfig, hub: &Hub, current: bool) -> bool {
    turbo_process_allowed(cfg, hub) && (current || antigravity_cli_usable(&hub.store, cfg.login_profile.as_deref()))
}

/// Whether a mode change crosses Turbo's launch boundary, which needs a new process but keeps the session.
pub(super) fn crosses_turbo(before: &BotConfig, after: &BotConfig) -> bool {
    let turbo = |cfg: &BotConfig| codync_agent::turbo::is_mode(&cfg.backend, cfg.mode.as_deref());
    turbo(before) != turbo(after)
}

pub(super) use waits::MID_TURN_SWITCH;

use crate::chat::team::ceiling_of as ceiling;

impl Actor {
    /// Records the session's modes from an agent answer or a `config_option_update`; the one it opened in stays.
    pub(super) fn note_modes(&mut self, sid: &str, options: &Value, listing: Listing) {
        let skipped = self.cfg.backend == "codex" && options["codyncEffortSkipped"] == true;
        if skipped
            && listing == Listing::Session
            && self.conn.as_ref().is_some_and(|conn| !conn.modes.contains_key(sid))
        {
            self.notice(
                "Codex couldn't confirm the saved reasoning effort. This session keeps its default. Your saved setting hasn't changed.",
                super::NoticeStyle::Info,
            );
        }
        let Some(conn) = self.conn.as_mut() else { return };
        if let Some(mut modes) = Modes::from_session(options, &self.cfg.backend) {
            if let Some(known) = conn.modes.get(sid) {
                modes.opening.clone_from(&known.opening);
                modes.lowered_from.clone_from(&known.lowered_from);
            } else if self.cfg.backend == "codex" {
                // Codex's own ids (Codync's adapter): `read-only`, `workspace`, `agent`, `agent-full-access`, `custom`.
                let properties = json!({
                    "mode": modes.opening, "plan": self.cfg.plan, "effort_skipped": skipped,
                });
                let properties = properties.as_object().cloned().unwrap_or_default();
                crate::analytics::capture(&self.hub, crate::analytics::Event::CodexSessionOpened, properties);
            }
            if conn.turbo && turbo_process_allowed(&self.cfg, &self.hub) {
                modes.current = Some(codync_agent::modes::BYPASS.into());
            }
            conn.modes.insert(sid.to_owned(), modes);
            if listing == Listing::Session || self.turn_session.as_deref() == Some(sid) {
                self.publish_modes(sid);
            }
        } else if listing == Listing::Session && !conn.modes.contains_key(sid) {
            self.hub.ceilings.note_modes(&self.cfg, None, true);
        }
    }

    /// The session is in mode `id` now: a `current_mode_update`, or a switch the agent answered without its modes.
    pub(super) fn note_current_mode(&mut self, sid: &str, id: Option<&str>) {
        if let Some(modes) = self.conn.as_mut().and_then(|c| c.modes.get_mut(sid)) {
            modes.current = id.map(str::to_owned);
            if self.turn_session.as_deref() == Some(sid) {
                self.publish_modes(sid);
            }
        }
    }

    /// Re-select the session on a warm switch too. Late updates from a parked session
    /// stay in its own entry until it runs again.
    pub(super) fn publish_modes(&self, sid: &str) {
        let Some(modes) = self.conn.as_ref().and_then(|c| c.modes.get(sid)) else { return };
        let before = self.hub.ceilings.current_mode(&self.cfg);
        // Not yet switched to the bot's mode, it says nothing of how the bot works at its next turn.
        let settled = self.mode_is_set(Some(sid)) || self.hub.ceilings.holds(&self.cfg.id);
        self.hub.ceilings.note_modes(&self.cfg, Some(modes.clone()), settled);
        if before != self.hub.ceilings.current_mode(&self.cfg) {
            self.hub.emit_bot(&self.cfg.id);
        }
        // The agent took the picked mode after all, or moved on to another.
        if self.hub.runtime(&self.cfg.id).mode_waits.is_some() {
            self.note_mode_waits(None);
        }
    }

    /// Switches a live session to the bot's mode before its turn, once per session. An agent lacking it runs in its
    /// stand-in, with a notice: the bot never works more freely than the mode the user picked. Without a stand-in, or
    /// refused, the turn fails; on a fallback step as a `ModeMissing` failure, so the turn moves on to the next agent.
    pub(super) async fn sync_mode(&mut self, sid: &str) -> Result<()> {
        self.publish_modes(sid);
        let Some(conn) = self.conn.as_ref() else { return Ok(()) };
        let modes = conn.modes.get(sid);
        let access = self.hub.ceilings.access(&self.cfg.id);
        let switch = match pick(&self.cfg, access, conn.turbo, modes) {
            Pick::Turbo => {
                self.note_current_mode(sid, Some(codync_agent::modes::BYPASS));
                self.mode_synced(sid);
                return Ok(());
            }
            Pick::TurboRefused => {
                turbo_launch(&self.hub, TurboWork::Bot, TurboLaunch::Refused(TurboRefusal::CeilingBoundary));
                bail!("turbo is not allowed for this turn; the running process must be retired first");
            }
            Pick::Under(mode) => return self.sync_mode_under(sid, mode.clone()).await,
            Pick::NoneCareful => return Err(self.none_careful(sid)),
            // A plan thread works in the bot's mode as any thread does (Turbo's flag aside: its stand-in): the OS
            // sandbox holds it, and one it can't hold never gets a turn (`session`).
            Pick::Own { switch, turbo_unflagged } => {
                // No official CLI carries Turbo's flag (a registry build, a custom command, a fallback step on a login
                // agy can't serve): the agent's own stand-in, never freer, with its notice. Codync never answers for it.
                if turbo_unflagged {
                    turbo_launch(&self.hub, TurboWork::Bot, TurboLaunch::Refused(TurboRefusal::CliUnavailable));
                }
                switch
            }
        };
        if conn.mode_set.contains(sid) {
            return Ok(());
        }
        let wanted = self.cfg.mode.clone();
        let on_fallback = self.step().is_some_and(|s| s > 0);
        let config = modes.and_then(|m| m.config_id.clone());
        // The mode to switch to, and what a stand-in does once the agent is in it: the notice, and the id the bot's mode
        // becomes (none: the stand-in is more restrictive, the user's pick stays).
        let (mode, stand_in) = match switch {
            Switch::Stay => {
                self.mode_synced(sid);
                return Ok(());
            }
            Switch::To(mode) => (mode.clone(), None),
            Switch::StandIn(mode) => {
                let agent = crate::agent::fallback::name(&self.cfg.backend);
                let asked = wanted.as_deref().unwrap_or_default();
                let notice = if codync_agent::turbo::is_mode(&self.cfg.backend, Some(asked)) {
                    // Turbo by its name: Antigravity can't run its flag here.
                    format!(
                        "{agent} can't run Turbo here, the mode this bot works in; it runs this bot as {} instead.",
                        mode.name
                    )
                } else {
                    format!(
                        "{agent} doesn't have {asked}, the mode this bot works in; it runs this bot as {} instead.",
                        mode.name
                    )
                };
                let kept = modes.and_then(|m| m.kept_id(asked, mode));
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
                return Err(super::StartFailure::error(super::StartKind::ModeMissing, message));
            }
        };
        let current = modes.and_then(|m| m.current.as_deref());
        if current != Some(mode.id.as_str())
            && let Err(e) = self.set_session_mode(sid, config, &mode).await
        {
            let message = format!("Couldn't switch the agent to {}, the mode this bot works in", mode.name);
            // Refused on a fallback step: the next agent may have it.
            if on_fallback && !acp::takes_mode_next_turn(&e) && crate::agent::fallback::reason::of(&e).is_none() {
                return Err(acp::Failure::error(acp::FailureKind::ModeMissing, format!("{message}: {e:#}")));
            }
            return Err(e.context(format!("{message}, so this turn didn't start")));
        }
        self.mode_synced(sid);
        if let Some((notice, kept)) = stand_in {
            if self.hub.ceilings.current_mode(&self.cfg).is_none() {
                crate::analytics::approvals_sync_failed(&self.hub, crate::analytics::ApprovalsStage::Display);
            }
            self.notice(&notice, super::NoticeStyle::Info);
            // A thread's mode is its bot's (or its task's own), which `chat::work` gives it back at every host start:
            // storing the stand-in on it made each start "put it right" again (`approvals_sync_failed` `stale`).
            if let Some(kept) = kept.filter(|_| !on_fallback && !self.cfg.is_thread()) {
                self.keep_stand_in(&kept);
            }
        }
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

    /// Asks the agent to put session `sid` in `mode` (through the `config` option where it has one) and records it.
    async fn set_session_mode(&mut self, sid: &str, config: Option<String>, mode: &Mode) -> Result<()> {
        if codync_agent::turbo::is_mode(&self.cfg.backend, Some(&mode.id)) {
            bail!("not an ACP session mode: Antigravity's Turbo is a launch flag");
        }
        // It would answer and go on as it is: the next turn that works opens another (`leave_fixed_mode`).
        if self.mode_is_fixed() {
            return Ok(());
        }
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
        self.publish_modes(sid);
    }

    /// A turn under a ceiling runs in `mode`, no freer than it ([`pick`]), whatever the bot's: under a ceiling nothing
    /// is approved for it, and a freer mode sends fewer requests to the user. The bot's own mode comes back before its
    /// next turn. An agent with no mode for Auto works under its asking mode instead (every request a card); one with
    /// none careful enough doesn't take the turn ([`Self::none_careful`]).
    async fn sync_mode_under(&mut self, sid: &str, mode: Mode) -> Result<()> {
        let Some(conn) = self.conn.as_mut() else { return Ok(()) };
        conn.mode_set.remove(sid);
        let Some(modes) = conn.modes.get_mut(sid) else { return Ok(()) };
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

    /// Why an agent with no mode careful enough for the turn's ceiling (or that lists none, so how freely it works can't
    /// be told) doesn't take the turn: its current mode may approve tools by itself (Goose's `auto`).
    fn none_careful(&mut self, sid: &str) -> anyhow::Error {
        if let Some(conn) = self.conn.as_mut() {
            conn.mode_set.remove(sid);
        }
        crate::analytics::network_failed(&self.hub, crate::analytics::NetworkStage::Ceiling);
        let message = format!(
            "{} has no mode careful enough for what this computer's rules allow the sender, so this bot didn't work on \
             its message.",
            crate::agent::fallback::name(&self.cfg.backend)
        );
        acp::Failure::error(acp::FailureKind::ModeMissing, message)
    }

    /// The level the running turn was really lowered to: none where the session would run in this mode without the
    /// messages the turn handles (no ceiling of theirs, or the bot's mode or the thread's own level is as careful).
    pub(super) fn lowered_to(&self) -> Option<Level> {
        let mut hold = self.hub.ceilings.held(&self.cfg.id);
        if self.cfg.is_thread() && !self.cfg.is_group_chat() && hold.is_from_message() {
            // What an app held its words to in its own thread (`accessLimit`) is the message's, not the thread's own.
            hold.carried = crate::access::stricter(hold.carried, hold.said);
            hold.own = crate::chat::work::ceiling_of(&self.hub, &self.cfg).0;
        }
        let modes = self.conn.as_ref()?.modes.get(self.turn_session.as_ref()?)?;
        let turbo = codync_agent::turbo::is_mode(&self.cfg.backend, self.cfg.mode.as_deref());
        lowered(modes, self.cfg.mode.as_deref(), turbo, hold)
    }

    /// Says on each of `entries` another party's level lowered this turn for (`data.held`), as the clients show it.
    pub(super) fn mark_held(&self, entries: &[String]) {
        let Some(level) = self.lowered_to() else { return };
        for id in entries.iter().filter(|id| self.entries_hold(std::slice::from_ref(id)).is_from_message()) {
            let marked = self.hub.edit_entry(id, |e| {
                e.data["held"] = level.word().into();
                Ok(true)
            });
            if let Err(error) = marked {
                tracing::warn!(entry = id, error = format!("{error:#}"), "couldn't mark a held message");
            }
        }
    }
}

/// What [`Actor::lowered_to`] says of a session listing `modes`, held by `hold`, of a bot that wants `wanted` (`turbo`:
/// Antigravity's launch flag, freer than any mode).
fn lowered(modes: &Modes, wanted: Option<&str>, turbo: bool, hold: Hold) -> Option<Level> {
    ceiling(crate::access::stricter(hold.carried, hold.row))?;
    let held = ceiling(hold.access())?;
    let careful = if turbo { None } else { wanted };
    let under = |ceiling| modes.under(careful, ceiling).or_else(|| modes.under(careful, Ceiling::Ask));
    let runs = under(held)?;
    let mut unset = modes.clone();
    unset.current = None;
    let alone = match ceiling(hold.own) {
        Some(own) => under(own),
        None if turbo => None,
        // Read off a session in no mode yet, so the bot's own is what it would switch to.
        None => match switch(Some(&unset), wanted) {
            Switch::To(mode) | Switch::StandIn(mode) => Some(mode),
            Switch::Stay | Switch::Missing => {
                modes.under(careful, held).filter(|m| Some(&m.id) == modes.opening.as_ref())
            }
        },
    };
    if alone.is_some_and(|mode| mode.id == runs.id) {
        return None;
    }
    // Held to Auto, an agent without it runs in its asking mode.
    let asks = modes.under(careful, Ceiling::Ask).is_some_and(|mode| mode.id == runs.id);
    Some(if asks { Level::Ask } else { Level::Auto })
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
    use codync_agent::modes::BYPASS;
    use codync_network::Access;

    #[test]
    fn a_message_is_held_only_where_its_turn_runs_in_another_mode_for_it() {
        let listed = |ids: &[&str], opening: &str| {
            let list: Vec<Value> = ids.iter().map(|id| json!({"id": id, "name": id})).collect();
            let session = json!({"modes": {"currentModeId": opening, "availableModes": list}});
            Modes::from_session(&session, "claude").expect("modes")
        };
        let all = listed(&["default", "auto", BYPASS], "default");
        let ask = Hold::message(Access::Ask);
        assert_eq!(lowered(&all, Some(BYPASS), false, ask), Some(Level::Ask));
        assert_eq!(lowered(&all, Some(BYPASS), false, Hold::message(Access::Auto)), Some(Level::Auto));
        assert_eq!(lowered(&all, Some("default"), false, ask), None, "as careful already");
        assert_eq!(lowered(&all, None, false, ask), None, "its agent's own mode asks");
        assert_eq!(lowered(&all, Some(BYPASS), false, Hold::FREE), None);
        // An app's thread at its own level; another app's stricter message lowers it.
        assert_eq!(lowered(&all, Some(BYPASS), false, Hold::thread(Access::Ask, Access::Allow)), None);
        assert_eq!(lowered(&all, Some(BYPASS), false, Hold::thread(Access::Ask, Access::Ask)), None);
        assert_eq!(lowered(&all, Some(BYPASS), false, Hold::thread(Access::Auto, Access::Ask)), Some(Level::Ask));
        // Without an Auto mode the turn asks, and says so.
        let no_auto = listed(&["default", BYPASS], "default");
        assert_eq!(lowered(&no_auto, Some(BYPASS), false, Hold::message(Access::Auto)), Some(Level::Ask));
        assert_eq!(lowered(&all, None, true, ask), Some(Level::Ask), "Turbo is freer than any mode");
    }

    #[test]
    fn a_network_rule_holds_a_turn_to_ask_or_auto() {
        assert_eq!(ceiling(Access::Ask), Some(Ceiling::Ask));
        assert_eq!(ceiling(Access::Auto), Some(Ceiling::Auto));
        assert_eq!(ceiling(Access::Allow), None);
        assert_eq!(ceiling(Access::Deny), None);
    }

    #[test]
    fn only_unrestricted_native_fallback_uses_the_official_turbo_flag() {
        let bot: BotConfig = serde_json::from_value(json!({
            "id": "review", "name": "Review", "cwd": "/nowhere", "backend": "codex", "mode": "agent-full-access",
            "fallbacks": [{"backend": "antigravity"}]
        }))
        .unwrap();
        let mut step = crate::agent::fallback::effective(&bot, 1);
        let launch = |cfg: &BotConfig, access, server| {
            let mut cmd = Cmd { program: "agy".into(), args: "acp".into() };
            add_turbo_flag(cfg, access, server, &mut cmd);
            cmd.acp()
        };
        assert_eq!(launch(&step, Access::Allow, Server::Cli), "agy acp --dangerously-skip-permissions");
        for access in [Access::Ask, Access::Auto, Access::Deny] {
            assert_eq!(launch(&step, access, Server::Cli), "agy acp");
        }
        for server in [Server::Registry, Server::Custom] {
            assert_eq!(launch(&step, Access::Allow, server), "agy acp");
        }
        for mode in ["auto", "ask", "plan", "approveAll", "unknown", "read-only"] {
            step.mode = Some(mode.into());
            assert_eq!(launch(&step, Access::Allow, Server::Cli), "agy acp");
        }
    }

    #[test]
    fn turbo_needs_an_official_antigravity_process_and_a_permitting_ceiling() {
        let cfg = |backend: &str, mode: Option<&str>, command: Option<&str>| -> BotConfig {
            serde_json::from_value(json!({
                "id": "turbo-test", "name": "Turbo", "backend": backend, "cwd": "/nowhere", "mode": mode, "command": command
            }))
            .expect("valid bot")
        };
        let hub = crate::chat::calls::context::tests::hub();
        let turbo = cfg("antigravity", Some(BYPASS), None);
        assert!(turbo_process_allowed(&turbo, &hub));
        assert!(!turbo_process_allowed(&cfg("claude", Some(BYPASS), None), &hub), "Claude's bypass is its own mode");
        assert!(!turbo_process_allowed(&cfg("antigravity", Some("auto"), None), &hub));
        assert!(!turbo_process_allowed(&cfg("antigravity", Some(BYPASS), Some("agy acp")), &hub));
        let mut plan = turbo.clone();
        plan.plan = true;
        assert!(!turbo_process_allowed(&plan, &hub), "plan bots never use Turbo");
        hub.ceilings.set(&turbo.id, Access::Ask);
        assert!(!turbo_process_allowed(&turbo, &hub), "Ask ceiling is a permission boundary");
        hub.ceilings.set(&turbo.id, Access::Deny);
        assert!(!turbo_process_allowed(&turbo, &hub), "words from elsewhere at Deny hold the turn as Ask, never free");
        hub.ceilings.set(&turbo.id, Access::Allow);
        let auto = cfg("antigravity", Some("auto"), None);
        assert!(crosses_turbo(&auto, &turbo));
        assert!(crosses_turbo(&turbo, &cfg("antigravity", Some("default"), None)));
        assert!(!crosses_turbo(&auto, &cfg("antigravity", Some("default"), None)));
        assert!(!crosses_turbo(&cfg("claude", Some("auto"), None), &cfg("claude", Some(BYPASS), None)));
    }
}
