//! A turn left running across a host restart (`agent::shim`): as this host stops, the agent working on it stays in its
//! shim; the next host takes the turn over where it is, the agent never stopped. A turn it can't take over is resumed
//! as before (`resume_interrupted`), with the kept agent stopped first, so no session ever has two.

use super::{Actor, Conn, Done, HostTurn, Inflight};
use crate::agent::shim::{self, Kept};
use crate::analytics::{self, Event};
use crate::chat::work;
use crate::hub::BotStatus;
use crate::store::Lane;
use anyhow::Result;
use serde_json::{Map, json};
use std::time::Instant;
use tokio::sync::mpsc;

/// How a kept turn went, for analytics (`turn_kept`).
#[derive(Clone, Copy)]
enum Keeping {
    /// This host stopped and left the turn running.
    Left,
    /// This host took it over.
    Adopted,
    /// This host couldn't take it over: it resumed it instead.
    Failed,
}

impl Actor {
    /// The previous host stopped mid-turn in `lane`: takes over the turn it left running in `kept`, or resumes it.
    pub(super) async fn take_over(&mut self, lane: Lane, kept: Option<Kept>, done_tx: &mpsc::UnboundedSender<Done>) {
        let Some(kept) = kept else { return self.resume_interrupted(lane, done_tx).await };
        match self.adopt_turn(&lane, &kept, done_tx).await {
            Ok(()) => self.report_kept(Keeping::Adopted),
            Err(error) => {
                tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't take over a kept turn");
                self.report_kept(Keeping::Failed);
                self.conn = None;
                shim::stop(&kept).await;
                // An old turn is resumed only as any cut-off turn would be.
                if super::inflight::resumable(&self.hub.store, &self.cfg.id) {
                    self.resume_interrupted(lane, done_tx).await;
                }
            }
        }
    }

    async fn adopt_turn(&mut self, lane: &Lane, kept: &Kept, done_tx: &mpsc::UnboundedSender<Done>) -> Result<()> {
        anyhow::ensure!(kept.backend == self.cfg.backend, "the bot runs another agent now");
        let marked =
            Inflight::load(&self.hub.store, &self.cfg.id).ok_or_else(|| anyhow::anyhow!("no turn is marked"))?;
        let attached = codync_agent::acp::Acp::attach(&kept.socket, kept.ack, Some(kept.prompt)).await?;
        let mut conn = Conn::new(attached.acp, attached.inbox, kept.init.clone(), &kept.command);
        conn.loaded.insert(kept.session.clone(), Instant::now());
        if let Some(renamed) = &kept.renamed {
            conn.renamed.insert(kept.session.clone(), renamed.clone());
        }
        self.hub.dev_servers.agent_started(&self.cfg, &conn.acp, &kept.command);
        self.conn = Some(conn);
        self.task_source = work::source_of(&self.hub.store, &self.cfg);
        if self.cfg.is_thread() {
            self.hub.ceilings.set(&self.cfg.id, work::access_of(&self.hub, &self.cfg));
            // A routine run worked as a thread keeps its time limit, from now as `resume_interrupted`'s turn would.
            self.routine_deadline = match &self.task_source {
                work::Source::Routine { run, .. } => Some(Instant::now() + self.hub.routines.timeout(run)),
                _ => None,
            };
        }
        if let Some(chain) = marked.follow_up {
            // Still the follow-up's turn, as `resume_interrupted` keeps it.
            self.host_turn = Some(HostTurn::FollowUp);
            self.hub.routines.resume_follow_up(&self.cfg.id, chain);
        }
        self.lane = lane.clone();
        self.turn = Some(self.hub.store.max_turn(&lane.chat));
        self.turn_session = Some(kept.session.clone());
        self.reset_turn_state();
        self.hidden_turn();
        self.tools.clone_from(&kept.tools);
        self.plan_entry.clone_from(&kept.plan_entry);
        self.sent.clone_from(&kept.sent);
        self.last_text.clone_from(&kept.last_text);
        self.prompt_id = Some(kept.prompt);
        self.hub.team.start_turn(&self.cfg.id, crate::chat::team::Turn::Chat(0));
        // What its memory folders change from here is this turn's, as `start_turn` marks it.
        let asked = kept.message.clone().filter(|_| !self.cfg.is_thread());
        crate::chat::memory::turns::begin_turn(&self.cfg, &kept.session, asked);
        // Its process was set up by the last host: a new one, set up by this one, takes the next turn.
        self.restart_before_turn = true;
        let (session, message) = (kept.session.clone(), kept.message.clone());
        self.hub.set_runtime(&self.id(), |r| {
            r.status = BotStatus::Working;
            r.activity = "Working…".into();
            r.started_at = Some(marked.started);
            r.lane = Some(lane.clone());
            r.message = message;
            r.session = Some(session);
        });
        let done_tx = done_tx.clone();
        match attached.answer {
            Some(answer) => {
                tokio::spawn(async move {
                    let _ = done_tx.send(answer.response().await.and_then(codync_agent::acp::codebuddy::prompt_result));
                });
            }
            // The last host read the agent's answer but stopped before it ended the turn.
            None => {
                let _ = done_tx.send(Ok(json!({"stopReason": "end_turn"})));
            }
        }
        Ok(())
    }

    /// As the host stops: leaves the running turn to the agent's shim for the next host to take over, when the next
    /// host would resume it anyway and nothing tying it to this process is lost. Whether it did; if not, the agent
    /// is stopped as before.
    pub(super) async fn leave_running(&mut self) -> bool {
        if !self.hub.is_stopping()
            || self.turn.is_none()
            || !self.resumes()
            || self.active_routine.is_some()
            || self.compacting.is_some()
            || self.agent_turn.is_some()
            || self.held_done.is_some()
            || !self.steers_in_flight.is_empty()
            || Inflight::load(&self.hub.store, &self.cfg.id).is_none()
        {
            return false;
        }
        let (Some(prompt), Some(session)) = (self.prompt_id, self.turn_session.clone()) else { return false };
        // What it said that this host already took in is in the chat before the next host adds to it.
        self.flush(true);
        let Some(conn) = self.conn.as_mut() else { return false };
        // A cloud computer's keeper grants end with this process.
        if conn.acp.holds() {
            return false;
        }
        let Some((socket, ack)) = conn.acp.detach(&mut conn.rx).await else { return false };
        let kept = Kept {
            socket,
            ack,
            prompt,
            session: session.clone(),
            backend: self.cfg.backend.clone(),
            command: conn.command.clone(),
            init: conn.init.clone(),
            tools: self.tools.clone(),
            plan_entry: self.plan_entry.clone(),
            sent: self.sent.clone(),
            last_text: self.last_text.clone(),
            message: self.hub.runtime(&self.cfg.id).message,
            renamed: conn.renamed.get(&session).cloned(),
        };
        if let Err(error) = shim::save(&self.hub.store, &self.cfg.id, &kept) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record a kept turn");
            shim::stop(&kept).await;
            self.conn = None;
            return false;
        }
        self.conn = None;
        self.report_kept(Keeping::Left);
        true
    }

    fn report_kept(&self, outcome: Keeping) {
        let outcome = match outcome {
            Keeping::Left => "left",
            Keeping::Adopted => "adopted",
            Keeping::Failed => "failed",
        };
        let props = Map::from_iter([
            ("outcome".to_owned(), outcome.into()),
            ("backend".to_owned(), self.cfg.backend.clone().into()),
        ]);
        analytics::capture(&self.hub, Event::TurnKept, props);
    }
}
