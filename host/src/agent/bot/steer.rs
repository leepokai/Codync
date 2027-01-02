//! The user's queued messages before their turn comes: handled now (`steer`), taken back (`unqueue`) or brought back
//! to the message box (`recallQueued`).

use super::{Actor, Cmd, Done, Inflight, Queued};
use crate::analytics::{self, Steer, TurnSource};
use crate::chat::decision::{self, AnswerWait, Expiry};
use crate::chat::team::{Hold, RequestStatus};
use crate::chat::uploads;
use crate::store::{Entry, EntryKind, Lane};
use anyhow::{Result, anyhow};
use codync_agent::acp::Steered;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;

/// How long the agent may take to say whether a steered message joined its turn.
const STEER_ANSWER: Duration = Duration::from_secs(15);

/// What becomes of a message the running turn can't take (`steer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Otherwise {
    /// The user's turn stops for it: *Send now*.
    StopTurn,
    /// It waits, first in line: the answer to a card (`answers`), which no one asked to stop anything for.
    Wait,
}

/// A queued message handed to the agent to join its running turn, until the agent answers.
pub(super) struct InFlight {
    /// The user took it back meanwhile (`unqueue`): it goes unless the agent took it.
    taken_back: bool,
}

/// What the agent's answer to a steer made of the message.
fn steer_outcome(answer: &Result<Steered>) -> Steer {
    match answer {
        Ok(Steered::Joined) => Steer::Joined,
        Ok(Steered::Next) => Steer::Next,
        _ => Steer::Failed,
    }
}

impl Actor {
    /// Where the user's queued message `entry_id` waits.
    pub(super) fn queued_at(&self, entry_id: &str) -> Option<usize> {
        self.queue.iter().position(|q| matches!(q, Queued::User { entry_id: id, .. } if id == entry_id))
    }

    /// The running turn answers the user's own messages in `lane`: not a routine's, a room's, another bot's or the
    /// host's, nor a compaction, nor one the user already stopped.
    fn answers_user_in(&self, lane: &Lane) -> bool {
        self.turn.is_some()
            && !self.stop_requested
            && self.lane == *lane
            && self.compacting.is_none()
            && self.source() == TurnSource::User
    }

    /// A message that holds a turn to `hold` joins the running one, which covers it: what the turn passes on goes no
    /// higher than that message from here on, also after a host restart (the mark is saved before the agent has it).
    /// `own`: the message is between this computer's own bots and threads.
    fn join_hold(&mut self, hold: Hold, own: bool) {
        let held = self.hub.ceilings.held(&self.cfg.id);
        let joined = held.joined(hold);
        if joined == held && (self.own_row || !own) {
            return;
        }
        self.own_row |= own;
        self.turn_carried = Some(self.turn_carried.unwrap_or(Hold::FREE).joined(hold));
        self.hub.ceilings.hold(&self.cfg.id, joined);
        if Inflight::load(&self.hub.store, &self.cfg.id).is_some() {
            self.set_inflight(true);
        }
    }

    /// `steer`: the agent takes the message into its running turn when it can (`_session/steering`). Otherwise the
    /// user's turn stops for it (unless it is to `Wait`), or, behind other work, it goes first in line.
    pub(super) async fn steer(&mut self, entry_id: String, otherwise: Otherwise) {
        // Already with the agent.
        if self.steers_in_flight.contains_key(&entry_id) {
            return;
        }
        let Some(at) = self.queued_at(&entry_id) else { return };
        let Some(Queued::User { lane, text, .. }) = self.queue.get(at) else { return };
        let own = self.answers_user_in(lane);
        let text = text.clone();
        // A message whose level is stricter than the running turn's ceiling never joins or stops it: it waits and
        // runs in a turn of its own once this turn ends (`docs/architecture/permissions.md#message-levels`).
        let entry_data = self.hub.store.entry(&entry_id).map(|e| e.data);
        let thread_by =
            self.cfg.is_thread().then(|| crate::chat::work::external::of_thread(&self.hub.store, &self.cfg)).flatten();
        if self.turn.is_some()
            && let Some(data) = entry_data.as_ref()
        {
            let msg_hold = crate::chat::work::level::hold(&self.hub.store, thread_by.as_ref(), [data]);
            if !self.hub.ceilings.held(&self.cfg.id).covers(msg_hold) {
                analytics::message_steered(&self.hub, &self.cfg.backend, Steer::Held, self.is_answer(&entry_id));
                self.answer_waits(&entry_id, AnswerWait::Held);
                return;
            }
            if own {
                self.join_hold(msg_hold, crate::chat::work::level::from_own(thread_by.as_ref(), data));
            }
        }
        if own && self.hand_to_agent(entry_id.clone(), &text) {
            return;
        }
        if otherwise == Otherwise::Wait {
            self.move_first(at);
            self.answer_waits(&entry_id, if own { AnswerWait::Agent } else { AnswerWait::OtherTurn });
            return;
        }
        // Another thread's message, a cross-domain app message, or Codync's word of a conflict never stops a turn:
        // an agent that can't take it mid-turn reads it next.
        if entry_data.as_ref().is_some_and(|data| {
            crate::chat::work::never_interrupts(data)
                || crate::chat::work::level::is_cross_domain_mcp(&self.hub.store, thread_by.as_ref(), data)
        }) {
            return;
        }
        self.move_first(at);
        let how = if own {
            self.cancel_turn().await;
            self.stopped_for_message = true;
            Steer::Interrupted
        } else {
            Steer::MovedUp
        };
        analytics::message_steered(&self.hub, &self.cfg.backend, how, self.is_answer(&entry_id));
    }

    /// Hands the message to the agent to join its running turn (`steered` gets the answer); false when it can't steer.
    fn hand_to_agent(&mut self, entry_id: String, text: &str) -> bool {
        let (Some(conn), Some(sid)) = (self.conn.as_ref().filter(|c| c.sessions.steering), self.turn_session.clone())
        else {
            return false;
        };
        let (acp, hub, bot) = (conn.acp.clone(), self.hub.clone(), self.cfg.id.clone());
        // What was written to a thread says by whom, as when it starts a turn of its own.
        let written = self.hub.store.entry(&entry_id).filter(|e| e.data["from"] != "host");
        let text = match written.filter(|_| self.cfg.is_thread() && !self.cfg.plain) {
            Some(e) => {
                let by = crate::chat::work::WrittenBy::of(crate::chat::work::users_words(&e.data));
                crate::chat::work::in_thread(text, by, None)
            }
            None => text.to_owned(),
        };
        // A turn that just ended doesn't take it: it stays queued for the next one.
        let prompt = json!([{"type": "text", "text": text}]);
        // What the agent writes from here may answer it: a reply of its own, after the message in the chat.
        self.close_seg();
        self.steers_in_flight.insert(entry_id.clone(), InFlight { taken_back: false });
        self.mark_steering(&entry_id, true);
        // A steer the agent hasn't answered ties it to this host: the row goes before the steer does.
        self.forget_row();
        tokio::spawn(async move {
            let answer = tokio::time::timeout(STEER_ANSWER, acp.session(&sid).steer(prompt)).await;
            let outcome = answer.unwrap_or_else(|_| Err(anyhow!("the agent didn't answer the steer")));
            // Refused only once the bot was deleted meanwhile: no one is left to tell.
            let _ = hub.send_cmd(&bot, Cmd::Steered { entry_id, outcome });
        });
        true
    }

    /// The message's `steering` while the agent decides on it: the clients' Edit, Send now and Remove wait meanwhile.
    fn mark_steering(&self, entry_id: &str, on: bool) {
        let Some(mut e) = self.hub.store.entry(entry_id) else { return };
        let Some(fields) = e.data.as_object_mut() else { return };
        if on {
            fields.insert("steering".into(), true.into());
        } else if fields.remove("steering").is_none() {
            return;
        }
        self.hub.set_entry(entry_id, &e.data);
    }

    /// Moves what waits at `at` first in line.
    fn move_first(&mut self, at: usize) {
        let Some(item) = self.queue.remove(at) else { return };
        self.put_first(item);
        self.renumber_waiting();
    }

    /// Puts `item` first in line; a rebase that is due still goes before it.
    pub(super) fn put_first(&mut self, item: Queued) {
        let first = self.queue.iter().position(|q| !matches!(q, Queued::Rebase(_))).unwrap_or(self.queue.len());
        self.queue.insert(first, item);
    }

    /// Hands the waiting messages' turn numbers out again in their new order: a batch runs as its last message's turn
    /// (`start_turn`), and the clients take the highest for the running one.
    fn renumber_waiting(&self) {
        let waiting: Vec<_> = self
            .queue
            .iter()
            .filter_map(|q| match q {
                Queued::User { entry_id, .. } => self.hub.store.entry(entry_id),
                _ => None,
            })
            .collect();
        let mut turns: Vec<i64> = waiting.iter().map(|e| e.turn).collect();
        turns.sort_unstable();
        for (e, turn) in waiting.iter().zip(turns) {
            if e.turn != turn {
                self.hub.set_entry_turn(&e.id, Some(turn), &e.data);
            }
        }
    }

    /// The agent ended the running turn. Its answer to a steer travels apart from this, and a message it took belongs
    /// to this turn, so the end waits for every answer (at most `STEER_ANSWER`).
    pub(super) async fn turn_ended(&mut self, done: Done, done_tx: &mpsc::UnboundedSender<Done>) {
        self.mark_missed_answers();
        if self.steers_in_flight.is_empty() {
            self.on_turn_done(done, done_tx).await;
        } else {
            self.held_done = Some(done);
        }
    }

    /// The agent's answer to a steer; the last one lets a held turn end (`turn_ended`).
    pub(super) async fn steer_answered(
        &mut self,
        entry_id: &str,
        outcome: &Result<Steered>,
        done_tx: &mpsc::UnboundedSender<Done>,
    ) {
        self.steered(entry_id, outcome);
        if self.steers_in_flight.is_empty()
            && let Some(done) = self.held_done.take()
        {
            self.on_turn_done(done, done_tx).await;
        }
    }

    /// A message the agent took is the running turn's, sent; one it left for later goes next, as an answer to a card does
    /// either way; any other stays queued, unless the user took it back meanwhile.
    pub(super) fn steered(&mut self, entry_id: &str, outcome: &Result<Steered>) {
        let Some(steer) = self.steers_in_flight.remove(entry_id) else { return };
        self.mark_steering(entry_id, false);
        if let Err(error) = outcome {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't steer; the message waits");
        }
        let how = steer_outcome(outcome);
        let answer = self.is_answer(entry_id);
        analytics::message_steered(&self.hub, &self.cfg.backend, how, answer);
        // A Stop meanwhile dropped it from the queue (and marked it cancelled).
        let Some(at) = self.queued_at(entry_id) else { return };
        if how != Steer::Joined {
            if steer.taken_back {
                self.unqueue(entry_id);
                return;
            }
            if how == Steer::Next || answer {
                self.move_first(at);
            }
            // Once that turn has ended (`turn_ended`; not where the agent goes on by itself), its own starts right away.
            if self.held_done.is_none() || self.agent_turn.is_some() {
                let why = if how == Steer::Next { AnswerWait::Next } else { AnswerWait::Failed };
                self.answer_waits(entry_id, why);
            }
            return;
        }
        let Some(item) = self.queue.remove(at) else { return };
        let Queued::User { text, .. } = &item else { return };
        let text = text.clone();
        self.unheard.push(item);
        // The host's copy, never `removed`, also brings it back to a client that took it back meanwhile.
        if let Some(mut e) = self.hub.store.entry(entry_id) {
            e.data["status"] = json!(RequestStatus::Sent);
            self.hub.set_entry_turn(entry_id, self.turn, &e.data);
            self.answer_heard(&e);
            // What the user wrote to a thread is in its task's next report, as when it starts a turn (what its chat
            // passed on is not theirs).
            if self.cfg.is_thread() && crate::chat::work::users_words(&e.data) {
                let words = crate::chat::work::written(&e.data);
                crate::chat::work::heard(&self.hub, &self.cfg, &[words]);
            }
        }
        self.mark_held(std::slice::from_ref(&entry_id.to_owned()));
        self.record_joined_input(entry_id, &text);
    }

    /// The agent cancelled its turn on its own before a word on what joined it (`unheard`): those messages go first in
    /// line again, waiting as before, and what the user wrote to a thread is its task's again once their turn comes.
    pub(super) fn requeue_unheard(&mut self) {
        let unheard = std::mem::take(&mut self.unheard);
        let mut words = Vec::new();
        for item in &unheard {
            let Queued::User { entry_id, .. } = item else { continue };
            let Some(mut e) = self.hub.store.entry(entry_id) else { continue };
            e.data["status"] = json!(RequestStatus::Queued);
            self.hub.set_entry(entry_id, &e.data);
            // What `steered` passed on to the task as heard, which their turn passes on again.
            if self.cfg.is_thread() && crate::chat::work::users_words(&e.data) {
                words.push(e.data["text"].as_str().unwrap_or_default().to_owned());
            }
        }
        for item in unheard.into_iter().rev() {
            if let Queued::User { entry_id, text, .. } = &item {
                self.relay_left(entry_id, text);
            }
            self.put_first(item);
        }
        self.renumber_waiting();
        if !words.is_empty() {
            crate::chat::work::unhear(&self.hub, &self.cfg, &words);
        }
    }

    /// A user input delivered inside this turn belongs in its reply, memory and fallback context.
    pub(super) fn record_joined_input(&mut self, entry_id: &str, text: &str) {
        self.joined = true;
        self.turn_entries.push(entry_id.to_owned());
        if let Some(turn_text) = &mut self.turn_text {
            turn_text.push_str("\n\n");
            turn_text.push_str(text);
        }
        self.relay_joined(entry_id, text);
        // `send --wait` learns a started message's turn from the bot's next event, and a status and activity that stay
        // the same send none.
        self.hub.emit_bot(&self.cfg.id);
    }

    /// `unqueue`: the message never goes out, the chat no longer shows it, and its files leave the bot's folder.
    pub(super) fn unqueue(&mut self, entry_id: &str) {
        // Already with the agent, which may take it: `steered` decides.
        if let Some(steer) = self.steers_in_flight.get_mut(entry_id) {
            steer.taken_back = true;
            return;
        }
        if let Some(data) = self.take_out(entry_id, false) {
            self.delete_uploads(&data);
        }
    }

    /// Takes the queued message out: it never goes out and the chat no longer shows it; a card it answered asks again.
    /// Its saved `data`.
    pub(super) fn take_out(&mut self, entry_id: &str, recalled: bool) -> Option<Value> {
        let at = self.queued_at(entry_id)?;
        self.queue.remove(at);
        let mut e = self.hub.store.entry(entry_id)?;
        e.data["status"] = json!(RequestStatus::Cancelled);
        e.data["removed"] = true.into();
        if recalled {
            // When its files may go, unless a message sent again names them (`recall::sweep`).
            e.data["recalled"] = crate::store::now_ms().into();
        }
        self.hub.set_entry(entry_id, &e.data);
        if self.cfg.is_thread() {
            crate::chat::work::taken_out(&self.hub, &self.cfg, |id| id == entry_id);
        }
        self.answer_taken_back(&e);
        // The roster previews the chat's newest message.
        self.hub.emit_bot(&self.cfg.id);
        Some(e.data)
    }

    /// Stop drops a message that waits: it never goes out, and a card it answered expires. The answer that went with a
    /// task when it gave its thread up was cancelled then (`work::thread::answers_left`): its card stays answered.
    pub(super) fn cancel_waiting(&self, mut e: Entry) {
        if e.data["status"] == json!(RequestStatus::Cancelled) {
            return;
        }
        e.data["status"] = json!(RequestStatus::Cancelled);
        self.hub.set_entry(&e.id, &e.data);
        // Taken back while the agent still had to say whether it takes it: that can't take it out any more.
        if self.cfg.is_thread() && self.steers_in_flight.get(&e.id).is_some_and(|steer| steer.taken_back) {
            crate::chat::work::taken_out(&self.hub, &self.cfg, |id| id == e.id);
        }
        decision::unanswered(&self.hub, &e, Expiry::Stopped);
    }

    /// The user's messages still queued in the bot's own chat, written again as its newest entries (the old copies
    /// removed), so they read below what was just added there: the *New session* divider.
    pub(super) fn requeue_below(&mut self) {
        let main = Lane::main(&self.cfg.id);
        for queued in &mut self.queue {
            let Queued::User { lane, entry_id, .. } = queued else { continue };
            // With the agent, which may take it: `steered` finds it by this id.
            if self.steers_in_flight.contains_key(entry_id.as_str()) {
                continue;
            }
            let Some(old) = self.hub.store.entry(entry_id).filter(|_| *lane == main) else { continue };
            let mut data = old.data.clone();
            // The clients' optimistic copy already gave way to the old entry.
            if let Some(fields) = data.as_object_mut() {
                fields.remove("clientNonce");
            }
            let Some(moved) = self.hub.add_entry(lane, EntryKind::User, old.turn, &data) else { continue };
            let mut gone = old.data;
            // No longer waiting: the copy below is (a host restart hands on what still reads queued).
            gone["status"] = json!(RequestStatus::Cancelled);
            gone["removed"] = true.into();
            self.hub.set_entry(entry_id, &gone);
            *entry_id = moved.id;
        }
    }

    /// Deletes the files of a message (its saved `data`) that never went out.
    fn delete_uploads(&self, data: &Value) {
        let ids: Vec<String> = data["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["id"].as_str().map(str::to_owned))
            .collect();
        if ids.is_empty() {
            return;
        }
        let (root, bot) = (uploads::root(&self.cfg), self.cfg.id.clone());
        tokio::task::spawn_blocking(move || {
            for id in ids {
                if let Err(error) = uploads::remove(&root, &id) {
                    tracing::warn!(%bot, error = format!("{error:#}"), "couldn't delete a removed message's file");
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agents_answer_says_what_became_of_the_message() {
        assert_eq!(steer_outcome(&Ok(Steered::Joined)), Steer::Joined);
        assert_eq!(steer_outcome(&Ok(Steered::Next)), Steer::Next);
        assert_eq!(steer_outcome(&Ok(Steered::Other("somethingNew".into()))), Steer::Failed);
        assert_eq!(steer_outcome(&Err(anyhow!("gone"))), Steer::Failed);
        assert_eq!(json!(Steer::MovedUp), "moved_up", "as the event reports it");
    }
}
