//! Commands from clients and the queue of turns waiting for the bot.

use super::decisions::Picked;
use super::{Actor, CANCEL_GRACE, Cmd, Done, HostTurn, Inflight, NoticeStyle, Queued, RESUME_PROMPT, StartedBy};
use crate::agent::fallback::carry::Change;
use crate::agent::own_memory;
use crate::chat::group::TurnKind;
use crate::chat::memory;
use crate::chat::work::{self, Failure, Outcome};
use crate::hub::BotStatus;
use crate::prompt::{self, NoteKind};
use crate::store::{Lane, now_ms};
use anyhow::{Result, anyhow};
use codync_network::Access;
use std::time::Instant;
use tokio::sync::mpsc;

impl Actor {
    pub(super) async fn on_cmd(&mut self, cmd: Cmd, done_tx: &mpsc::UnboundedSender<Done>) -> bool {
        match cmd {
            Cmd::RefreshTools => self.restart_stale(),
            Cmd::KeeperRestarted => self.keeper_restarted().await,
            Cmd::FollowUp(id) => self.enqueue(Queued::FollowUp(id), done_tx).await,
            Cmd::TaskReport(report) => self.enqueue(Queued::TaskReport(report), done_tx).await,
            Cmd::WorkflowStep { step_id } => self.enqueue(Queued::WorkflowStep(step_id), done_tx).await,
            Cmd::WorkflowStop { step_id } => self.stop_workflow(&step_id).await,
            Cmd::Watchdog(stuck) => {
                // A newer look at the thread stands for one still waiting.
                self.queue.retain(|q| !matches!(q, Queued::Watchdog(s) if s.thread() == stuck.thread()));
                self.enqueue(Queued::Watchdog(stuck), done_tx).await;
            }
            Cmd::TaskAnswer { prompt, hops } => self.enqueue(Queued::TaskAnswer { prompt, hops }, done_tx).await,
            Cmd::Send { lane, entry_id, mut text } => {
                // `Hub::delete_bot` sends `Shutdown` behind a message already in this channel, so this arm can see
                // a bot whose row is gone. A read error is not a delete: the accepted message still runs.
                if self.row_gone(|error| {
                    tracing::debug!(
                        bot = %self.cfg.id,
                        entry_id,
                        error = format!("{error:#}"),
                        "couldn't read the bot row; the message runs"
                    );
                }) {
                    tracing::debug!(bot = %self.cfg.id, entry_id, "dropped a message for a deleted bot");
                    // The actor goes on: its `Shutdown` is waiting behind this message.
                    return true;
                }
                // What the user writes where a card waits answers it (a thread's too): the agent reads it.
                if !self.try_decision_message(&lane, &entry_id, &mut text) {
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
                    |q| !matches!(q, Queued::Group(g) if g.lane == turn.lane && !g.asked.kind.keeps_its_place()),
                );
                self.enqueue(Queued::Group(turn), done_tx).await;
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
            // A thread or a group has no box: dropped, the request is cancelled before it ran.
            Cmd::BotRequest(request) if self.cfg.is_thread() || self.cfg.is_group() => {
                tracing::warn!(bot = %self.cfg.id, "a bot request reached a thread or a group");
                drop(request);
            }
            // A lead's hop-review notice is not work for the box: the lead answers it in this chat, with the
            // hop-review tools, and dropping it before it starts rolls its review part back.
            Cmd::BotRequest(request) if request.hop_notice() => {
                self.enqueue(Queued::BotRequest(request), done_tx).await;
            }
            // The arm above takes every request this command carries: `lead_notice` is its only producer
            // (`chat::team`), and every request it builds is a hop notice. Ordinary requests between bots arrive in
            // the conversation instead (`chat::team::conversation`), so nothing sends a non-notice one here.
            Cmd::BotRequest(request) => {
                tracing::warn!(bot = %self.cfg.id, "a bot request that isn't a lead's notice reached a bot");
                drop(request);
            }
            Cmd::BotReply(reply) => self.enqueue(Queued::BotReply(reply), done_tx).await,
            Cmd::Prompt { text, call } => self.enqueue(Queued::Prompt { text, call }, done_tx).await,
            Cmd::RemoteReview { text, refusal_id, hops, control, epoch } => {
                self.enqueue(Queued::RemoteReview { text, refusal_id, hops, control, epoch }, done_tx).await;
            }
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
                        self.answer_open_card(&entry_id, &choice, by.as_ref().map_or(Picked::User, Picked::App))
                    } else {
                        self.decided(&entry_id, &choice, None, by.as_ref())
                    };
                    let _ = reply.send(answer);
                }
            }
            Cmd::AnswerForUser { answer, message, reply } => {
                if !reply.is_closed() {
                    let _ = reply.send(self.answer_for_user(&answer, &message));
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
            }
            Cmd::Shutdown => {
                // The actor ends here and its queue goes with it, so no queued work is replayed. A hop-review wake it
                // never heard is rolled back first: an approval its permit, a clarification the lead's next ask.
                let wakes: Vec<(u64, bool, u64)> = self
                    .queue
                    .iter()
                    .filter_map(|q| match q {
                        Queued::RemoteReview { refusal_id, control, epoch, .. } => {
                            Some((*refusal_id, *control, *epoch))
                        }
                        _ => None,
                    })
                    .collect();
                for (refusal, control, epoch) in wakes {
                    self.hub.team.roll_back_unstarted(refusal, control, epoch);
                }
                return false;
            }
        }
        true
    }

    /// Whether this bot's row is known to be gone. A failed read is not a delete: report it through the caller's own
    /// trace and let accepted work run instead of losing it over one store error. Those debug events are this host's
    /// only counters, so each call site keeps the level, fields and message its own work needs.
    pub(super) fn row_gone(&self, on_error: impl FnOnce(anyhow::Error)) -> bool {
        match self.hub.store.bot(&self.cfg.id) {
            Ok(Some(row)) if !row.deleted => false,
            Ok(_) => true,
            Err(error) => {
                on_error(error);
                false
            }
        }
    }

    /// Rolls back and drops every turn this actor never started, for `Stop`. A queued hop-review wake is rolled back
    /// the same way here as on the shutdown path (`on_cmd`'s `Shutdown` arm).
    fn drain_queue(&mut self) {
        for queued in std::mem::take(&mut self.queue) {
            match queued {
                Queued::WorkflowStep(step) => {
                    self.hub.workflows.finish(&self.hub, &step, None, None, true);
                }
                // A task's report, and a thread's answer to the bot's question, are news the user still wants.
                Queued::TaskReport(_) | Queued::TaskAnswer { .. } => self.queue.push_back(queued),
                // Its notice keeps the outcome; a host restart doesn't bring back what the user stopped.
                Queued::BotReply(reply) => crate::chat::team::relayed(&self.hub, std::slice::from_ref(&reply), &[]),
                // A clarification that never started can be asked again. An approval wake that never started drops
                // only that refusal's unspent permit and opens its review again, as on shutdown, by refusal.
                Queued::RemoteReview { refusal_id, control, epoch, .. } => {
                    self.hub.team.roll_back_unstarted(refusal_id, control, epoch);
                }
                Queued::User { entry_id, .. } => {
                    if let Some(mut e) = self.hub.store.entry(&entry_id) {
                        e.data["status"] = "cancelled".into();
                        self.hub.set_entry(&entry_id, &e.data);
                        work::reply::withdrawn(&self.hub, &self.cfg, &e.data);
                    }
                }
                // A lead's hop-review notice: its lifetime rolls the review part back, as a wake's does.
                Queued::BotRequest(request) => drop(request),
                _ => {}
            }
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
            && (self.open_card.is_some() || work::ask_chat::waits(&self.hub, &self.cfg.id));
        // Stop means "stop everything": the question the bot left open goes too.
        self.expire_open_card(crate::chat::decision::Expiry::Stopped);
        if let Err(error) = self.hub.routines.drop_queued_follow_ups(&self.hub, &self.cfg.id) {
            tracing::error!(error = format!("{error:#}"), "couldn't drop queued follow-ups");
        }
        // Queued messages are dropped too: Stop means "stop everything".
        self.drain_queue();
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
        self.queue.retain(|queued| !matches!(queued, Queued::WorkflowStep(id) if id == step_id));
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
        let main = Lane::main(&self.cfg.id);
        while self.turn.is_none() && !self.queue.is_empty() {
            // What the rest of the queue works on is the user's, or this computer's own: only bot replies carry
            // another computer's text.
            self.hub.ceilings.set(&self.cfg.id, Access::Allow);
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
                                self.routine_deadline = None;
                                self.hub.workflows.finish(&self.hub, &id, None, Some(&format!("{error:#}")), false);
                                self.active_workflow = None;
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
                Some(Queued::BotRequest(_)) => {
                    // A lead's hop-review notice: an ordinary turn in this chat, under the lead's own rules, so the
                    // hop-review tools and its chat are there for it. It holds the request's lifetime until the turn
                    // ends, so a turn that never starts rolls its review part back (`MessageLifetime` drop).
                    let Some(Queued::BotRequest(request)) = self.queue.pop_front() else {
                        unreachable!("front is a hop-review notice")
                    };
                    // The review closed while this notice waited (the user wrote, or another notice was answered):
                    // nothing here is this turn's to do, and dropping it rolls back only its own unstarted part.
                    if let Some(refusal) = request.refusal()
                        && !self.hub.team.refusal_open(refusal)
                    {
                        drop(request);
                        continue;
                    }
                    self.hub.ceilings.set(&self.cfg.id, request.access());
                    self.active_request = Some(request);
                    // A lead's hop-review notice is host-started work, not a user turn: it must not classify
                    // as user-started work or feed automatic naming.
                    self.host_turn = Some(HostTurn::RemoteReview);
                    let prompt = self.active_request.as_ref().map(|r| r.prompt().to_owned()).unwrap_or_default();
                    let result = self.start_turn(main.clone(), &[], &prompt, false, done_tx).await;
                    match result {
                        // The agent has the prompt: its notices say so, and `started` is what a rollback of the
                        // review part is held back by (`MessageLifetime::drop`).
                        Ok(()) => {
                            if let Some(request) = self.active_request.as_mut() {
                                request.mark_started();
                            }
                        }
                        Err(e) => {
                            self.start_error(e, done_tx).await;
                            // A fallback that now has the prompt is this same notice. Mark it started, or the
                            // lifetime's drop treats the finished turn as never sent and deletes the approval.
                            // When nothing starts, `start_failed` already dropped the request, so this stays
                            // unstarted and that drop still rolls the review back.
                            if self.turn.is_some()
                                && let Some(request) = self.active_request.as_mut()
                            {
                                request.mark_started();
                            }
                        }
                    }
                    continue;
                }
                Some(Queued::BotReply(_)) => {
                    // Replies that came in while the bot worked are one turn, as the user's messages are, those a
                    // network rule holds to the same level: a turn that can't start under a ceiling takes no other
                    // bot's reply down with it.
                    let mut replies: Vec<crate::chat::team::BotReply> = Vec::new();
                    while let Some(Queued::BotReply(next)) = self.queue.front()
                        && replies.first().is_none_or(|first| first.access() == next.access())
                    {
                        if let Some(Queued::BotReply(reply)) = self.queue.pop_front() {
                            replies.push(reply);
                        }
                    }
                    let access = replies.first().map_or(Access::Allow, crate::chat::team::BotReply::access);
                    self.hub.ceilings.set(&self.cfg.id, access);
                    self.reply_hops = replies.iter().map(crate::chat::team::BotReply::hops).max();
                    // A reply keeps the hops it arrived with. It does not spend an outbound hop-review permit
                    // and it does not restart this chain at hop 0.
                    let prompt = crate::chat::team::reply_prompt(&replies, access);
                    let result = self.start_turn(main.clone(), &[], &prompt, false, done_tx).await;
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
                    // Reports that came in while the bot worked are one turn, as replies are.
                    let mut reports = Vec::new();
                    while let Some(Queued::TaskReport(_)) = self.queue.front() {
                        if let Some(Queued::TaskReport(report)) = self.queue.pop_front() {
                            reports.push(report);
                        }
                    }
                    self.host_turn = Some(HostTurn::TaskReport);
                    let hops = reports.iter().map(|r| r.hops).max().unwrap_or(0);
                    let prompt = work::report_prompt(&reports);
                    self.reports = reports;
                    match self.start_turn(main.clone(), &[], &prompt, false, done_tx).await {
                        // A task this turn adds carries the chain on.
                        Ok(()) => self.hub.work.answering(&self.cfg.id, hops),
                        Err(e) => self.start_error(e, done_tx).await,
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
                    match self.start_turn(main.clone(), &[], &prompt, false, done_tx).await {
                        // A task this turn adds carries the chain on, as a report's turn does.
                        Ok(()) => self.hub.work.answering(&self.cfg.id, hops),
                        Err(e) => self.start_error(e, done_tx).await,
                    }
                    continue;
                }
                Some(Queued::TaskAnswer { .. }) => {
                    let Some(Queued::TaskAnswer { prompt, hops }) = self.queue.pop_front() else {
                        unreachable!("front is a thread's answer")
                    };
                    self.host_turn = Some(HostTurn::TaskAnswer);
                    match self.start_turn(main.clone(), &[], &prompt, false, done_tx).await {
                        // A task this turn adds carries the chain on, as a report's turn does.
                        Ok(()) => self.hub.work.answering(&self.cfg.id, hops),
                        Err(e) => self.start_error(e, done_tx).await,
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
                Some(Queued::RemoteReview { .. }) => {
                    let Some(Queued::RemoteReview { text, refusal_id, hops, control, epoch }) = self.queue.pop_front()
                    else {
                        unreachable!("front is a hop-review wake")
                    };
                    if !self.hub.team.refusal_open(refusal_id) {
                        // The chain went on (the user wrote, or the review was denied): this wake is stale, and
                        // denying or forgetting already took back any permit, so nothing here is this turn's to roll
                        // back.
                        continue;
                    }
                    if !control && !self.hub.team.start_approval_wake(&self.cfg.id, refusal_id, epoch) {
                        // Review was turned off and on and this refusal approved again while the wake waited. The
                        // fresh wake owns the permit now; this old one must not start or roll it back.
                        tracing::debug!(
                            bot = %self.cfg.id,
                            refusal = refusal_id,
                            epoch,
                            "skipped a stale hop-review approval wake"
                        );
                        continue;
                    }
                    if control {
                        self.hub.team.control(&self.cfg.id, true);
                    }
                    // The chain's real hop count. Not zero: hop 0 would skip the usage brake.
                    self.reply_hops = Some(hops);
                    // Only an approval wake holds a permit to roll back; a clarification wake says so itself.
                    self.review_refusal = Some((refusal_id, control, epoch));
                    self.host_turn = Some(HostTurn::RemoteReview);
                    if let Err(e) = self.start_turn(main.clone(), &[], &text, false, done_tx).await {
                        // The first agent didn't start. A fallback retries this same prompt, so the hop count and
                        // the permit stay until that startup finally fails (`start_failed`). Clearing them here
                        // would retry the approval as hop 0, which skips the usage brake and can send with no
                        // approval. Requeueing would retry a start that just failed in the same loop.
                        self.start_error(e, done_tx).await;
                    }
                    continue;
                }
                Some(Queued::FollowUp(_)) => {
                    let Some(Queued::FollowUp(id)) = self.queue.pop_front() else {
                        unreachable!("front is a follow-up")
                    };
                    match self.hub.routines.begin_follow_up(&self.hub, &self.cfg.id, &id) {
                        Ok(Some(prompt)) => {
                            self.host_turn = Some(HostTurn::FollowUp);
                            if let Err(e) = self.start_turn(main.clone(), &[], &prompt, false, done_tx).await {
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
                    // A newer message in the room (or Stop) ended the room turn that queued this. A request, a reply
                    // or a thread's question is asked all the same, however long it waited behind another turn.
                    let kind = turn.asked.kind;
                    if !kind.keeps_its_place()
                        && (turn.reply.is_closed() || !self.hub.groups.current(&turn.lane, turn.epoch))
                    {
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
                    self.hub.ceilings.set(&self.cfg.id, crate::access::stricter(turn.asked.access, held));
                    self.active_group = Some(turn);
                    match self.start_turn(lane, &[], &prompt, false, done_tx).await {
                        // A task such a turn adds carries the chain on, as in the bot's own chat.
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
                    let Some(Queued::Compact { idle }) = self.queue.pop_front() else {
                        unreachable!("front is a compaction")
                    };
                    self.start_compaction(idle, done_tx).await;
                    continue;
                }
                _ => {}
            }
            // Messages sent while the agent worked go out together as its next turn
            // without crossing a bot request or reply or another lane: each gets its own reply.
            let Some(Queued::User { lane, .. }) = self.queue.front() else { continue };
            let lane = lane.clone();
            let mut batch = Vec::new();
            while let Some(Queued::User { lane: l, .. }) = self.queue.front()
                && *l == lane
            {
                if let Some(Queued::User { entry_id, text, .. }) = self.queue.pop_front() {
                    batch.push((entry_id, text));
                }
            }
            let ids: Vec<String> = batch.iter().map(|(id, _)| id.clone()).collect();
            let text = batch.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n\n");
            // Check again for messages accepted while the bot was live: if the turn's done event wins the actor's
            // `select!`, this batch would otherwise start after `Hub::delete_bot` removed the row.
            if self.row_gone(|error| {
                tracing::debug!(
                    bot = %self.cfg.id,
                    messages = batch.len(),
                    error = format!("{error:#}"),
                    "couldn't read the bot row; the queued batch runs"
                );
            }) {
                // Dropped with no trace, asymmetric with `stop`'s `Queued::User` arm, which marks the same entries
                // `cancelled` so their reader sees why they never ran.
                tracing::debug!(bot = %self.cfg.id, messages = batch.len(), "dropped queued messages for a deleted bot");
                continue;
            }
            // A handoff waiting in the chat starts a new conversation with this message, as does one already taken
            // for a turn that couldn't start.
            if lane == main {
                self.handoff = self.take_handoff().or_else(|| self.handoff.take());
                self.hub.team.user_message_started(&self.cfg.id);
            }
            if let Err(e) = self.start_turn(lane, &ids, &text, false, done_tx).await {
                self.start_error(e, done_tx).await;
            }
        }
    }

    pub(super) fn start_failed(&mut self, e: &anyhow::Error) {
        if self.turn.is_some() {
            self.report_turn(false, Some(e), "start_failed");
        }
        self.complete_request(Err(crate::chat::team::no_reply::not_started(format_args!("{e:#}"))), false);
        self.complete_group(Err(anyhow!("couldn't start: {e:#}")));
        if !self.invite_sign_in(e) {
            // `{:#}` keeps the reason ("starting `npx …`: EACCES"), not just "agent process exited".
            self.failure_notice(e, &format!("Couldn't start the agent: {e:#}"), "start_failed");
        }
        let goes_on = self.end_task(|| Outcome::start_failed(e));
        self.forget_tried();
        // What the chain carried in (a recap, a takeover) was this turn's; the user's handoff waits for the next.
        self.relay.carried = None;
        self.turn = None;
        self.reply_hops = None;
        // A hop-review wake that never reached its bot gives back what it took: an approval its permit, a
        // clarification the lead's next ask. A turn that did start keeps its permit for the send it is about to make.
        if let Some((refusal, control, epoch)) = self.review_refusal.take() {
            self.hub.team.roll_back_unstarted(refusal, control, epoch);
        }
        self.end_host_turn(false);
        memory::turns::drop_turn(&self.cfg.id);
        self.set_inflight(false);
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
        let was_control = self.hub.team.in_control(&self.cfg.id);
        self.hub.end_turn(&self.cfg.id);
        if was_control {
            self.hub.team.abandon_open_ask(&self.cfg.id);
        }
    }

    /// The host-started turn is over; what it was, for the turn's end to act on. `answered`: the agent ended it
    /// with a reply of its own.
    pub(super) fn end_host_turn(&mut self, answered: bool) -> Option<HostTurn> {
        let ended = self.host_turn.take();
        match ended {
            Some(HostTurn::FollowUp) => self.hub.routines.end_follow_up(&self.cfg.id),
            Some(HostTurn::TaskReport) => self.reports_over(answered),
            Some(HostTurn::Opening | HostTurn::Watchdog | HostTurn::RemoteReview | HostTurn::TaskAnswer) | None => {}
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
            // Cancelled (the user stopped the recipient, or the bot shut down): the request's drop ends it as
            // cancelled and its sender hears so.
            match result {
                Ok(text) if !cancelled => request.complete(&text, false),
                Err(error) if !cancelled => request.fail(&error),
                _ => drop(request),
            }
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
                .filter_map(|queued| match queued {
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
        let follow_up = Inflight::load(&self.hub.store, &self.cfg.id).and_then(|turn| turn.follow_up);
        self.set_inflight(false);
        if self.session_id.is_none() {
            self.turn_over(Outcome::Failed(Failure::Restart, work::CUT_OFF.into()));
            return;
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
        if let Err(e) = self.start_turn(lane, &[], &prompt, true, done_tx).await {
            self.start_failed(&e);
        }
    }

    /// Whether a host restart resumes the turn starting now. A room turn isn't (the room that waited is gone). Nor is a call's
    /// opening (the call is over). A reply turn is, and so is a follow-up, which is gone from the list by now. A turn
    /// under a network rule's ceiling isn't: the ceiling doesn't outlive the host, and the turn that resumed it would
    /// work on the sender's text as the bot is set. Nor is a workflow step: its run doesn't outlive the host.
    pub(super) fn resumes(&self) -> bool {
        !self.hub.ceilings.holds(&self.cfg.id)
            && self.active_group.is_none()
            && self.active_request.is_none()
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
