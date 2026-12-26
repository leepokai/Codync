//! Commands from clients and the queue of turns waiting for the bot.

use super::background_work::background_work;
use super::cmd::Refresh;
use super::decisions::Picked;
use super::opened_servers;
use super::steer::Otherwise;
use super::tools_change::{self, Apply, Change as ToolsChange};
use super::{Actor, CANCEL_GRACE, Cmd, Done, HostTurn, Inflight, Queued, RESUME_PROMPT, Replies, Seg, StartedBy};
use crate::agent::fallback::carry::Change;
use crate::agent::own_memory;
use crate::analytics::RebaseCause;
use crate::chat::group::{GroupTurn, TurnKind};
use crate::chat::work::{self, Failure, Outcome};
use crate::chat::{memory, rounds};
use crate::hub::BotStatus;
use crate::prompt::{self, NoteKind};
use crate::store::{Lane, now_ms};
use anyhow::{Result, anyhow};
use codync_agent::acp::StoppedPrompt;
use std::time::Instant;
use tokio::sync::mpsc;

impl Actor {
    pub(super) async fn on_cmd(&mut self, cmd: Cmd, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        match cmd {
            Cmd::RefreshTools(why) => {
                let change = match why {
                    // Its tools are the same: the restart keeps the cache.
                    Refresh::Edited => None,
                    Refresh::Asked => Some(tools_change::Change::Asked),
                    Refresh::Back => Some(tools_change::Change::Back),
                };
                if change.is_none_or(|change| self.connectors_reach(change) == Apply::Now) {
                    if change.is_some() {
                        opened_servers::forget(&self.hub.store, &self.cfg.id);
                    }
                    self.restart_stale();
                }
                self.rebase_input();
                self.rebase_if_due(RebaseCause::Patch, done_tx).await;
            }
            Cmd::FolderNotTrusted { name } => self.folder_not_trusted(&name),
            Cmd::KeeperRestarted => self.keeper_restarted().await,
            Cmd::FollowUp(id) => self.enqueue(Queued::FollowUp(id), done_tx).await,
            Cmd::WorkflowStep { step_id } => self.enqueue(Queued::WorkflowStep(step_id), done_tx).await,
            Cmd::WorkflowStop { step_id } => self.stop_workflow(&step_id).await,
            Cmd::Watchdog(stuck) => {
                // A newer look at the thread stands for one still waiting.
                self.queue.retain(|q| !matches!(q, Queued::Watchdog(s) if s.thread() == stuck.thread()));
                self.enqueue(Queued::Watchdog(stuck), done_tx).await;
            }
            // Stopped before it got here (`stop_on_the_way`).
            Cmd::Send { entry_id, .. }
                if self.hub.store.entry(&entry_id).is_some_and(|e| e.data["status"] == "cancelled") => {}
            Cmd::Send { lane, entry_id, mut text } => {
                // What the user writes where a card waits answers it (a thread's too): the agent reads it.
                if !self.try_decision_message(&lane, &entry_id, &mut text) {
                    // A message is a new input to the rebase: one tried on the old ones may run before it.
                    self.rebase_input();
                    self.enqueue(Queued::User { lane, entry_id: entry_id.clone(), text }, done_tx).await;
                    self.hand_answer_over(entry_id).await;
                }
            }
            Cmd::Steer { entry_id } => self.steer(entry_id, Otherwise::StopTurn).await,
            Cmd::Steered { entry_id, outcome } => self.steer_answered(&entry_id, &outcome, done_tx).await,
            Cmd::Unqueue { entry_id } => self.unqueue(&entry_id),
            Cmd::Recall { entry_id, ask, reply } => {
                let _ = reply.send(self.recall(&entry_id, ask));
            }
            Cmd::Group(turn) => {
                // The room asks again: this turn, which shows all of it, answers for one still waiting there. Any other
                // is for something of its own: a report, a follow-up, a mention, or what a page's turn is for
                // (`chat::rounds`).
                let room = |turn: &GroupTurn| turn.page.is_none() && turn.asked.kind == TurnKind::Room;
                if room(&turn) {
                    self.queue.retain(|q| !matches!(q, Queued::Group(g) if room(g) && g.lane == turn.lane));
                }
                self.enqueue(Queued::Group(turn), done_tx).await;
            }
            Cmd::RoundOver(round) => {
                self.round_over = Some(round);
                self.end_round().await;
            }
            // A group chat works for its room alone: the room's Stop is its Stop, which ends whatever it does
            // (the work a card it raised goes on with too) and marks what waited as cancelled.
            Cmd::CancelGroup { .. } if self.cfg.is_group_chat() => self.stop().await,
            Cmd::CancelGroup { chat } => {
                // Dropping a queued turn's reply tells the room it won't come.
                self.queue.retain(|q| !matches!(q, Queued::Group(g) if g.lane.chat == chat));
                if self.active_group.as_ref().is_some_and(|g| g.lane.chat == chat) {
                    self.cancel_turn().await;
                }
            }
            Cmd::BotReply(reply) => {
                // An answer that came as the host started is told again once that took up what the last one left.
                let waits = |q: &Queued| matches!(q, Queued::BotReply(waiting) if waiting.id() == reply.id());
                if !self.queue.iter().any(waits) && rounds::unheard(&self.hub, reply.id()) {
                    self.enqueue(Queued::BotReply(reply), done_tx).await;
                }
            }
            Cmd::Conclusions => {
                if !self.queue.iter().any(|q| matches!(q, Queued::Conclusions)) {
                    self.enqueue(Queued::Conclusions, done_tx).await;
                }
            }
            Cmd::Prompt { text, call } => self.enqueue(Queued::Prompt { text, call }, done_tx).await,
            // Each is claimed first: one whose call gave up waiting was told it failed, and never happens.
            Cmd::SendToUser { text, quote, reply } => {
                reply.answer(|| self.send_to_user(text, quote));
            }
            Cmd::Ask { data, started_at, reply } => {
                // A call gone since it was claimed was never told the card is up: it comes down again.
                if let Some(reply) = reply.claim()
                    && reply.send(self.ask(data, started_at)).is_err_and(|posted| posted.is_ok())
                {
                    self.expire_open_card(crate::chat::decision::Expiry::Cancelled);
                }
            }
            Cmd::Decision { entry_id, choice, by, reply } => {
                reply.answer(|| {
                    // `request_decision`'s card is open: a press on it is the asker's next message.
                    self.expire_abandoned_decisions();
                    if self.open_card.as_ref().is_some_and(|card| card.id == entry_id) {
                        self.answer_open_card(&entry_id, &choice, by.as_ref().map_or(Picked::User, Picked::App))
                    } else {
                        // A kept card its question hasn't come back to yet keeps the press for it (`kept_cards`).
                        self.hold_kept_question(&entry_id, &choice, by.as_ref())
                            .unwrap_or_else(|| self.decided(&entry_id, &choice, None, by.as_ref()))
                    }
                });
            }
            Cmd::React { emoji, to, reply } => {
                reply.answer(|| self.react(&emoji, to.as_deref()));
            }
            Cmd::SendFile { path, name, text, quote, cancelled, reply } => {
                self.begin_file(path, name, text, quote, cancelled, reply);
            }
            Cmd::PostArtifact { data, reply } => {
                reply.answer(|| self.post_artifact(data));
            }
            Cmd::Stop { seen } => {
                self.stop().await;
                self.stop_on_the_way(seen);
            }
            Cmd::StopHung { step } => {
                if self.turn.is_some() && self.queue.is_empty() && work::hung_at(&self.hub, &self.cfg.id, step) {
                    self.hub.end_turn(&self.cfg.id);
                    self.cancel_turn().await;
                }
            }
            // A thread whose card is in the thread itself (a plan's) keeps it open: the user is there to answer it.
            Cmd::TaskOver if self.cfg.cards_in_chat() => {
                self.expire_open_card(crate::chat::decision::Expiry::TaskEnded);
            }
            Cmd::TaskOver => {}
            Cmd::CardsTakenBack { ids } => self.cards_taken_back(&ids).await,
            Cmd::Permission { entry_id, option_id } => self.answer_permission(&entry_id, option_id).await,
            Cmd::ShowAction { kind, title, detail, action, reply } => {
                reply.answer(|| self.show_action(kind, &title, &detail, &action));
            }
            Cmd::ReachHost { host } => self.ask_to_reach(host),
            Cmd::CardSettled { entry_id } => self.card_settled(&entry_id),
            Cmd::NewSession(by) => {
                // Only the running turn stops: queued messages and follow-ups run in the new session; queued
                // workflow steps still run, each in its own.
                self.cancel_turn().await;
                self.forget_session();
                self.network.forget();
                let drawn = by == StartedBy::User;
                // Before the new start is marked, so no agent is ever told what came before the divider.
                if drawn {
                    self.new_session_line();
                }
                self.forget_parked();
                // The queued messages run in the new session, so the chat shows them below its divider.
                if drawn {
                    self.requeue_below();
                }
                self.drop_handoff();
                // Retain and summarize completed exchanges even when the user starts afresh.
                let _ = self.dreamer.send(memory::DreamEvent::Flush);
            }
            Cmd::Rewind { entry_id, folder, reply } => self.rewind(&entry_id, folder, reply).await,
            Cmd::RecallStopped { ask, reply } => {
                let _ = reply.send(self.recall_stopped(ask).await);
            }
            Cmd::SwitchBack => self.switch_back().await,
            Cmd::Dream(turn) => {
                let _ = self.dreamer.send(memory::DreamEvent::Turn(turn));
            }
            Cmd::DreamRecount => {
                let _ = self.dreamer.send(memory::DreamEvent::Recount);
            }
            Cmd::CallEnded { call } => {
                if self.turn_call.as_ref() == Some(&call) {
                    self.turn_call = None;
                }
                let _ = self.dreamer.send(memory::DreamEvent::Flush);
            }
            Cmd::Reconfigure(mut base) => {
                // A task thread's folder is its own (`enter_worktree`): its bot's changes (`work::bot_changed`)
                // keep it. A group chat answers in its bot's.
                if self.cfg.in_box() {
                    base.cwd.clone_from(&self.base.cwd);
                }
                let old = std::mem::replace(&mut self.base, *base);
                self.versions.ready(&self.hub, &self.base);
                // On its own agent the bot takes the new one; on a fallback it keeps that agent (its step may have
                // moved) until `settle_chain` moves it off one it no longer uses.
                let mut cfg =
                    if crate::agent::fallback::step_of(&old, &crate::agent::fallback::key_of(&self.cfg)) == Some(0) {
                        crate::agent::fallback::effective(&self.base, 0)
                    } else {
                        super::fallback::running(&self.base, &self.cfg)
                    };
                super::fallback::keep_settled_model(&old, &self.base, &self.cfg, &mut cfg);
                // The harness reads its own memory's switch when it starts: an agent that can resume its session
                // restarts into it, one that can't starts afresh.
                let memory_changed = own_memory::kept(&cfg) != own_memory::kept(&self.cfg);
                let resumes = self.conn.as_ref().is_none_or(|c| c.sessions.reopen().is_some());
                // Each starts a new session, so each owes a recap below.
                let new_folder = cfg.cwd != self.cfg.cwd;
                let new_model = cfg.model != self.cfg.model || cfg.model_options != self.cfg.model_options;
                let new_login = cfg.backend != self.cfg.backend
                    || cfg.command != self.cfg.command
                    || cfg.login_profile != self.cfg.login_profile;
                // Another login of the same agent, whose logins share their sessions: it starts again on that login in
                // the session it was in (`switched_by_user` owes the recap for when that fails).
                let reopens = new_login
                    && cfg.command == self.cfg.command
                    && resumes
                    && !new_folder
                    && !new_model
                    && super::fallback::carries_session(&self.cfg.backend, &cfg);
                let restart = (new_login && !reopens) || new_folder || new_model || (memory_changed && !resumes);
                // Live sessions switch before their next turn (see `fast_mode`); the running turn's mode right away.
                let fast_changed = cfg.fast_mode != self.cfg.fast_mode;
                let mode_changed = cfg.mode != self.cfg.mode;
                let turbo_changed = super::modes::crosses_turbo(&self.cfg, &cfg);
                let applies = self.reconfigured_applies(&old, &cfg, memory_changed && resumes);
                // Another login (credentials), Turbo crossed (a permission boundary) and the agent's own keep-warm
                // pings (`agent::warming`: they spend the user's usage, and a pinging agent's cache never shows cold)
                // apply now, whatever the cache.
                let now = reopens || turbo_changed || cfg.cache_warming != self.cfg.cache_warming;
                self.restart_before_turn |= now || applies.contains(&Apply::Now);
                if !self.restart_before_turn && self.conn.is_some() && applies.last() == Some(&Apply::AtRebase) {
                    self.settings_waiting = true;
                }
                // Owed even with no process to restart, or across a host restart: the next reopen takes the servers
                // as they are now.
                if self.restart_before_turn {
                    opened_servers::forget(&self.hub.store, &self.cfg.id);
                }
                let threshold_changed =
                    (cfg.compaction, cfg.idle_choice()) != (self.cfg.compaction, self.cfg.idle_choice());
                // Name, description and skill changes reach the agent as a profile update
                // on the next message (see `context`).
                self.switched_by_user(&cfg);
                if new_folder && !self.cfg.is_thread() {
                    self.changed_in_place(Change::Folder);
                }
                // A switch of login owes its recap above (`switched_by_user`); one of model on it, here.
                if new_model {
                    self.changed_in_place(Change::Model);
                }
                self.cfg = cfg;
                self.apply_stranded().await;
                if new_login || new_model {
                    // Read again for the new one on its next turn (`note_agents_own_size`), from its own agent.
                    self.set_agents_own_size(None);
                }
                if threshold_changed {
                    self.threshold_changed();
                }
                if fast_changed {
                    self.fast_mode_changed();
                }
                // A running turn keeps its process: the next turn retires it (`start_turn`), as a restart waits.
                if self.turn.is_none() && (turbo_changed || self.conn.as_ref().is_some_and(|c| c.turbo)) {
                    self.enforce_turn_turbo_boundary().await;
                }
                let mode_changed = mode_changed && !turbo_changed;
                if mode_changed {
                    self.mode_changed().await;
                }
                if memory_changed {
                    // Claude Code's notes come or go on the memory screen.
                    memory::screen_changed(&self.hub, &self.cfg.id);
                }
                // The running turn finishes first: it may be the bot changing its own model (`update_bot`).
                if restart && self.turn.is_some() {
                    self.restart_after_turn = true;
                } else if restart {
                    self.restart_agent().await;
                }
                self.settle_chain(&old).await;
                self.rebase_input();
                self.rebase_if_due(RebaseCause::Patch, done_tx).await;
            }
            Cmd::Shutdown => return false,
        }
        true
    }

    /// When each change from the bot as it ran (`self.cfg`, `old` as saved) to `cfg` reaches its session
    /// (`tools_change`): its tools (connectors, computer use, team management, Codync's memory, the project's linked
    /// servers) by the agent and its cache, then the settings the agent reads only as it starts (its own memory where
    /// it resumes, `own_memory`; Claude Code's session messaging; the size it compacts at, which one under Claude Code's
    /// minimum changes all the same), last.
    fn reconfigured_applies(
        &self,
        old: &crate::store::BotConfig,
        cfg: &crate::store::BotConfig,
        own_memory: bool,
    ) -> Vec<Apply> {
        let linked = |c: &crate::store::BotConfig| crate::agent::project_settings::linked(c).map(str::to_owned);
        let project = match (linked(&self.cfg), linked(cfg)) {
            (before, after) if before == after => ToolsChange::None,
            (None, Some(_)) => ToolsChange::Added,
            _ => ToolsChange::Removed,
        };
        let tools = [
            ToolsChange::of(&self.cfg.connectors, &cfg.connectors),
            ToolsChange::switched(self.cfg.computer, cfg.computer),
            ToolsChange::switched(self.cfg.manage_team, cfg.manage_team),
            // Codync's memory tools come or go with Codync's memory (`chat::memory::on`, of the bot as saved).
            ToolsChange::switched(memory::on(old), memory::on(&self.base)),
            project,
        ];
        let settings = own_memory
            || cfg.agent_messaging != self.cfg.agent_messaging
            || super::compaction::agent_compact_at(cfg) != super::compaction::agent_compact_at(&self.cfg);
        let mut applies: Vec<Apply> = tools.into_iter().map(|change| self.connectors_reach(change)).collect();
        applies.push(tools_change::setting(settings, self.can_rebase()));
        applies
    }

    /// Changes that waited for the rebase apply before the next turn once none can come to the session (*Compact
    /// while idle* turned off, in this edit or after the one that made them wait): a setting the agent reads as it
    /// starts, or a server set that differs from the one it opened with.
    async fn apply_stranded(&mut self) {
        if self.restart_before_turn || self.conn.is_none() || self.can_rebase() {
            return;
        }
        let servers = match self.session_id.clone() {
            Some(sid) if !self.tools_wait() => self.servers_changed(&sid).await,
            _ => false,
        };
        if self.settings_waiting || servers {
            self.restart_before_turn = true;
            self.settings_waiting = false;
            opened_servers::forget(&self.hub.store, &self.cfg.id);
        }
    }

    /// How a change to the bot's tools reaches its session (`tools_change`): by the agent it runs, and whether the
    /// session may go on with the tools it has (its cache may still be warm, and they wait: `tools_wait`; no session:
    /// nothing to keep).
    fn connectors_reach(&self, change: tools_change::Change) -> Apply {
        let warm = self.session_id.as_deref().is_some_and(|sid| !self.session_cold(sid));
        tools_change::reach(change, self.adapter().defers_mcp_tools(), warm && self.tools_wait())
    }

    /// A turbo process is a permission boundary: a turn may only reuse it while the bot's mode and this turn's
    /// ceiling still allow it, and it may only start a new one when the official CLI can carry the flag. A restricted
    /// process left by a ceiling turn is retired the same way once a turn may use Turbo again.
    pub(super) async fn enforce_turn_turbo_boundary(&mut self) {
        let current = self.conn.as_ref().is_some_and(|c| c.turbo);
        let wanted = super::modes::turbo_process_wanted(&self.cfg, &self.hub, current);
        let acp = self.conn.as_ref().filter(|c| c.turbo != wanted).map(|c| c.acp.clone());
        if let Some(acp) = acp {
            tracing::info!(bot = %self.cfg.id, current, wanted, "retiring an agent process across a Turbo boundary");
            self.forget_row();
            let sid = self.turn_session.clone().or_else(|| self.session_id.clone());
            if let Some(sid) = sid.as_deref() {
                self.close_reopenable(sid).await;
            }
            self.restart_before_turn = true;
            acp.kill().await;
            self.background_lost();
            self.conn = None;
        }
    }

    /// Queues `item`, and starts it right away when the bot is free.
    async fn enqueue(&mut self, item: Queued, done_tx: &mpsc::UnboundedSender<Done>) {
        self.queue.push_back(item);
        if self.turn.is_none() {
            self.next_in_queue(done_tx).await;
        }
    }

    pub(super) async fn stop(&mut self) {
        self.hub.end_turn(&self.cfg.id);
        // A thread whose task waits between turns for an answer (its card's, its chat's) has no turn to cancel.
        let waited = self.turn.is_none()
            && self.cfg.is_thread()
            && (self.open_card.is_some() || rounds::waits(&self.hub, &self.cfg.id));
        // Stop means "stop everything": the question the bot left open goes too.
        self.expire_open_card(crate::chat::decision::Expiry::Stopped);
        if let Err(error) = self.hub.routines.drop_queued_follow_ups(&self.hub, &self.cfg.id) {
            tracing::error!(error = format!("{error:#}"), "couldn't drop queued follow-ups");
        }
        // Queued messages are dropped too: Stop means "stop everything".
        for queued in std::mem::take(&mut self.queue) {
            match queued {
                Queued::WorkflowStep(step) => {
                    self.hub.workflows.finish(&self.hub, &step, None, None, true);
                }
                // Conclusions are news the user still wants (a task's report among them): they wait in the store.
                Queued::Conclusions => self.queue.push_back(queued),
                // Its page keeps the outcome; a host restart doesn't bring back what the user stopped.
                Queued::BotReply(reply) => rounds::heard(&self.hub, &[reply.id().to_owned()], &[]),
                Queued::User { entry_id, .. } => {
                    if let Some(message) = self.hub.store.entry(&entry_id) {
                        self.cancel_waiting(message);
                    }
                }
                _ => {}
            }
        }
        self.cancel_turn().await;
        // A thread whose task waited for a sign-in has no turn to cancel: it no longer needs the user, and its box is
        // looked over again (its task stopped or gave way, so the thread ends).
        if waited
            || (self.turn.is_none()
                && self.cfg.is_thread()
                && self.hub.runtime(&self.id()).status == BotStatus::NeedsYou)
        {
            self.hub.set_runtime(&self.id(), |r| {
                r.status = BotStatus::Idle;
                r.activity.clear();
            });
            self.turn_over(Outcome::Stopped);
        }
        // Nor does one whose task waits on what its agent runs in the background: that stops with its agent.
        if self.turn.is_none() && self.cfg.is_thread() && self.runs_in_background() {
            self.hub.set_runtime(&self.id(), |r| r.background.clear());
            self.kill_agent().await;
            self.turn_over(Outcome::Stopped);
        }
    }

    /// Cancels the user's messages up to `seen` that the chat shows as queued while this actor doesn't have them yet
    /// (`chat::messages` saves a message, then hands it over): Stop came in between, and they would run after it.
    fn stop_on_the_way(&self, seen: i64) {
        for message in self.hub.store.queued_until(&self.cfg.id, seen) {
            self.cancel_waiting(message);
            crate::analytics::stop_crossed_message(&self.hub, &self.cfg.backend);
        }
    }

    async fn stop_workflow(&mut self, step_id: &str) {
        self.queue.retain(|queued| !matches!(queued, Queued::WorkflowStep(id) if id == step_id));
        if self.active_workflow.as_deref() == Some(step_id) {
            self.cancel_turn().await;
        } else {
            self.hub.workflows.finish(&self.hub, step_id, None, None, true);
        }
    }

    /// Stops the running turn only (queued ones stay), or the compaction that runs in place while none does.
    pub(super) async fn cancel_turn(&mut self) {
        if self.turn.is_none() {
            return self.stop_in_place().await;
        }
        self.stop_requested = true;
        // A host that dies from here neither resumes the turn nor takes its agent over: what the user stopped stays
        // stopped. Both are written before the stop goes out.
        self.set_inflight(false);
        self.keep_row().await;
        self.expire_decisions(crate::chat::decision::Expiry::Stopped);
        self.cancel_deadline.get_or_insert_with(|| Instant::now() + CANCEL_GRACE);
        self.files.cancel();
        let ids: Vec<String> = self.perms.keys().cloned().collect();
        for id in ids {
            self.answer_permission(&id, None).await;
        }
        self.expire_network_cards();
        crate::actions::turn_stopped(&self.hub, &self.cfg.id);
        self.action_cards.clear();
        if let (Some(c), Some(sid)) = (&self.conn, &self.turn_session) {
            let _ = c.acp.session(sid).cancel().await;
            let unspoken = self.agent_text.is_empty() && self.tools.is_empty() && matches!(self.seg, Seg::None);
            if unspoken
                && c.sessions.answers_early_stops_late()
                && let (Some(id), Some(sent)) = (self.prompt_id, self.prompt_sent)
            {
                let (session, cwd) = (sid.clone(), self.cfg.cwd.clone());
                c.acp.end_late_stop(StoppedPrompt { id, session, cwd, sent });
            }
            // A compaction no cancel reaches ends with its agent, whose session then reopens as it was. Beside work the
            // agent runs, which would end too, it has the time any turn has to end by itself.
            if self.prompt_id.is_some_and(|id| c.acp.compacts_on(id)) && !background_work(&c.acp).await {
                self.kill_agent().await;
            }
        }
    }

    /// A new agent, model, command, folder or memory: the agent starts again with a fresh context.
    pub(super) async fn restart_agent(&mut self) {
        self.files.cancel();
        self.kill_agent().await;
        for slot in self.run_slots() {
            self.set_session(Some(&slot), None);
        }
        self.forget_session();
    }

    pub(super) async fn next_in_queue(&mut self, done_tx: &mpsc::UnboundedSender<Done>) {
        // Everything waits for a compaction in place, which goes on in the session it would run in.
        if self.in_place.is_some() {
            return;
        }
        // A rewind stopped the turn that just ended: it goes first, and takes what waited after its message.
        self.finish_rewind().await;
        // Before the next round's first turn, which may wait here already.
        self.end_round().await;
        if self.turn.is_none() && std::mem::take(&mut self.restart_after_turn) {
            self.restart_agent().await;
        }
        let main = Lane::main(&self.cfg.id);
        while self.turn.is_none() && self.in_place.is_none() && !self.queue.is_empty() {
            // What the rest of the queue works on is the user's, or this computer's own: only bot replies, held
            // reports/answers or restricted messages carry a ceiling. Don't retire a process here before the item's
            // own access is known (a restricted Group, BotReply or thread sets it below).
            self.turn_carried = None;
            self.own_row = false;
            self.turn_hops = 0;
            self.hold_turn();
            // A turn that comes back to the chat waits for a rebase that is due. The user's own `/compact` is that rebase,
            // and a call's opening doesn't wait: someone is on the line.
            let returns = match self.queue.front() {
                Some(Queued::User { lane, text, .. }) if *lane == main && !self.is_compact(text) => {
                    Some(RebaseCause::Message)
                }
                Some(Queued::BotReply(_) | Queued::Watchdog(_) | Queued::FollowUp(_)) => Some(RebaseCause::NextTurn),
                // A thread's end (its report is a conclusion) may also free the bot's own chat for it.
                Some(Queued::Conclusions) => Some(RebaseCause::ThreadEnd),
                _ => None,
            };
            if let Some(cause) = returns
                && self.check_rebase(cause).await
            {
                continue;
            }
            match self.queue.front() {
                Some(Queued::WorkflowStep(_)) => {
                    let Some(Queued::WorkflowStep(id)) = self.queue.pop_front() else {
                        unreachable!("front is a workflow step")
                    };
                    self.active_workflow = Some(id.clone());
                    match crate::workflows::agent_begin(&self.hub, &id) {
                        Ok(Some(prepared)) => {
                            self.routine_deadline = Some(Instant::now() + prepared.timeout);
                            let result = self.start_turn(prepared.lane, &[], &prepared.prompt, false, done_tx).await;
                            if let Err(error) = result {
                                self.start_error(error, done_tx).await;
                            }
                            // Still the step's turn, on the bot's own agent or the next in its list.
                            if self.active_workflow.is_some()
                                && let Err(error) = crate::workflows::agent_mark_started(&self.hub, &id)
                            {
                                tracing::warn!(error = format!("{error:#}"), "couldn't mark a workflow step started");
                            }
                        }
                        Ok(None) => self.active_workflow = None,
                        Err(error) => self.settle_step(None, Some(&format!("{error:#}")), false),
                    }
                    continue;
                }
                Some(Queued::BotReply(_)) => {
                    // Replies that came in while the bot worked are one turn, as the user's messages are, those a
                    // network rule holds to the same level: a turn that can't start under a ceiling takes no other
                    // bot's reply down with it.
                    let mut replies: Vec<crate::chat::team::BotReply> = Vec::new();
                    while let Some(Queued::BotReply(next)) = self.queue.front()
                        && replies.first().is_none_or(|first| first.hold() == next.hold())
                    {
                        if let Some(Queued::BotReply(reply)) = self.queue.pop_front() {
                            replies.push(reply);
                        }
                    }
                    let hold = replies.first().map_or(crate::chat::team::Hold::FREE, crate::chat::team::BotReply::hold);
                    self.turn_carried = Some(hold);
                    self.own_row = replies.iter().any(crate::chat::team::BotReply::is_under_own_row);
                    self.turn_hops = replies.iter().map(crate::chat::team::BotReply::hops).max().unwrap_or(0);
                    self.replies = Some(Replies::Unheard);
                    let prompt = crate::chat::team::reply_prompt(&replies, hold.access());
                    if let Err(e) = self.start_turn(main.clone(), &[], &prompt, false, done_tx).await {
                        self.start_error(e, done_tx).await;
                    }
                    // Only once an agent has the prompt, the bot's own or the next in its list (or the turn failed
                    // where the user sees it): a host restart before that tells them again. From then on a restart
                    // resumes the turn: the one write that takes them also marks it running.
                    let runs = self.turn.is_some();
                    self.replies = runs.then_some(Replies::Heard);
                    let running = (runs && self.resumes()).then(|| self.inflight_row(true));
                    let ids: Vec<String> = replies.iter().map(|reply| reply.id().to_owned()).collect();
                    rounds::heard(&self.hub, &ids, running.as_slice());
                    continue;
                }
                Some(Queued::Conclusions) => {
                    self.queue.pop_front();
                    // Another turn took them, or none are left: nothing to read.
                    let Some(taken) = crate::chat::team::conclusion::take(&self.hub, &self.cfg.id) else {
                        continue;
                    };
                    self.conclusions = taken.keys;
                    self.host_turn = Some(HostTurn::Conclusions { work: taken.work });
                    self.turn_hops = taken.hops;
                    if let Err(e) = self.start_turn(main.clone(), &[], &taken.prompt, false, done_tx).await {
                        self.start_error(e, done_tx).await;
                    }
                    continue;
                }
                Some(Queued::Watchdog(_)) => {
                    let Some(Queued::Watchdog(stuck)) = self.queue.pop_front() else {
                        unreachable!("front is the watchdog's")
                    };
                    // The task ended or was set aside while this waited: nothing is left to look at.
                    let Some((prompt, hops)) = stuck.turn(&self.hub.store, &self.cfg.id) else { continue };
                    self.host_turn = Some(HostTurn::Watchdog);
                    self.turn_hops = hops;
                    if let Err(e) = self.start_turn(main.clone(), &[], &prompt, false, done_tx).await {
                        self.start_error(e, done_tx).await;
                    }
                    continue;
                }
                Some(Queued::Prompt { .. }) => {
                    let Some(Queued::Prompt { text, call }) = self.queue.pop_front() else {
                        unreachable!("front is a prompt")
                    };
                    self.host_turn = Some(HostTurn::Opening);
                    self.prompt_call = call;
                    if let Err(e) = self.start_turn(main.clone(), &[], &text, false, done_tx).await {
                        self.start_error(e, done_tx).await;
                    }
                    continue;
                }
                Some(Queued::FollowUp(_)) => {
                    let Some(Queued::FollowUp(id)) = self.queue.pop_front() else {
                        unreachable!("front is a follow-up")
                    };
                    match self.hub.routines.begin_follow_up(&self.hub, &self.cfg.id, &id) {
                        Ok(Some(begun)) => {
                            self.host_turn = Some(HostTurn::FollowUp);
                            self.hub.routines.resume_follow_up(&self.cfg.id, begun.chain);
                            self.turn_hops = begun.hops;
                            if let Err(e) = self.start_turn(main.clone(), &[], &begun.prompt, false, done_tx).await {
                                self.start_error(e, done_tx).await;
                            }
                        }
                        // Cancelled while it waited for its turn.
                        Ok(None) => {}
                        Err(error) => {
                            tracing::error!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't begin a follow-up");
                        }
                    }
                    continue;
                }
                Some(Queued::Group(_)) => {
                    let Some(Queued::Group(mut turn)) = self.queue.pop_front() else {
                        unreachable!("front is a group turn")
                    };
                    // A newer message in the room (or Stop) ended the room turn that queued this.
                    if turn.page.is_none()
                        && (turn.reply.is_closed() || !self.hub.groups.current(&turn.lane, turn.epoch))
                    {
                        continue;
                    }
                    match self.prepare_group(&mut turn) {
                        Ok(true) => {}
                        // Nothing is left of what it was for.
                        Ok(false) => {
                            let _ = turn.reply.send(Ok(None));
                            continue;
                        }
                        Err(error) => {
                            tracing::warn!(bot = self.cfg.id, error = format!("{error:#}"), "group turn dropped");
                            if turn.page.is_some() {
                                self.active_group = Some(*turn);
                                self.complete_group(Err(error), false);
                            }
                            continue;
                        }
                    }
                    let (lane, prompt, kind) = (turn.lane.clone(), turn.prompt.clone(), turn.asked.kind);
                    let resumed = turn.page.as_ref().is_some_and(rounds::Turn::is_cut_off);
                    // What it brings (a reply from a stricter side) or reads there (`group::held_at`) holds the turn.
                    self.active_group = Some(*turn);
                    self.hold_turn();
                    self.side_turn_began(if kind == TurnKind::Room { "user" } else { "message" });
                    if let Err(e) = self.start_turn(lane, &[], &prompt, resumed, done_tx).await {
                        self.start_error(e, done_tx).await;
                    }
                    continue;
                }
                Some(Queued::Rebase(_)) => {
                    let Some(Queued::Rebase(rebase)) = self.queue.pop_front() else {
                        unreachable!("front is a rebase")
                    };
                    self.start_rebase(rebase, done_tx).await;
                    continue;
                }
                _ => {}
            }
            // Messages sent while the agent worked go out together as its next turn
            // without crossing a bot request or reply, another lane, or a different message level: each gets its own
            // turn so a user's waiting message and an outside app's never open one turn together.
            let Some(Queued::User { lane, entry_id, .. }) = self.queue.front() else { continue };
            let lane = lane.clone();
            let typed =
                |id: &str| self.cfg.in_box() && self.hub.store.entry(id).is_some_and(|e| work::direct_input(&e.data));
            let first_typed = typed(entry_id);
            let first_hold = self.entries_hold(std::slice::from_ref(entry_id));
            let mut batch = Vec::new();
            while let Some(Queued::User { lane: l, entry_id: next_id, .. }) = self.queue.front()
                && *l == lane
                && typed(next_id) == first_typed
                && self.entries_hold(std::slice::from_ref(next_id)) == first_hold
            {
                if let Some(Queued::User { entry_id, text, .. }) = self.queue.pop_front() {
                    batch.push((entry_id, text));
                }
            }
            let ids: Vec<String> = batch.iter().map(|(id, _)| id.clone()).collect();
            let text = batch.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n\n");
            // A handoff waiting in the chat starts a new conversation with this message, as does one already taken
            // for a turn that couldn't start.
            if lane == main {
                self.handoff = self.take_handoff().or_else(|| self.handoff.take());
            }
            let manual = if lane == main && batch.len() == 1 { self.manual_rebase(&text).await } else { None };
            let text = manual.unwrap_or(text);
            if let Err(e) = self.start_turn(lane, &ids, &text, false, done_tx).await {
                self.start_error(e, done_tx).await;
            }
        }
    }

    pub(super) fn start_failed(&mut self, e: &anyhow::Error) {
        // A rebase's compaction that never started (the threshold's, or the user's `/compact`) ran nothing to finish.
        self.rebase_dropped();
        if self.turn.is_some() {
            self.report_turn(false, Some(e), "start_failed");
        }
        self.complete_group(Err(anyhow!("couldn't start: {e:#}")), false);
        let asked = self.note_routine_setup(e);
        if !self.invite_folder_trust(e) && (asked || !self.invite_sign_in(e)) {
            // `{:#}` keeps the reason ("starting `npx …`: EACCES"), not just "agent process exited".
            self.failure_notice(e, &format!("Couldn't start the agent: {e:#}"), "start_failed");
        }
        self.settle_step(None, Some(&format!("{e:#}")), false);
        let cant_hold = self.cfg.is_thread()
            && self.hub.ceilings.held(&self.cfg.id).is_from_message()
            && crate::agent::fallback::reason::of(e) == Some(crate::agent::fallback::Reason::ModeMissing);
        let goes_on = if cant_hold {
            let entries = std::mem::take(&mut self.turn_all_entries);
            let idle = self.queue.is_empty()
                && !self.runs_in_background()
                && self.open_card.is_none()
                && !rounds::waits(&self.hub, &self.cfg.id);
            work::peer::cant_hold(&self.hub, &self.cfg, &entries, idle);
            None
        } else {
            self.end_task(|| Outcome::start_failed(e))
        };
        self.forget_tried();
        // What the chain carried in (a recap, a takeover) was this turn's; the user's handoff waits for the next.
        self.relay.carried = None;
        self.turn = None;
        self.turn_carried = None;
        self.replies = None;
        self.end_host_turn(false);
        memory::turns::drop_turn(&self.cfg.id);
        self.set_inflight(false);
        let needs = self.needs_after(goes_on.as_ref());
        self.hub.set_runtime(&self.id(), |r| {
            r.status = if needs.is_some() {
                BotStatus::NeedsYou
            } else if cant_hold {
                BotStatus::Idle
            } else {
                BotStatus::Failed
            };
            r.activity = needs.unwrap_or_else(|| if cant_hold { String::new() } else { "Couldn't start".into() });
            r.started_at = None;
            r.lane = None;
            r.message = None;
            r.session = None;
        });
        self.wait_for_sign_in(goes_on.as_ref());
        self.wait_for_folder_trust(goes_on.as_ref());
        self.hub.end_turn(&self.cfg.id);
    }

    /// The host-started turn is over; what it was, for the turn's end to act on. `answered`: the agent ended it
    /// with a reply of its own.
    pub(super) fn end_host_turn(&mut self, answered: bool) -> Option<HostTurn> {
        let ended = self.host_turn.take();
        match ended {
            Some(HostTurn::FollowUp) => self.hub.routines.end_follow_up(&self.cfg.id),
            // Read to its end, they are handed on; else they wait for the chat's next turn of conclusions, or a restart.
            Some(HostTurn::Conclusions { .. }) => {
                let keys = std::mem::take(&mut self.conclusions);
                if answered {
                    crate::chat::team::conclusion::read(&self.hub, &self.cfg.id, &keys);
                }
            }
            Some(HostTurn::Opening | HostTurn::Watchdog | HostTurn::Own) | None => {}
        }
        ended
    }

    /// The turn is over, however it ended (or never began): a thread's task says how and its bot gets the report;
    /// the tasks a bot added in the turn may start. Whether the thread's task goes on with what the turn left running
    /// instead, which then stays as it is ([`work::finished`]).
    pub(super) fn turn_over(&mut self, outcome: Outcome) -> bool {
        self.hub.mark_turn_ended(&self.cfg.id);
        if !self.cfg.is_thread() {
            work::turn_over(&self.hub, &self.cfg.id, matches!(outcome, Outcome::Stopped));
            return false;
        }
        let goes_on = work::finished(&self.hub, &self.cfg, outcome);
        if !goes_on {
            // Its task's next round begins from what runs then.
            self.detached_before = None;
        }
        goes_on
    }

    /// Readies `turn` as it starts: a room's shows the room as it is now, a page's what its side reads there, in a new
    /// session when this one is from an earlier round. False when nothing is left of what it was for.
    fn prepare_group(&mut self, turn: &mut GroupTurn) -> Result<bool> {
        if turn.page.is_none() {
            crate::chat::group::refresh(&self.hub, turn, self.side())?;
            if let Some(chain) = turn.asked.follow_up {
                self.hub.routines.resume_follow_up(&self.cfg.id, chain);
            }
            return Ok(true);
        }
        match rounds::ready(&self.hub, turn, self.side(), self.session_id.is_some())? {
            rounds::Ready::Over => return Ok(false),
            rounds::Ready::Runs { afresh: true } => self.start_afresh(),
            rounds::Ready::Runs { afresh: false } => {}
        }
        self.round = turn.page.as_ref().map(rounds::Turn::round);
        Ok(true)
    }

    /// The running turn in a room or on a page is over, as `result` says: its page takes note first (`rounds::ended`),
    /// then whoever handed it over hears so. `left`: its agent still runs something it will say more of.
    pub(super) fn complete_group(&mut self, result: Result<Option<String>>, left: bool) {
        let Some(turn) = self.active_group.take() else { return };
        self.hub.mark_turn_ended(&self.cfg.id);
        if turn.asked.follow_up.is_some() {
            self.hub.routines.end_follow_up(&self.cfg.id);
        }
        rounds::ended(&self.hub, self.side(), &turn, &result, left);
        let _ = turn.reply.send(result);
    }

    /// Grok Bot's upgrade resume: the previous host process stopped mid-turn, so
    /// the agent is told, in the same session, to finish without redoing steps.
    pub(super) async fn resume_interrupted(&mut self, lane: Lane, done_tx: &mpsc::UnboundedSender<Done>) {
        let inflight = Inflight::load(&self.hub.store, &self.cfg.id).map(|turn| turn.under_row_now(&self.hub.store));
        let follow_up = inflight.and_then(|turn| turn.follow_up);
        let hold = inflight.and_then(|turn| turn.hold);
        self.set_inflight(false);
        self.resume_chain(inflight.map_or(0, |turn| turn.hops));
        if self.session_id.is_none() {
            self.turn_over(Outcome::Failed(Failure::Restart, work::CUT_OFF.into()));
            return;
        }
        self.turn_carried = hold;
        self.own_row = inflight.is_some_and(|turn| turn.own_row);
        let prompt = if let Some(chain) = follow_up {
            // Still the follow-up's turn: a `(pass)` stays silent and alerts no one, and a follow-up it sets
            // continues the chain it was in.
            self.host_turn = Some(HostTurn::FollowUp);
            self.hub.routines.resume_follow_up(&self.cfg.id, chain);
            prompt::note(
                NoteKind::Restart,
                &format!(
                    // interface-text-ok: the agent reads it
                    "{RESUME_PROMPT} This is still the follow-up you set for yourself. If there is nothing worth telling the user yet, return exactly (pass)."
                ),
            )
        } else {
            prompt::note(NoteKind::Restart, RESUME_PROMPT)
        };
        let cut_off = self.kept_turn();
        match self.start_turn(lane.clone(), &[], &prompt, true, done_tx).await {
            // Still the cut-off turn's messages: it moves on as it would have.
            Ok(()) if self.turn.is_some() => self.relay_restored(&lane, cut_off),
            Ok(()) => {}
            // It couldn't start: the cut-off turn is restored all the same, so the chain can still move it on.
            Err(e) => {
                self.relay_restored(&lane, cut_off);
                self.start_error(e, done_tx).await;
            }
        }
    }

    /// The turn that was cut off, or is taken over, goes on as far into its chain as its row says, and a thread's work
    /// with it.
    pub(super) fn resume_chain(&mut self, hops: u8) {
        self.turn_hops = hops;
        work::thread_turn_resumes(&self.hub, &self.cfg, hops);
    }

    /// Whether a host restart resumes the turn starting now. A room turn isn't (the room that waited is gone). Nor is a call's
    /// opening (the call is over). A reply turn is, and so is a follow-up, which is gone from the list by now. A held
    /// turn is resumed held (`Inflight::hold`), words from elsewhere included. Nor is a workflow step: its run doesn't
    /// outlive the host.
    pub(super) fn resumes(&self) -> bool {
        self.active_group.is_none() && self.host_turn.is_none_or(HostTurn::resumed) && self.active_workflow.is_none()
    }

    /// Marks a turn in the bot's own chat as running across host restarts (see [`Self::resume_interrupted`]); a
    /// follow-up's turn is marked as one, with its place in its chain, and a held turn keeps its hold.
    pub(super) fn set_inflight(&self, on: bool) {
        if let Err(error) = self.hub.store.update_entries_kv(&[], &[], &[], &[self.inflight_row(on)]) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the running turn");
        }
    }

    /// The row [`Self::set_inflight`] saves, for a write that saves it with others.
    pub(super) fn inflight_row(&self, on: bool) -> crate::store::Put {
        let turn = on.then(|| {
            let follow_up = (self.host_turn == Some(HostTurn::FollowUp))
                .then(|| self.hub.routines.follow_up_chain(&self.cfg.id).unwrap_or(0));
            let held = self.hub.ceilings.held(&self.cfg.id);
            let hold = held.access().is_ceiling().then_some(held);
            let hops = crate::chat::team::limit::hops(&self.hub, &self.cfg.id);
            Inflight { started: now_ms(), follow_up, hold, own_row: self.own_row, hops }
        });
        Inflight::put(&self.cfg.id, turn)
    }
}

#[cfg(all(test, unix))]
pub(super) mod turbo_tests {
    use super::*;
    use crate::agent::bot::cache_ttl::Turn;
    use crate::agent::bot::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
    use crate::chat::calls::context::tests::hub;
    use crate::chat::group::{Asked, GroupTurn, TurnKind};
    use crate::chat::team::control::Level;
    use crate::store::rounds::Levels;
    use codync_agent::acp::{Incoming, copilot};
    use codync_agent::modes::BYPASS as TURBO;
    use codync_mem::cache_ttl::{CacheTtl, Source};
    use codync_mem::compaction as rules;
    use codync_network::Access;
    use serde_json::{Value, json};
    use std::time::Duration;
    use tokio::sync::oneshot;

    pub(in crate::agent::bot) const PROCESS_EXIT: Duration = Duration::from_secs(20);

    pub(in crate::agent::bot) fn fixture_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-turbo-regression-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create the fixture folder");
        dir
    }

    fn calls(log: &std::path::Path) -> Vec<Value> {
        std::fs::read_to_string(log)
            .unwrap_or_default()
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("one ACP call"))
            .collect()
    }

    pub(in crate::agent::bot) async fn wait_for_prompts(
        log: &std::path::Path,
        count: usize,
        label: &str,
    ) -> Vec<Value> {
        wait_for_calls(log, "session/prompt", count, label).await;
        calls(log)
    }

    /// The calls of `method` that reached an ACP process, once there are `count` of them.
    pub(in crate::agent::bot) async fn wait_for_calls(
        log: &std::path::Path,
        method: &str,
        count: usize,
        label: &str,
    ) -> Vec<Value> {
        tokio::time::timeout(PROCESS_EXIT, async {
            loop {
                let of_method: Vec<Value> = calls(log).into_iter().filter(|c| c["method"] == method).collect();
                if of_method.len() >= count {
                    return of_method;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{label}: no {method} reached an ACP process"))
    }

    async fn wait_for_exit(pid: u32) {
        tokio::time::timeout(PROCESS_EXIT, async {
            loop {
                // SAFETY: signal 0 only checks whether the old fixture process still exists.
                if unsafe { libc::kill(pid as libc::pid_t, 0) } != 0
                    && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
                {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the old Turbo process {pid} stayed alive"));
    }

    fn assert_restricted(log: &[Value], label: &str) {
        let prompts: Vec<_> = log.iter().filter(|c| c["method"] == "session/prompt").collect();
        assert!(!prompts.is_empty(), "{label}: no prompt reached a process: {log:?}");
        assert!(
            prompts.iter().all(|c| c["turbo"] == false),
            "{label}: a prompt reached an unrestricted process: {log:?}"
        );
        assert!(
            log.iter()
                .any(|c| c["method"] == "session/resume" && c["turbo"] == false && c["params"]["sessionId"] == SID),
            "{label}: the session id wasn't kept: {log:?}"
        );
    }

    fn pid(fixture: &TurboFixture) -> u32 {
        fixture.actor.conn.as_ref().and_then(|c| c.acp.pid()).expect("the fixture process has a pid")
    }

    fn reply(access: Access) -> crate::chat::team::BotReply {
        crate::chat::team::BotReply::with_access(access)
    }

    /// A turn on a report held to `access` in a room of the fixture's bot, and the room's wait for its end, without which
    /// the turn is dropped.
    fn group_turn(fixture: &TurboFixture, access: Access) -> (GroupTurn, oneshot::Receiver<Result<Option<String>>>) {
        let group = format!("{}-room", fixture.actor.cfg.id);
        let mut group_cfg = crate::chat::calls::context::tests::bot(&group, "Room", &fixture.actor.cfg.cwd);
        group_cfg.kind = crate::store::BotKind::Group;
        group_cfg.members = vec![fixture.actor.cfg.id.clone()];
        fixture.actor.hub.store.save_bot(&group_cfg).expect("save group");
        fixture.actor.hub.store.save_bot(&fixture.actor.cfg).expect("save group member");
        let lane = Lane::main(&group);
        let epoch = fixture.actor.hub.groups.start_test_epoch(&lane);
        let (reply, ends) = oneshot::channel();
        let turn = GroupTurn {
            lane,
            asked: Asked {
                kind: TurnKind::Report,
                lead: None,
                hops: 0,
                hold: crate::chat::team::Hold::message(access),
                follow_up: None,
            },
            prompt: "a restricted room report".into(),
            shown: 0,
            epoch,
            fresh: false,
            reply,
            answers: Vec::new(),
            page: None,
        };
        (turn, ends)
    }

    /// A room that asks a busy member again is answered once, by a turn that shows it all. What else waits there for that
    /// member keeps its place.
    #[tokio::test]
    async fn a_rooms_next_ask_takes_the_place_of_its_last_and_of_nothing_else() {
        crate::agent::init_runtime();
        let dir = fixture_dir("asks");
        let cfg = turbo_cfg("asks", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        let mut room = Vec::new();
        for (kind, words) in [
            (TurnKind::Report, "runs"),
            (TurnKind::Room, "first ask"),
            (TurnKind::Report, "report"),
            (TurnKind::Mentioned, "mention"),
            (TurnKind::FollowUp, "follow-up"),
            (TurnKind::Room, "second ask"),
        ] {
            let (mut turn, ends) = group_turn(&fixture, Access::Allow);
            (turn.asked.kind, turn.prompt) = (kind, words.into());
            room.push(ends);
            Box::pin(fixture.actor.on_cmd(Cmd::Group(Box::new(turn)), &done_tx)).await;
        }
        let words =
            |queued: &Queued| if let Queued::Group(turn) = queued { turn.prompt.clone() } else { String::new() };
        let waiting: Vec<_> = fixture.actor.queue.iter().map(words).collect();
        assert_eq!(waiting, ["report", "mention", "follow-up", "second ask"]);
    }

    /// A follow-up's turn in a room is marked as that follow-up's from its start to its end, however long the room waits.
    #[tokio::test]
    async fn a_group_turn_is_its_follow_ups_from_start_to_end() {
        crate::agent::init_runtime();
        let dir = fixture_dir("follow-up");
        let cfg = turbo_cfg("follow-up", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let (mut turn, _ends) = group_turn(&fixture, Access::Allow);
        (turn.asked.kind, turn.asked.follow_up) = (TurnKind::FollowUp, Some(3));
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture.actor.queue.push_back(Queued::Group(Box::new(turn)));
        Box::pin(fixture.actor.next_in_queue(&done_tx)).await;
        let (hub, chat) = (fixture.actor.hub.clone(), fixture.actor.cfg.id.clone());
        assert_eq!(hub.routines.follow_up_chain(&chat), Some(3), "what it sets is the fourth in a row");
        fixture.actor.complete_group(Ok(None), false);
        assert_eq!(hub.routines.follow_up_chain(&chat), None);
    }

    /// Replies are heard once an agent has them, the bot's own or, with that one out of usage, the next in its list: a
    /// restart resumes the turn on whichever runs it.
    #[tokio::test]
    async fn a_turn_on_replies_is_resumed_on_whichever_agent_runs_it() {
        crate::agent::init_runtime();
        let dir = fixture_dir("replies");
        let mut cfg = turbo_cfg("replies", &dir, None, false);
        cfg.fallbacks = vec![crate::store::Fallback {
            backend: cfg.backend.clone(),
            command: Some(format!("python3 -X utf8 -u '{}'", dir.join("turbo_acp.py").display())),
            ..Default::default()
        }];
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        let resumes = |actor: &Actor| Inflight::load(&actor.hub.store, &actor.cfg.id).is_some();
        actor.queue.push_back(Queued::BotReply(reply(Access::Allow)));
        Box::pin(actor.next_in_queue(&done_tx)).await;
        assert!(actor.turn.is_some() && resumes(actor), "its agent has them");

        let limit = codync_agent::acp::RpcError {
            code: -32603,
            message: "out of usage".into(),
            kind: Some("rate_limit".into()),
        };
        assert!(Box::pin(actor.fall_back(&limit.into(), &done_tx)).await, "the next agent takes it");
        assert!(actor.cfg.command.is_some() && resumes(actor), "the turn runs on the fallback");
        assert!(matches!(actor.source(), crate::analytics::TurnSource::Bot), "it is still the replies' turn");
    }

    /// The user's message starts a thread's count over, and a restart in the middle of its turn keeps that, however far
    /// its task came before.
    #[tokio::test]
    async fn a_threads_turn_goes_on_after_a_restart_as_far_into_its_chain_as_it_was() {
        crate::agent::init_runtime();
        let dir = fixture_dir("thread-chain");
        let cfg = turbo_cfg("thread-chain", &dir, Some("owner"), false);
        let mut fixture = turbo_test_actor(hub(), cfg.clone(), &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        let hub = actor.hub.clone();
        for cfg in [&turbo_cfg("owner", &dir, None, false), &cfg] {
            hub.store.save_bot(cfg).expect("saved");
        }
        let task = json!({"id": "t", "title": "Docs", "brief": "x", "status": "working", "order": 0, "createdAt": 0,
            "startedAt": 1, "thread": cfg.id, "hops": 7});
        hub.store.kv_set("work.owner", &json!([task]).to_string()).expect("saved");
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        let into = |actor: &Actor| (actor.turn.is_some(), crate::chat::team::limit::hops(&hub, &cfg.id));
        let lane = actor.lane.clone();
        let typed = hub.add_entry(&lane, crate::store::EntryKind::User, 1, &json!({"text": "go on"})).expect("typed");
        actor.start_turn(lane.clone(), &[typed.id], "go on", false, &done_tx).await.expect("starts");
        assert_eq!(into(actor), (true, 0), "a chain of the user's");

        // The next host has the task's count and the turn's row.
        work::thread_turn_resumes(&hub, &cfg, 7);
        actor.turn = None;
        Box::pin(actor.resume_interrupted(lane, &done_tx)).await;
        assert_eq!(into(actor), (true, 0), "the row says how far this turn is");
    }

    fn external_thread(owner: &mut TurboFixture, id: &str, level: Level) -> Lane {
        let task = json!({
            "id": "task-restricted", "title": "Restricted thread", "brief": "a restricted thread turn",
            "source": {"kind": "user"}, "status": "working", "order": 0, "createdAt": 0, "startedAt": 1,
            "thread": id, "startedBy": {"client": "external", "label": "App", "level": level},
        });
        let key = format!("work.{}", owner.actor.cfg.id);
        let mut tasks: Vec<Value> =
            owner.actor.hub.store.kv_get(&key).and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default();
        tasks.push(task);
        owner.actor.hub.store.kv_set(&key, &Value::Array(tasks).to_string()).expect("save task");
        let mut thread_cfg =
            turbo_cfg(id, std::path::Path::new(&owner.actor.cfg.cwd), Some(&owner.actor.cfg.id), false);
        thread_cfg.cwd.clone_from(&owner.actor.cfg.cwd);
        owner.actor.hub.store.save_bot(&thread_cfg).expect("save thread bot");
        owner.actor.cfg = thread_cfg;
        owner.actor.base = owner.actor.cfg.clone();
        owner.actor.lane = Lane::main(id);
        owner.actor.lane.clone()
    }

    async fn assert_request_boundary(access: Access) {
        crate::agent::init_runtime();
        let dir = fixture_dir("request");
        let cfg = turbo_cfg("turbo-request", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let old = pid(&fixture);
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture.actor.turn_carried = Some(crate::chat::team::Hold::message(access));
        fixture
            .actor
            .start_turn(fixture.actor.lane.clone(), &[], "a restricted request", false, &done_tx)
            .await
            .expect("restricted turn starts");
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted request").await;
        assert_restricted(&log, "a restricted request");
    }

    #[tokio::test]
    async fn a_request_held_to_ask_retires_turbo_before_its_prompt() {
        Box::pin(assert_request_boundary(Access::Ask)).await;
    }

    #[tokio::test]
    async fn a_request_held_to_auto_retires_turbo_before_its_prompt() {
        Box::pin(assert_request_boundary(Access::Auto)).await;
    }

    async fn assert_reply_boundary(access: Access) {
        crate::agent::init_runtime();
        let dir = fixture_dir("reply");
        let cfg = turbo_cfg("turbo-reply", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let old = pid(&fixture);
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture.actor.queue.push_back(Queued::BotReply(reply(access)));
        Box::pin(fixture.actor.next_in_queue(&done_tx)).await;
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted reply").await;
        assert_restricted(&log, "a restricted bot reply");
    }

    #[tokio::test]
    async fn a_reply_held_to_ask_retires_turbo_before_its_prompt() {
        Box::pin(assert_reply_boundary(Access::Ask)).await;
    }

    #[tokio::test]
    async fn a_reply_held_to_auto_retires_turbo_before_its_prompt() {
        Box::pin(assert_reply_boundary(Access::Auto)).await;
    }

    async fn assert_group_boundary(access: Access) {
        crate::agent::init_runtime();
        let dir = fixture_dir("group");
        let cfg = turbo_cfg("turbo-group", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let old = pid(&fixture);
        let (turn, _ends) = group_turn(&fixture, access);
        fixture.actor.queue.push_back(Queued::Group(Box::new(turn)));
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        Box::pin(fixture.actor.next_in_queue(&done_tx)).await;
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted group").await;
        assert_restricted(&log, "a restricted group report");
    }

    #[tokio::test]
    async fn a_group_report_held_to_ask_retires_turbo_before_its_prompt() {
        Box::pin(assert_group_boundary(Access::Ask)).await;
    }

    #[tokio::test]
    async fn a_group_report_held_to_auto_retires_turbo_before_its_prompt() {
        Box::pin(assert_group_boundary(Access::Auto)).await;
    }

    /// A page's round gained words held to Ask since the side's last turn there: the process that started in Turbo for
    /// a free turn is replaced before it reads them, in the same session.
    #[tokio::test]
    async fn a_page_turn_that_reads_held_words_is_held_before_its_prompt() {
        crate::agent::init_runtime();
        let dir = fixture_dir("page");
        let cfg = turbo_cfg("turbo-page", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let old = pid(&fixture);
        let page = group_turn(&fixture, Access::Allow).0.lane;
        let (hub, me) = (fixture.actor.hub.clone(), fixture.actor.cfg.id.clone());
        let mut talk = hub.store.bot(&page.chat).expect("read").expect("the group").config;
        talk.conversation = Some(crate::store::Conversation::default());
        hub.store.save_bot(&talk).expect("a conversation");
        hub.change_rounds(|c| {
            let (round, _) = c.join(&page.chat, "other", &Levels::default())?;
            // It had a turn in it, so its session goes on.
            c.side(&page.chat, round.n, &me, |_, state| state.turns = 1)
        })
        .expect("a round");
        let held = json!({"text": "HELD WORDS", "final": true, "author": "other", "level": "ask"});
        hub.add_entry(&page, crate::store::EntryKind::Agent, 1, &held).expect("a line");
        hub.add_entry(&page, crate::store::EntryKind::User, 1, &json!({"text": "go on"})).expect("a message");
        fixture.actor.queue.push_back(Queued::Group(Box::new(rounds::on_users_words(&page.chat))));
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        Box::pin(fixture.actor.next_in_queue(&done_tx)).await;
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "a page's prompt").await;
        let prompt = log.iter().find(|c| c["method"] == "session/prompt").expect("a prompt");
        assert!(prompt["params"].to_string().contains("HELD WORDS"), "it reads them: {prompt}");
        assert_restricted(&log, "a page's turn");
        assert_eq!(hub.ceilings.carried(&me), Access::Ask);
    }

    /// The user wrote to a thread whose task had just ended, while its actor still stopped the agent: the turn that
    /// answers is the next actor's, which goes on sending once this one is gone.
    #[tokio::test]
    async fn an_actor_on_its_way_out_leaves_the_next_ones_turn_running() {
        crate::agent::init_runtime();
        let hub = hub();
        for next in [true, false] {
            let dir = fixture_dir("left-late");
            let cfg = turbo_cfg("left-late", &dir, Some("owner"), false);
            let mut fixture = turbo_test_actor(hub.clone(), cfg.clone(), &dir, Access::Allow, Some(false)).await;
            if next {
                hub.spawn_bot(cfg);
            }
            hub.team.start_turn("left-late", 0);
            fixture.actor.shut_down().await;
            assert_eq!(hub.team.chain_hops("left-late").is_some(), next, "with a next actor: {next}");
            hub.stop_actor("left-late");
        }
    }

    async fn assert_thread_boundary(level: Level) {
        crate::agent::init_runtime();
        let dir = fixture_dir("thread");
        let owner = turbo_cfg("turbo-owner", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), owner, &dir, Access::Allow, Some(true)).await;
        let thread = external_thread(&mut fixture, "turbo-thread", level);
        let old = pid(&fixture);
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture
            .actor
            .start_turn(thread, &[], "a restricted thread turn", false, &done_tx)
            .await
            .expect("thread turn starts");
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted thread").await;
        assert_restricted(&log, "a restricted thread turn");
    }

    #[tokio::test]
    async fn a_thread_held_to_ask_retires_turbo_before_its_prompt() {
        Box::pin(assert_thread_boundary(Level::Ask)).await;
    }

    #[tokio::test]
    async fn a_thread_held_to_auto_retires_turbo_before_its_prompt() {
        Box::pin(assert_thread_boundary(Level::Auto)).await;
    }

    #[tokio::test]
    async fn a_plan_thread_never_runs_on_the_owners_turbo_process_nor_outside_the_sandbox() {
        crate::agent::init_runtime();
        let dir = fixture_dir("plan");
        let cfg = turbo_cfg("turbo-plan-thread", &dir, None, true);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let old = pid(&fixture);
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        // Unit tests never sandbox: the plan turn is refused, and the process that started outside it stops.
        let refused = fixture
            .actor
            .start_turn(fixture.actor.lane.clone(), &[], "a plan turn", false, &done_tx)
            .await
            .expect_err("a plan turn outside the sandbox is refused");
        assert!(format!("{refused:#}").contains("Plan mode isn't available"), "{refused:#}");
        wait_for_exit(old).await;
        let prompted = std::fs::read_to_string(&fixture.log).unwrap_or_default();
        assert!(!prompted.contains("a plan turn"), "no prompt reached the agent");
    }

    #[tokio::test]
    async fn a_custom_command_carrying_the_flag_keeps_its_process_across_turns() {
        crate::agent::init_runtime();
        let dir = fixture_dir("custom-flag");
        let mut cfg = turbo_cfg("custom-flag", &dir, None, false);
        cfg.mode = Some("default".into());
        cfg.command = Some(format!(
            "python3 -X utf8 -u '{}' {}",
            dir.join("turbo_acp.py").display(),
            codync_agent::turbo::SKIP_PERMISSIONS
        ));
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture
            .actor
            .start_turn(fixture.actor.lane.clone(), &[], "a turn on the user's own command", false, &done_tx)
            .await
            .expect("the turn starts");
        assert!(!fixture.actor.conn.as_ref().expect("a process").turbo, "the user's own flag isn't Turbo's");
        let old = pid(&fixture);

        fixture.actor.enforce_turn_turbo_boundary().await;

        assert_eq!(pid(&fixture), old, "the user's own command isn't restarted before every turn");
    }

    #[tokio::test]
    async fn crossing_turbo_mid_turn_leaves_the_running_turn_its_process() {
        crate::agent::init_runtime();
        let dir = fixture_dir("mid-turn");
        let cfg = turbo_cfg("turbo-mid-turn", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture
            .actor
            .start_turn(fixture.actor.lane.clone(), &[], "a turbo turn", false, &done_tx)
            .await
            .expect("turbo turn starts");
        assert!(fixture.actor.turn.is_some(), "the turn is running");
        let old = pid(&fixture);

        let mut native = fixture.actor.cfg.clone();
        native.mode = Some("default".into());
        fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(native)), &done_tx).await;

        assert_eq!(pid(&fixture), old, "the running turn keeps its process until it ends");
        assert!(fixture.actor.restart_before_turn, "the next turn starts without Turbo's flag");
    }

    #[tokio::test]
    async fn a_custom_command_never_restarts_a_restricted_process_for_turbo() {
        crate::agent::init_runtime();
        let dir = fixture_dir("custom-command");
        let mut cfg = turbo_cfg("turbo-custom", &dir, None, false);
        cfg.command = Some("my-agy".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let old = pid(&fixture);

        fixture.actor.enforce_turn_turbo_boundary().await;

        assert_eq!(pid(&fixture), old, "a user command doesn't carry Turbo's flag");
        assert!(!fixture.actor.restart_before_turn, "no restart is owed across a flag that can't be used");
    }

    #[tokio::test]
    async fn a_local_turbo_turn_replaces_a_restricted_process_and_keeps_the_session() {
        crate::agent::init_runtime();
        let dir = fixture_dir("restore");
        let cfg = turbo_cfg("turbo-restore", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let old = pid(&fixture);

        fixture.actor.enforce_turn_turbo_boundary().await;

        wait_for_exit(old).await;
        assert!(fixture.actor.conn.is_none(), "the restricted process was retired");
        assert!(fixture.actor.restart_before_turn, "the next turn starts the Turbo process");
        fixture.release_search_path();
        let next = turbo_test_actor(hub(), fixture.actor.cfg.clone(), &dir, Access::Allow, Some(true)).await;
        let log = calls(&fixture.log);
        assert!(log.iter().any(|c| c["turbo"] == true), "a local turn must be able to use Turbo again");
        drop(next);
    }

    #[tokio::test]
    async fn a_connector_turned_on_while_warm_waits_on_an_upfront_agent_and_one_turned_off_goes_now() {
        crate::agent::init_runtime();
        let dir = fixture_dir("connectors-warm");
        let mut cfg = turbo_cfg("connectors-warm", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        a_rebase_can_come(&mut fixture.actor);
        assert!(!fixture.actor.adapter().defers_mcp_tools(), "Antigravity loads its tools upfront");
        let (done_tx, _done_rx) = mpsc::unbounded_channel();

        let mut on = fixture.actor.cfg.clone();
        on.connectors = vec!["github".into()];
        fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(on)), &done_tx).await;
        assert!(!fixture.actor.restart_before_turn, "its tools wait for the rebase; a warm patch says so");
        fixture.actor.on_cmd(Cmd::RefreshTools(Refresh::Back), &done_tx).await;
        assert!(!fixture.actor.restart_before_turn, "a connector back waits the same way");

        let mut off = fixture.actor.cfg.clone();
        off.connectors.clear();
        fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(off)), &done_tx).await;
        assert!(fixture.actor.restart_before_turn, "a connector turned off goes at once");
        fixture.actor.restart_before_turn = false;
        fixture.actor.on_cmd(Cmd::RefreshTools(Refresh::Asked), &done_tx).await;
        assert!(fixture.actor.restart_before_turn, "a connection the bot asked for comes now");

        // Stopped at its idle stop: no process to restart, so the next reopen is told to take the current servers.
        let (hub, key) = (fixture.actor.hub.clone(), format!("context.servers.{}.{SID}", fixture.actor.cfg.id));
        hub.store.kv_set(&key, r#"[{"name":"chat"}]"#).expect("a record");
        fixture.actor.kill_agent().await;
        fixture.actor.on_cmd(Cmd::RefreshTools(Refresh::Asked), &done_tx).await;
        assert!(hub.store.kv_get(&key).is_none(), "the asked-for connector reaches the reopen");
    }

    /// The servers each session request of `log` sent: (method, each server's name and arguments).
    pub(in crate::agent::bot) fn opens(log: &[Value]) -> Vec<(String, Vec<(String, String)>)> {
        let opens = log
            .iter()
            .filter(|c| matches!(c["method"].as_str(), Some("session/new" | "session/load" | "session/resume")));
        opens
            .map(|c| {
                let servers = c["params"]["mcpServers"].as_array().cloned().unwrap_or_default();
                let named = servers.iter().map(|s| (s["name"].to_string(), s["args"].to_string())).collect();
                (c["method"].to_string(), named)
            })
            .collect()
    }

    #[tokio::test]
    async fn a_change_while_warm_only_appends_and_a_warm_reopen_sends_the_servers_the_session_opened_with() {
        crate::agent::init_runtime();
        let dir = fixture_dir("warm-reopen");
        let mut cfg = turbo_cfg("warm-reopen", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        a_rebase_can_come(&mut fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        let lane = fixture.actor.lane.clone();
        for (n, text) in ["first", "second", "third"].into_iter().enumerate() {
            fixture.actor.start_turn(lane.clone(), &[], text, false, &done_tx).await.expect("the turn starts");
            let done = done_rx.recv().await.expect("the turn ends");
            fixture.actor.turn_ended(done, &done_tx).await;
            match n {
                // While the cache is warm the bot is given the lead (its `chat` server would list `open_plan`) and a
                // new description, and its agent stops at its idle stop.
                0 => {
                    fixture.actor.cfg.lead = true;
                    fixture.actor.cfg.description = "Ships releases".into();
                    fixture.actor.kill_agent().await;
                }
                // A restart it is due for takes the servers as they are now.
                1 => fixture.actor.restart_before_turn = true,
                _ => {}
            }
        }
        let log = wait_for_prompts(&fixture.log, 3, "warm reopen").await;
        let opens = opens(&log);
        assert_eq!(opens.len(), 3, "{opens:?}");
        assert!(opens[0].1.iter().any(|(name, _)| name == "\"chat\""), "{opens:?}");
        assert_eq!(opens[1].1, opens[0].1, "the warm reopen sends the set the session opened with: {opens:?}");
        assert!(opens[2].1.iter().any(|(_, args)| args.contains("--lead")), "the restart takes the new set: {opens:?}");
        let prompts: Vec<String> =
            log.iter().filter(|c| c["method"] == "session/prompt").map(|c| c["params"].to_string()).collect();
        assert!(
            prompts[1].contains("warm_patch kind=\\\"profile\\\""),
            "the change goes with the message: {}",
            prompts[1]
        );
        assert!(prompts[1].contains("Ships releases"), "{}", prompts[1]);
        assert!(!prompts[2].contains("kind=\\\"profile\\\""), "said once: {}", prompts[2]);
    }

    /// A thread of bot `owner`'s, which is saved as `cfg` is, with its own chat's id.
    fn thread_of(hub: &crate::hub::Hub, owner: &str, cfg: crate::store::BotConfig) -> crate::store::BotConfig {
        let bot = crate::store::BotConfig { id: owner.into(), ..cfg.clone() };
        hub.store.save_bot(&bot).expect("the bot");
        crate::store::BotConfig { thread_of: Some(owner.into()), ..cfg }
    }

    #[tokio::test]
    async fn a_thread_keeps_the_tools_it_opened_with_while_its_cache_is_warm_though_no_rebase_comes_to_it() {
        crate::agent::init_runtime();
        let dir = fixture_dir("thread-warm-reopen");
        let mut cfg = turbo_cfg("thread-warm-reopen", &dir, None, false);
        cfg.mode = Some("default".into());
        let hub = hub();
        let cfg = thread_of(&hub, "warm-owner", cfg);
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, None).await;
        assert!(!fixture.actor.can_rebase());
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;

        // Its bot is given a server and a connector while the thread's cache is warm, and its agent stops.
        let mut bot = hub.store.bot("warm-owner").expect("read").expect("the bot").config;
        bot.manage_team = true;
        hub.store.save_bot(&bot).expect("saved");
        let mut on = fixture.actor.cfg.clone();
        on.connectors = vec!["github".into()];
        fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(on)), &done_tx).await;
        assert!(!fixture.actor.restart_before_turn, "its tools stay as the cache holds them");
        fixture.actor.kill_agent().await;
        run_turn(&mut fixture, "second", &done_tx, &mut done_rx).await;

        // Once its cache is gone, the reopen takes the servers as they are now.
        caches_for(&fixture.actor, 1);
        let mut c = fixture.actor.conversation(SID);
        c.last_turn = now_ms() - 60_000;
        fixture.actor.save_conversation(SID, &c);
        fixture.actor.kill_agent().await;
        run_turn(&mut fixture, "third", &done_tx, &mut done_rx).await;

        let opens = opens(&wait_for_prompts(&fixture.log, 3, "a thread's reopens").await);
        assert_eq!(opens.len(), 3, "{opens:?}");
        assert_eq!(opens[1].1, opens[0].1, "warm: the set it opened with: {opens:?}");
        assert!(opens[2].1.iter().any(|(name, _)| name == "\"manage\""), "cold: the current set: {opens:?}");
    }

    #[tokio::test]
    async fn a_fork_of_a_chat_just_rebased_carries_the_instructions_that_chat_had_yet_to_send() {
        use crate::chat::context;
        use crate::prompt::Tag;
        crate::agent::init_runtime();
        for (rebased, label) in [(true, "fork-after-rebase"), (false, "fork-of-a-chat-told")] {
            let dir = fixture_dir(label);
            let mut cfg = turbo_cfg(label, &dir, None, false);
            cfg.mode = Some("default".into());
            let hub = hub();
            let cfg = thread_of(&hub, "fork-owner", cfg);
            let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, Some(false)).await;
            let bot = hub.store.bot("fork-owner").expect("read").expect("the bot").config;
            let told = context::adopt(&hub.store, &bot, "chat", "SYSTEM v1".into(), String::new()).expect("adopt");
            context::mark_prompted(&hub.store, &bot.id, &told).expect("told");
            if rebased {
                context::rebase(&hub.store, &bot, "chat").expect("rebase");
            }
            context::fork(&hub.store, &bot.id, "chat", SID).expect("fork").expect("its snapshot");
            hub.store.kv_set(&format!("conversation.fork.{}", fixture.actor.cfg.id), SID).expect("a fork");
            let (done_tx, mut done_rx) = mpsc::unbounded_channel();
            run_turn(&mut fixture, "go", &done_tx, &mut done_rx).await;
            let prompts = prompts(&wait_for_prompts(&fixture.log, 1, label).await);
            assert!(prompts[0].contains("began as a copy of your own chat"), "{label}: {}", prompts[0]);
            assert_eq!(prompts[0].contains(&Tag::BotProfile.open()), rebased, "{label}: {}", prompts[0]);
        }
    }

    #[tokio::test]
    async fn a_warm_reopen_no_rebase_can_come_to_sends_the_current_servers() {
        crate::agent::init_runtime();
        let dir = fixture_dir("warm-reopen-off");
        let mut cfg = turbo_cfg("warm-reopen-off", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        a_rebase_can_come(&mut fixture.actor);
        fixture.actor.cfg.idle_compaction = false;
        fixture.actor.base.idle_compaction = false;
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        // Given the lead while warm, then stopped at its idle stop.
        fixture.actor.cfg.lead = true;
        fixture.actor.kill_agent().await;
        run_turn(&mut fixture, "second", &done_tx, &mut done_rx).await;
        let opens = opens(&wait_for_prompts(&fixture.log, 2, "warm reopen, no rebase").await);
        assert_eq!(opens.len(), 2, "{opens:?}");
        assert!(opens[1].1.iter().any(|(_, args)| args.contains("--lead")), "the current set: {opens:?}");
    }

    /// Has the fixture agent list `/compact`, as an agent that compacts on request does.
    pub(in crate::agent::bot) fn lists_compact(actor: &Actor) {
        let listed = json!({"agent": actor.cfg.backend, "commands": [{"name": "compact"}]});
        actor.hub.store.kv_set(&format!("agent.commands.{}", actor.cfg.id), &listed.to_string()).expect("listed");
    }

    /// Runs one turn of `text` in the bot's chat to its end.
    async fn run_turn(fixture: &mut TurboFixture, text: &str, done_tx: &DoneTx, done_rx: &mut DoneRx) {
        let lane = fixture.actor.lane.clone();
        fixture.actor.start_turn(lane, &[], text, false, done_tx).await.expect("the turn starts");
        finish(fixture, done_tx, done_rx).await;
    }

    /// Ends the running turn as the actor would.
    pub(in crate::agent::bot) async fn finish(fixture: &mut TurboFixture, done_tx: &DoneTx, done_rx: &mut DoneRx) {
        let done = tokio::time::timeout(PROCESS_EXIT, done_rx.recv()).await.expect("in time").expect("the turn ends");
        fixture.actor.turn_ended(done, done_tx).await;
        if fixture.actor.conn.is_some() {
            fixture.actor.turn_session = Some(SID.to_owned());
        }
    }

    pub(in crate::agent::bot) type DoneTx = mpsc::UnboundedSender<Done>;
    type DoneRx = mpsc::UnboundedReceiver<Done>;

    /// The text of each prompt in `log`, in order.
    pub(in crate::agent::bot) fn prompts(log: &[Value]) -> Vec<String> {
        log.iter().filter(|c| c["method"] == "session/prompt").map(|c| c["params"]["prompt"].to_string()).collect()
    }

    /// The rebase condition holds for the bot's session: *Compact while idle* on, its hour-long cache five minutes
    /// from expiring, and a setting waiting for the agent's next start.
    fn rebase_due_now(actor: &mut Actor, away_ms: i64) {
        a_rebase_can_come(actor);
        actor.session_id = Some(SID.to_owned());
        let mut c = actor.conversation(SID);
        c.last_turn = now_ms() - away_ms;
        actor.save_conversation(SID, &c);
        actor.settings_waiting = true;
    }

    /// A rebase can come to the bot's session (`Actor::can_rebase`): *Compact while idle* on and an hour-long cache.
    pub(in crate::agent::bot) fn a_rebase_can_come(actor: &mut Actor) {
        actor.cfg.idle_compaction = true;
        actor.base.idle_compaction = true;
        caches_for(actor, CacheTtl::ONE_HOUR);
    }

    /// The bot's session keeps its cache exactly `ms`.
    fn caches_for(actor: &Actor, ms: i64) {
        let record = json!({"ttl": CacheTtl::exact(ms, Source::Usage), "prefix": ""});
        actor.hub.store.kv_set(&format!("cache.{}.{SID}", actor.cfg.id), &record.to_string()).expect("a TTL");
    }

    /// The bot's chat has `used` tokens of a million in use, and was left `minutes` ago with nothing to fold.
    pub(in crate::agent::bot) fn left(actor: &mut Actor, used: u64, minutes: i64) {
        actor.session_id = Some(SID.to_owned());
        actor.settings_waiting = false;
        let mut c = actor.conversation(SID);
        (c.used, c.size, c.last_turn) = (used, 1_000_000, now_ms() - minutes * 60_000);
        actor.save_conversation(SID, &c);
    }

    const NEAR_EXPIRY: i64 = 56 * 60_000;

    #[tokio::test]
    async fn a_rebase_compacts_in_the_session_as_it_opened_then_stops_and_resumes_with_the_current_servers() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-sequence");
        let mut cfg = turbo_cfg("rebase-sequence", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        lists_compact(&fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        // Its servers change while the agent runs (the `chat` server would list `open_plan`), and the agent compacts
        // by itself: that keeps its process and its session's servers, as it always did.
        fixture.actor.cfg.lead = true;
        fixture.actor.compacted(SID, "own", None);
        run_turn(&mut fixture, "second", &done_tx, &mut done_rx).await;
        // Its description changes while warm: a warm patch now, its opening's at the rebase.
        fixture.actor.cfg.description = "Ships releases".into();

        let rebase = super::super::rebase::Rebase::new(RebaseCause::IdleTick, codync_mem::compaction::Cache::Warm);
        fixture.actor.start_rebase(rebase, &done_tx).await;
        assert!(fixture.actor.compacting.is_some(), "the compaction runs as a hidden turn");
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert!(fixture.actor.conn.is_none(), "the agent stops after its compaction, always");
        assert!(fixture.actor.compacting.is_none());
        let after = format!("rebase.after.{}", fixture.actor.cfg.id);
        assert_eq!(fixture.actor.hub.store.kv_get(&after).as_deref(), Some("warm"), "the next turn is the first after");
        assert!(fixture.actor.waiting_patches(SID).await.is_empty(), "everything folded in");
        fixture.actor.rebase_input();
        rebase_due_now(&mut fixture.actor, NEAR_EXPIRY);
        fixture.actor.settings_waiting = false;
        assert!(!fixture.actor.check_rebase(RebaseCause::Message).await, "nothing left to rebase for");
        run_turn(&mut fixture, "third", &done_tx, &mut done_rx).await;
        assert!(fixture.actor.hub.store.kv_get(&after).is_none(), "taken by that turn's end");

        let log = wait_for_prompts(&fixture.log, 4, "rebase sequence").await;
        let prompts = prompts(&log);
        let order = ["first", "second", "/compact", "third"];
        for (prompt, text) in prompts.iter().zip(order) {
            assert!(prompt.contains(text), "{text} in {prompt}");
        }
        let opens = opens(&log);
        assert_eq!(opens.len(), 2, "one open, one reopen after the rebase: {opens:?}");
        assert!(!opens[0].1.iter().any(|(_, args)| args.contains("--lead")), "{opens:?}");
        assert_eq!(opens[1].0, "\"session/resume\"", "resume first: {opens:?}");
        assert!(opens[1].1.iter().any(|(_, args)| args.contains("--lead")), "the current set: {opens:?}");
        let third = prompts.iter().find(|p| p.contains("third")).expect("the third prompt");
        assert!(third.contains("Ships releases") && third.contains("replaces any earlier bot profile"), "{third}");
        assert!(!third.contains("kind=\\\"profile"), "not as a warm patch: {third}");
        let pid_of = |text: &str| {
            log.iter()
                .find(|c| c["method"] == "session/prompt" && c["params"]["prompt"].to_string().contains(text))
                .and_then(|c| c["pid"].as_u64())
        };
        assert_eq!(pid_of("/compact"), pid_of("second"), "the compaction runs in the process the session opened in");
        assert_ne!(pid_of("third"), pid_of("second"), "the next turn starts it again");
    }

    #[tokio::test]
    async fn with_no_compact_command_the_rebase_opens_a_new_session_that_hears_codyncs_recap() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-fresh");
        let mut cfg = turbo_cfg("rebase-fresh", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        assert!(fixture.actor.compact_command().is_none(), "the fixture lists no compact command");

        let rebase = super::super::rebase::Rebase::new(RebaseCause::IdleTick, codync_mem::compaction::Cache::Cold);
        fixture.actor.start_rebase(rebase, &done_tx).await;
        assert!(fixture.actor.turn.is_none(), "no compaction turn");
        assert!(fixture.actor.conn.is_none(), "the agent stops");
        assert!(fixture.actor.session_id.is_none(), "the chat goes on in a new session");
        let owed = format!("fallback.handoff.{}", fixture.actor.cfg.id);
        assert!(fixture.actor.hub.store.kv_get(&owed).is_some(), "its next message carries Codync's recap");
        run_turn(&mut fixture, "second", &done_tx, &mut done_rx).await;

        let log = wait_for_prompts(&fixture.log, 2, "fresh rebase").await;
        let opens = opens(&log);
        assert_eq!(opens.last().map(|o| o.0.as_str()), Some("\"session/new\""), "{opens:?}");
    }

    #[tokio::test]
    async fn the_rebase_condition_is_tried_once_per_input_and_held_while_the_bot_works() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-condition");
        let mut cfg = turbo_cfg("rebase-condition", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.hub.run_built_in_schedules();
        rebase_due_now(actor, NEAR_EXPIRY);
        let lane = actor.lane.clone();
        let message = Queued::User { lane, entry_id: "m1".into(), text: "hello".into() };

        // Held by what waits in line, but not for the message the check runs ahead of.
        actor.queue.push_back(message);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "a queued message holds it");
        assert!(actor.conversation(SID).rebase_held, "said once");
        assert!(actor.check_rebase(RebaseCause::Message).await, "the message waits for it");
        let Some(Queued::Rebase(rebase)) = actor.queue.front() else { panic!("the rebase goes first") };
        assert_eq!(rebase.cache, codync_mem::compaction::Cache::Warm);
        assert!(rebase.patches.contains(&prompt::PatchKind::Settings), "{:?}", rebase.patches);
        actor.queue.clear();

        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "tried on these inputs");
        actor.rebase_input();
        assert!(actor.check_rebase(RebaseCause::Patch).await, "a new input checks again");
        actor.queue.clear();

        rebase_due_now(actor, 2 * 60 * 60_000);
        actor.rebase_input();
        assert!(actor.check_rebase(RebaseCause::Wake).await);
        assert!(
            matches!(actor.queue.front(), Some(Queued::Rebase(r)) if r.cache == codync_mem::compaction::Cache::Cold)
        );
        actor.queue.clear();

        actor.rebase_input();
        rebase_due_now(actor, 10 * 60_000);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "the cache is far from expiring");
        rebase_due_now(actor, NEAR_EXPIRY);
        actor.settings_waiting = false;
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "nothing to fold");
        rebase_due_now(actor, NEAR_EXPIRY);
        actor.cfg.idle_compaction = false;
        actor.base.idle_compaction = false;
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "*Compact while idle* off");
    }

    #[tokio::test]
    async fn time_alone_rebases_no_chat_of_a_tests_host() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-tests-host");
        let cfg = turbo_cfg("rebase-tests-host", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        rebase_due_now(actor, NEAR_EXPIRY);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "the bot is idle");
        assert!(!actor.check_rebase(RebaseCause::Wake).await, "the computer woke");
        assert!(actor.check_rebase(RebaseCause::Message).await, "someone writes: it goes ahead of the message");
    }

    #[tokio::test]
    async fn at_the_users_own_time_and_size_a_stopped_agent_is_started_again_to_compact_once() {
        crate::agent::init_runtime();
        let dir = fixture_dir("idle-own-time");
        let mut cfg = turbo_cfg("idle-own-time", &dir, None, false);
        cfg.mode = Some("default".into());
        (cfg.idle_compaction, cfg.idle_compaction_after, cfg.idle_compaction_size) = (true, Some(120), Some(50_000));
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        lists_compact(&fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        // Stopped at its idle stop, long before the user's two hours; nothing is known of its cache.
        fixture.actor.kill_agent().await;
        let actor = &mut fixture.actor;
        actor.hub.run_built_in_schedules();
        left(actor, 60_000, 119);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "short of two hours");
        assert!(!actor.check_rebase(RebaseCause::Message).await, "nor as a message comes");
        left(actor, 40_000, 121);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "short of 50k");
        left(actor, 60_000, 600);
        assert!(actor.check_rebase(RebaseCause::Wake).await, "past both, missed while the computer slept");
        let Some(Queued::Rebase(rebase)) = actor.queue.front() else { panic!("the rebase goes first") };
        assert!(rebase.size && rebase.patches.is_empty(), "for its size alone");
        let own = crate::analytics::IdleBy { own_time: true, minutes: 120, own_size: true };
        assert_eq!(rebase.idle, Some(own));

        actor.next_in_queue(&done_tx).await;
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        let log = wait_for_prompts(&fixture.log, 2, "compacted at the user's time").await;
        assert!(prompts(&log)[1].contains("/compact"), "{log:?}");
        assert_eq!(opens(&log).last().map(|o| o.0.clone()).as_deref(), Some("\"session/resume\""), "in its session");
        let actor = &mut fixture.actor;
        let compacted = actor.conversation(SID);
        assert_eq!((compacted.compactions, compacted.used), (1, 0), "what it leaves is known at the next report");
        actor.rebase_input();
        left(actor, compacted.used, 600);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "once");
    }

    #[tokio::test]
    async fn an_idle_chat_is_compacted_at_a_size_of_its_own_whatever_summarize_long_chats_says() {
        let mut fixture = Box::pin(rested("idle-size")).await;
        let actor = &mut fixture.actor;
        a_rebase_can_come(actor);
        actor.cfg.compaction = rules::Threshold::Tokens(400_000);
        left(actor, 90_000, 56);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "short of the recommended 100k");
        left(actor, 120_000, 56);
        assert!(actor.check_rebase(RebaseCause::IdleTick).await, "short of the 400k it is summarized at in use");
    }

    #[tokio::test]
    async fn a_short_cache_is_compacted_as_a_turn_comes_back_to_the_chat_never_while_nobody_is_there() {
        crate::agent::init_runtime();
        let dir = fixture_dir("idle-return");
        let mut cfg = turbo_cfg("idle-return", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        lists_compact(&fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        let actor = &mut fixture.actor;
        actor.hub.run_built_in_schedules();
        a_rebase_can_come(actor);
        caches_for(actor, CacheTtl::FIVE_MINUTES);
        left(actor, 150_000, 4);
        assert!(!actor.check_rebase(RebaseCause::Message).await, "still cached");
        left(actor, 150_000, 6);
        for nobody in [RebaseCause::IdleTick, RebaseCause::Wake] {
            assert!(!actor.check_rebase(nobody).await, "{nobody:?}");
        }
        // A thread's report, a follow-up, another bot's reply: each reads the chat as a message does.
        for turn in [RebaseCause::Message, RebaseCause::ThreadEnd, RebaseCause::NextTurn] {
            assert!(actor.check_rebase(turn).await, "{turn:?}");
            assert!(matches!(actor.queue.front(), Some(Queued::Rebase(r)) if r.cache == rules::Cache::Cold));
            actor.queue.clear();
            actor.rebase_input();
        }

        actor.queue.push_back(Queued::FollowUp("f1".into()));
        actor.next_in_queue(&done_tx).await;
        assert!(actor.compacting.as_ref().is_some_and(|r| r.cause == RebaseCause::NextTurn));
        assert_eq!(actor.queue.len(), 1, "the follow-up waits");
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert_eq!(fixture.actor.conversation(SID).compactions, 1);
    }

    #[tokio::test]
    async fn a_chat_goes_by_the_stated_time_until_its_turns_report_one_and_then_by_that() {
        crate::agent::init_runtime();
        let dir = fixture_dir("idle-reported");
        let mut cfg = turbo_cfg("idle-reported", &dir, None, false);
        (cfg.backend, cfg.compaction, cfg.idle_compaction) = ("claude".into(), rules::Threshold::Off, true);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        actor.hub.run_built_in_schedules();
        // Claude Code with a key: five minutes, says the provider.
        let key = [("ANTHROPIC_API_KEY".to_owned(), Some("test".to_owned()))];
        crate::agent::auth::save_env(&actor.hub.store, "agent-env:claude", &key).expect("a key");
        let advised = |actor: &Actor| {
            let shown = crate::agent::idle_compaction::wire(&actor.hub.store, &actor.cfg, Some(SID));
            let (_, advice) = shown.into_iter().find(|(key, _)| *key == "idleCompactionAdvice").expect("advice");
            let time = &advice["time"];
            (time["text"].as_str().expect("text").to_owned(), time["reason"].as_str().expect("why").to_owned())
        };
        let reports = |actor: &Actor, five: u64, hour: u64| {
            let usage = json!({"cachedReadTokens": 0, "_meta": {"cacheWrites": {"5m": five, "1h": hour}}});
            actor.learn_ttl(SID, &first_turn(&usage));
        };
        left(actor, 150_000, 56);
        let (time, why) = advised(actor);
        assert_eq!(time, "When you come back");
        assert!(why.starts_with("Anthropic's docs (") && why.ends_with(" the cache lasts 5 minutes."), "{why}");
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "nobody is there");
        assert!(actor.check_rebase(RebaseCause::Message).await, "as they come back");
        actor.queue.clear();
        actor.rebase_input();

        reports(actor, 300, 149_000);
        let hour = "Claude Code reports that this chat's cache lasts 1 hour.";
        assert_eq!(advised(actor), ("55 minutes".to_owned(), hour.to_owned()));
        left(actor, 150_000, 54);
        assert!(!actor.check_rebase(RebaseCause::Message).await, "still cached, as its turn reported");
        left(actor, 150_000, 56);
        assert!(actor.check_rebase(RebaseCause::IdleTick).await, "at the new time, nobody there");
        actor.queue.clear();
        actor.rebase_input();

        reports(actor, 149_000, 0);
        let five = "Claude Code reports that this chat's cache lasts 5 minutes.";
        assert_eq!(advised(actor), ("When you come back".to_owned(), five.to_owned()));
        left(actor, 150_000, 56);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "each turn's own report counts");
    }

    /// GitHub Copilot's own event of a model call that sent the whole of a 150K chat.
    fn model_call(read: u64, written: u64, seconds: Option<u64>) -> Incoming {
        let event = json!({"sessionId": SID, "type": "assistant.usage", "data": {"interactionType": "conversation-agent",
            "inputTokens": 150_000, "cacheReadTokens": read, "cacheWriteTokens": written,
            "cachePolicyTtlSeconds": seconds}});
        let call = copilot::model_call(copilot::SESSION_EVENT, &event);
        Incoming::Update(call.expect("a call of the conversation's"))
    }

    /// A turn in a 150K chat left `minutes` ago, whose agent tells of `calls`: the TTL known before it ends, and after.
    async fn turn_of(fixture: &mut TurboFixture, minutes: i64, calls: Vec<Incoming>) -> (CacheTtl, CacheTtl) {
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        left(&mut fixture.actor, 150_000, minutes);
        let lane = fixture.actor.lane.clone();
        fixture.actor.start_turn(lane, &[], "go on", false, &done_tx).await.expect("the turn starts");
        for call in calls {
            fixture.actor.on_incoming(Some(call)).await;
        }
        let during = fixture.actor.cache_ttl();
        finish(fixture, &done_tx, &mut done_rx).await;
        (during, fixture.actor.cache_ttl())
    }

    #[tokio::test]
    async fn an_agent_that_tells_its_model_calls_is_heard_at_once_and_judged_by_a_turns_first() {
        let mut fixture = Box::pin(rested("model-calls")).await;
        let unknown = CacheTtl::unknown();
        assert_eq!(fixture.actor.cache_ttl(), unknown, "nobody says how long this agent's cache lasts");

        // Its first call sent the whole chat again, and the next read that: nothing of the chat was left.
        let cold = vec![model_call(9_000, 140_000, None), model_call(149_000, 900, None)];
        assert_eq!(turn_of(&mut fixture, 240, cold).await, (unknown, unknown));
        let warm = vec![model_call(149_000, 900, None), model_call(149_000, 0, None)];
        let two_hours = turn_of(&mut fixture, 120, warm).await.1;
        assert_eq!((two_hours.warm_for / 60_000, two_hours.source), (120, Source::Observed));

        let hour = CacheTtl::exact(CacheTtl::ONE_HOUR, Source::Usage);
        let told = vec![model_call(149_000, 900, Some(3_600)), model_call(149_000, 0, None)];
        assert_eq!(turn_of(&mut fixture, 180, told).await, (hour, hour), "a call that only reads says nothing new");
        // Another chat's isn't this one's.
        let Incoming::Update(mut step) = model_call(0, 150_000, Some(300)) else { unreachable!() };
        step.session = Some("step".into());
        fixture.actor.on_incoming(Some(Incoming::Update(step))).await;
        assert_eq!(fixture.actor.cache_ttl(), hour);
    }

    #[tokio::test]
    async fn a_pause_says_how_long_the_cache_lasts_only_where_the_model_was_surely_last_called_before_it() {
        let mut fixture = Box::pin(rested("unsure-pause")).await;
        let (warm, cold) = (|| vec![model_call(149_000, 900, None)], || vec![model_call(0, 150_000, None)]);
        let bounds = |(_, ttl): (CacheTtl, CacheTtl)| (ttl.warm_for / 60_000, ttl.cold_after.map(|ms| ms / 60_000));
        assert_eq!(bounds(turn_of(&mut fixture, 2, warm()).await), (5, None));

        // Stopped before its agent's first answer, or failed: whether the model was called isn't known.
        assert_eq!(bounds(turn_of(&mut fixture, 60, Vec::new()).await), (5, None));
        assert_eq!(bounds(turn_of(&mut fixture, 20, cold()).await), (5, None), "gone, nobody knows since when");
        assert_eq!(bounds(turn_of(&mut fixture, 20, cold()).await), (5, Some(20)));
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        let lane = fixture.actor.lane.clone();
        fixture.actor.start_turn(lane, &[], "go on", false, &done_tx).await.expect("the turn starts");
        fixture.actor.joined_failure = Some(anyhow::anyhow!("the provider didn't answer"));
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert_eq!(bounds(turn_of(&mut fixture, 10, cold()).await), (5, Some(20)));
        assert_eq!(bounds(turn_of(&mut fixture, 10, cold()).await), (5, Some(10)));

        // A compaction reads the cache itself, after the last turn did.
        fixture.actor.compacted(SID, "own", None);
        assert_eq!(bounds(turn_of(&mut fixture, 180, warm()).await), (5, Some(10)));
        assert_eq!(bounds(turn_of(&mut fixture, 90, warm()).await), (90, Some(90)));
    }

    /// A session's first turn, whose answer said `usage`.
    fn first_turn(usage: &Value) -> Turn<'_> {
        Turn { usage, first_call: None, pause_ms: None, before: 0, after: 0, tools: false, compactions: 0 }
    }

    /// A bot at rest after its first turn, on a host that keeps its own clock.
    pub(in crate::agent::bot) async fn rested(name: &str) -> TurboFixture {
        crate::agent::init_runtime();
        let dir = fixture_dir(name);
        let mut cfg = turbo_cfg(name, &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        fixture.actor.hub.run_built_in_schedules();
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        fixture
    }

    /// `update` as the agent says it of `session`.
    fn says_of(session: &str, update: &Value) -> Incoming {
        Incoming::Update(codync_agent::events::Update::parse(&json!({"sessionId": session, "update": update})))
    }

    /// `update` as the agent says it of the chat's session.
    fn says(update: &Value) -> Incoming {
        says_of(SID, update)
    }

    /// The agent sends `update` of the chat's session while no turn runs in it.
    pub(in crate::agent::bot) async fn hears(actor: &mut Actor, update: Value) {
        actor.on_incoming(Some(says(&update))).await;
    }

    pub(in crate::agent::bot) fn compaction(status: &str) -> Value {
        json!({"sessionUpdate": "compaction_update", "compactionId": "c1", "status": status})
    }

    fn holds(used: u64) -> Value {
        json!({"sessionUpdate": "usage_update", "used": used, "size": 1_000_000})
    }

    /// The chat's notices that its context was summarized.
    pub(in crate::agent::bot) fn compaction_notices(actor: &Actor) -> Vec<Value> {
        let entries = actor.hub.store.history(&actor.cfg.id, i64::MAX, 50).expect("the chat");
        entries.into_iter().map(|mut e| e.data["compaction"].take()).filter(Value::is_object).collect()
    }

    #[tokio::test]
    async fn a_compaction_the_agent_runs_at_rest_holds_codyncs_own_and_leaves_nothing_for_it() {
        let mut fixture = Box::pin(rested("idle-agents-own")).await;
        let actor = &mut fixture.actor;
        a_rebase_can_come(actor);
        left(actor, 150_000, 56);

        hears(actor, compaction("in_progress")).await;
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "one is running");
        assert!(actor.conversation(SID).rebase_held);
        hears(actor, compaction("completed")).await;
        let c = actor.conversation(SID);
        assert_eq!((c.compactions, c.used), (1, 0));
        assert!(c.host_compactions.is_empty(), "the agent's, not Codync's");
        let notices = compaction_notices(actor);
        assert_eq!(notices.len(), 1, "the chat says so, once");
        assert_eq!(notices[0]["byHost"], false);
        // It reports what the summary left with no turn running either.
        hears(actor, holds(30_000)).await;
        assert_eq!(actor.conversation(SID).used, 30_000);
        actor.rebase_input();
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "small again: nothing left to compact");
    }

    #[tokio::test]
    async fn the_chats_compaction_is_its_own_while_a_workflow_step_runs_in_another_session() {
        let mut fixture = Box::pin(rested("idle-beside-step")).await;
        let actor = &mut fixture.actor;
        left(actor, 150_000, 10);
        (actor.turn, actor.turn_session) = (Some(9), Some("step".to_owned()));

        hears(actor, compaction("in_progress")).await;
        assert!(actor.agent_compacts(), "Codync's own waits for it");
        actor.on_incoming(Some(says_of("step", &compaction("completed")))).await;
        assert_eq!(actor.conversation("step").compactions, 1);
        assert!(actor.agent_compacts(), "the step's ended, the chat's still runs");
        let said = compaction_notices(actor).len();
        hears(actor, compaction("completed")).await;
        assert!(!actor.agent_compacts());
        hears(actor, holds(30_000)).await;
        let c = actor.conversation(SID);
        assert_eq!((c.compactions, c.used), (1, 30_000));
        assert_eq!(actor.conversation("step").compactions, 1, "not the step's");
        assert_eq!(compaction_notices(actor).len(), said + 1, "said in the chat");
    }

    #[tokio::test]
    async fn an_agent_that_compacts_at_rest_and_only_says_the_new_size_is_heard_too() {
        // Hermes: no compaction of its is ever reported, only a chat that holds less.
        let mut fixture = Box::pin(rested("idle-agents-size")).await;
        let actor = &mut fixture.actor;
        a_rebase_can_come(actor);
        hears(actor, holds(150_000)).await;
        left(actor, 150_000, 56);
        assert!(compaction_notices(actor).is_empty(), "a chat that grew");

        hears(actor, holds(40_000)).await;
        let c = actor.conversation(SID);
        assert_eq!((c.compactions, c.used), (1, 40_000));
        assert_eq!(compaction_notices(actor).len(), 1);
        assert!(!actor.check_rebase(RebaseCause::IdleTick).await, "not compacted a second time");
    }

    #[tokio::test]
    async fn a_compaction_the_agent_reports_as_the_next_turn_starts_is_heard_too() {
        let mut fixture = Box::pin(rested("idle-agents-late")).await;
        left(&mut fixture.actor, 150_000, 10);
        // Its report waits in line, ahead of what it says from here on, when the next message starts a turn.
        let (line, waits) = mpsc::unbounded_channel();
        line.send(says(&compaction("completed"))).expect("in line");
        let conn = fixture.actor.conn.as_mut().expect("the agent runs");
        let mut later = std::mem::replace(&mut conn.rx, waits);
        tokio::spawn(async move {
            while let Some(inc) = later.recv().await {
                let _ = line.send(inc);
            }
        });

        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "second", &done_tx, &mut done_rx).await;
        assert_eq!(fixture.actor.conversation(SID).compactions, 1);
        assert_eq!(compaction_notices(&fixture.actor).len(), 1, "said in the chat");
    }

    #[tokio::test]
    async fn a_message_waits_for_a_due_rebase_which_runs_before_it() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-message");
        let mut cfg = turbo_cfg("rebase-message", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        lists_compact(&fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        rebase_due_now(&mut fixture.actor, NEAR_EXPIRY);

        let lane = fixture.actor.lane.clone();
        fixture.actor.queue.push_back(Queued::User { lane, entry_id: "m1".into(), text: "hello".into() });
        fixture.actor.next_in_queue(&done_tx).await;
        assert!(fixture.actor.compacting.as_ref().is_some_and(|r| r.cause == RebaseCause::Message));
        assert_eq!(fixture.actor.queue.len(), 1, "the message waits");
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert!(!fixture.actor.settings_waiting, "the setting arrives with the agent's start");
        finish(&mut fixture, &done_tx, &mut done_rx).await;

        let log = wait_for_prompts(&fixture.log, 3, "message after rebase").await;
        let prompts = prompts(&log);
        assert!(prompts[1].contains("/compact") && prompts[2].contains("hello"), "{prompts:?}");
        assert_eq!(opens(&log).last().map(|o| o.0.clone()).as_deref(), Some("\"session/resume\""));
    }

    #[tokio::test]
    async fn the_users_compact_and_the_threshold_both_run_the_rebase() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-manual");
        let mut cfg = turbo_cfg("rebase-manual", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        lists_compact(&fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;

        let lane = fixture.actor.lane.clone();
        // A turn that ends past the threshold queues the rebase, which starts as the turn's end goes on.
        crate::agent::bot::fallback::set_context_window(&fixture.actor.hub.store, &fixture.actor.cfg, 200_000);
        fixture.actor.cfg.compaction = codync_mem::compaction::Threshold::Early;
        fixture.actor.start_turn(lane.clone(), &[], "big", false, &done_tx).await.expect("the turn starts");
        let mut c = fixture.actor.conversation(SID);
        (c.size, c.used) = (200_000, 190_000);
        fixture.actor.save_conversation(SID, &c);
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert!(fixture.actor.compacting.as_ref().is_some_and(|r| r.cause == RebaseCause::Threshold));
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert!(fixture.actor.conn.is_none());

        fixture.actor.queue.push_back(Queued::User {
            lane: lane.clone(),
            entry_id: "m1".into(),
            text: "/compact".into(),
        });
        fixture.actor.next_in_queue(&done_tx).await;
        assert!(fixture.actor.compacting.as_ref().is_some_and(|r| r.cause == RebaseCause::Manual));
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert!(fixture.actor.conn.is_none(), "the user's compaction stops the agent too");
    }

    #[tokio::test]
    async fn a_users_compact_that_cant_start_leaves_no_rebase_for_the_next_turn() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-start-failed");
        let mut cfg = turbo_cfg("rebase-start-failed", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        lists_compact(&fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        fixture.actor.kill_agent().await;
        // The agent is gone from the computer, so the user's compaction can't start it.
        std::fs::remove_file(dir.join("agy")).expect("remove the agent");

        let lane = fixture.actor.lane.clone();
        fixture.actor.queue.push_back(Queued::User { lane, entry_id: "m1".into(), text: "/compact".into() });
        fixture.actor.next_in_queue(&done_tx).await;
        assert!(fixture.actor.turn.is_none(), "the compaction couldn't start");
        assert!(fixture.actor.compacting.is_none(), "no compaction is pending for the next answer to finish");
    }

    #[tokio::test]
    async fn a_setting_read_at_start_waits_for_the_rebase_and_keep_warm_pings_apply_now() {
        crate::agent::init_runtime();
        let dir = fixture_dir("restart-split");
        let mut cfg = turbo_cfg("restart-split", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        let toggle = async |fixture: &mut TurboFixture| {
            let mut messaging = fixture.actor.cfg.clone();
            messaging.agent_messaging = !messaging.agent_messaging;
            fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(messaging)), &done_tx).await;
            std::mem::take(&mut fixture.actor.restart_before_turn)
        };

        // No rebase can come: Antigravity's TTL is unknown, so the agent restarts for it as before.
        fixture.actor.cfg.idle_compaction = true;
        fixture.actor.base.idle_compaction = true;
        assert!(toggle(&mut fixture).await, "an unknown TTL never holds the condition: now");
        a_rebase_can_come(&mut fixture.actor);
        fixture.actor.cfg.idle_compaction = false;
        fixture.actor.base.idle_compaction = false;
        assert!(toggle(&mut fixture).await, "Compact while idle off: now");
        assert!(!fixture.actor.settings_waiting);

        a_rebase_can_come(&mut fixture.actor);
        assert!(!toggle(&mut fixture).await, "an hour-long cache and the switch on: it waits for the rebase");
        assert!(fixture.actor.settings_waiting, "and is a reason for it");

        let mut warming = fixture.actor.cfg.clone();
        warming.cache_warming = !warming.cache_warming;
        fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(warming)), &done_tx).await;
        assert!(fixture.actor.restart_before_turn, "keep-warm pings apply now");
    }

    #[tokio::test]
    async fn a_due_rebase_waits_for_work_running_in_the_background() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-background");
        let mut cfg = turbo_cfg("rebase-background", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        lists_compact(&fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        let (hub, id) = (fixture.actor.hub.clone(), fixture.actor.cfg.id.clone());
        let build = crate::hub::BackgroundTask {
            id: "build".into(),
            kind: crate::hub::BackgroundKind::Shell,
            name: "npm run dev".into(),
            activity: None,
            started_at: 0,
        };
        rebase_due_now(&mut fixture.actor, NEAR_EXPIRY);
        hub.run_built_in_schedules();

        // A dev server the agent started still runs: the rebase's stop would end it.
        hub.set_runtime(&id, |r| r.background = vec![build.clone()]);
        assert!(!fixture.actor.check_rebase(RebaseCause::IdleTick).await, "the running dev server holds it");
        assert!(fixture.actor.queue.is_empty());
        assert!(fixture.actor.conn.is_some(), "the agent keeps running it");

        // It ends: that input checks again, and the rebase runs.
        hub.set_runtime(&id, |r| r.background.clear());
        fixture.actor.rebase_input();
        assert!(fixture.actor.check_rebase(RebaseCause::BackgroundEnd).await, "once the work is done");
        assert!(matches!(fixture.actor.queue.front(), Some(Queued::Rebase(_))), "the rebase goes first");
    }

    #[tokio::test]
    async fn the_users_compaction_keeps_the_agent_running_while_it_runs_work_in_the_background() {
        crate::agent::init_runtime();
        let dir = fixture_dir("manual-rebase-background");
        let mut cfg = turbo_cfg("manual-rebase-background", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        lists_compact(&fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        let (hub, id) = (fixture.actor.hub.clone(), fixture.actor.cfg.id.clone());
        let build = crate::hub::BackgroundTask {
            id: "build".into(),
            kind: crate::hub::BackgroundKind::Shell,
            name: "npm run dev".into(),
            activity: None,
            started_at: 0,
        };
        hub.set_runtime(&id, |r| r.background = vec![build]);

        // The user's `/compact` (as the threshold's) doesn't wait for the condition: the compaction runs, the stop that
        // would end the dev server doesn't.
        let compact = fixture.actor.manual_rebase("/compact").await.expect("the user's compaction");
        let lane = fixture.actor.lane.clone();
        fixture.actor.start_turn(lane, &[], &compact, true, &done_tx).await.expect("the compaction starts");
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert!(fixture.actor.conn.is_some(), "the agent keeps running the dev server");
        let after = format!("rebase.after.{id}");
        assert!(hub.store.kv_get(&after).is_none(), "nothing rebased");
    }

    #[tokio::test]
    async fn a_stopped_rebase_compaction_neither_stops_the_agent_nor_starts_its_session_over() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-cancelled");
        let mut cfg = turbo_cfg("rebase-cancelled", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        lists_compact(&fixture.actor);
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;

        let rebase = super::super::rebase::Rebase::new(RebaseCause::IdleTick, codync_mem::compaction::Cache::Warm);
        fixture.actor.start_rebase(rebase, &done_tx).await;
        assert!(fixture.actor.compacting.is_some());
        // The user pressed Stop: the agent may still answer the prompt without an error.
        fixture.actor.stop_requested = true;
        finish(&mut fixture, &done_tx, &mut done_rx).await;
        assert!(fixture.actor.conn.is_some(), "a stopped compaction isn't a rebase");
        let after = format!("rebase.after.{}", fixture.actor.cfg.id);
        assert!(fixture.actor.hub.store.kv_get(&after).is_none(), "nothing rebased");
    }

    #[tokio::test]
    async fn turning_compact_while_idle_off_applies_what_waited_for_the_rebase() {
        crate::agent::init_runtime();
        let dir = fixture_dir("rebase-switched-off");
        let mut cfg = turbo_cfg("rebase-switched-off", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        run_turn(&mut fixture, "first", &done_tx, &mut done_rx).await;
        // A setting the agent reads as it starts waits for the rebase (an earlier edit).
        rebase_due_now(&mut fixture.actor, 10 * 60_000);
        assert!(fixture.actor.conn.is_some() && fixture.actor.can_rebase() && fixture.actor.settings_waiting);

        let mut off = fixture.actor.cfg.clone();
        off.idle_compaction = false;
        fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(off)), &done_tx).await;
        assert!(fixture.actor.restart_before_turn, "no rebase comes now: the next turn starts the agent with it");
        assert!(!fixture.actor.settings_waiting);
    }

    #[tokio::test]
    async fn a_warm_reopen_after_a_server_went_away_opens_with_the_current_set_and_records_it() {
        crate::agent::init_runtime();
        let dir = fixture_dir("warm-reopen-gone");
        let mut cfg = turbo_cfg("warm-reopen-gone", &dir, None, false);
        cfg.mode = Some("default".into());
        cfg.manage_team = true;
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let (done_tx, mut done_rx) = mpsc::unbounded_channel();
        let lane = fixture.actor.lane.clone();
        for (n, text) in ["first", "second"].into_iter().enumerate() {
            fixture.actor.start_turn(lane.clone(), &[], text, false, &done_tx).await.expect("the turn starts");
            let done = done_rx.recv().await.expect("the turn ends");
            fixture.actor.turn_ended(done, &done_tx).await;
            if n == 0 {
                // While the cache is warm a server it opened with goes away (as a paused connector does) and another
                // one's arguments change; its agent stops at its idle stop.
                fixture.actor.cfg.manage_team = false;
                fixture.actor.cfg.lead = true;
                fixture.actor.kill_agent().await;
            }
        }
        let log = wait_for_prompts(&fixture.log, 2, "warm reopen, a server gone").await;
        let opens = opens(&log);
        assert_eq!(opens.len(), 2, "{opens:?}");
        assert!(opens[0].1.iter().any(|(name, _)| name == "\"manage\""), "{opens:?}");
        assert!(!opens[1].1.iter().any(|(name, _)| name == "\"manage\""), "{opens:?}");
        assert!(opens[1].1.iter().any(|(_, args)| args.contains("--lead")), "the current set: {opens:?}");
        let record = fixture.actor.hub.store.kv_get(&format!("context.servers.{}.{SID}", fixture.actor.cfg.id));
        let record = record.expect("the record");
        assert!(!record.contains("\"manage\"") && record.contains("--lead"), "it records what it sent: {record}");
    }

    #[tokio::test]
    async fn native_mode_changes_keep_the_same_process() {
        crate::agent::init_runtime();
        let dir = fixture_dir("native-modes");
        let mut cfg = turbo_cfg("native-modes", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let old = pid(&fixture);
        let (done_tx, _done_rx) = mpsc::unbounded_channel();

        for mode in ["auto", "accept-edits", "default"] {
            let mut changed = fixture.actor.cfg.clone();
            changed.mode = Some(mode.to_owned());
            fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(changed.clone())), &done_tx).await;
            assert_eq!(pid(&fixture), old, "switching among native modes {mode} must not restart the process");
            let mut before = changed.clone();
            before.mode = Some("default".into());
            assert!(!crate::agent::bot::modes::crosses_turbo(&before, &changed));
        }
    }

    #[tokio::test]
    async fn crossing_into_and_out_of_turbo_retires_the_process_and_preserves_the_session() {
        crate::agent::init_runtime();
        let dir = fixture_dir("crossings");
        let mut cfg = turbo_cfg("turbo-crossings", &dir, None, false);
        cfg.mode = Some("default".into());
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let old = pid(&fixture);
        let (done_tx, _done_rx) = mpsc::unbounded_channel();

        let mut turbo = fixture.actor.cfg.clone();
        turbo.mode = Some(TURBO.into());
        fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(turbo)), &done_tx).await;
        wait_for_exit(old).await;
        assert!(fixture.actor.conn.is_none(), "the old process was retired before the Turbo turn");
        assert!(fixture.actor.restart_before_turn, "a new process carries Turbo's flag");
        assert_eq!(fixture.actor.session_id.as_deref(), Some(SID), "the session survives a Turbo crossing");
        assert!(!fixture.actor.conn.as_ref().is_some_and(|c| c.turbo), "no stale Turbo process is held");

        let mut native = fixture.actor.cfg.clone();
        native.mode = Some("default".into());
        fixture.actor.on_cmd(Cmd::Reconfigure(Box::new(native)), &done_tx).await;
        assert!(fixture.actor.conn.is_none(), "the old Turbo process was retired before the native turn");
        assert_eq!(fixture.actor.session_id.as_deref(), Some(SID), "the session survives the way back");
    }

    #[tokio::test]
    async fn no_stale_turbo_process_survives_a_restricted_turn() {
        crate::agent::init_runtime();
        let dir = fixture_dir("no-stale");
        let cfg = turbo_cfg("turbo-no-stale", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let old = pid(&fixture);
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture.actor.turn_carried = Some(crate::chat::team::Hold::message(Access::Ask));
        fixture
            .actor
            .start_turn(fixture.actor.lane.clone(), &[], "a restricted turn", false, &done_tx)
            .await
            .expect("restricted turn starts");
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted turn").await;
        let restricted_pids: std::collections::HashSet<_> =
            log.iter().filter(|c| c["method"] == "session/prompt").filter_map(|c| c["pid"].as_u64()).collect();
        assert!(!restricted_pids.contains(&u64::from(old)), "the old Turbo process still took a prompt");
        assert!(fixture.actor.conn.as_ref().is_none_or(|c| !c.turbo), "a stale Turbo process is still held");
    }

    /// A bot's own chat is never held: a turn of it that starts held is counted (`main_chat_held`); a free one, or a
    /// held thread's, isn't.
    #[tokio::test]
    async fn only_a_held_turn_of_a_bots_own_chat_counts_as_main_chat_held() {
        crate::agent::init_runtime();
        let dir = fixture_dir("main-held");
        let cfg = turbo_cfg("main-held", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture.actor.start_turn(fixture.actor.lane.clone(), &[], "free", false, &done_tx).await.expect("starts");
        fixture.actor.turn = None;
        fixture.actor.turn_carried = Some(crate::chat::team::Hold::message(Access::Ask));
        fixture.actor.start_turn(fixture.actor.lane.clone(), &[], "held", false, &done_tx).await.expect("starts");
        fixture.actor.turn = None;
        let thread = external_thread(&mut fixture, "main-held-thread", Level::Ask);
        fixture.actor.hub.ceilings.set(&fixture.actor.cfg.id, Access::Ask);
        fixture.actor.start_turn(thread, &[], "a held thread", false, &done_tx).await.expect("starts");
        // The free turn and the held thread's count nothing: only the chat's held turn does.
        let events: Vec<Value> =
            fixture.actor.hub.analytics.take_events().into_iter().filter(|e| e["event"] == "main_chat_held").collect();
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0]["properties"]["level"], "ask");
        assert_eq!(events[0]["properties"]["source"], "user");
    }

    fn drain_turn_finished(hub: &crate::hub::Hub) -> Vec<Value> {
        hub.analytics.take_events().into_iter().filter(|event| event["event"] == "turn_finished").collect()
    }

    #[tokio::test]
    async fn a_crashed_turbo_turn_still_reports_turbo_active() {
        crate::agent::init_runtime();
        let dir = fixture_dir("crashed-turbo-analytics");
        let cfg = turbo_cfg("turbo-crash", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture
            .actor
            .start_turn(fixture.actor.lane.clone(), &[], "a turbo turn that crashes", false, &done_tx)
            .await
            .expect("turbo turn starts");
        assert!(fixture.actor.turn_turbo);

        fixture.actor.on_incoming(Some(Incoming::Closed { stderr_tail: "boom".into() })).await;
        assert!(fixture.actor.conn.is_none(), "crash clears conn");

        fixture.actor.report_turn(false, Some(&anyhow!("process exited")), "error");
        let events = drain_turn_finished(&fixture.actor.hub);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["properties"]["outcome"], "failed");
        assert_eq!(events[0]["properties"]["turbo"], true);
        assert_eq!(events[0]["properties"]["turbo_requested"], true);
    }

    #[tokio::test]
    async fn a_force_stopped_turbo_turn_still_reports_turbo_active() {
        crate::agent::init_runtime();
        let dir = fixture_dir("stopped-turbo-analytics");
        let cfg = turbo_cfg("turbo-stop", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture
            .actor
            .start_turn(fixture.actor.lane.clone(), &[], "a turbo turn force-stopped", false, &done_tx)
            .await
            .expect("turbo turn starts");
        assert!(fixture.actor.turn_turbo);

        fixture.actor.kill_agent().await;
        assert!(fixture.actor.conn.is_none(), "forced stop takes conn");

        fixture.actor.report_turn(true, None, "cancelled");
        let events = drain_turn_finished(&fixture.actor.hub);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["properties"]["outcome"], "stopped");
        assert_eq!(events[0]["properties"]["turbo"], true);
        assert_eq!(events[0]["properties"]["turbo_requested"], true);
    }

    #[tokio::test]
    async fn a_restricted_turn_reports_turbo_requested_false() {
        crate::agent::init_runtime();
        let dir = fixture_dir("restricted-turbo-analytics");
        let cfg = turbo_cfg("turbo-restricted-analytics", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture.actor.turn_carried = Some(crate::chat::team::Hold::message(Access::Ask));
        fixture
            .actor
            .start_turn(fixture.actor.lane.clone(), &[], "a restricted turn", false, &done_tx)
            .await
            .expect("restricted turn starts");
        assert!(!fixture.actor.turn_turbo);

        fixture.actor.report_turn(false, None, "end_turn");
        let events = drain_turn_finished(&fixture.actor.hub);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["properties"]["turbo"], false);
        assert_eq!(events[0]["properties"]["turbo_requested"], true);
        assert_eq!(events[0]["properties"]["ceiling"], "ask");
    }
}

#[cfg(test)]
mod late_tests {
    // The stand-in agent the actor is built with runs on Unix.
    #[cfg(unix)]
    mod unix {
        use super::super::*;
        use crate::agent::bot::test_support::{TurboFixture, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use codync_network::Access;
        use serde_json::{Value, json};
        use std::time::Duration;

        /// A bot in the middle of a turn, and what is sent to it: its actor takes nothing until the test says so.
        async fn busy_bot(id: &str) -> (TurboFixture, mpsc::UnboundedReceiver<Cmd>) {
            let dir = std::env::temp_dir().join(format!("codync-late-{id}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).expect("create the fixture folder");
            let cfg = turbo_cfg(id, &dir, None, false);
            let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, None).await;
            fixture.actor.hub.store.save_bot(&fixture.actor.cfg).expect("save the bot");
            fixture.actor.turn = Some(1);
            let waiting = fixture.actor.hub.attach_bot_for_test(id);
            (fixture, waiting)
        }

        /// The actor gets to everything that waits for it.
        async fn catch_up(fixture: &mut TurboFixture, waiting: &mut mpsc::UnboundedReceiver<Cmd>) {
            let (done_tx, _done_rx) = mpsc::unbounded_channel();
            while let Ok(cmd) = waiting.try_recv() {
                fixture.actor.on_cmd(cmd, &done_tx).await;
            }
        }

        fn messages(fixture: &TurboFixture) -> Vec<String> {
            let sent = fixture
                .actor
                .hub
                .store
                .search_messages(&[&fixture.actor.cfg.id], &[], None, 10)
                .expect("read the chat");
            sent.iter().map(|e| e.data["text"].as_str().unwrap_or_default().to_owned()).collect()
        }

        async fn send(fixture: &TurboFixture, name: &str, arguments: Value) -> Result<Value> {
            crate::chat::outbox::call(&fixture.actor.hub, &fixture.actor.cfg.id, name, &arguments).await
        }

        /// #1117: the call says the message failed, so the bot sends it again: the first one must never show up too.
        #[tokio::test]
        async fn a_message_reported_as_failed_is_never_sent_later() {
            let (mut fixture, mut waiting) = busy_bot("late-message").await;
            tokio::time::pause();
            send(&fixture, "send_message", json!({"text": "Done."})).await.expect_err("nobody took it");
            tokio::time::resume();
            catch_up(&mut fixture, &mut waiting).await;
            assert_eq!(messages(&fixture), Vec::<String>::new(), "it was reported as failed");
        }

        /// The bridge gave up, or the agent cancelled its call: the request is gone, and so is what it asked for.
        #[tokio::test]
        async fn a_message_whose_caller_left_is_never_sent_later() {
            let (mut fixture, mut waiting) = busy_bot("late-caller").await;
            tokio::time::timeout(Duration::from_millis(50), send(&fixture, "send_message", json!({"text": "Done."})))
                .await
                .expect_err("nobody took it");
            catch_up(&mut fixture, &mut waiting).await;
            assert_eq!(messages(&fixture), Vec::<String>::new(), "nobody waits for it");
        }

        /// A message the bot takes in time is sent, and the call says so.
        #[tokio::test]
        async fn a_message_the_bot_takes_is_sent() {
            let (mut fixture, mut waiting) = busy_bot("taken-message").await;
            let hub = fixture.actor.hub.clone();
            let (done_tx, _done_rx) = mpsc::unbounded_channel();
            let text = json!({"text": "Done."});
            let (sent, ()) =
                tokio::join!(crate::chat::outbox::call(&hub, "taken-message", "send_message", &text), async {
                    let cmd = waiting.recv().await.expect("the message reaches the bot");
                    fixture.actor.on_cmd(cmd, &done_tx).await;
                });
            sent.expect("it was sent");
            assert_eq!(messages(&fixture), ["Done."]);
        }
    }
}
