//! Commands from clients and the queue of turns waiting for the bot.

use super::decisions::Picked;
use super::{
    Actor, Admitted, CANCEL_GRACE, Cmd, Done, HostTurn, Inflight, NoticeStyle, PAUSED_NOTICE, Queued, RESUME_PROMPT,
    Seg, StartedBy,
};
use crate::agent::fallback::carry::Change;
use crate::agent::own_memory;
use crate::chat::group::TurnKind;
use crate::chat::memory;
use crate::chat::work::{self, Failure, Outcome};
use crate::hub::BotStatus;
use crate::prompt::{self, NoteKind};
use crate::store::{EntryKind, Lane, now_ms};
use anyhow::{Result, anyhow};
use codync_agent::acp::StoppedPrompt;
use codync_network::Access;
use serde_json::json;
use std::time::Instant;
use tokio::sync::mpsc;

impl Actor {
    pub(super) async fn on_cmd(&mut self, cmd: Cmd, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        match cmd {
            Cmd::RefreshTools => self.restart_stale(),
            Cmd::KeeperRestarted => self.keeper_restarted().await,
            Cmd::FollowUp(id) => self.enqueue(Queued::FollowUp(id), done_tx).await,
            Cmd::TaskReport(report) => self.enqueue(Queued::TaskReport(report), done_tx).await,
            Cmd::WorkflowStep { step_id, sent_epoch, sent_blocked } => {
                let current = self.hub.pause.generation(self.cfg.owner());
                if sent_blocked || current.epoch != sent_epoch {
                    // Sent before this pause, or while admission was closed. Stop it here so a resume
                    // cannot start it under the generation read at dequeue time.
                    self.hub.workflows.finish(&self.hub, &step_id, None, None, true);
                } else {
                    // The check above is not the stamp. A pause can move the epoch before `queued` reads it.
                    super::race_gate::wait("before_workflow_step_stamp").await;
                    self.enqueue(Queued::WorkflowStep { id: step_id, sent_epoch }, done_tx).await;
                    // The step is in `self.queue` and has not started. A later pause can still see it.
                    super::race_gate::wait("workflow_step_queued").await;
                }
            }
            Cmd::WorkflowStop { step_id } => self.stop_workflow(&step_id).await,
            Cmd::Watchdog(stuck) => {
                // A newer look at the thread stands for one still waiting.
                self.queue.retain(|q| !matches!(&q.item, Queued::Watchdog(s) if s.thread() == stuck.thread()));
                self.enqueue(Queued::Watchdog(stuck), done_tx).await;
            }
            Cmd::TaskAnswer { prompt, hops, access, question } => {
                self.enqueue(Queued::TaskAnswer { prompt, hops, access, question }, done_tx).await;
            }
            Cmd::Send { lane, entry_id, mut text, arrived_epoch, arrived_blocked } => {
                // Arrival is the snapshot from `hand_on` (`Pause::arrival`), not `paused()` now. A resume does not
                // move the epoch, so an equal epoch is not proof the message arrived afterwards: `arrived_blocked`
                // is that fact. A message that arrived while admission was open — or while a pause was only saving,
                // which may still be refused — is held when this actor only reads it after a later pause began.
                //
                // Wait for a save still in flight first: while it saves, admission is closed and a message must not be
                // left queued behind a pause the bot never got. The message's own generation is what it arrived with.
                self.hub.pause.settled(self.cfg.owner()).await;
                let pause_began_after_arrival = self.hub.pause.epoch(self.cfg.owner()) != arrived_epoch;
                if arrived_blocked {
                    // A message that reached the paused bot is cancelled whatever it says. It must not
                    // answer a card first: `try_decision_message` would release the asker into a turn
                    // the pause is stopping, which is a reply and a spend during the pause.
                    self.cancel_paused_message(&entry_id);
                } else {
                    let open = self.open_card.as_ref().map(|card| card.epoch);
                    let has_card = open.is_some() || !self.asked.is_empty();
                    if has_card && !pause_began_after_arrival {
                        let hub = self.hub.clone();
                        // The words and the card must belong to the same open generation.
                        if card_epoch(open, self.turn, self.turn_epoch, arrived_epoch) == Some(arrived_epoch)
                            && let Some(_ticket) = hub.pause.admit_prompt(self.cfg.owner(), arrived_epoch)
                            && self.try_decision_message(&lane, &entry_id, &mut text)
                        {
                            return true;
                        }
                    }
                    // A message from before a pause waits as ordinary input, even after resume.
                    if pause_began_after_arrival {
                        tracing::debug!(arrived_epoch, "holding a message that arrived before this pause");
                    }
                    self.enqueue(Queued::User { lane, entry_id, text }, done_tx).await;
                }
            }

            Cmd::Steer { entry_id } => self.steer(entry_id).await,
            Cmd::PeerGone { thread, data } => work::peer::told_gone(&self.hub, &self.cfg, &thread, data),
            Cmd::Steered { entry_id, outcome } => self.steer_answered(&entry_id, &outcome, done_tx).await,
            Cmd::Unqueue { entry_id } => self.unqueue(&entry_id),
            Cmd::Recall { entry_id, ask, reply } => {
                let _ = reply.send(self.recall(&entry_id, ask));
            }
            Cmd::Group(turn) => {
                // The room asks again: this turn answers for any still waiting there, but not a request, a reply or a
                // thread's question, which only a turn of its own delivers.
                self.queue.retain(
                    |q| !matches!(&q.item, Queued::Group(g) if g.lane == turn.lane && !g.asked.kind.keeps_its_place()),
                );
                self.enqueue(Queued::Group(turn), done_tx).await;
            }
            // A group chat works for its room alone: the room's Stop is its Stop, which ends whatever it does
            // (the work a card it raised goes on with too) and marks what waited as cancelled.
            Cmd::CancelGroup { .. } if self.cfg.is_group_chat() => self.stop().await,
            Cmd::CancelGroup { chat } => {
                // Dropping a queued turn's reply tells the room it won't come.
                self.queue.retain(|q| !matches!(&q.item, Queued::Group(g) if g.lane.chat == chat));
                if self.active_group.as_ref().is_some_and(|g| g.lane.chat == chat) {
                    self.cancel_turn().await;
                }
            }
            Cmd::BotReply(reply) => self.enqueue(Queued::BotReply(reply), done_tx).await,
            Cmd::Prompt { text, call } => self.enqueue(Queued::Prompt { text, call }, done_tx).await,
            Cmd::SendToUser { text, quote, reply } => {
                let _ = reply.send(self.send_to_user(text, quote));
            }
            Cmd::Ask { data, started_at, reply } => {
                // A call that gave up waiting was told the card isn't up: it doesn't go up, or comes down again.
                if !reply.is_closed() && reply.send(self.ask(data, started_at)).is_err_and(|posted| posted.is_ok()) {
                    self.expire_open_card(crate::chat::decision::Expiry::Cancelled);
                }
            }
            Cmd::Decision { entry_id, choice, by, reply } => {
                // A card a running turn raised belongs to that turn, so the press is admitted against **its**
                // generation: a pause since the turn started — and a resume that follows it, which does not move the
                // epoch — refuses the press, and a pause that begins from here waits for the answer it admits. A card
                // no running turn owns (a plan's, kept open after its task, or one a host turn raised before a turn
                // began) is admitted against the generation now: `turn_epoch` outlives its turn and would otherwise
                // refuse the press long after a resume. `request_decision`'s card outlives its turn too, so it records
                // the generation it was raised in (`OpenCard::epoch`): a pause since then ended its offer, and a press
                // after the resume that follows is refused.
                let hub = self.hub.clone();
                let owner = self.cfg.owner().to_owned();
                let open = self.open_card.as_ref().filter(|card| card.id == entry_id).map(|card| card.epoch);
                let admitted = card_epoch(open, self.turn, self.turn_epoch, hub.pause.epoch(&owner))
                    .and_then(|epoch| hub.pause.admit_prompt(&owner, epoch));
                if !reply.is_closed() && admitted.is_none() {
                    let _ = reply.send(Err(anyhow!("a pause ended this card")));
                } else if !reply.is_closed() {
                    // `request_decision`'s card is open: a press on it is the asker's next message.
                    self.expire_abandoned_decisions();
                    let answer = if self.open_card.as_ref().is_some_and(|card| card.id == entry_id) {
                        self.answer_open_card(&entry_id, &choice, by.as_ref().map_or(Picked::User, Picked::App))
                    } else {
                        self.decided(&entry_id, &choice, None, by.as_ref())
                    };
                    let _ = reply.send(answer);
                }
                drop(admitted);
            }
            Cmd::AnswerForUser { answer, message, reply } => {
                // A bot answering its thread's card for the user belongs to the generation the card was raised in, as
                // a press does (`card_epoch`): a pause since then ended the offer, and the thread's task must not go on
                // from the paused period. Without this the new `answer_thread(forUser:)` path was the one card answer
                // the pause rule did not cover.
                let hub = self.hub.clone();
                let owner = self.cfg.owner().to_owned();
                let open = self.open_card.as_ref().map(|card| card.epoch);
                let admitted = card_epoch(open, self.turn, self.turn_epoch, hub.pause.epoch(&owner))
                    .and_then(|epoch| hub.pause.admit_prompt(&owner, epoch));
                if !reply.is_closed() {
                    let answer = match &admitted {
                        Some(_ticket) => self.answer_for_user(&answer, &message),
                        None => Err(anyhow!("a pause ended this card")),
                    };
                    let _ = reply.send(answer);
                }
                drop(admitted);
            }
            Cmd::React { emoji, to, reply } => {
                let _ = reply.send(self.react(&emoji, to.as_deref()));
            }
            Cmd::SendFile { path, name, text, quote, cancelled, reply } => {
                self.begin_file(path, name, text, quote, cancelled, reply);
            }
            Cmd::PostArtifact { data, reply } => {
                let _ = reply.send(self.post_artifact(data));
            }
            Cmd::Stop => self.stop().await,
            // A thread whose card is in the thread itself (a plan's) keeps it open: the user is there to answer it.
            Cmd::TaskOver if self.cfg.cards_in_chat() => {
                self.expire_open_card(crate::chat::decision::Expiry::TaskEnded);
            }
            Cmd::TaskOver => {}
            // A click is answered only for the turn that raised the card, and the ticket makes the pause wait for the
            // answer it admits: a pause since that turn started — and a resume after it — refuses the click, and a
            // pause that begins from here waits for the response to reach the agent. Without a ticket the click is
            // dropped; the pause's own cleanup answers the card as cancelled.
            Cmd::Permission { entry_id, option_id } => {
                let hub = self.hub.clone();
                let owner = self.cfg.owner().to_owned();
                // The card belongs to the running turn; with none, the click is admitted against the generation now
                // (`turn_epoch` outlives its turn).
                let admitted = card_epoch(None, self.turn, self.turn_epoch, hub.pause.epoch(&owner))
                    .and_then(|epoch| hub.pause.admit_prompt(&owner, epoch));
                if admitted.is_some() {
                    self.answer_permission(&entry_id, option_id).await;
                }
                drop(admitted);
            }
            Cmd::Approve { title, detail, reply } => self.ask_approval(&title, &detail, reply),
            Cmd::NewSession(by) => {
                // Only the running turn stops: queued messages and follow-ups run in the new session; queued
                // workflow steps still run, each in its own.
                self.cancel_turn().await;
                self.forget_session();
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
            Cmd::Paused { paused, pause_epoch } => self.pause_changed(paused, pause_epoch, done_tx).await,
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
                // The flag is not this snapshot's: a whole snapshot can be built before a pause (a lead change, a
                // thread save, a fallback switch) and arrive after it, or built during one and arrive after its
                // resume, where the pause generation is equal and cannot tell the two apart. A pause travels only
                // on `Cmd::Paused`, from the save that changed it, so no snapshot can move the flag either way.
                base.paused = self.base.paused;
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
                self.restart_before_turn |= reopens
                    || cfg.connectors != self.cfg.connectors
                    || cfg.computer != self.cfg.computer
                    || cfg.manage_team != self.cfg.manage_team
                    // The project's agent config is read when the agent starts (`agent::project_settings`).
                    || crate::agent::project_settings::linked(&cfg) != crate::agent::project_settings::linked(&self.cfg)
                    || memory_changed
                    // Codync's memory tools come or go with Codync's memory (`chat::memory::on`, of the bot as saved).
                    || memory::on(&self.base) != memory::on(&old)
                    // The size the agent compacts at is read when it starts too (`compaction::agent_compact_at`; one
                    // under Claude Code's minimum, which it ignores, restarts it all the same).
                    || super::compaction::agent_compact_at(&cfg) != super::compaction::agent_compact_at(&self.cfg);
                // Live sessions switch before their next turn (see `fast_mode`); the running turn's mode right away.
                let fast_changed = cfg.fast_mode != self.cfg.fast_mode;
                let mode_changed = cfg.mode != self.cfg.mode;
                let turbo_changed = super::modes::crosses_turbo(&self.cfg, &cfg);
                self.restart_before_turn |= turbo_changed;
                let threshold_changed = cfg.compaction != self.cfg.compaction;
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
                // A pause is not this command's: it stops the running turn (nothing more is spent), cancels every
                // run of its routines and closes what waits on it, but it arrives as `Cmd::Paused`.
            }
            Cmd::Shutdown => return false,
        }
        true
    }

    /// The pause generation to store with `item`.
    pub(super) fn queued(&self, item: Queued) -> Admitted {
        let epoch = match &item {
            // A fresh read here would admit a step under a pause that landed after its guard.
            Queued::WorkflowStep { sent_epoch, .. } => *sent_epoch,
            // A request keeps the generation its admission compared (`Requests::begin`): a pause and a resume that
            // both finished while its room turn waited must refuse it, where a fresh read would admit it.
            Queued::Group(turn) => turn.asked.pause_epoch.unwrap_or_else(|| self.hub.pause.epoch(self.cfg.owner())),
            _ => self.hub.pause.epoch(self.cfg.owner()),
        };
        Admitted { item, epoch }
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
        self.queue.push_back(self.queued(item));
        if self.turn.is_none() {
            self.next_in_queue(done_tx).await;
        }
    }

    pub(super) async fn stop(&mut self) {
        // `Hub::end_turn` drops the request turn and gives the computer back. `team.end_turn` alone
        // leaves the screen lock held until the cancelled turn finishes (`CANCEL_GRACE`, 15s).
        self.hub.end_turn(&self.cfg.id);
        // A thread whose task waits between turns for an answer (its card's, its chat's) has no turn to cancel.
        let waited = self.turn.is_none()
            && self.cfg.is_thread()
            && (self.open_card.is_some() || work::ask_chat::waits(&self.hub, &self.cfg.id));
        // Stop means "stop everything": the question the bot left open goes too.
        self.expire_open_card(crate::chat::decision::Expiry::Stopped);
        if let Err(error) = self.hub.routines.cancel_for_stop(&self.hub.store, &self.cfg.id) {
            tracing::error!(error = format!("{error:#}"), "couldn't cancel queued routines");
        }
        if let Err(error) = self.hub.routines.drop_queued_follow_ups(&self.hub, &self.cfg.id) {
            tracing::error!(error = format!("{error:#}"), "couldn't drop queued follow-ups");
        }
        // Queued messages are dropped too: Stop means "stop everything". A group turn isn't here: it is queued on
        // its group chat's actor (`chat::group::chats`), so this member's Stop doesn't drop it.
        for admitted in std::mem::take(&mut self.queue) {
            let epoch = admitted.epoch;
            match admitted.item {
                Queued::WorkflowStep { id: step, .. } => {
                    self.hub.workflows.finish(&self.hub, &step, None, None, true);
                }
                // A task's report, and a thread's answer to the bot's question, are news the user still wants.
                Queued::TaskReport(report) => {
                    self.queue.push_back(Admitted { item: Queued::TaskReport(report), epoch });
                }
                Queued::TaskAnswer { prompt, hops, access, question } => {
                    self.queue
                        .push_back(Admitted { item: Queued::TaskAnswer { prompt, hops, access, question }, epoch });
                }
                // Its notice keeps the outcome; a host restart doesn't bring back what the user stopped.
                Queued::BotReply(reply) => crate::chat::team::relayed(&self.hub, std::slice::from_ref(&reply), &[]),
                Queued::User { entry_id, .. } => {
                    if let Some(mut e) = self.hub.store.entry(&entry_id) {
                        e.data["status"] = "cancelled".into();
                        self.hub.set_entry(&entry_id, &e.data);
                        work::reply::withdrawn(&self.hub, &self.cfg, &e.data);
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

    async fn stop_workflow(&mut self, step_id: &str) {
        self.queue.retain(|queued| !matches!(&queued.item, Queued::WorkflowStep { id, .. } if id == step_id));
        if self.active_workflow.as_deref() == Some(step_id) {
            self.cancel_turn().await;
        } else {
            self.hub.workflows.finish(&self.hub, step_id, None, None, true);
        }
    }

    /// Stops the running turn only (queued ones stay).
    pub(super) async fn cancel_turn(&mut self) {
        if self.turn.is_none() {
            return;
        }
        self.stop_requested = true;
        self.expire_decisions(crate::chat::decision::Expiry::Stopped);
        self.cancel_deadline.get_or_insert_with(|| Instant::now() + CANCEL_GRACE);
        self.files.cancel();
        let ids: Vec<String> = self.perms.keys().cloned().collect();
        for id in ids {
            self.answer_permission(&id, None).await;
        }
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
        // A rewind stopped the turn that just ended: it goes first, and takes what waited after its message.
        self.finish_rewind().await;
        if self.turn.is_none() && std::mem::take(&mut self.restart_after_turn) {
            self.restart_agent().await;
        }
        // Paused: no turn starts, so nothing is spent. What is already queued stays for resume, except the
        // kinds `refuse_paused` drops. A user message that arrives while paused never reaches this queue.
        if self.paused() {
            self.refuse_paused();
            return;
        }
        let main = Lane::main(&self.cfg.id);
        while self.turn.is_none() && !self.queue.is_empty() {
            // The check above is not enough for a pause that lands while the turn it let through is setting
            // up: the refused turn clears `self.turn`, and this loop comes round again with the queue still
            // full. What waits there arrived before the pause, so it keeps waiting for the resume: starting
            // it now would cancel or spend it during the pause.
            if self.paused() {
                self.refuse_paused();
                return;
            }
            // What the rest of the queue works on is the user's, or this computer's own: only bot replies, held
            // reports/answers or restricted messages carry a ceiling. Don't retire a process here before the item's
            // own access is known (a restricted Group, BotReply, TaskReport, TaskAnswer or thread sets it below).
            self.turn_carried = None;
            self.hub.ceilings.hold(&self.cfg.id, crate::chat::team::Hold::FREE);
            match self.queue.front().map(|queued| &queued.item) {
                Some(Queued::WorkflowStep { .. }) => {
                    let Some(Admitted { item: Queued::WorkflowStep { id, .. }, epoch }) = self.queue.pop_front() else {
                        unreachable!("front is a workflow step")
                    };
                    self.active_workflow = Some(id.clone());
                    match crate::workflows::agent_begin(&self.hub, &id) {
                        Ok(Some(prepared)) => {
                            self.routine_deadline = Some(Instant::now() + prepared.timeout);
                            let result =
                                self.start_turn(prepared.lane, &[], &prepared.prompt, false, done_tx, epoch).await;
                            if let Err(error) = result {
                                self.routine_deadline = None;
                                // Admission rejected the carried epoch. Stopping the step is the same end as
                                // `WorkflowStop`. Recording the error would mark it failed, and reading a fresh
                                // epoch here would reopen the race the carried epoch closes.
                                let paused = error.to_string() == super::PAUSED_BEFORE_PROMPT;
                                let why = (!paused).then(|| format!("{error:#}"));
                                self.hub.workflows.finish(&self.hub, &id, None, why.as_deref(), paused);
                                self.active_workflow = None;
                                if paused {
                                    self.start_error(error, done_tx).await;
                                }
                            } else if let Err(error) = crate::workflows::agent_mark_started(&self.hub, &id) {
                                tracing::warn!(error = format!("{error:#}"), "couldn't mark a workflow step started");
                            }
                        }
                        Ok(None) => self.active_workflow = None,
                        Err(error) => {
                            self.hub.workflows.finish(&self.hub, &id, None, Some(&format!("{error:#}")), false);
                            self.active_workflow = None;
                        }
                    }
                    continue;
                }
                Some(Queued::BotReply(_)) => {
                    // Replies that came in while the bot worked are one turn, as the user's messages are, those a
                    // network rule holds to the same level: a turn that can't start under a ceiling takes no other
                    // bot's reply down with it. The oldest generation in the batch is the one admission uses.
                    let mut replies: Vec<crate::chat::team::BotReply> = Vec::new();
                    let mut epoch = u64::MAX;
                    while self.queue.front().is_some_and(|queued| {
                        let Queued::BotReply(next) = &queued.item else { return false };
                        replies.first().is_none_or(|first| first.access() == next.access())
                    }) {
                        let Some(Admitted { item, epoch: queued }) = self.queue.pop_front() else { break };
                        let Queued::BotReply(reply) = item else { break };
                        epoch = epoch.min(queued);
                        replies.push(reply);
                    }
                    let access = replies.first().map_or(Access::Allow, crate::chat::team::BotReply::access);
                    self.hub.ceilings.set(&self.cfg.id, access);
                    self.enforce_turn_turbo_boundary().await;
                    self.reply_hops = replies.iter().map(crate::chat::team::BotReply::hops).max();
                    let prompt = crate::chat::team::reply_prompt(&replies, access);
                    let result = self.start_turn(main.clone(), &[], &prompt, false, done_tx, epoch).await;
                    let started = result.is_ok();
                    if let Err(e) = result {
                        self.start_error(e, done_tx).await;
                    }
                    // Only once the agent has the prompt (or the turn failed where the user sees it): a host restart
                    // before that relays them again from their notices. From then on a restart resumes the turn: the
                    // one write that takes them also marks it running.
                    let running = (started && self.resumes()).then(|| self.inflight_row(true));
                    crate::chat::team::relayed(&self.hub, &replies, running.as_slice());
                    continue;
                }
                Some(Queued::TaskReport(_)) => {
                    // Reports that came in while the bot worked are one turn, as replies are: those at the same
                    // carried level only, so a restricted report never lowers or mixes with an unheld one. The actor
                    // decides to deliver them now, including after a resume, so admission reads the generation at
                    // this start.
                    let mut reports: Vec<work::Report> = Vec::new();
                    while let Some(Queued::TaskReport(next)) = self.queue.front().map(|queued| &queued.item)
                        && reports.first().is_none_or(|first| first.access() == next.access())
                    {
                        let Some(Admitted { item, .. }) = self.queue.pop_front() else { break };
                        let Queued::TaskReport(report) = item else { break };
                        reports.push(report);
                    }
                    let access = reports.first().map_or(Access::Allow, work::Report::access);
                    self.hub.ceilings.hold(&self.cfg.id, crate::chat::team::Hold::message(access));
                    self.enforce_turn_turbo_boundary().await;
                    self.host_turn = Some(HostTurn::TaskReport);
                    let hops = reports.iter().map(|r| r.hops).max().unwrap_or(0);
                    let prompt = work::report_prompt(&reports);
                    self.reports = reports;
                    let epoch = self.hub.pause.epoch(self.cfg.owner());
                    match self.start_turn(main.clone(), &[], &prompt, false, done_tx, epoch).await {
                        // A task this turn adds carries the chain on.
                        Ok(()) => self.hub.work.answering(&self.cfg.id, hops),
                        Err(e) => self.start_error(e, done_tx).await,
                    }
                    continue;
                }
                Some(Queued::Watchdog(_)) => {
                    let Some(Admitted { item: Queued::Watchdog(stuck), .. }) = self.queue.pop_front() else {
                        unreachable!("front is the watchdog's")
                    };
                    // The task ended or was set aside while this waited: nothing is left to look at.
                    let Some((prompt, hops)) = stuck.turn(&self.hub.store, &self.cfg.id) else { continue };
                    self.host_turn = Some(HostTurn::Watchdog);
                    let epoch = self.hub.pause.epoch(self.cfg.owner());
                    match self.start_turn(main.clone(), &[], &prompt, false, done_tx, epoch).await {
                        // A task this turn adds carries the chain on, as a report's turn does.
                        Ok(()) => self.hub.work.answering(&self.cfg.id, hops),
                        Err(e) => self.start_error(e, done_tx).await,
                    }
                    continue;
                }
                Some(Queued::TaskAnswer { .. }) => {
                    let Some(Admitted { item: Queued::TaskAnswer { prompt, hops, access, question }, .. }) =
                        self.queue.pop_front()
                    else {
                        unreachable!("front is a thread's answer")
                    };
                    self.hub.ceilings.hold(&self.cfg.id, crate::chat::team::Hold::message(access));
                    self.enforce_turn_turbo_boundary().await;
                    self.host_turn = Some(HostTurn::TaskAnswer);
                    self.question = question;
                    let epoch = self.hub.pause.epoch(self.cfg.owner());
                    match self.start_turn(main.clone(), &[], &prompt, false, done_tx, epoch).await {
                        // A task this turn adds carries the chain on, as a report's turn does.
                        Ok(()) => self.hub.work.answering(&self.cfg.id, hops),
                        Err(e) => self.start_error(e, done_tx).await,
                    }
                    // Started by this agent or a fallback one; one that never started closed the question already.
                    if let Some(question) = self.question.as_ref().filter(|_| self.turn.is_some()) {
                        work::ask_chat::taken(&self.hub, question, self.lowered_to());
                    }
                    continue;
                }
                Some(Queued::Prompt { .. }) => {
                    let Some(Admitted { item: Queued::Prompt { text, call }, epoch }) = self.queue.pop_front() else {
                        unreachable!("front is a prompt")
                    };
                    self.host_turn = Some(HostTurn::Opening);
                    self.prompt_call = call;
                    if let Err(e) = self.start_turn(main.clone(), &[], &text, false, done_tx, epoch).await {
                        self.start_error(e, done_tx).await;
                    }
                    continue;
                }
                Some(Queued::FollowUp(_)) => {
                    let Some(Admitted { item: Queued::FollowUp(id), .. }) = self.queue.pop_front() else {
                        unreachable!("front is a follow-up")
                    };
                    match self.hub.routines.begin_follow_up(&self.hub, &self.cfg.id, &id) {
                        Ok(Some(prompt)) => {
                            self.host_turn = Some(HostTurn::FollowUp);
                            let epoch = self.hub.pause.epoch(self.cfg.owner());
                            if let Err(e) = self.start_turn(main.clone(), &[], &prompt, false, done_tx, epoch).await {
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
                    let Some(Admitted { item: Queued::Group(mut turn), epoch }) = self.queue.pop_front() else {
                        unreachable!("front is a group turn")
                    };
                    // A newer message in the room (or Stop) ended the room turn that queued this. A request, a reply
                    // or a thread's question is asked all the same, however long it waited behind another turn.
                    let kind = turn.asked.kind;
                    if !kind.keeps_its_place()
                        && (turn.reply.is_closed() || !self.hub.groups.current(&turn.lane, turn.epoch))
                    {
                        continue;
                    }
                    // A request stopped or answered before its turn began: the room's Stop can get here first.
                    if kind == TurnKind::Request
                        && turn.asked.request.as_deref().is_some_and(|id| !self.hub.team.is_open(id))
                    {
                        crate::analytics::capture(
                            &self.hub,
                            crate::analytics::Event::BotRequestStoppedStarting,
                            serde_json::Map::new(),
                        );
                        continue;
                    }
                    if let Err(error) = crate::chat::group::refresh(&self.hub, &mut turn, self.cfg.owner()) {
                        tracing::warn!(bot = self.cfg.id, error = format!("{error:#}"), "room turn dropped");
                        continue;
                    }
                    let (lane, prompt) = (turn.lane.clone(), turn.prompt.clone());
                    let carries =
                        matches!(kind, TurnKind::Report | TurnKind::Request | TurnKind::Reply | TurnKind::Question)
                            .then_some(turn.asked.hops);
                    let delivers = turn.asked.delivers.clone();
                    // Another computer's text holds the turn to what its rules allow: what this one was asked with,
                    // and what its conversation's other side may do, whoever the turn answers.
                    let held = crate::chat::team::conversation::ceiling(&self.hub.store, &turn.lane.chat);
                    let access = crate::access::stricter(turn.asked.access, held);
                    if !held.is_ceiling() && matches!(kind, TurnKind::Question | TurnKind::Report) {
                        self.hub.ceilings.hold(&self.cfg.id, crate::chat::team::Hold::message(access));
                    } else {
                        self.hub.ceilings.set(&self.cfg.id, access);
                    }
                    self.enforce_turn_turbo_boundary().await;
                    self.active_group = Some(turn);
                    match self.start_turn(lane, &[], &prompt, false, done_tx, epoch).await {
                        // A task a report's turn adds carries the chain on, as in the bot's own chat.
                        Ok(()) => {
                            if let Some(entry) = delivers {
                                crate::chat::team::delivered(&self.hub, &entry);
                            }
                            if let Some(hops) = carries {
                                self.hub.work.answering(&self.cfg.id, hops);
                            }
                        }
                        Err(e) => self.start_error(e, done_tx).await,
                    }
                    continue;
                }
                Some(Queued::Compact { .. }) => {
                    let Some(Admitted { item: Queued::Compact { idle }, .. }) = self.queue.pop_front() else {
                        unreachable!("front is a compaction")
                    };
                    self.start_compaction(idle, done_tx).await;
                    continue;
                }
                _ => {}
            }
            // Messages sent while the agent worked go out together as its next turn
            // without crossing a bot request or reply, another lane, or a different message level: each gets its own
            // turn so a user's waiting message and an outside app's never open one turn together.
            let Some(Queued::User { lane, entry_id, .. }) = self.queue.front().map(|queued| &queued.item) else {
                continue;
            };
            let lane = lane.clone();
            let first_hold = self.entries_hold(std::slice::from_ref(entry_id));
            let mut batch = Vec::new();
            while let Some(Queued::User { lane: l, entry_id: next_id, .. }) =
                self.queue.front().map(|queued| &queued.item)
                && *l == lane
                && self.entries_hold(std::slice::from_ref(next_id)) == first_hold
            {
                let Some(Admitted { item, .. }) = self.queue.pop_front() else { break };
                let Queued::User { entry_id, text, .. } = item else { break };
                batch.push((entry_id, text));
            }
            let ids: Vec<String> = batch.iter().map(|(id, _)| id.clone()).collect();
            let text = batch.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n\n");
            // A handoff waiting in the chat starts a new conversation with this message, as does one already taken
            // for a turn that couldn't start.
            if lane == main {
                self.handoff = self.take_handoff().or_else(|| self.handoff.take());
            }
            // The generation stored at enqueue is the one from before a pause, and admission would reject it
            // after resume. This start is the actor deciding to run the message now, so it reads the generation
            // here, as a task report does. A pause during setup still rejects the prompt: the read is not repeated
            // at the write.
            let epoch = self.hub.pause.epoch(self.cfg.owner());
            if let Err(e) = self.start_turn(lane, &ids, &text, false, done_tx, epoch).await {
                self.start_error(e, done_tx).await;
            }
        }
    }

    /// The owner's pause changed: a pause stops a thread's running turn too, not only the bot's own, and a resume
    /// lets what was already waiting go on. The host's pause transaction already cancelled its routine runs, so a
    /// delayed notification cannot cancel work admitted after a resume.
    async fn pause_changed(&mut self, paused: bool, notice_epoch: u64, done_tx: &mpsc::UnboundedSender<Done>) {
        // The actor's own copy follows the notice: nothing else may move the flag (see `Cmd::Reconfigure`).
        self.base.paused = paused;
        if paused {
            // `notice_epoch` is the generation committed for this pause. A turn admitted
            // at that generation or a later one started after the pause: a resume does not move the
            // generation. Cancelling it drops work a newer resume already started, and `cancel_turn`
            // does not put the message back.
            if !self.stale_pause_notice(notice_epoch) {
                self.cancel_turn().await;
                // `request_decision`'s card outlives its turn, but not a pause: the offer it made ended with the turn
                // the pause stopped, and answering it after the resume would send the asker into work that no longer
                // stands. (A press already read is refused by `card_epoch`, which recorded the card's generation.)
                self.expire_open_card(crate::chat::decision::Expiry::Stopped);
                self.stop_paused_background(notice_epoch).await;
            }
            // The running turn is stopped. A resume can admit new work before the queue is refused.
            super::race_gate::wait("before_refuse_paused").await;
            self.refuse_paused();
        } else {
            self.next_in_queue(done_tx).await;
            if !self.cfg.is_thread() {
                work::dispatch(&self.hub, &self.cfg.id);
            }
        }
        // After the notice's effects, so a test can tell the backlog has been applied.
        super::race_gate::wait("after_pause_changed").await;
    }

    /// A pause notice from `notice_epoch` is older than the running turn. It must not cancel it.
    fn stale_pause_notice(&self, notice_epoch: u64) -> bool {
        self.turn.is_some() && self.turn_epoch.is_some_and(|started| notice_epoch <= started)
    }

    /// Between turns the task can still own work on its agent. A delayed notice must spare a resumed task.
    async fn stop_paused_background(&mut self, notice_epoch: u64) {
        if self.turn.is_some() || self.agent_turn.is_some() || self.conn.is_none() || !self.cfg.in_box() {
            return;
        }
        let owner = self.cfg.owner();
        // A workflow that just ended leaves `background` empty while `own_turn_due` waits for the agent's own turn.
        let pending_own_turn = self.own_turn_due.is_some();
        if self.turn_epoch.is_some_and(|started| started >= notice_epoch)
            || (!pending_own_turn && self.hub.runtime(&self.cfg.id).background.is_empty())
            || !self.hub.paused(owner)
            || self.hub.pause.epoch(owner) != notice_epoch
            || !work::thread_works(&self.hub.store, owner, &self.cfg.id)
        {
            return;
        }
        self.own_turn_due = None;
        // As on user Stop, claim the reported work before teardown. Otherwise background_lost settles it as failed.
        self.hub.set_runtime(&self.cfg.id, |r| r.background.clear());
        self.kill_agent().await;
        self.turn_over(Outcome::Stopped);
    }

    /// A user message that reached an already-paused bot. It was not waiting in the queue, so it does not run
    /// on resume. The chat keeps it, marked cancelled, with the same notice as before.
    fn cancel_paused_message(&mut self, entry_id: &str) {
        if let Some(mut entry) = self.hub.store.entry(entry_id) {
            entry.data["status"] = "cancelled".into();
            self.hub.set_entry(entry_id, &entry.data);
        }
        self.add_between_turns(EntryKind::Notice, &json!({"text": PAUSED_NOTICE, "style": "info"}));
    }

    /// Paused: what waits on this bot hears so now, and nothing of theirs is spent. A user message already in
    /// this queue keeps waiting and runs when the bot is resumed. A message that arrives while paused is refused
    /// at `Cmd::Send` instead. Replies go to their notices, a room's turn is dropped with why, a workflow step is
    /// stopped, and a call's opening is not spoken. Host turns (a task's report, the watchdog, a due follow-up) and
    /// compactions stay queued: they run when it is resumed. A due routine run is cancelled instead (see below): its
    /// schedule continues from the next trigger after the resume.
    pub(super) fn refuse_paused(&mut self) {
        let (kept, refused): (Vec<_>, Vec<_>) = std::mem::take(&mut self.queue).into_iter().partition(|q| {
            !matches!(
                &q.item,
                Queued::BotReply(_) | Queued::Group(_) | Queued::WorkflowStep { .. } | Queued::Prompt { .. }
            )
        });
        self.queue = kept.into_iter().collect();
        for item in refused {
            match item.item {
                Queued::BotReply(reply) => crate::chat::team::relayed(&self.hub, std::slice::from_ref(&reply), &[]),
                Queued::Group(turn) => {
                    let _ = turn.reply.send(Err(anyhow!("this bot is paused")));
                }
                // The same end as `stop` and `WorkflowStop`: stopped, not failed at the next admission.
                Queued::WorkflowStep { id: step, .. } => {
                    self.hub.workflows.finish(&self.hub, &step, None, None, true);
                }
                // A call opening speaks on the call. Stop drops one that is still queued; a pause does too,
                // so it is not started later with the epoch from before the pause.
                Queued::Prompt { .. } => {}
                _ => unreachable!("only the queued kinds above are refused"),
            }
        }
    }

    pub(super) fn start_failed(&mut self, e: &anyhow::Error) {
        if self.turn.is_some() {
            self.report_turn(false, Some(e), "start_failed");
        }
        self.complete_group(Err(anyhow!("couldn't start: {e:#}")));
        if !self.invite_sign_in(e) {
            // `{:#}` keeps the reason ("starting `npx …`: EACCES"), not just "agent process exited".
            self.failure_notice(e, &format!("Couldn't start the agent: {e:#}"), "start_failed");
        }
        let cant_hold = self.cfg.is_thread()
            && self.hub.ceilings.held(&self.cfg.id).is_from_message()
            && crate::agent::fallback::reason::of(e) == Some(crate::agent::fallback::Reason::ModeMissing);
        let goes_on = if cant_hold {
            let entries = std::mem::take(&mut self.turn_all_entries);
            let idle = self.queue.is_empty()
                && !self.runs_in_background()
                && self.open_card.is_none()
                && !work::ask_chat::waits(&self.hub, &self.cfg.id);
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
        self.reply_hops = None;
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
        self.hub.end_turn(&self.cfg.id);
    }

    /// The host-started turn is over; what it was, for the turn's end to act on. `answered`: the agent ended it
    /// with a reply of its own.
    pub(super) fn end_host_turn(&mut self, answered: bool) -> Option<HostTurn> {
        let ended = self.host_turn.take();
        let question = self.question.take();
        match ended {
            Some(HostTurn::FollowUp) => self.hub.routines.end_follow_up(&self.cfg.id),
            Some(HostTurn::TaskReport) => self.reports_over(answered),
            // One that ended by itself may still answer in a later turn (it asked the user first).
            Some(HostTurn::TaskAnswer) if !answered => {
                if let Some(question) = question {
                    work::ask_chat::unheard(&self.hub, &question);
                }
            }
            Some(HostTurn::Opening | HostTurn::Watchdog | HostTurn::TaskAnswer) | None => {}
        }
        ended
    }

    /// The turn for the tasks' reports is over. Unanswered (stopped, failed, never started), they show in the chat
    /// as they came, so what a thread found isn't lost with the turn.
    fn reports_over(&mut self, answered: bool) {
        let reports = std::mem::take(&mut self.reports);
        if !answered {
            for report in &reports {
                self.notice(&work::report_notice(report), NoticeStyle::Info);
            }
        }
        let tasks: Vec<String> = reports.into_iter().map(|report| report.task).collect();
        work::reported(&self.hub, &self.cfg.id, &tasks);
    }

    /// The turn is over, however it ended (or never began): a thread's task says how and its bot gets the report;
    /// the tasks a bot added in the turn may start. Whether the thread's task goes on with what the turn left running
    /// instead, which then stays as it is ([`work::finished`]).
    pub(super) fn turn_over(&mut self, outcome: Outcome) -> bool {
        if self.cfg.is_thread() {
            let goes_on = work::finished(&self.hub, &self.cfg, outcome);
            if !goes_on {
                // Its task's next round begins from what runs then.
                self.detached_before = None;
            }
            goes_on
        } else {
            work::turn_over(&self.hub, &self.cfg.id, matches!(outcome, Outcome::Stopped));
            false
        }
    }

    pub(super) fn complete_group(&mut self, result: Result<Option<String>>) {
        if let Some(turn) = self.active_group.take() {
            self.hub.work.answered(&self.cfg.id);
            let card_open = self.open_card.is_some();
            // A request whose turn still waits here is answered by that turn, not by this one's end.
            let waiting: Vec<&str> = self
                .queue
                .iter()
                .filter_map(|queued| match &queued.item {
                    Queued::Group(group) => group.asked.request.as_deref(),
                    _ => None,
                })
                .collect();
            let owner = self.cfg.owner();
            crate::chat::team::conversation::turn_ended(&self.hub, owner, &turn, &result, card_open, &waiting);
            let _ = turn.reply.send(result);
        }
    }

    /// Grok Bot's upgrade resume: the previous host process stopped mid-turn, so
    /// the agent is told, in the same session, to finish without redoing steps.
    pub(super) async fn resume_interrupted(&mut self, lane: Lane, done_tx: &mpsc::UnboundedSender<Done>) {
        let inflight = Inflight::load(&self.hub.store, &self.cfg.id);
        let follow_up = inflight.and_then(|turn| turn.follow_up);
        let hold = inflight.and_then(|turn| turn.hold);
        self.set_inflight(false);
        if self.session_id.is_none() {
            self.turn_over(Outcome::Failed(Failure::Restart, work::CUT_OFF.into()));
            return;
        }
        if let Some(hold) = hold {
            self.turn_carried = Some(hold);
            self.hub.ceilings.hold(&self.cfg.id, hold);
        }
        let prompt = if let Some(chain) = follow_up {
            // Still the follow-up's turn: a `(pass)` stays silent and alerts no one, and a follow-up it sets
            // continues the chain it was in.
            self.host_turn = Some(HostTurn::FollowUp);
            self.hub.routines.resume_follow_up(&self.cfg.id, chain);
            prompt::note(
                NoteKind::Restart,
                &format!(
                    "{RESUME_PROMPT} This is still the follow-up you set for yourself. If there is nothing worth telling the user yet, return exactly (pass)."
                ),
            )
        } else {
            prompt::note(NoteKind::Restart, RESUME_PROMPT)
        };
        let epoch = self.hub.pause.epoch(self.cfg.owner());
        let cut_off = self.kept_turn();
        match self.start_turn(lane.clone(), &[], &prompt, true, done_tx, epoch).await {
            // Still the cut-off turn's messages: it moves on as it would have.
            Ok(()) if self.turn.is_some() => self.relay_restored(&lane, cut_off, epoch),
            Ok(()) => {}
            // It couldn't start: the cut-off turn is restored all the same, so the chain can still move it on.
            Err(e) => {
                self.relay_restored(&lane, cut_off, epoch);
                self.start_error(e, done_tx).await;
            }
        }
    }

    /// Whether a host restart resumes the turn starting now. A room turn isn't (the room that waited is gone). Nor is a call's
    /// opening (the call is over). A reply turn is, and so is a follow-up, which is gone from the list by now. A turn
    /// held by its thread's level or a message's is resumed held (`Inflight::hold`); one under a conversation/network
    /// rule isn't. Nor is a workflow step: its run doesn't outlive the host.
    pub(super) fn resumes(&self) -> bool {
        !self.hub.ceilings.held(&self.cfg.id).conversation
            && self.active_group.is_none()
            && self.host_turn.is_none_or(HostTurn::resumed)
            && self.active_workflow.is_none()
    }

    /// Marks a turn in the bot's own chat as running across host restarts (see [`Self::resume_interrupted`]); a
    /// follow-up's turn is marked as one, with its place in its chain, and a held turn keeps its hold.
    pub(super) fn set_inflight(&self, on: bool) {
        let (key, mark) = self.inflight_row(on);
        if let Err(error) = self.hub.store.kv_set(&key, &mark) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the running turn");
        }
    }

    /// The kv row [`Self::set_inflight`] saves, for a write that saves it with others.
    pub(super) fn inflight_row(&self, on: bool) -> (String, String) {
        let turn = on.then(|| {
            let follow_up = (self.host_turn == Some(HostTurn::FollowUp))
                .then(|| self.hub.routines.follow_up_chain(&self.cfg.id).unwrap_or(0));
            let held = self.hub.ceilings.held(&self.cfg.id);
            let hold = held.access().is_ceiling().then_some(held);
            Inflight { started: now_ms(), follow_up, hold }
        });
        Inflight::row(&self.cfg.id, turn)
    }
}

/// The pause generation a press or a grant against a card is admitted under (`Cmd::Decision`, `Cmd::Permission`).
///
/// A card raised by a turn belongs to that turn's generation, and a pause since it began — a resume after it too,
/// which does not move the epoch — refuses the answer. `request_decision`'s card outlives its turn, so it passes the
/// generation it recorded when it asked (`open`). A card no turn of this actor owns (a plan's, kept open after its
/// task, or one a host turn raised before a turn began) is admitted against the generation now (`now`).
///
/// `None` — refused — when a running turn recorded no generation. Admitting it against `now` is exactly what let a
/// restored turn's card through after a pause: `adopt::restore_turn` set `turn` without `turn_epoch`, so the grant
/// matched `(Some, None)`, took the current epoch, and reached the agent while pause cleanup found no card to cancel.
fn card_epoch(open: Option<u64>, turn: Option<i64>, turn_epoch: Option<u64>, now: u64) -> Option<u64> {
    match (open, turn) {
        (Some(epoch), _) => Some(epoch),
        (None, Some(_)) => turn_epoch,
        (None, None) => Some(now),
    }
}

#[cfg(test)]
mod tests {
    use super::{Cmd, card_epoch};
    use crate::hub::{BotStatus, Hub};
    use crate::store::{BotConfig, Store};
    use serde_json::json;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn a_card_is_admitted_under_the_generation_its_own_turn_was_raised_in() {
        // A running turn's card: its turn's generation, not the one now.
        assert_eq!(card_epoch(None, Some(7), Some(3), 9), Some(3));
        // `request_decision`'s card records its own, even with no turn running (it outlives the turn).
        assert_eq!(card_epoch(Some(4), None, None, 9), Some(4));
        assert_eq!(card_epoch(Some(4), Some(7), Some(3), 9), Some(4), "the open card's own generation wins");
        // A card no turn of this actor owns is admitted against the generation now.
        assert_eq!(card_epoch(None, None, None, 9), Some(9));
        assert_eq!(card_epoch(None, None, Some(3), 9), Some(9), "`turn_epoch` outlives its turn");
        // A running turn with no recorded generation is refused, never admitted against the generation now: a
        // restored or agent-begun turn used to answer a pause's card that way.
        assert_eq!(card_epoch(None, Some(7), None, 9), None);
    }

    /// A host on a temp store with one bot on the work fixture agent, started as a host starts it: it logs each prompt
    /// to `prompts.jsonl`, and `HOLD:<name>` keeps its turn open until the test writes `release-<name>`.
    fn fixture() -> (Arc<Hub>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-pause-snapshot-{}", uuid::Uuid::new_v4()));
        let cwd = dir.join("b");
        std::fs::create_dir_all(&cwd).unwrap();
        let store = Store::open(&dir.join("test.db")).unwrap();
        let agent = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/work_agent.py");
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "b", "backend": "fixture", "cwd": cwd,
            "command": codync_agent::shell::python(&agent), "notify": false,
        }))
        .unwrap();
        store.save_bot(&cfg).unwrap();
        let hub = Hub::new(
            store,
            "test-host".into(),
            crate::remote::identity::Identity::load_or_create(&dir).unwrap(),
            "test-token".into(),
            0,
        );
        hub.start().unwrap();
        (hub, dir)
    }

    async fn send(hub: &Arc<Hub>, text: &str) {
        crate::api::dispatch(hub, &crate::api::devices::Caller::Local, "send", json!({"botId": "b", "text": text}))
            .await
            .unwrap();
    }

    async fn until(what: &str, condition: impl Fn() -> bool) {
        let ran = tokio::time::timeout(Duration::from_secs(30), async {
            while !condition() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        assert!(ran.is_ok(), "timed out waiting for {what}");
    }

    /// The agent has the prompt: the turn is past setup, with its prompt out.
    fn prompted(dir: &std::path::Path, text: &str) -> bool {
        std::fs::read_to_string(dir.join("b").join("prompts.jsonl")).is_ok_and(|log| log.contains(text))
    }

    fn idle(hub: &Hub) -> bool {
        hub.runtime("b").status == BotStatus::Idle
    }

    /// The user's message sits behind a running turn.
    fn queued(hub: &Hub, text: &str) -> bool {
        history(hub).iter().any(|e| e.kind == "user" && e.data["text"] == text && e.data["status"] == "queued")
    }

    /// How many turns a pause stopped: each leaves one `Stopped.` notice in the bot's chat.
    fn stopped(hub: &Hub) -> usize {
        history(hub).iter().filter(|e| e.data["text"] == "Stopped.").count()
    }

    /// What the bot's agent answered in its chat, as the user sees it.
    fn replies(hub: &Hub) -> Vec<String> {
        history(hub)
            .into_iter()
            .filter(|e| e.kind == "agent" && e.data["final"] == true)
            .map(|e| e.data["text"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    fn history(hub: &Hub) -> Vec<crate::store::Entry> {
        hub.store.history("b", i64::MAX, 200).unwrap()
    }

    fn pause(hub: &Arc<Hub>, paused: bool) {
        hub.update_bot(&json!({"id": "b", "paused": paused})).unwrap();
    }

    /// A whole config snapshot is not a pause, in either direction: the flag travels only on `Cmd::Paused`, from the
    /// save that changed it. A lead, fallback or thread save builds one snapshot and delivers it later; here it is
    /// built before the pause and delivered after it, while the newer pause stands.
    #[tokio::test]
    async fn a_snapshot_built_before_a_pause_cannot_resume_the_bot() {
        let (hub, dir) = fixture();
        send(&hub, "HOLD:first").await;
        until("the first turn's prompt", || prompted(&dir, "HOLD:first")).await;
        send(&hub, "keep me").await;
        until("the second message to queue behind the turn", || queued(&hub, "keep me")).await;
        // The snapshot a lead, fallback or thread save builds now: before the pause, so it says unpaused.
        let stale = hub.store.bot("b").unwrap().unwrap().config;
        pause(&hub, true);
        until("the pause to stop the first turn", || idle(&hub)).await;
        assert_eq!(stopped(&hub), 1, "the pause did not stop the running turn");
        // Delivered after the pause. Queued right behind it, so the actor reads the snapshot while the bot is paused:
        // the newer pause is the one that stands, in the saved config and at the gate.
        hub.send_cmd("b", Cmd::Reconfigure(Box::new(stale))).unwrap();
        assert!(hub.store.bot("b").unwrap().unwrap().config.paused, "a snapshot unpaused the saved config");
        assert!(hub.paused("b") && hub.pause.blocked("b"), "a snapshot opened the gate");
        // And it is not a pause of its own: the resume that follows it in the queue still starts the message that
        // waited through the pause.
        pause(&hub, false);
        until("the message queued through the pause to reach the agent", || prompted(&dir, "keep me")).await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The equal-generation case: a snapshot built during a pause says paused, and arrives after the resume, where
    /// the pause generation is the same. It must not pause the bot: it would leave the actor's flag set, so the next
    /// pause would look unchanged and stop nothing.
    #[tokio::test]
    async fn a_snapshot_built_during_a_pause_cannot_pause_a_resumed_bot() {
        let (hub, dir) = fixture();
        send(&hub, "HOLD:first").await;
        until("the first turn's prompt", || prompted(&dir, "HOLD:first")).await;
        pause(&hub, true);
        until("the pause to stop the first turn", || idle(&hub)).await;
        assert_eq!(stopped(&hub), 1, "the pause did not stop the running turn");
        // The snapshot a lead, fallback or thread save builds now: during the pause, so it says paused.
        let stale = hub.store.bot("b").unwrap().unwrap().config;
        assert!(stale.paused, "the snapshot was not built during the pause");
        pause(&hub, false);
        send(&hub, "HOLD:second").await;
        until("the resumed bot's second turn's prompt", || prompted(&dir, "HOLD:second")).await;
        hub.send_cmd("b", Cmd::Reconfigure(Box::new(stale))).unwrap();
        // Nothing cancelled it, so the turn answers once it is let go.
        std::fs::write(dir.join("b").join("release-second"), "").unwrap();
        until("the second turn to end", || idle(&hub)).await;
        assert_eq!(stopped(&hub), 1, "a snapshot built during the pause stopped the turn the resume started");
        assert!(
            replies(&hub).iter().any(|reply| reply.contains("HOLD:second")),
            "the second turn's answer is missing: {:?}",
            replies(&hub)
        );
        assert!(
            !hub.store.bot("b").unwrap().unwrap().config.paused && !hub.pause.blocked("b"),
            "a snapshot built during the pause paused the resumed bot"
        );
        // The next pause is the actor's own flag's business, and still stops a running turn.
        send(&hub, "HOLD:third").await;
        until("the third turn's prompt", || prompted(&dir, "HOLD:third")).await;
        pause(&hub, true);
        until("the second pause to stop the third turn", || idle(&hub)).await;
        assert_eq!(stopped(&hub), 2, "the next pause did not stop the running turn");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(all(test, unix))]
mod turbo_tests {
    use super::*;
    use crate::agent::bot::test_support::{SID, TurboFixture, turbo_cfg, turbo_test_actor};
    use crate::chat::calls::context::tests::hub;
    use crate::chat::group::{Asked, GroupTurn, TurnKind};
    use crate::chat::team::control::Level;
    use codync_agent::modes::BYPASS as TURBO;
    use codync_network::Access;
    use serde_json::{Value, json};
    use std::time::Duration;

    const PROCESS_EXIT: Duration = Duration::from_secs(20);

    fn fixture_dir(name: &str) -> std::path::PathBuf {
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

    async fn wait_for_prompts(log: &std::path::Path, count: usize, label: &str) -> Vec<Value> {
        tokio::time::timeout(PROCESS_EXIT, async {
            loop {
                let calls = calls(log);
                if calls.iter().filter(|c| c["method"] == "session/prompt").count() >= count {
                    return calls;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{label}: no prompt reached an ACP process"))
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

    fn group_turn(fixture: &TurboFixture, access: Access) -> GroupTurn {
        let group = format!("{}-room", fixture.actor.cfg.id);
        let mut group_cfg = crate::chat::calls::context::tests::bot(&group, "Room", &fixture.actor.cfg.cwd);
        group_cfg.kind = crate::store::BotKind::Group;
        group_cfg.members = vec![fixture.actor.cfg.id.clone()];
        fixture.actor.hub.store.save_bot(&group_cfg).expect("save group");
        fixture.actor.hub.store.save_bot(&fixture.actor.cfg).expect("save group member");
        let lane = Lane::main(&group);
        let epoch = fixture.actor.hub.groups.start_test_epoch(&lane);
        let (tx, _rx) = tokio::sync::oneshot::channel();
        GroupTurn {
            lane,
            asked: Asked {
                kind: TurnKind::Request,
                access,
                fallback: None,
                request: None,
                pause_epoch: None,
                delivers: None,
                lead: None,
                hops: 0,
            },
            prompt: "a restricted room request".into(),
            shown: 0,
            epoch,
            fresh: false,
            reply: tx,
            answers: Vec::new(),
        }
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
        fixture.actor.hub.ceilings.set(&fixture.actor.cfg.id, access);
        fixture
            .actor
            .start_turn(
                fixture.actor.lane.clone(),
                &[],
                "a restricted request",
                false,
                &done_tx,
                fixture.actor.hub.pause.epoch(fixture.actor.cfg.owner()),
            )
            .await
            .expect("restricted turn starts");
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted request").await;
        assert_restricted(&log, "a restricted request");
    }

    #[tokio::test]
    async fn a_request_held_to_ask_retires_turbo_before_its_prompt() {
        assert_request_boundary(Access::Ask).await;
    }

    #[tokio::test]
    async fn a_request_held_to_auto_retires_turbo_before_its_prompt() {
        assert_request_boundary(Access::Auto).await;
    }

    async fn assert_reply_boundary(access: Access) {
        crate::agent::init_runtime();
        let dir = fixture_dir("reply");
        let cfg = turbo_cfg("turbo-reply", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let old = pid(&fixture);
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        let admitted = fixture.actor.queued(Queued::BotReply(reply(access)));
        fixture.actor.queue.push_back(admitted);
        fixture.actor.next_in_queue(&done_tx).await;
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted reply").await;
        assert_restricted(&log, "a restricted bot reply");
    }

    #[tokio::test]
    async fn a_reply_held_to_ask_retires_turbo_before_its_prompt() {
        assert_reply_boundary(Access::Ask).await;
    }

    #[tokio::test]
    async fn a_reply_held_to_auto_retires_turbo_before_its_prompt() {
        assert_reply_boundary(Access::Auto).await;
    }

    async fn assert_group_boundary(access: Access) {
        crate::agent::init_runtime();
        let dir = fixture_dir("group");
        let cfg = turbo_cfg("turbo-group", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(true)).await;
        let old = pid(&fixture);
        let turn = group_turn(&fixture, access);
        let admitted = fixture.actor.queued(Queued::Group(turn));
        fixture.actor.queue.push_back(admitted);
        let (done_tx, _done_rx) = mpsc::unbounded_channel();
        fixture.actor.next_in_queue(&done_tx).await;
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted group").await;
        assert_restricted(&log, "a restricted group request");
    }

    #[tokio::test]
    async fn a_group_request_held_to_ask_retires_turbo_before_its_prompt() {
        assert_group_boundary(Access::Ask).await;
    }

    #[tokio::test]
    async fn a_group_request_held_to_auto_retires_turbo_before_its_prompt() {
        assert_group_boundary(Access::Auto).await;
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
            .start_turn(
                thread,
                &[],
                "a restricted thread turn",
                false,
                &done_tx,
                fixture.actor.hub.pause.epoch(fixture.actor.cfg.owner()),
            )
            .await
            .expect("thread turn starts");
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted thread").await;
        assert_restricted(&log, "a restricted thread turn");
    }

    #[tokio::test]
    async fn a_thread_held_to_ask_retires_turbo_before_its_prompt() {
        assert_thread_boundary(Level::Ask).await;
    }

    #[tokio::test]
    async fn a_thread_held_to_auto_retires_turbo_before_its_prompt() {
        assert_thread_boundary(Level::Auto).await;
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
            .start_turn(
                fixture.actor.lane.clone(),
                &[],
                "a plan turn",
                false,
                &done_tx,
                fixture.actor.hub.pause.epoch(fixture.actor.cfg.owner()),
            )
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
            .start_turn(
                fixture.actor.lane.clone(),
                &[],
                "a turn on the user's own command",
                false,
                &done_tx,
                fixture.actor.hub.pause.epoch(fixture.actor.cfg.owner()),
            )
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
            .start_turn(
                fixture.actor.lane.clone(),
                &[],
                "a turbo turn",
                false,
                &done_tx,
                fixture.actor.hub.pause.epoch(fixture.actor.cfg.owner()),
            )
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
        fixture.actor.hub.ceilings.set(&fixture.actor.cfg.id, Access::Ask);
        fixture
            .actor
            .start_turn(
                fixture.actor.lane.clone(),
                &[],
                "a restricted turn",
                false,
                &done_tx,
                fixture.actor.hub.pause.epoch(fixture.actor.cfg.owner()),
            )
            .await
            .expect("restricted turn starts");
        wait_for_exit(old).await;
        let log = wait_for_prompts(&fixture.log, 1, "restricted turn").await;
        let restricted_pids: std::collections::HashSet<_> =
            log.iter().filter(|c| c["method"] == "session/prompt").filter_map(|c| c["pid"].as_u64()).collect();
        assert!(!restricted_pids.contains(&u64::from(old)), "the old Turbo process still took a prompt");
        assert!(fixture.actor.conn.as_ref().is_none_or(|c| !c.turbo), "a stale Turbo process is still held");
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
            .start_turn(
                fixture.actor.lane.clone(),
                &[],
                "a turbo turn that crashes",
                false,
                &done_tx,
                fixture.actor.hub.pause.epoch(fixture.actor.cfg.owner()),
            )
            .await
            .expect("turbo turn starts");
        assert!(fixture.actor.turn_turbo);

        fixture.actor.on_incoming(Some(codync_agent::acp::Incoming::Closed { stderr_tail: "boom".into() })).await;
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
            .start_turn(
                fixture.actor.lane.clone(),
                &[],
                "a turbo turn force-stopped",
                false,
                &done_tx,
                fixture.actor.hub.pause.epoch(fixture.actor.cfg.owner()),
            )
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
        fixture.actor.hub.ceilings.set(&fixture.actor.cfg.id, Access::Ask);
        fixture
            .actor
            .start_turn(
                fixture.actor.lane.clone(),
                &[],
                "a restricted turn",
                false,
                &done_tx,
                fixture.actor.hub.pause.epoch(fixture.actor.cfg.owner()),
            )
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
