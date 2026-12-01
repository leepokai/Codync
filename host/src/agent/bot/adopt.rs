//! A turn left running across a host restart (`agent::shim`): as this host stops, the agent working on it stays in its
//! shim; the next host takes the turn over where it is, the agent never stopped. A turn it can't take over is resumed
//! as before (`resume_interrupted`), with the kept agent stopped first, so no session ever has two.

use super::{Actor, Conn, Done, HostTurn, Inflight, Seg};
use crate::agent::shim::{self, Keeping, Kept, OpenSeg, Unkept};
use crate::hub::BotStatus;
use crate::store::Lane;
use codync_agent::acp::{Acp, Answer, Attached};
use serde_json::json;
use std::time::Instant;
use tokio::sync::mpsc;

impl Actor {
    /// The previous host stopped mid-turn in `lane`: takes over the turn it left running in `kept`, or resumes it.
    pub(super) async fn take_over(&mut self, lane: Lane, kept: Option<Kept>, done_tx: &mpsc::UnboundedSender<Done>) {
        let Some(kept) = kept else { return self.resume_interrupted(lane, done_tx).await };
        match self.adopt_turn(&lane, &kept, done_tx).await {
            Ok(()) => self.report_kept(Keeping::Adopted),
            Err(why) => {
                tracing::warn!(bot = %self.cfg.id, ?why, "couldn't take over a kept turn");
                self.drop_kept(&kept, why).await;
                // An old turn is resumed only as any cut-off turn would be.
                if super::inflight::resumable(&self.hub.store, &self.cfg.id) {
                    self.resume_interrupted(lane, done_tx).await;
                }
            }
        }
    }

    /// Stops the agent of a turn the last host left running, which isn't taken over: `why`.
    pub(super) async fn drop_kept(&mut self, kept: &Kept, why: Unkept) {
        self.report_kept(Keeping::Failed(why));
        self.conn = None;
        shim::stop(kept).await;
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
        // The mode is compared before the agent is touched: one started under the other mode (the change reached this
        // bot after its host stopped, or the mode can't be read) holds servers and tokens that no longer apply.
        let now = crate::api::agent_scope::scope_of(&self.hub.store)
            .inspect_err(
                |e| tracing::warn!(bot = %self.cfg.id, error = format!("{e:#}"), "couldn't read the scoped mode"),
            )
            .ok();
        if !crate::api::agent_scope::scope_unchanged(kept.scope.as_deref(), now.as_deref()) {
            return Err(Unkept::ScopeChanged);
        }
        let marked = Inflight::load(&self.hub.store, &self.cfg.id).ok_or(Unkept::NoMark)?;
        let attached = Acp::attach(&kept.socket, kept.ack, Some(kept.prompt)).await.map_err(|error| {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't reach a kept agent");
            Unkept::ShimGone
        })?;
        let Attached { acp, inbox, answer } = attached;
        let mut conn = Conn::new(acp, inbox, kept.init.clone(), &kept.command);
        // Compared equal above, so the mode it has now is the one it vouches for (a record from before the field too).
        conn.scope = now;
        self.restore_conn(conn, kept);
        self.restore_turn(lane, kept, &marked);
        await_answer(answer, done_tx);
        Ok(())
    }

    /// The kept agent becomes the bot's, its session loaded as the last host left it.
    fn restore_conn(&mut self, mut conn: Conn, kept: &Kept) {
        conn.loaded.insert(kept.session.clone(), Instant::now());
        if let Some(renamed) = &kept.renamed {
            conn.renamed.insert(kept.session.clone(), renamed.clone());
        }
        // Its login profile isn't removed under it while it runs, as when this host starts one.
        conn.on_profile = kept.profile.as_deref().map(crate::agent::login_profiles::Running::on);
        self.hub.dev_servers.agent_started(&self.cfg, &conn.acp, &kept.command);
        self.conn = Some(conn);
    }

    /// The turn as the last host left it, for what the agent says next to land on it.
    fn restore_turn(&mut self, lane: &Lane, kept: &Kept, marked: &Inflight) {
        self.begin_task_source();
        if let Some(chain) = marked.follow_up {
            // Still the follow-up's turn, as `resume_interrupted` keeps it.
            self.host_turn = Some(HostTurn::FollowUp);
            self.hub.routines.resume_follow_up(&self.cfg.id, chain);
        }
        self.lane = lane.clone();
        self.turn = Some(kept.turn);
        self.turn_session = Some(kept.session.clone());
        self.reset_turn_state();
        self.hidden_turn();
        self.tools.clone_from(&kept.tools);
        self.plan_entry.clone_from(&kept.plan_entry);
        self.sent.clone_from(&kept.sent);
        self.last_text.clone_from(&kept.last_text);
        if let Some(open) = kept.seg.clone() {
            self.seg = Seg::Open {
                kind: open.kind,
                entry_id: open.entry,
                buf: open.text,
                flushed: Instant::now(),
                dirty: false,
            };
        }
        self.prompt_id = Some(kept.prompt);
        self.hub.team.start_turn(&self.cfg.id, crate::chat::team::Turn::Chat(0));
        // What its memory folders change from here is this turn's, as `start_turn` marks it.
        let asked = kept.message.clone().filter(|_| !self.cfg.is_thread());
        crate::chat::memory::turns::begin_turn(&self.cfg, &kept.session, asked);
        // Its process was set up by the last host: a new one, set up by this one, takes the next turn.
        self.restart_before_turn = true;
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

    /// As the host stops: leaves the running turn to the agent's shim for the next host to take over, when the next
    /// host would resume it anyway and nothing tying it to this process is lost. Whether it did; if not, the agent
    /// is stopped as before.
    pub(super) async fn leave_running(&mut self) -> bool {
        if !self.hub.is_stopping()
            || !self.resumes()
            || self.active_routine.is_some()
            || self.compacting.is_some()
            || self.agent_turn.is_some()
            || self.held_done.is_some()
            // A switch waiting for the turn to end (`restart_after_turn`) leaves this process no longer the bot's.
            || self.restart_after_turn
            // The same for a stop waiting for the turn to end (`stop_after_turn`, scoped mode changed): the next host
            // doesn't know it, and this process would keep the old mode's servers and tokens.
            || self.stop_after_turn
            || !self.steers_in_flight.is_empty()
            || Inflight::load(&self.hub.store, &self.cfg.id).is_none()
        {
            return false;
        }
        let (Some(prompt), Some(session), Some(turn)) = (self.prompt_id, self.turn_session.clone(), self.turn) else {
            return false;
        };
        // What it said that this host already took in is in the chat before the next host adds to it.
        self.flush(true);
        let seg = match &self.seg {
            Seg::Open { kind, entry_id, buf, .. } => {
                Some(OpenSeg { kind: *kind, entry: entry_id.clone(), text: buf.clone() })
            }
            Seg::None => None,
        };
        let Some(conn) = self.conn.as_mut() else { return false };
        // A cloud computer's keeper grants end with this process.
        if conn.acp.holds() {
            return false;
        }
        // A prompt answered already ends the turn here: the answer isn't kept for the next host.
        let Some((socket, ack)) = conn.acp.detach(&mut conn.rx, Some(prompt)).await else { return false };
        let kept = Kept {
            socket,
            ack,
            prompt,
            turn,
            session: session.clone(),
            backend: self.cfg.backend.clone(),
            profile: conn.on_profile.as_ref().map(|running| running.id().to_owned()),
            command: conn.command.clone(),
            init: conn.init.clone(),
            tools: self.tools.clone(),
            plan_entry: self.plan_entry.clone(),
            sent: self.sent.clone(),
            last_text: self.last_text.clone(),
            seg,
            message: self.hub.runtime(&self.cfg.id).message,
            renamed: conn.renamed.get(&session).cloned(),
            // A conn without a record (not started by `ensure_session`) can't vouch for its mode.
            scope: Some(conn.scope.clone().unwrap_or_else(|| crate::api::agent_scope::UNKNOWN.to_owned())),
        };
        if let Err(error) = shim::save(&self.hub.store, &self.cfg.id, &kept) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record a kept turn");
            self.drop_kept(&kept, Unkept::NotSaved).await;
            return false;
        }
        self.conn = None;
        self.report_kept(Keeping::Left);
        true
    }

    fn report_kept(&self, keeping: Keeping) {
        shim::report(&self.hub, keeping, Some(&self.cfg.backend));
    }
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
