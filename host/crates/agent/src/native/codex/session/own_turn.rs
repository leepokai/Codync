//! Turns Codex begins by itself, with no prompt that waits for them (it goes on towards a goal of the thread's). Each is
//! told to a client that asks as a task of kind [`TaskKind::Turn`], as Claude Code's adapter tells its own, and a
//! `session/cancel` interrupts it as it does a prompt's.

use super::{CANCEL_CROSSING, INTERNAL_ERROR, Session, failure};
use crate::events::{Event, Task, TaskChange, TaskEnd, TaskKind, TurnEnd, TurnOutcome};
use serde_json::{Value, json};
use std::sync::Arc;

/// The one that runs.
pub(super) struct OwnTurn {
    id: String,
    /// The client stopped it.
    stopped: bool,
    /// What Codex's commands ran in as it began: a stop ends those it started alone.
    #[cfg(unix)]
    commands_before: Option<Vec<libc::pid_t>>,
}

impl Session {
    /// `turn/started` named `id` with no prompt waiting: Codex began it. Its id when a cancel that came just before,
    /// between two of these, was meant for it.
    pub(super) async fn own_turn_began(&self, id: &str) -> Option<String> {
        let stopped = self.early_cancel.lock().await.take().is_some_and(|at| at.elapsed() < CANCEL_CROSSING);
        let own = OwnTurn {
            id: id.to_owned(),
            stopped,
            #[cfg(unix)]
            commands_before: self.command_sessions().await,
        };
        *self.own.lock().await = Some(own);
        let change = TaskChange::Started {
            kind: TaskKind::Turn,
            name: "Codex is working".to_owned(),
            description: None,
            tool_call: None,
        };
        self.tell_own(Task { id: id.to_owned(), change, error: None }).await;
        stopped.then(|| id.to_owned())
    }

    /// The running turn's id, now marked as stopped, when Codex began it.
    pub(super) async fn stop_own_turn(&self) -> Option<String> {
        let mut own = self.own.lock().await;
        let own = own.as_mut()?;
        own.stopped = true;
        Some(own.id.clone())
    }

    /// A turn of the thread ended: one Codex began is over, with why it failed as a prompt's answer says it.
    pub(super) async fn own_turn_ended(self: &Arc<Self>, end: &TurnEnd) {
        let Some(own) = self.own.lock().await.take() else { return };
        let (ended, error) = match end.outcome {
            _ if own.stopped => (TaskEnd::Stopped, None),
            TurnOutcome::Failed => (TaskEnd::Failed, Some(failure(end).json())),
            TurnOutcome::Interrupted => (TaskEnd::Stopped, None),
            TurnOutcome::Completed => (TaskEnd::Completed, None),
        };
        let task = Task { id: own.id, change: TaskChange::Ended(ended), error };
        if !own.stopped {
            self.report_left_running(false).await;
            return self.tell_own(task).await;
        }
        // Apart from what Codex says meanwhile: ending a command waits on its answers.
        let session = self.clone();
        #[cfg(unix)]
        let kept = own.commands_before;
        tokio::spawn(async move {
            #[cfg(unix)]
            if let Some(kept) = &kept {
                session.end_stopped_commands(kept).await;
            }
            session.report_left_running(true).await;
            session.tell_own(task).await;
        });
    }

    /// Codex exited, and a turn it had begun ended with it.
    pub(super) async fn own_turn_lost(&self) {
        let Some(own) = self.own.lock().await.take() else { return };
        let error = Some(json!({"code": INTERNAL_ERROR, "message": "Codex exited"}));
        self.tell_own(Task { id: own.id, change: TaskChange::Ended(TaskEnd::Failed), error }).await;
    }

    async fn tell_own(&self, task: Task) {
        if self.tells_own {
            self.report(&Event::Task(task)).await;
        }
    }

    /// The id of the thread's turn a `turn/started` names.
    pub(super) fn turn_in<'a>(&self, method: &str, params: &'a Value) -> Option<&'a str> {
        params["turn"]["id"].as_str().filter(|_| method == "turn/started" && params["threadId"] == *self.id)
    }
}
