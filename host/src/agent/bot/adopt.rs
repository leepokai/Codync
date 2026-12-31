//! An agent left running across a host restart (`agent::shim`): as this host stops, the agent stays in its shim, mid-turn
//! or idle with what it runs in the background; the next host takes it over where it is, the agent never stopped. A
//! turn it can't take over is resumed as before (`resume_interrupted`), with the kept agent stopped first, so no
//! session ever has two.

use super::background_tasks::AgentTurn;
use super::{Actor, Conn, Done, FreeRestart, HostTurn, Inflight, Seg};
use crate::agent::shim::{self, Keeping, Kept, OpenSeg, Tie, Unkept};
use crate::hub::BotStatus;
use crate::store::{Lane, now_ms};
use codync_agent::acp::{Acp, Answer, Attached};
use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

impl Actor {
    /// The previous host stopped mid-turn in `lane`: takes over the turn it left running in `kept`, or resumes it.
    pub(super) async fn take_over(&mut self, lane: Lane, kept: Option<Kept>, done_tx: &mpsc::UnboundedSender<Done>) {
        let Some(kept) = kept else { return self.resume_interrupted(lane, done_tx).await };
        match self.adopt_turn(&lane, &kept, done_tx).await {
            Ok(()) => self.report_kept(Keeping::Adopted { idle: false, crash: kept.running }),
            Err(why) => {
                tracing::warn!(bot = %self.cfg.id, ?why, "couldn't take over a kept turn");
                // Its agent was still at work on it and stops for the row alone: it goes on however old it is.
                let lowered = matches!(why, Unkept::RowLowered);
                self.drop_kept(&kept, why).await;
                // Any other old turn is resumed only as a cut-off turn would be.
                if lowered || super::inflight::resumable(&self.hub.store, &self.cfg.id) {
                    self.resume_interrupted(lane, done_tx).await;
                }
            }
        }
    }

    /// The last host left the bot's agent idle: it is the bot's again, with what it runs in the background; or, when it
    /// can't be, stopped.
    pub(super) async fn take_idle(&mut self, kept: &Kept) {
        match self.adopt_idle(kept).await {
            Ok(()) => self.report_kept(Keeping::Adopted { idle: true, crash: kept.running }),
            Err(why) => {
                tracing::warn!(bot = %self.cfg.id, ?why, "couldn't take over a kept agent");
                self.drop_kept(kept, why).await;
            }
        }
    }

    async fn adopt_idle(&mut self, kept: &Kept) -> Result<(), Unkept> {
        if kept.backend != self.cfg.backend {
            return Err(Unkept::AgentChanged);
        }
        if self.cfg.plan {
            return Err(Unkept::PlanThread);
        }
        let Attached { acp, inbox, .. } = attach(kept, None, &self.cfg.id).await?;
        self.restore_conn(Conn::new(acp, inbox, kept.init.clone(), &kept.command), kept);
        self.keep_cards(&kept.cards);
        Ok(())
    }

    /// Stops the agent of a turn the last host left running, which isn't taken over: `why`.
    pub(super) async fn drop_kept(&mut self, kept: &Kept, why: Unkept) {
        crate::workflows::native::finish(
            &self.hub,
            &self.cfg.id,
            &kept.background,
            codync_agent::events::TaskEnd::Lost,
        );
        shim::report_turn(&self.hub, Keeping::Failed(why), Some(&self.cfg.backend), kept.side.as_ref());
        // Their calls and requests end with the agent.
        crate::actions::turn_ended(&self.hub, &self.cfg.id, true);
        super::kept_cards::expire_kept_cards(&self.hub, &kept.cards);
        self.conn = None;
        shim::stop(&self.hub, kept).await;
        shim::forget(&self.hub.store, &self.cfg.id);
    }

    /// A side's turn on its page the last host left running in `kept`: taken over with its agent, or its agent stops
    /// and its round, which finds the turn cut off, goes on with it (`rounds::restore`, which waits for this).
    pub(super) async fn take_side(&mut self, kept: &Kept, done_tx: &mpsc::UnboundedSender<Done>) {
        let side = kept.side.as_ref().expect("only a conversation turn comes here");
        match self.adopt_turn(&Lane::main(&side.page), kept, done_tx).await {
            Ok(()) => self.report_kept(Keeping::Adopted { idle: false, crash: kept.running }),
            Err(why) => {
                tracing::warn!(bot = %self.cfg.id, ?why, "couldn't take over a conversation's turn");
                self.drop_kept(kept, why).await;
            }
        }
        self.hub.adoptions.side_settled(&self.cfg.id);
    }

    async fn adopt_turn(
        &mut self,
        lane: &Lane,
        kept: &Kept,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) -> Result<(), Unkept> {
        if kept.backend != self.cfg.backend {
            return Err(Unkept::AgentChanged);
        }
        if self.cfg.plan {
            return Err(Unkept::PlanThread);
        }
        let marked = kept
            .side
            .as_ref()
            .map(super::SideTurn::mark)
            .or_else(|| Inflight::load(&self.hub.store, &self.cfg.id))
            .ok_or(Unkept::NoMark)?;
        if marked.under_row_now(&self.hub.store).hold != marked.hold {
            // Its session still runs in the freer mode: stopped, the turn is resumed under the row as it is now.
            return Err(Unkept::RowLowered);
        }
        let begun = kept.prompt.is_some() || kept.own_turn.is_some();
        let turn = kept.turn.filter(|_| begun).ok_or(Unkept::NoMark)?;
        let Attached { acp, inbox, answer } = attach(kept, kept.prompt, &self.cfg.id).await?;
        // Rules can change while attach waits. Install exactly the hold checked after it returns.
        if let Some(saved) = &kept.side {
            let (side, hold) = self.restore_side(saved)?;
            self.active_group = Some(side);
            self.hub.ceilings.hold(&self.cfg.id, hold);
        }
        self.restore_conn(Conn::new(acp, inbox, kept.init.clone(), &kept.command), kept);
        self.restore_turn(lane, kept, turn, &marked);
        if self.mode_is_set(None) {
            // Nothing waits, also when the agent left the bot's mode by itself since: that stands until the next session.
            self.publish_modes(&kept.session);
        } else {
            // A mode picked during the turn waited as the last host stopped: it still does, or the turn takes it now.
            self.mode_changed().await;
        }
        self.keep_cards(&kept.cards);
        // Its calls waiting on Codync's own actions still wait: their cards are this turn's.
        let pending = crate::actions::pending_of(&self.hub, &self.cfg.id);
        self.action_cards = pending.into_iter().filter_map(|row| row.card).collect();
        // A turn the agent began by itself ends as the agent says it did (`agent_turn_ended`): no prompt answers it.
        if kept.own_turn.is_none() {
            await_answer(answer, done_tx);
        }
        Ok(())
    }

    /// The kept agent becomes the bot's, its session loaded as the last host left it, with what it runs in the
    /// background. Its process was set up by the last host: a new one, set up by this one, takes the next turn, unless
    /// that would end work it still runs in the background.
    fn restore_conn(&mut self, mut conn: Conn, kept: &Kept) {
        // Its idle stop goes on from the last turn's end: a host restart doesn't give an idle agent a new wait.
        let last_turn = last_turn_at(self.conversation(&kept.session).last_turn, now_ms(), Instant::now());
        conn.loaded.insert(kept.session.clone(), last_turn);
        conn.started = last_turn;
        if let Some(renamed) = &kept.renamed {
            conn.renamed.insert(kept.session.clone(), renamed.clone());
        }
        hold_session_options(&mut conn, kept, self.cfg.mode.as_deref());
        // Its login profile isn't removed under it while it runs, as when this host starts one.
        conn.on_profile = kept.profile.as_deref().map(crate::agent::login_profiles::Running::on);
        conn.took_over(kept.under.clone());
        self.hub.dev_servers.agent_started(&self.cfg, &conn.acp, &kept.command);
        self.conn = Some(conn);
        // The last host left its actor row in the database until this one writes over it or forgets it.
        self.row = Some(String::new());
        self.restart_when_free = Some(FreeRestart::Adopted);
        let background = kept.background.clone();
        self.hub.set_runtime(&self.id(), |r| r.background = background);
    }

    /// The turn as the last host left it, for what the agent says next to land on it.
    fn restore_turn(&mut self, lane: &Lane, kept: &Kept, turn: i64, marked: &Inflight) {
        self.turn_carried = marked.hold;
        self.own_row = marked.own_row;
        self.resume_chain(marked.hops);
        if self.active_group.is_none() {
            self.begin_task_source();
        }
        if let Some(chain) = marked.follow_up {
            // Still the follow-up's turn, as `resume_interrupted` keeps it.
            self.host_turn = Some(HostTurn::FollowUp);
            self.hub.routines.resume_follow_up(&self.cfg.id, chain);
        } else if marked.own {
            self.host_turn = Some(HostTurn::Own);
        }
        self.lane = lane.clone();
        self.turn = Some(turn);
        self.turn_session = Some(kept.session.clone());
        self.reset_turn_state();
        self.turn_turbo = self.conn.as_ref().is_some_and(|c| c.turbo);
        self.hidden_turn();
        self.relay_restored(lane, self.kept_turn());
        self.tools.clone_from(&kept.tools);
        self.plan_entry.clone_from(&kept.plan_entry);
        self.sent.clone_from(&kept.sent);
        self.last_text.clone_from(&kept.last_text);
        self.turn_notes.clone_from(&kept.turn_notes);
        self.agent_text.clone_from(&kept.agent_text);
        self.pending_limit_notice.clone_from(&kept.pending_limit_notice);
        self.last_chunk_unrecognized_limit = kept.last_chunk_unrecognized_limit;
        self.turn_text.clone_from(&kept.turn_text);
        self.turn_entries.clone_from(&kept.turn_entries);
        self.turn_all_entries.clone_from(&kept.turn_all_entries);
        self.turn_call.clone_from(&kept.turn_call);
        if let Some(open) = kept.seg.clone() {
            self.seg = Seg::Open {
                kind: open.kind,
                entry_id: open.entry,
                buf: open.text,
                flushed: Instant::now(),
                // Restored text may be ahead of the entry if the previous host crashed before flushing it.
                dirty: true,
                parted: false,
            };
        }
        self.prompt_id = kept.prompt;
        self.agent_turn = kept.own_turn.clone().map(AgentTurn::Own);
        let hops = self.active_group.as_ref().map_or(self.turn_hops, |turn| turn.asked.hops);
        self.hub.team.start_turn(&self.cfg.id, hops);
        crate::chat::work::thread_turn_starts(&self.hub, &self.cfg, &[]);
        // What its memory folders change from here is this turn's, as `start_turn` marks it.
        let asked = kept.message.clone().filter(|_| !self.cfg.is_thread());
        crate::chat::memory::turns::begin_turn(&self.cfg, &kept.session, asked);
        let (session, message, started) = (kept.session.clone(), kept.message.clone(), marked.started);
        self.hub.set_runtime(&self.id(), |r| {
            r.status = BotStatus::Working;
            r.activity = "Working…".into();
            r.started_at = Some(started);
            r.lane = Some(lane.clone());
            r.message = message;
            r.session = Some(session);
        });
    }

    /// As the host stops: leaves the agent running in its shim for the next host to take over, mid-turn or idle
    /// (with what it runs in the background), when nothing tying it to this process is lost. Whether it did; if not,
    /// the agent is stopped as before, and why is logged and reported (`turn_kept` `failed`).
    pub(super) async fn leave_running(&mut self) -> bool {
        let stopped = (self.stop_requested || self.cancel_deadline.is_some()) && !self.stopped_for_mode;
        if self.turn.is_some() && stopped {
            // What the user stopped (or a rewind did) ends with this host, whether its agent runs in a shim or not:
            // the next one doesn't resume it.
            self.set_inflight(false);
        }
        let Some(conn) = &self.conn else { return false };
        if !self.hub.is_stopping() {
            return false;
        }
        // Without shims on this host every agent stops with it, as it always did: nothing to report per bot.
        if conn.acp.socket().is_none() && shim::shim().is_none() {
            return false;
        }
        let idle = self.turn.is_none();
        let left = match self.tie(conn) {
            Err(why) => Err(why),
            Ok(()) if idle => self.leave_idle().await,
            Ok(()) => self.leave_turn().await,
        };
        let Err(why) = left else { return true };
        // A thread whose task still works loses it with the agent (`work::pick_up` fails it as cut off).
        let task = self.task_works();
        tracing::info!(bot = %self.cfg.id, why = why.name(), idle, task, "the agent stops with the host");
        self.report_kept(Keeping::Stopped { why, idle, task });
        false
    }

    /// What ties the agent to this process, mid-turn or idle: what of its state the next host would lose. While one
    /// does, it has no actor row, and a clean stop stops it.
    fn tie(&self, conn: &Conn) -> Result<(), Unkept> {
        let tie = if conn.acp.socket().is_none() {
            // It should run under a shim but doesn't (`shim::started`): it ends with this host.
            return Err(Unkept::Unshimmed);
        } else if conn.acp.holds() {
            // A cloud computer's keeper grants end with this process.
            Some(Tie::Grants)
        } else if self.cfg.plan || conn.puts_back() {
            // What its sandbox can't block (Linux) is put back by this process.
            Some(Tie::Sandbox)
        } else if conn.proxy.is_some() {
            // Its connections out go through this process.
            Some(Tie::Network)
        } else if self.turn.is_some() {
            self.turn_tie()
        } else {
            self.idle_tie(conn).or_else(|| self.idle_session(conn).is_none().then_some(Tie::NoSession))
        };
        tie.map_or(Ok(()), |tie| Err(Unkept::Tied(tie)))
    }

    /// What ties the running turn to this process, if anything.
    fn turn_tie(&self) -> Option<Tie> {
        if !self.resumes() && !self.on_page() {
            Some(Tie::NotResumable)
        } else if self.stop_requested || self.cancel_deadline.is_some() {
            // The user stopped it (or a rewind did): the next host would let it go on.
            Some(Tie::Cancel)
        } else if self.compacting.is_some() {
            Some(Tie::Compaction)
        } else if self.agent_turn.is_some() && self.own_turn_to_leave().is_none() {
            Some(Tie::AgentTurn)
        } else if (self.held_done.is_some() && self.agent_turn.is_none()) || !self.steers_in_flight.is_empty() {
            Some(Tie::Steer)
        } else if self.restart_after_turn {
            // A switch waiting for the turn to end leaves this process no longer the bot's.
            Some(Tie::Restart)
        } else if (self.prompt_id.is_none() && self.agent_turn.is_none()) || self.turn_session.is_none() {
            // Its prompt hasn't gone out yet.
            Some(Tie::Opening)
        } else {
            None
        }
    }

    /// Leaves the running turn, when the next host would resume it anyway.
    async fn leave_turn(&mut self) -> Result<(), Unkept> {
        if self.active_group.is_none() {
            Inflight::load(&self.hub.store, &self.cfg.id).ok_or(Unkept::NoMark)?;
        }
        // What it said that this host already took in is in the chat before the next host adds to it.
        self.flush(true);
        self.leave().await
    }

    /// What ties an agent no turn runs on to this process ([`Self::leave_idle`]), if anything.
    fn idle_tie(&self, conn: &Conn) -> Option<Tie> {
        idle_tie(&IdleWaits {
            request: self.active_group.is_some() || self.active_workflow.is_some(),
            ceiling: self.hub.ceilings.holds(&self.cfg.id),
            compaction: self.compacting.is_some(),
            agent_turn: self.agent_turn.is_some(),
            steer: self.held_done.is_some() || !self.steers_in_flight.is_empty(),
            cancel: self.cancel_deadline.is_some(),
            restart: self.restart_after_turn || self.restart_before_turn || conn.spent,
            opening: conn.opening,
        })
    }

    /// The bot's own session, when the agent has it open: the one an idle agent is left in.
    fn idle_session(&self, conn: &Conn) -> Option<String> {
        self.session_id.clone().filter(|sid| conn.loaded.contains_key(sid))
    }

    /// Leaves an agent no turn runs on, in the bot's own session, unless something waits on this process: a card, a
    /// request, a switch it starts again for. A thread's only while its task still works, whether on what it runs in
    /// the background (a server among it too, unlike at a turn's end: the restart is the host's, not the end of the
    /// work) or on the report it hasn't begun yet: the next host takes up the thread through it (`work::pick_up`).
    /// After a crash such a thread's row is let go at the next start instead, unclaimed (`Adoptions`).
    async fn leave_idle(&mut self) -> Result<(), Unkept> {
        if self.cfg.is_thread() && !self.task_works() {
            return Err(Unkept::Tied(Tie::NoTask));
        }
        self.leave().await
    }

    /// Detaches from the agent and records it for the next host, with the last line it handled.
    async fn leave(&mut self) -> Result<(), Unkept> {
        let conn = self.conn.as_mut().expect("leave_running checked the agent is connected");
        let prompt = self.turn.and(self.prompt_id);
        // A prompt answered already ends the turn here: the answer isn't kept for the next host.
        let Some((socket, ack)) = conn.acp.detach(&mut conn.rx, prompt).await else {
            return Err(Unkept::Tied(Tie::Detach));
        };
        let conn = self.conn.as_ref().expect("still connected");
        let kept =
            Kept { running: false, ..self.kept(conn, socket, ack).expect("leave_running checked its turn or session") };
        let idle = kept.turn.is_none();
        if let Err(error) = shim::save(&self.hub.store, &self.cfg.id, &kept) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record a kept agent");
            self.conn = None;
            shim::stop(&self.hub, &kept).await;
            return Err(Unkept::NotSaved);
        }
        self.conn = None;
        tracing::info!(bot = %self.cfg.id, idle, "left the agent running for the next host");
        self.report_kept(Keeping::Left { idle });
        Ok(())
    }

    /// The actor row as things stand: the agent on `socket`, every line up to `ack` handled. None while its turn's
    /// prompt hasn't gone out, or an idle agent doesn't hold the bot's session.
    fn kept(&self, conn: &Conn, socket: PathBuf, ack: u64) -> Option<Kept> {
        let own_turn = self.own_turn_to_leave().cloned();
        let (prompt, turn, session, seg) = match self.turn {
            Some(turn) if self.prompt_id.is_some() || own_turn.is_some() => {
                let seg = match &self.seg {
                    Seg::Open { kind, entry_id, buf, .. } => {
                        Some(OpenSeg { kind: *kind, entry: entry_id.clone(), text: buf.clone() })
                    }
                    Seg::None => None,
                };
                (self.prompt_id, Some(turn), self.turn_session.clone()?, seg)
            }
            Some(_) => return None,
            None => (None, None, self.idle_session(conn)?, None),
        };
        let runtime = self.hub.runtime(&self.cfg.id);
        Some(Kept {
            side: if self.active_group.is_some() { Some(self.side_turn()?) } else { None },
            socket,
            ack,
            running: true,
            prompt,
            own_turn,
            turn,
            backend: self.cfg.backend.clone(),
            profile: conn.on_profile.as_ref().map(|running| running.id().to_owned()),
            command: conn.command.clone(),
            under: conn.under.clone(),
            init: conn.init.clone(),
            tools: self.tools.clone(),
            plan_entry: self.plan_entry.clone(),
            sent: self.sent.clone(),
            last_text: self.last_text.clone(),
            turn_notes: self.turn_notes.clone(),
            agent_text: self.agent_text.clone(),
            pending_limit_notice: self.pending_limit_notice.clone(),
            last_chunk_unrecognized_limit: self.last_chunk_unrecognized_limit,
            seg,
            message: runtime.message,
            turn_text: self.turn_text.clone(),
            turn_entries: self.turn_entries.clone(),
            turn_all_entries: self.turn_all_entries.clone(),
            turn_call: self.turn_call.clone(),
            renamed: conn.renamed.get(&session).cloned(),
            background: runtime.background,
            modes: conn.modes.get(&session).cloned(),
            mode_set: conn.mode_set.contains(&session),
            bot_mode: self.cfg.mode.clone(),
            fast_option: conn.fast_options.get(&session).cloned(),
            model: conn.current_model.get(&session).cloned(),
            cards: self.agents_cards(),
            session,
        })
    }

    /// Writes (or forgets) the actor row synchronously, returning the last line number it recorded so [`Self::keep_row`]
    /// can acknowledge it to the shim. `None` when nothing should be acknowledged yet.
    pub(super) fn sync_row(&mut self) -> Option<u64> {
        let hold = self.turn.and(self.prompt_id);
        let (handled, socket, tied) = {
            let Some(conn) = &self.conn else {
                self.forget_row();
                return None;
            };
            let Some(handled) = conn.acp.handled(&conn.rx, hold) else {
                self.forget_row();
                return None;
            };
            let socket = conn.acp.socket().expect("a link that counts lines has a shim").to_owned();
            (handled, socket, self.tie(conn).is_err())
        };
        if tied {
            self.forget_row();
            return Some(handled);
        }
        // Any buffered text this row records and acknowledges must be in its chat entry too.
        self.flush(true);
        let kept = self.conn.as_ref().and_then(|conn| self.kept(conn, socket, handled));
        match kept {
            Some(kept) => {
                let row = serde_json::to_string(&kept).expect("the actor row is plain JSON");
                if self.row.as_deref() != Some(row.as_str()) {
                    if let Err(error) = shim::save(&self.hub.store, &self.cfg.id, &kept) {
                        tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't keep the actor row");
                        return None;
                    }
                    self.row = Some(row);
                }
            }
            None => self.forget_row(),
        }
        Some(handled)
    }

    /// Keeps the actor row as things stand, so the next host takes the agent over however this one ends (why:
    /// docs/plans/host-handoff-state.md): written when it changed, then the shim is told the lines it records were
    /// handled, never before. While something ties the agent to this host there is none. At the flush points, before
    /// and after a prompt or before a steer goes out, as a turn ends, and as a line or command changes its shape
    /// ([`Self::row_shape`]).
    pub(super) async fn keep_row(&mut self) {
        let Some(handled) = self.sync_row() else { return };
        if let Some(conn) = &self.conn {
            conn.acp.ack(handled).await;
        }
    }

    /// Deletes the actor row this host wrote: the agent is gone, or tied to this host.
    pub(super) fn forget_row(&mut self) {
        if self.row.take().is_some() {
            shim::forget(&self.hub.store, &self.cfg.id);
        }
    }

    /// What a line can change that makes an entry or a card, or ties the agent to this host: the row is written as
    /// it changes ([`Self::keep_row`]), so a line the shim replays after a crash finds what it made.
    pub(super) fn row_shape(&self) -> RowShape {
        let seg = match &self.seg {
            Seg::Open { entry_id, .. } => Some(entry_id.clone()),
            Seg::None => None,
        };
        let tied = self.conn.as_ref().is_some_and(|conn| self.tie(conn).is_err());
        let cards = self.perms.len() + self.asked.len();
        let (plan, last) = (self.plan_entry.clone(), self.last_text.clone());
        (tied, self.turn, self.tools.len(), seg, plan, cards, self.sent.len(), last)
    }

    /// The cards waiting on the agent's own requests: its permission requests and its questions.
    fn agents_cards(&self) -> Vec<String> {
        self.perms.keys().chain(self.asked.keys()).chain(self.unbound_kept()).cloned().collect()
    }

    /// Whether this is a thread whose task still works.
    pub(super) fn task_works(&self) -> bool {
        self.cfg.is_thread() && crate::chat::work::works_on(&self.hub.store, &self.cfg)
    }

    fn report_kept(&self, keeping: Keeping) {
        shim::report_turn(&self.hub, keeping, Some(&self.cfg.backend), self.side_turn().as_ref());
    }
}

/// What [`Actor::row_shape`] compares: whether the agent is tied, its turn (one it begins by itself starts with a
/// line), its tool entries, open segment, plan, cards, sent messages and last text.
pub(super) type RowShape = (bool, Option<i64>, usize, Option<String>, Option<String>, usize, usize, Option<String>);

/// What waits on this process for an agent no turn runs on ([`idle_tie`]).
#[derive(Default)]
struct IdleWaits {
    /// A group turn or a workflow step it answers.
    request: bool,
    /// A network rule's ceiling over the work it goes on with: memory only, so the next host would answer its requests
    /// under the bot's own mode.
    ceiling: bool,
    compaction: bool,
    agent_turn: bool,
    steer: bool,
    cancel: bool,
    restart: bool,
    opening: bool,
}

/// What of `w` ties the agent to this process, if anything; the first that does.
fn idle_tie(w: &IdleWaits) -> Option<Tie> {
    [
        (w.request, Tie::Request),
        (w.ceiling, Tie::Ceiling),
        (w.compaction, Tie::Compaction),
        (w.agent_turn, Tie::AgentTurn),
        (w.steer, Tie::Steer),
        (w.cancel, Tie::Cancel),
        (w.restart, Tie::Restart),
        (w.opening, Tie::Opening),
    ]
    .into_iter()
    .find_map(|(holds, tie)| holds.then_some(tie))
}

/// The kept session's modes, Fast mode option and model, as the last host held them: the agent doesn't list them again.
/// The bot's mode counts as set on it only while it is still `mode`, the one the bot works in now.
fn hold_session_options(conn: &mut Conn, kept: &Kept, mode: Option<&str>) {
    let sid = &kept.session;
    if let Some(modes) = &kept.modes {
        conn.modes.insert(sid.clone(), modes.clone());
    }
    if kept.mode_set && kept.bot_mode.as_deref() == mode {
        conn.mode_set.insert(sid.clone());
    }
    if let Some(option) = &kept.fast_option {
        conn.fast_options.insert(sid.clone(), option.clone());
    }
    if let Some(model) = &kept.model {
        conn.current_model.insert(sid.clone(), model.clone());
    }
}

/// Attaches to `kept`'s agent for `bot`, waiting on `prompt`'s answer.
async fn attach(kept: &Kept, prompt: Option<i64>, bot: &str) -> Result<Attached, Unkept> {
    Acp::attach(&kept.socket, kept.ack, prompt, &kept.init).await.map_err(|error| {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't reach a kept agent");
        Unkept::ShimGone
    })
}

/// When a turn that ended at `last_turn_ms` (wall clock; 0: none recorded) ended, on this process's clock: `now` at
/// the latest.
fn last_turn_at(last_turn_ms: i64, now_ms: i64, now: Instant) -> Instant {
    if last_turn_ms == 0 {
        return now;
    }
    let ago = Duration::from_millis(u64::try_from(now_ms - last_turn_ms).unwrap_or(0));
    now.checked_sub(ago).unwrap_or(now)
}

/// The turn ends with the agent's answer to its prompt.
fn await_answer(answer: Option<Answer>, done_tx: &mpsc::UnboundedSender<Done>) {
    let done_tx = done_tx.clone();
    match answer {
        Some(answer) => {
            tokio::spawn(async move {
                let _ = done_tx.send(answer.response().await.and_then(codync_agent::acp::codebuddy::prompt_result));
            });
        }
        // The last host read the agent's answer, which ended the turn, but stopped before it ended it here
        // (`detach` leaves no turn whose answer arrived unhandled).
        None => {
            let _ = done_tx.send(Ok(json!({"stopReason": "end_turn"})));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_adopted_agent_is_idle_since_its_last_turn() {
        let now = Instant::now();
        let at = |last_turn_ms| last_turn_at(last_turn_ms, 1_000_000, now);
        assert_eq!(at(0), now, "no turn recorded");
        assert_eq!(now.duration_since(at(1_000_000 - 420_000)), Duration::from_mins(7));
        assert_eq!(at(1_000_000 + 60_000), now, "a turn in the future, from a clock that moved back");
    }

    /// Where each durable field of the actor and its connection is stored: a key of the actor row (`Kept`) or of the
    /// turn row (`Inflight`).
    const STORED: &[(&str, Row)] = &[
        ("init", Row::Actor("init")),
        ("command", Row::Actor("command")),
        ("under", Row::Actor("under")),
        ("fast_options", Row::Actor("fast_option")),
        ("current_model", Row::Actor("model")),
        ("modes", Row::Actor("modes")),
        ("mode_set", Row::Actor("mode_set")),
        ("renamed", Row::Actor("renamed")),
        ("on_profile", Row::Actor("profile")),
        ("turn_session", Row::Actor("session")),
        ("active_group", Row::Actor("side")),
        ("turn_text", Row::Actor("turn_text")),
        ("turn_entries", Row::Actor("turn_entries")),
        ("turn_all_entries", Row::Actor("turn_all_entries")),
        ("turn_call", Row::Actor("turn_call")),
        ("turn", Row::Actor("turn")),
        ("prompt_id", Row::Actor("prompt")),
        ("agent_turn", Row::Actor("own_turn")),
        ("seg", Row::Actor("seg")),
        ("tools", Row::Actor("tools")),
        ("plan_entry", Row::Actor("plan_entry")),
        ("last_text", Row::Actor("last_text")),
        ("turn_notes", Row::Actor("turn_notes")),
        ("sent", Row::Actor("sent")),
        ("agent_text", Row::Actor("agent_text")),
        ("pending_limit_notice", Row::Actor("pending_limit_notice")),
        ("last_chunk_unrecognized_limit", Row::Actor("last_chunk_unrecognized_limit")),
        ("perms", Row::Actor("cards")),
        ("asked", Row::Actor("cards")),
        ("kept_cards", Row::Actor("cards")),
        ("turn_carried", Row::Turn("hold")),
        ("own_row", Row::Turn("own_row")),
        ("turn_hops", Row::Turn("hops")),
        ("host_turn", Row::Turn("follow_up")),
    ];

    /// What the actor row holds that isn't an actor's field: the shim's checkpoints, and what it reads from the bot's
    /// row and its runtime as it is written.
    const NOT_FIELDS: &[&str] = &["socket", "ack", "running", "backend", "bot_mode", "message", "background"];

    #[derive(Clone, Copy)]
    enum Row {
        Actor(&'static str),
        Turn(&'static str),
    }

    fn keys(sample: &str) -> Vec<String> {
        let sample: serde_json::Value = serde_json::from_str(sample).unwrap();
        sample.as_object().unwrap().keys().cloned().collect()
    }

    /// A field marked `#[handoff(durable)]` that no row stores, or a row key nothing fills, fails here.
    #[test]
    fn every_durable_field_has_its_place_in_a_row() {
        let actor = keys(include_str!("../../../tests/fixtures/durable/actor/v8.json"));
        let turn = keys(include_str!("../../../tests/fixtures/durable/turn/v4.json"));
        let mut durable: Vec<&str> = Actor::HANDOFF_DURABLE.iter().chain(Conn::HANDOFF_DURABLE).copied().collect();
        let mut mapped: Vec<&str> = STORED.iter().map(|(field, _)| *field).collect();
        durable.sort_unstable();
        mapped.sort_unstable();
        assert_eq!(durable, mapped, "every durable field, and only those, says where it is stored");
        for (field, row) in STORED {
            let (keys, key) = match row {
                Row::Actor(key) => (&actor, key),
                Row::Turn(key) => (&turn, key),
            };
            assert!(keys.iter().any(|k| k == key), "{field}: the row has no {key}");
        }
        let filled = |key: &String| {
            NOT_FIELDS.contains(&key.as_str()) || STORED.iter().any(|(_, row)| matches!(row, Row::Actor(k) if k == key))
        };
        assert!(actor.iter().all(filled), "every key of the actor row comes from somewhere");
    }

    /// What the turn was answering (its prompt's text, the messages, the call) goes on with the turn a host takes over.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_taken_over_turn_still_answers_what_it_was_answering() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-restore", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub, cfg, &dir, codync_network::Access::Allow, None).await;
        let kept: Kept = serde_json::from_str(include_str!("../../../tests/fixtures/durable/actor/v8.json")).unwrap();
        let marked = Inflight { started: 1, follow_up: None, own: false, hold: None, own_row: false, hops: 3 };
        let lane = fixture.actor.lane.clone();
        fixture.actor.restore_turn(&lane, &kept, 3, &marked);
        let actor = &fixture.actor;
        assert_eq!(actor.turn_text.as_deref(), Some("Fix the tests"));
        assert_eq!(actor.turn_entries, ["entry-user-1"]);
        assert_eq!(actor.turn_all_entries, ["entry-user-1", "entry-run-1"]);
        assert_eq!(actor.turn_call.as_deref(), Some("call-1"));
        assert_eq!((actor.prompt_id, actor.turn), (Some(7), Some(3)));
        assert!(matches!(actor.agent_turn, Some(AgentTurn::Own(_))), "and ends as the agent says its own turn does");
        let hops = crate::chat::team::limit::hops(&actor.hub, &actor.cfg.id);
        assert_eq!(hops, 3, "as far into its chain as it was");
    }

    /// A held turn a host takes over is held in this host too: its tools and cards are checked against the hold, whatever
    /// mode its agent still runs in. Once the user lowered the row that holds it, its agent isn't taken over at all.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_taken_over_turn_is_held_as_it_was_and_never_freer_than_the_row_now() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        use crate::chat::team::Hold;
        use codync_network::Access;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-held-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-held", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, None).await;
        let actor = &mut fixture.actor;
        let mut kept: Kept =
            serde_json::from_str(include_str!("../../../tests/fixtures/durable/actor/v8.json")).unwrap();
        let lane = actor.lane.clone();
        let hold = Some(Hold::message(Access::Ask));
        let marked = Inflight { started: 1, follow_up: None, own: false, hold, own_row: false, hops: 0 };
        actor.restore_turn(&lane, &kept, 3, &marked);
        assert_eq!(hub.ceilings.access(&actor.cfg.id), Access::Ask);

        kept.side = None; // This is an ordinary turn with its own inflight mark.
        kept.backend.clone_from(&actor.cfg.backend);
        let free = Inflight { hold: None, own_row: true, ..marked };
        hub.store.put(&actor.cfg.id, Some(&free)).expect("saved");
        crate::access::api::set(&hub, &serde_json::Value::Null, &"ask".into()).await.expect("lowered");
        let (done_tx, _done) = mpsc::unbounded_channel();
        let refused = actor.adopt_turn(&lane, &kept, &done_tx).await;
        assert!(matches!(refused, Err(Unkept::RowLowered)), "{refused:?}");
    }

    /// A turn the agent began by itself stays with the agent only where the next host would still see it end.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_agents_own_turn_ties_it_to_the_host_while_its_end_would_go_unseen() {
        use crate::agent::bot::background_tasks::{OwnTurn, Rest, finished};
        use crate::agent::bot::test_support::{SID, turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-own-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-own", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let access = codync_network::Access::Allow;
        let mut fixture = turbo_test_actor(hub, cfg, &dir, access, Some(false)).await;
        let actor = &mut fixture.actor;
        actor.turn = None;
        actor.agent_turn_began(OwnTurn::goal("own", Some(SID))).await;
        assert_eq!(actor.turn_tie(), None);
        actor.own_turn_rest = Some(Rest::new(Duration::from_secs(1), Ok(finished())));
        assert_eq!(actor.turn_tie(), Some(Tie::AgentTurn), "the agent may begin its next round");
        actor.own_turn_rest = None;

        actor.agent_turn = Some(AgentTurn::Joined(OwnTurn::of("own", Some(SID))));
        assert_eq!(actor.turn_tie(), Some(Tie::AgentTurn), "the prompt it joined still runs");
        let mut answered = |prompt: Done| {
            actor.held_done = Some(prompt);
            actor.turn_tie()
        };
        assert_eq!(answered(Ok(finished())), None);
        assert_eq!(answered(Ok(json!({"stopReason": "max_tokens"}))), Some(Tie::AgentTurn), "the chat is to say so");
        assert_eq!(answered(Err(anyhow::anyhow!("out of usage"))), Some(Tie::AgentTurn));
    }

    #[test]
    fn an_idle_agent_under_a_network_rules_ceiling_stops_with_the_host() {
        assert_eq!(idle_tie(&IdleWaits::default()), None);
        assert_eq!(idle_tie(&IdleWaits { ceiling: true, ..IdleWaits::default() }), Some(Tie::Ceiling));
    }

    /// Taking over a kept agent leaves the previous host's actor row in the database until this host writes over it or
    /// forgets it: forgetting before this host's first write still clears that row.
    #[cfg(unix)]
    #[tokio::test]
    async fn forgetting_an_adopted_row_clears_it_before_the_first_write() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-forget-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-forget", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, Some(false)).await;
        let kept: Kept = serde_json::from_str(include_str!("../../../tests/fixtures/durable/actor/v8.json")).unwrap();
        shim::save(&hub.store, &fixture.actor.cfg.id, &kept).expect("saved");
        assert!(shim::left_running(&hub.store, &fixture.actor.cfg.id));
        let conn = fixture.actor.conn.take().expect("connected");
        fixture.actor.restore_conn(conn, &kept);
        fixture.actor.forget_row();
        assert!(!shim::left_running(&hub.store, &fixture.actor.cfg.id), "the previous host's row is gone");
    }

    /// The row keeps the agent's own command, so the host that takes it over knows the launch flag it runs with, and a bot
    /// moved to another mode meanwhile gets another process for it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_kept_agent_keeps_its_launch_mode() {
        use crate::agent::bot::test_support::{SID, turbo_cfg, turbo_test_actor};
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-launch-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-launch", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub, cfg, &dir, codync_network::Access::Allow, Some(true)).await;
        let actor = &mut fixture.actor;
        let mut conn = actor.conn.take().expect("connected");
        conn.loaded.insert(SID.to_owned(), Instant::now());
        let kept = actor.kept(&conn, dir.join("unused.sock"), 0).expect("an idle agent in the bot's session");
        let Conn { acp, rx, .. } = conn;
        actor.restore_conn(Conn::new(acp, rx, kept.init.clone(), &kept.command), &kept);

        actor.enforce_turn_turbo_boundary().await;
        assert!(actor.conn.as_ref().is_some_and(|conn| conn.turbo), "launched in Turbo, which the bot still works in");
        actor.cfg.mode = Some("default".into());
        actor.enforce_turn_turbo_boundary().await;
        assert!(actor.conn.is_none(), "its next turn starts another process");
    }

    /// Text checkpointed into `Kept::seg` before it reached the chat entry is flushed when the restored segment closes,
    /// even if the agent sends no further chunks before finishing the turn.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_restored_open_segment_flushes_its_text_before_the_turn_ends() {
        use crate::agent::bot::SegKind;
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        use crate::store::EntryKind;
        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-adopt-seg-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("adopt-seg", &dir, None, false);
        let hub = crate::chat::calls::context::tests::hub();
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, codync_network::Access::Allow, None).await;
        let lane = fixture.actor.lane.clone();
        let entry = hub
            .add_entry(&lane, EntryKind::Agent, 3, &json!({"text": "Half", "final": false, "author": "bot"}))
            .expect("entry created");
        let mut kept: Kept =
            serde_json::from_str(include_str!("../../../tests/fixtures/durable/actor/v8.json")).unwrap();
        kept.seg = Some(OpenSeg { kind: SegKind::Text, entry: entry.id.clone(), text: "Half a sentence".into() });
        let marked = Inflight { started: 1, follow_up: None, own: false, hold: None, own_row: false, hops: 0 };
        fixture.actor.restore_turn(&lane, &kept, 3, &marked);
        fixture.actor.close_seg();
        let stored = hub.store.entry(&entry.id).expect("entry exists");
        assert_eq!(stored.data["text"], "Half a sentence");
    }
}
