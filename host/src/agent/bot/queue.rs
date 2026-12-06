//! Commands from clients and the queue of turns waiting for the bot.

use super::{
    Actor, Admitted, CANCEL_GRACE, Cmd, Done, HostTurn, Inflight, NoticeStyle, PAUSED_NOTICE, Queued, RESUME_PROMPT,
    RoutineCompletion, StartedBy,
};
use crate::agent::fallback::carry::Change;
use crate::agent::own_memory;
use crate::chat::memory;
use crate::chat::work::{self, Failure, Outcome};
use crate::hub::BotStatus;
use crate::store::{EntryKind, Lane, now_ms};
use anyhow::{Result, anyhow};
use codync_network::Access;
use serde_json::json;
use std::time::Instant;
use tokio::sync::mpsc;

impl Actor {
    pub(super) async fn on_cmd(&mut self, cmd: Cmd, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        match cmd {
            Cmd::RefreshTools => self.restart_stale(),
            Cmd::KeeperRestarted => self.keeper_restarted().await,
            Cmd::Routine(id) => {
                self.enqueue(Queued::Routine(id), done_tx).await;
                // The run is in `self.queue` and has not started. A later pause can still see it.
                super::race_gate::wait("routine_queued").await;
            }
            Cmd::FollowUp(id) => self.enqueue(Queued::FollowUp(id), done_tx).await,
            Cmd::TaskReport(report) => self.enqueue(Queued::TaskReport(report), done_tx).await,
            Cmd::WorkflowStep { step_id } => {
                self.enqueue(Queued::WorkflowStep(step_id), done_tx).await;
                // The step is in `self.queue` and has not started. A later pause can still see it.
                super::race_gate::wait("workflow_step_queued").await;
            }
            Cmd::WorkflowStop { step_id } => self.stop_workflow(&step_id).await,
            Cmd::Watchdog(stuck) => {
                // A newer look at the thread stands for one still waiting.
                self.queue.retain(|q| !matches!(&q.item, Queued::Watchdog(s) if s.thread() == stuck.thread()));
                self.enqueue(Queued::Watchdog(stuck), done_tx).await;
            }
            Cmd::TaskAnswer { prompt, hops } => self.enqueue(Queued::TaskAnswer { prompt, hops }, done_tx).await,
            Cmd::Send { lane, entry_id, mut text, arrived_epoch, arrived_blocked } => {
                // What the user writes to a thread waits behind the turn its card holds: only a press
                // answers a thread's card, and a message neither answers nor ends it.
                if self.cfg.is_thread() || !self.try_decision_message(&lane, &entry_id, &mut text) {
                    // Arrival is the snapshot from `hand_on`, not `paused()` now. A resume does not
                    // move the epoch, so an equal epoch is not proof the message arrived afterwards:
                    // `arrived_blocked` is that fact. A message that arrived while admission was open
                    // is held when this actor only reads it after a later pause began.
                    let pause_began_after_arrival = self.hub.pause.epoch(self.cfg.owner()) != arrived_epoch;
                    if arrived_blocked {
                        self.cancel_paused_message(&entry_id);
                    } else {
                        if pause_began_after_arrival && self.paused() {
                            tracing::debug!(arrived_epoch, "holding a message that arrived before this pause");
                        }
                        self.enqueue(Queued::User { lane, entry_id, text }, done_tx).await;
                    }
                }
            }
            Cmd::Steer { entry_id } => self.steer(entry_id).await,
            Cmd::Steered { entry_id, outcome } => self.steer_answered(&entry_id, &outcome, done_tx).await,
            Cmd::Unqueue { entry_id } => self.unqueue(&entry_id),
            Cmd::Group(turn) => {
                // The room asks again: this turn answers for any still waiting there.
                self.queue.retain(|q| !matches!(&q.item, Queued::Group(g) if g.lane == turn.lane));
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
            // A pause after the request was made refuses it here as well as in the sender: the owner may have been
            // resumed before this actor handled the command, and no turn may start from work admitted inside a pause.
            Cmd::BotRequest(request)
                if self.paused() || self.hub.pause.epoch(self.cfg.owner()) != request.pause_epoch =>
            {
                request.complete(Err(crate::chat::team::no_reply::not_started("this bot is paused")), false);
            }
            // A task in its box, so the chat stays free; a bot that needs its chat's tools for it takes it here.
            Cmd::BotRequest(request) if work::boxed(&self.base) => {
                // The epoch check above has passed. Pause cleanup can run before the box insert.
                super::race_gate::wait("before_boxed_request_insert").await;
                work::add_request(&self.hub, &self.cfg.id, request);
            }
            Cmd::BotRequest(request) => {
                self.enqueue(Queued::BotRequest(request), done_tx).await;
                // The request is behind the running turn, admitted at the epoch it arrived with.
                super::race_gate::wait("unboxed_request_queued").await;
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
                if !reply.is_closed() {
                    // `request_decision`'s card is open: a press on it is the asker's next message.
                    self.expire_abandoned_decisions();
                    let answer = if self.open_card.as_ref().is_some_and(|card| card.id == entry_id) {
                        self.answer_open_card(&entry_id, &choice, by.as_ref())
                    } else {
                        self.decided(&entry_id, &choice, None, by.as_ref())
                    };
                    let _ = reply.send(answer);
                }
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
            Cmd::Permission { entry_id, option_id } => self.answer_permission(&entry_id, option_id).await,
            Cmd::Approve { title, detail, reply } => self.ask_approval(&title, &detail, reply),
            Cmd::NewSession(by) => {
                // Only the running turn stops: queued messages and follow-ups run in the new session; queued
                // routines still run, each in its own.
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
                    // The size the agent compacts at is read when it starts too (`compaction::agent_compact_at`; one
                    // under Claude Code's minimum, which it ignores, restarts it all the same).
                    || super::compaction::agent_compact_at(&cfg) != super::compaction::agent_compact_at(&self.cfg);
                // Live sessions switch before their next turn (see `fast_mode`); the running turn's mode right away.
                let fast_changed = cfg.fast_mode != self.cfg.fast_mode;
                let mode_changed = cfg.mode != self.cfg.mode;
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

    /// The pause generation to store with `item`. A bot request keeps the generation it was made under.
    pub(super) fn queued(&self, item: Queued) -> Admitted {
        let epoch = match &item {
            Queued::BotRequest(request) => request.pause_epoch,
            _ => self.hub.pause.epoch(self.cfg.owner()),
        };
        Admitted { item, epoch }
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
        if self.active_routine.is_none() {
            self.hub.routines.release(&self.cfg.id);
        }
        if let Err(error) = self.hub.routines.drop_queued_follow_ups(&self.hub, &self.cfg.id) {
            tracing::error!(error = format!("{error:#}"), "couldn't drop queued follow-ups");
        }
        // Queued messages are dropped too: Stop means "stop everything". A room's turn isn't here: it is queued on
        // its reply thread's actor (`chat::group::thread`), so this member's Stop doesn't drop it.
        for admitted in std::mem::take(&mut self.queue) {
            let epoch = admitted.epoch;
            match admitted.item {
                Queued::WorkflowStep(step) => {
                    self.hub.workflows.finish(&self.hub, &step, None, None, true);
                }
                // A task's report, and a thread's answer to the bot's question, are news the user still wants.
                Queued::TaskReport(report) => {
                    self.queue.push_back(Admitted { item: Queued::TaskReport(report), epoch });
                }
                Queued::TaskAnswer { prompt, hops } => {
                    self.queue.push_back(Admitted { item: Queued::TaskAnswer { prompt, hops }, epoch });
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
        self.queue.retain(|queued| !matches!(&queued.item, Queued::WorkflowStep(id) if id == step_id));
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
        while self.turn.is_none() && self.routine_completion.is_none() && !self.queue.is_empty() {
            // What the rest of the queue works on is the user's, or this computer's own: only a bot request and
            // bot replies carry another computer's text.
            self.hub.ceilings.set(&self.cfg.id, Access::Allow);
            match self.queue.front().map(|queued| &queued.item) {
                Some(Queued::WorkflowStep(_)) => {
                    let Some(Admitted { item: Queued::WorkflowStep(id), epoch }) = self.queue.pop_front() else {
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
                Some(Queued::Routine(_)) => {
                    let Some(Admitted { item: Queued::Routine(id), epoch }) = self.queue.pop_front() else {
                        unreachable!("front is a routine")
                    };
                    self.active_routine = Some(id.clone());
                    self.routine_timed_out = false;
                    match self.hub.routines.begin(&self.hub, &self.cfg.id, &id) {
                        Ok(Some(prepared)) => {
                            self.routine_deadline = Some(Instant::now() + prepared.timeout);
                            let result =
                                self.start_turn(prepared.lane, &[], &prepared.prompt, false, done_tx, epoch).await;
                            if let Err(error) = result {
                                self.start_error(error, done_tx).await;
                            }
                        }
                        Ok(None) => {
                            self.active_routine = None;
                            self.hub.routines.release(&self.cfg.id);
                        }
                        Err(error) => {
                            let why = crate::routines::could_not_start(format_args!("{error:#}"));
                            self.finish_routine(crate::routines::Status::Failed, Some(why), None);
                        }
                    }
                    continue;
                }
                Some(Queued::BotRequest(_)) => {
                    let Some(Admitted { item: Queued::BotRequest(mut request), epoch }) = self.queue.pop_front() else {
                        unreachable!("front is a bot request")
                    };
                    let ids = [request.entry_id.clone()];
                    let prompt = request.prompt.clone();
                    self.hub.ceilings.set(&self.cfg.id, request.access());
                    request.mark_started();
                    self.active_request = Some(request);
                    let result = self.start_turn(main.clone(), &ids, &prompt, false, done_tx, epoch).await;
                    if let Err(e) = result {
                        self.start_error(e, done_tx).await;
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
                    // Reports that came in while the bot worked are one turn, as replies are. The actor decides to
                    // deliver them now, including after a resume, so admission reads the generation at this start.
                    let mut reports = Vec::new();
                    while self.queue.front().is_some_and(|queued| matches!(&queued.item, Queued::TaskReport(_))) {
                        let Some(Admitted { item, .. }) = self.queue.pop_front() else { break };
                        let Queued::TaskReport(report) = item else { break };
                        reports.push(report);
                    }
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
                    let Some(Admitted { item: Queued::TaskAnswer { prompt, hops }, .. }) = self.queue.pop_front()
                    else {
                        unreachable!("front is a thread's answer")
                    };
                    self.host_turn = Some(HostTurn::TaskAnswer);
                    let epoch = self.hub.pause.epoch(self.cfg.owner());
                    match self.start_turn(main.clone(), &[], &prompt, false, done_tx, epoch).await {
                        // A task this turn adds carries the chain on, as a report's turn does.
                        Ok(()) => self.hub.work.answering(&self.cfg.id, hops),
                        Err(e) => self.start_error(e, done_tx).await,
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
                    // A newer message in the room (or Stop) ended the room turn that queued this.
                    if turn.reply.is_closed() || !self.hub.groups.current(&turn.lane, turn.epoch) {
                        continue;
                    }
                    if let Err(error) = crate::chat::group::refresh(&self.hub, &mut turn, self.cfg.owner()) {
                        tracing::warn!(bot = self.cfg.id, error = format!("{error:#}"), "room turn dropped");
                        continue;
                    }
                    let (lane, prompt) = (turn.lane.clone(), turn.prompt.clone());
                    let reports = (turn.asked.kind == crate::chat::group::TurnKind::Report).then_some(turn.asked.hops);
                    self.active_group = Some(turn);
                    match self.start_turn(lane, &[], &prompt, false, done_tx, epoch).await {
                        // A task a report's turn adds carries the chain on, as in the bot's own chat.
                        Ok(()) => {
                            if let Some(hops) = reports {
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
            // without crossing a bot request or reply or another lane: each gets its own reply.
            let Some(lane) = self.queue.front().and_then(|queued| match &queued.item {
                Queued::User { lane, .. } => Some(lane.clone()),
                _ => None,
            }) else {
                continue;
            };
            let mut batch = Vec::new();
            while self
                .queue
                .front()
                .is_some_and(|queued| matches!(&queued.item, Queued::User { lane: l, .. } if l == &lane))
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
            // `notice_epoch` is the generation `Pause::block` stored for this pause. A turn admitted
            // at that generation or a later one started after the pause: a resume does not move the
            // generation. Cancelling it drops work a newer resume already started, and `cancel_turn`
            // does not put the message back.
            if !self.stale_pause_notice(notice_epoch) {
                self.cancel_turn().await;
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
    /// at `Cmd::Send` instead. A bot's request ends as not started, replies go to their notices, a room's turn is
    /// dropped with why, a workflow step is stopped, and a call's opening is not spoken. Host turns (a task's
    /// report, the watchdog, a due follow-up) and compactions stay queued: they run when it is resumed. A due
    /// routine run is cancelled instead (see below): its schedule continues from the next trigger after the resume.
    pub(super) fn refuse_paused(&mut self) {
        let (kept, refused): (Vec<_>, Vec<_>) = std::mem::take(&mut self.queue).into_iter().partition(|q| {
            !matches!(
                &q.item,
                Queued::BotRequest(_)
                    | Queued::BotReply(_)
                    | Queued::Group(_)
                    | Queued::WorkflowStep(_)
                    | Queued::Prompt { .. }
            )
        });
        // Only the routine runs still in this queue. A run admitted after the resume is not one of them, so a late
        // pause notification cannot cancel it.
        let routine_ids: Vec<String> = kept
            .iter()
            .filter_map(|queued| match &queued.item {
                Queued::Routine(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        if !routine_ids.is_empty()
            && let Err(error) = self.hub.routines.cancel_queued(&self.hub.store, &routine_ids)
        {
            tracing::error!(error = format!("{error:#}"), "couldn't cancel a paused bot's queued routines");
        }
        self.queue = kept.into_iter().collect();
        for item in refused {
            match item.item {
                Queued::BotRequest(request) => {
                    request.complete(Err(crate::chat::team::no_reply::not_started("this bot is paused")), false);
                }
                Queued::BotReply(reply) => crate::chat::team::relayed(&self.hub, std::slice::from_ref(&reply), &[]),
                Queued::Group(turn) => {
                    let _ = turn.reply.send(Err(anyhow!("this bot is paused")));
                }
                // The same end as `stop` and `WorkflowStop`: stopped, not failed at the next admission.
                Queued::WorkflowStep(step) => {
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
        let why = crate::routines::could_not_start(format_args!("{e:#}"));
        self.finish_routine(crate::routines::Status::Failed, Some(why), None);
        self.complete_request(Err(crate::chat::team::no_reply::not_started(format_args!("{e:#}"))), false);
        self.complete_group(Err(anyhow!("couldn't start: {e:#}")));
        if !self.invite_sign_in(e) {
            // `{:#}` keeps the reason ("starting `npx …`: EACCES"), not just "agent process exited".
            self.failure_notice(e, &format!("Couldn't start the agent: {e:#}"), "start_failed");
        }
        let goes_on = self.end_task(|| Outcome::not_started(e));
        self.forget_tried();
        // What the chain carried in (a recap, a takeover) was this turn's; the user's handoff waits for the next.
        self.relay.carried = None;
        self.turn = None;
        self.reply_hops = None;
        self.end_host_turn(false);
        memory::turns::drop_turn(&self.cfg.id);
        if self.routine_completion.is_none() {
            self.set_inflight(false);
        }
        let needs = self.needs_after(goes_on.as_ref());
        self.hub.set_runtime(&self.id(), |r| {
            r.status = if needs.is_some() { BotStatus::NeedsYou } else { BotStatus::Failed };
            r.activity = needs.unwrap_or_else(|| "Couldn't start".into());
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
        match ended {
            Some(HostTurn::FollowUp) => self.hub.routines.end_follow_up(&self.cfg.id),
            Some(HostTurn::TaskReport) => self.reports_over(answered),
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

    pub(super) fn complete_request(&mut self, result: Result<String>, cancelled: bool) {
        if let Some(request) = self.active_request.take() {
            request.complete(result, cancelled);
        }
    }

    pub(super) fn complete_group(&mut self, result: Result<Option<String>>) {
        if let Some(turn) = self.active_group.take() {
            self.hub.work.answered(&self.cfg.id);
            let _ = turn.reply.send(result);
        }
    }

    pub(super) fn finish_routine(
        &mut self,
        status: crate::routines::Status,
        detail: Option<String>,
        text: Option<String>,
    ) {
        if let Some(id) = self.active_routine.take() {
            // The deadline also covers a session setup that ran out the clock before any turn began.
            let timed_out = self.routine_timed_out || self.routine_deadline.is_some_and(|d| Instant::now() >= d);
            self.routine_completion = Some(RoutineCompletion { id, status, detail, text, timed_out });
            self.routine_deadline = None;
            self.retry_routine_completion();
        }
    }

    /// If SQLite is temporarily unavailable, keep the result and block this
    /// actor's next turn until the durable completion has been saved.
    pub(super) fn retry_routine_completion(&mut self) -> bool {
        let Some(completion) = &self.routine_completion else {
            return true;
        };
        let ran = crate::routines::Ran { timed_out: completion.timed_out, thread: None };
        match self.hub.routines.complete(
            &self.hub,
            &completion.id,
            completion.status,
            completion.detail.clone(),
            completion.text.clone(),
            &ran,
        ) {
            Ok(()) => {
                // A finished run's session is never resumed.
                let slot = crate::routines::session_slot(&completion.id);
                self.routine_completion = None;
                self.set_session(Some(&slot), None);
                true
            }
            Err(error) => {
                tracing::error!(
                    error = format!("{error:#}"),
                    run = completion.id,
                    "couldn't save routine result; will retry"
                );
                false
            }
        }
    }

    /// Grok Bot's upgrade resume: the previous host process stopped mid-turn, so
    /// the agent is told, in the same session, to finish without redoing steps.
    pub(super) async fn resume_interrupted(&mut self, lane: Lane, done_tx: &mpsc::UnboundedSender<Done>) {
        let follow_up = Inflight::load(&self.hub.store, &self.cfg.id)
            .and_then(|turn| turn.follow_up)
            .filter(|_| self.active_routine.is_none());
        self.set_inflight(false);
        let slot = self.slot();
        if self.session_for(slot.as_deref()).is_none() {
            self.finish_routine(
                crate::routines::Status::Interrupted,
                Some("No saved agent session is available".into()),
                None,
            );
            self.turn_over(Outcome::Failed(Failure::Restart, work::CUT_OFF.into()));
            return;
        }
        let prompt = if self.active_routine.is_some() {
            format!(
                "{RESUME_PROMPT} This is still a scheduled routine run. If its instruction permits silence and there is nothing to report, return exactly (pass)."
            )
        } else if let Some(chain) = follow_up {
            // Still the follow-up's turn: a `(pass)` stays silent and alerts no one, and a follow-up it sets
            // continues the chain it was in.
            self.host_turn = Some(HostTurn::FollowUp);
            self.hub.routines.resume_follow_up(&self.cfg.id, chain);
            format!(
                "{RESUME_PROMPT} This is still the follow-up you set for yourself. If there is nothing worth telling the user yet, return exactly (pass)."
            )
        } else {
            RESUME_PROMPT.to_owned()
        };
        if let Err(e) = self.start_turn(lane, &[], &prompt, true, done_tx, self.hub.pause.epoch(self.cfg.owner())).await
        {
            self.start_failed(&e);
        }
    }

    /// Whether a host restart resumes the turn starting now. A bot request or room turn isn't (the room that waited is
    /// gone): a request's persisted notices are marked interrupted instead of silently repeating work. Nor is a call's
    /// opening (the call is over). A reply turn is, and so is a follow-up, which is gone from the list by now. A turn
    /// under a network rule's ceiling isn't: the ceiling doesn't outlive the host, and the turn that resumed it would
    /// work on the sender's text as the bot is set. Nor is a workflow step: its run doesn't outlive the host.
    pub(super) fn resumes(&self) -> bool {
        self.active_request.is_none()
            && !self.hub.ceilings.holds(&self.cfg.id)
            && self.active_group.is_none()
            && self.active_routine.is_none()
            && self.host_turn.is_none_or(HostTurn::resumed)
            && self.active_workflow.is_none()
    }

    /// Marks a turn in the bot's own chat as running across host restarts (see [`Self::resume_interrupted`]); a
    /// follow-up's turn is marked as one, with its place in its chain.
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
            Inflight { started: now_ms(), follow_up }
        });
        Inflight::row(&self.cfg.id, turn)
    }
}

#[cfg(test)]
mod tests {
    use super::Cmd;
    use crate::hub::{BotStatus, Hub};
    use crate::store::{BotConfig, Store};
    use serde_json::json;
    use std::sync::Arc;
    use std::time::Duration;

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
