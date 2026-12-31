//! Choice cards belong to the actor, so a click, typed answer, cancellation and turn end cannot answer twice. Two
//! kinds: `request_decision`'s card, which no call waits on (`open_card`: the choice becomes the asker's next message,
//! docs/architecture/conversation-runtime.md), and the agent's own question (`elicitations`), whose protocol request
//! waits on its card (`asked`) until it is answered or its turn ends.

use super::Actor;
use super::held::Held;
use crate::analytics::{self, Event};
use crate::chat::decision::{self, Asker, Expiry, Via};
use crate::chat::work::external::StartedBy;
use crate::chat::work::{self, SettleWhy};
use crate::chat::{replies, rounds};
use crate::hub::{BotStatus, Hub};
use crate::remote::push::{self, AlertKind, AlertSource, Words};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Result, anyhow, ensure};
use codync_agent::acp;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

/// The agent's own question, waiting on its card.
pub(super) struct Asked {
    reply: oneshot::Sender<Result<Value>>,
}

/// Who answered `request_decision`'s open card.
#[derive(Clone, Copy)]
pub(super) enum Picked<'a> {
    /// The user, with a press.
    User,
    /// An outside app (its choice is marked as its own, never the user's words).
    App(&'a StartedBy),
}

/// `request_decision`'s card, open until the user answers it.
pub(super) struct OpenCard {
    pub(super) id: String,
    /// The turn that asked it (its runtime's `started_at`): it asks one question.
    asked_in: i64,
}

impl Actor {
    /// `request_decision`: its card in the running turn's chat, open until the user answers; the card's id.
    pub(super) fn ask(&mut self, data: Value, started_at: i64) -> Result<String> {
        self.expire_abandoned_decisions();
        let running = self.hub.runtime(&self.cfg.id).started_at == Some(started_at);
        if running && self.can_ask_on_page() {
            self.close_seg();
            let card = rounds::put_up(&self.hub, &self.cfg.id, data, started_at)?;
            self.tell_of_card(&card, Asker::Tool);
            return Ok(card.id);
        }
        ensure!(
            running && self.can_ask(),
            "request_decision works only in the current turn of your own chat, or of a page you take part in"
        );
        let asked_here = self.open_card.as_ref().is_some_and(|card| card.asked_in == started_at);
        ensure!(
            self.asked.is_empty() && !asked_here,
            "a decision is already waiting: ask one question at a time; its answer comes as a message"
        );
        let card = self.post_decision(data, Asker::Tool).ok_or_else(|| anyhow!("couldn't save the card"))?;
        self.open_card = Some(OpenCard { id: card.id.clone(), asked_in: started_at });
        Ok(card.id)
    }

    /// Whether the running turn may put a choice card in front of the user: one of the bot's own chat (a task's
    /// included), not stopped and not started by the host. Room turns, routines and bot requests ask in a message.
    pub(super) fn can_ask(&self) -> bool {
        self.turn.is_some()
            && !self.stop_requested
            && self.in_own_chat()
            && self.host_turn.is_none()
            && (self.lane.chat == self.cfg.id || (self.active_workflow.is_some() && self.lane.workflow_log()))
    }

    /// Whether the running turn is a side's on a page, whose card is on that page (`rounds::cards`).
    fn can_ask_on_page(&self) -> bool {
        self.turn.is_some() && !self.stop_requested && self.shared_page().is_some()
    }

    /// The call that put card `id` up was gone before it heard so: the card comes down again.
    pub(super) fn take_card_down(&mut self, id: &str) {
        if self.open_card.as_ref().is_some_and(|card| card.id == id) {
            self.expire_open_card(Expiry::Cancelled);
        } else {
            rounds::take_down(&self.hub, id);
        }
    }

    /// Shows a card, telling the user it needs them. A card that was open goes: one card waits at a time.
    pub(super) fn post_decision(&mut self, data: Value, asker: Asker) -> Option<Entry> {
        self.expire_open_card(Expiry::AskedAgain);
        self.close_seg();
        // In the bot's chat a thread's card takes a press alone: what the user types there is for the bot. A message in
        // the thread itself answers it (`try_decision_message`).
        let mut data = if self.cfg.cards_in_chat() { decision::pressed_only(data) } else { data };
        // Whether it outlives the host (`decision::outlives_host`).
        data["asker"] = json!(asker);
        let card = self.add_for_user(EntryKind::Notice, data)?;
        self.needs_answer(card.data["question"].as_str().unwrap_or_default());
        self.tell_of_card(&card, asker);
        Some(card)
    }

    /// `card`, just put up, needs the user.
    fn tell_of_card(&self, card: &Entry, asker: Asker) {
        let question = card.data["question"].as_str().unwrap_or_default();
        // Tapping it opens where the card is: the thread the user started, else its bot's chat. A page's card is there
        // too.
        let on_page = decision::is_on_page(card);
        let bot = on_page.then(|| self.hub.store.bot(self.cfg.owner()).ok().flatten()).flatten();
        let chat = bot.map_or_else(|| self.alert_target(self.chat_of(card)), |row| row.config);
        if card.data["quietBrowserRequest"] != true {
            push::notify(
                &self.hub,
                &chat,
                None,
                Words::Theirs(&chat.name),
                Words::Theirs(&acp::truncate(question, 120)),
                AlertKind::NeedsInput,
                AlertSource::Card,
                None,
            );
        }
        analytics::capture(
            &self.hub,
            Event::DecisionAsked,
            Map::from_iter([
                ("options".into(), decision::choices(card).len().into()),
                ("asker".into(), json!(asker)),
                ("chat".into(), self.cfg.chat_kind().into()),
            ]),
        );
    }

    /// The agent's own question on a card, its answer on `reply` (`elicitations`).
    pub(super) fn ask_agents_question(&mut self, data: Value, reply: oneshot::Sender<Result<Value>>) {
        match self.post_decision(data, Asker::Agent) {
            Some(card) => {
                self.asked.insert(card.id, Asked { reply });
            }
            None => {
                let _ = reply.send(Err(anyhow!("couldn't save the card")));
            }
        }
    }

    /// `request_decision`'s card the last actor (or host) left open is this one's again: a press answers it as the
    /// bot's next message. It belongs to no turn of this actor, so the next question replaces it.
    pub(super) fn reopen_card(&mut self) {
        let chat = work::mark(&self.hub.store, &self.cfg).map_or_else(|| self.cfg.id.clone(), |m| m.bot);
        let cards = self.hub.store.waiting_cards(&chat).unwrap_or_default();
        let open = cards.into_iter().rev().find(|card| {
            decision::is_card(card) && card.data["asker"] == "tool" && work::card_actor(card) == self.cfg.id
        });
        if let Some(card) = open {
            self.open_card = Some(OpenCard { id: card.id, asked_in: 0 });
        }
    }

    /// The user took back the answer to `card` before the agent had it (`answers`): the card waits again, as one from
    /// before this actor does. Between turns its chat reads as with any card left open.
    pub(super) fn open_again(&mut self, card: Entry) {
        if self.turn.is_some() {
            self.needs_answer(card.data["question"].as_str().unwrap_or_default());
        }
        self.open_card = Some(OpenCard { id: card.id, asked_in: 0 });
    }

    /// The agent's question, asked again after a host restart, waits on its card from before (`kept_cards`).
    pub(super) fn ask_again_on(&mut self, card: &Entry, reply: oneshot::Sender<Result<Value>>) {
        self.needs_answer(card.data["question"].as_str().unwrap_or_default());
        self.asked.insert(card.id.clone(), Asked { reply });
    }

    /// The chat needs the user: a card in it asks `question`.
    fn needs_answer(&self, question: &str) {
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.status = BotStatus::NeedsYou;
            r.activity = asks(question);
        });
    }

    /// The question of a card whose agent stopped waiting on it (it cancelled its request) expires.
    pub(super) fn expire_abandoned_decisions(&mut self) {
        let gone: Vec<_> = self.asked.iter().filter(|(_, a)| a.reply.is_closed()).map(|(id, _)| id.clone()).collect();
        if gone.is_empty() {
            return;
        }
        for id in gone {
            self.asked.remove(&id);
            decision::expire(&self.hub, &id);
            Expiry::Cancelled.capture(&self.hub);
        }
        self.continue_after_decision();
    }

    /// The agent's questions stop waiting (`why`): their cards expire, and their requests hear so.
    pub(super) fn expire_decisions(&mut self, why: Expiry) {
        self.expire_abandoned_decisions();
        for (id, asked) in std::mem::take(&mut self.asked) {
            decision::expire(&self.hub, &id);
            let _ = asked.reply.send(Err(anyhow!("the choice expired: {}", why.text())));
            why.capture(&self.hub);
        }
        self.continue_after_decision();
    }

    /// `request_decision`'s open card stops waiting (`why`), unanswered.
    pub(super) fn expire_open_card(&mut self, why: Expiry) {
        if let Some(open) = self.take_open_card() {
            decision::expire(&self.hub, &open.id);
            why.capture(&self.hub);
        }
    }

    /// The open card no longer waits: a chat that then waits on no one reads as working again, between turns as idle.
    fn take_open_card(&mut self) -> Option<OpenCard> {
        let open = self.open_card.take()?;
        self.no_longer_asks();
        self.continue_after_decision();
        Some(open)
    }

    /// A rewind took the open card away (`gone`: whether it took an entry): it no longer waits.
    pub(super) fn drop_open_card_if(&mut self, gone: impl Fn(&str) -> bool) {
        if self.open_card.as_ref().is_some_and(|card| gone(&card.id)) {
            self.take_open_card();
        }
    }

    /// A rewind of its bot's chat took back this thread's cards `ids` there: the open one, or an agent's question
    /// waiting on one, no longer waits (#847). A thread that rests on the question it asked hears that no answer comes
    /// and goes on without one: nothing else would move it. One whose turn still runs hears it at that turn's end
    /// (`end_task`), which would otherwise report the question.
    pub(super) async fn cards_taken_back(&mut self, ids: &[String]) {
        let gone = |id: &str| ids.iter().any(|taken| taken == id);
        let asked_in_vain = self.open_card.as_ref().is_some_and(|card| gone(&card.id));
        if asked_in_vain {
            self.take_open_card();
            Expiry::TakenBack.capture(&self.hub);
        }
        let asked: Vec<String> = self.asked.keys().filter(|id| gone(id)).cloned().collect();
        for id in asked {
            if let Some(asked) = self.asked.remove(&id) {
                let _ = asked.reply.send(Err(anyhow!("the choice expired: {}", Expiry::TakenBack.text())));
                Expiry::TakenBack.capture(&self.hub);
            }
        }
        self.continue_after_decision();
        if !asked_in_vain {
            return;
        }
        if self.turn.is_some() {
            self.asked_in_vain = true;
        } else if !self.held() && !self.awaits_background().await {
            work::settle(&self.hub, &self.cfg, SettleWhy::QuestionTakenBack);
        }
    }

    /// What the chat needs between turns once its turn ended (`goes_on`: why its task goes on): what that waits on,
    /// else a thread's open card's question. A bot's own chat reads idle between turns with its card open: every
    /// client takes `needsYou` there for a running turn (its composer queues and offers Stop), and the card itself is
    /// in the chat, its alert already sent.
    pub(super) fn needs_after(&self, goes_on: Option<&Held>) -> Option<String> {
        let thread = self.cfg.is_thread();
        goes_on
            .and_then(Held::needs)
            .or_else(|| self.open_question().filter(|_| thread).map(|question| asks(&question)))
    }

    /// The question the open card asks while it waits for the user's choice.
    pub(super) fn open_question(&self) -> Option<String> {
        let card = decision::pending_card(&self.hub.store, &self.open_card.as_ref()?.id).ok()?;
        Some(card.data["question"].as_str().unwrap_or_default().to_owned())
    }

    /// Between turns, a chat that no longer waits on the user reads idle again.
    fn no_longer_asks(&self) {
        if self.turn.is_none() && self.relay.held.is_none() {
            self.hub.set_runtime(&self.cfg.id, |r| {
                if r.status == BotStatus::NeedsYou {
                    r.status = BotStatus::Idle;
                    r.activity.clear();
                }
            });
        }
    }

    fn continue_after_decision(&self) {
        if self.asked.is_empty()
            && self.perms.is_empty()
            && self.network_cards.is_empty()
            && self.turn.is_some()
            && !self.stop_requested
        {
            self.hub.set_runtime(&self.cfg.id, |r| {
                if r.status == BotStatus::NeedsYou {
                    r.status = BotStatus::Working;
                    r.activity = "Continuing…".into();
                }
            });
        }
    }

    /// The answer to the agent's own question, acknowledged. It never queues `Cmd::Send`. `by`: the outside app that
    /// picked it.
    pub(super) fn decided(
        &mut self,
        id: &str,
        wanted: &str,
        typed: Option<&Entry>,
        by: Option<&StartedBy>,
    ) -> Result<Value> {
        self.expire_abandoned_decisions();
        let mut card = decision::pending_card(&self.hub.store, id)?;
        // A workflow's card uses the chat's turn number, independent of its step transcript.
        let this_turn = match card.data["workflowStepId"].as_str() {
            Some(step) => self.active_workflow.as_deref() == Some(step) && self.turn.is_some(),
            None => self.cfg.cards_in_chat() || self.turn == Some(card.turn),
        };
        if !self.asked.contains_key(id) || self.stop_requested || !this_turn {
            decision::expire(&self.hub, id);
            return Err(anyhow!("that card expired: no live call is waiting"));
        }
        let (choice, via) = decision::answer_card(&card, wanted, typed.is_some())
            .ok_or_else(|| anyhow!("no such option on that card"))?;
        let mut answer = json!({"choice": choice});
        if via == Via::Custom {
            answer["custom"] = true.into();
        }
        // Save one user entry in this same turn; typed input already has an entry, so update it instead.
        let mut data = typed.map_or_else(|| json!({"text": choice}), |e| e.data.clone());
        if data["from"].is_null() {
            data["from"] = "decision".into();
        }
        data["decisionId"] = id.into();
        data["decisionChoice"] = choice.clone().into();
        data["status"] = "sent".into();
        if let Some(by) = by {
            by.mark(&mut data, &choice);
        }
        let user = match typed {
            // A message typed in a thread joins the thread's running turn; its card is numbered with its bot's chat's.
            Some(e) => {
                let turn = if self.cfg.cards_in_chat() { self.turn } else { Some(card.turn) };
                self.hub.set_entry_turn(&e.id, turn, &data)
            }
            None => self.hub.add_entry(&Lane { chat: card.bot_id.clone() }, EntryKind::User, card.turn, &data),
        }
        .ok_or_else(|| anyhow!("couldn't save the user's choice"))?;
        let asked = self.asked.remove(id).ok_or_else(|| anyhow!("the card stopped waiting"))?;
        if asked.reply.send(Ok(answer.clone())).is_err() {
            decision::expire(&self.hub, id);
            data["status"] = "failed".into();
            self.hub.set_entry(&user.id, &data);
            analytics::capture(&self.hub, Event::DecisionFailed, Map::new());
            self.continue_after_decision();
            return Err(anyhow!("the call stopped waiting before receiving the choice"));
        }
        // The tool delivered the label even when the old client typed a number. Carry both without losing either.
        let input = match typed {
            Some(entry) if via == Via::Text => {
                format!("{}\n{}", entry.data["text"].as_str().unwrap_or_default(), selected(&choice))
            }
            _ => choice.clone(),
        };
        self.record_joined_input(&user.id, &input);
        decision::mark_answered(&mut card.data, &choice);
        let saved = self.hub.set_entry(id, &card.data);
        self.continue_after_decision();
        ensure!(saved.is_some(), "the choice was delivered but the card could not be saved; do not repeat the action");
        via.capture(&self.hub, self.cfg.chat_kind());
        Ok(answer)
    }

    /// The user's message in the chat or thread where a card waits answers it: an exact choice, its number, or else
    /// their own words, which the agent reads as it likes. Only a `/command` (and, on a call, speech that names no
    /// option) is an ordinary message that expires it; in a thread, what the host or an app writes leaves it open.
    /// The message also closes the open card (`close_open_card`), which may change the `text` it goes to the bot with.
    pub(super) fn try_decision_message(&mut self, lane: &Lane, entry_id: &str, text: &mut String) -> bool {
        self.expire_abandoned_decisions();
        if lane.chat != self.cfg.id {
            return false;
        }
        let Some(entry) = self.hub.store.entry(entry_id) else { return false };
        // Host notes and voice relays are not the user's typed answer; a host note leaves a card waiting. A thread
        // hears its bot and apps too: only the user's own message there touches its card.
        if entry.data["from"] == "host" || (self.cfg.is_thread() && !written_by_user(&entry)) {
            return false;
        }
        // It answered its card already: a press, or an answer that waited when the host restarted. It is no answer to
        // the card that is open now.
        if let Some(card) = decision::answered_card(&self.hub.store, &entry.data) {
            if entry.data["from"].is_null() {
                *text = self.answer_prompt(&card, &entry);
            }
            return false;
        }
        if let Some(prompt) = self.close_open_card(&entry) {
            *text = prompt;
        }
        if self.asked.len() != 1 {
            return false;
        }
        if entry.data["from"].is_string() {
            self.expire_decisions(Expiry::OtherMessage);
            return false;
        }
        let id = self.asked.keys().next().cloned().unwrap_or_default();
        let Some(card) = self.hub.store.entry(&id) else { return false };
        if typed_answer(&card, &entry).is_some() {
            let text = entry.data["text"].as_str().unwrap_or_default();
            match self.decided(&id, text, Some(&entry), None) {
                Ok(_) => return true,
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), "typed choice was not acknowledged");
                    // Never send it again after delivery or a failed handoff.
                    return self.hub.store.entry(entry_id).is_some_and(|e| e.data["from"] == "decision");
                }
            }
        }
        self.expire_decisions(Expiry::OtherMessage);
        false
    }

    /// The user's answer typed where kept question card `id` waited before its request came back went in the queue
    /// as an ordinary message (no call waited yet): it answers the question now, as `try_decision_message` would have.
    /// A message written before the card stays for the next turn it was queued for.
    pub(super) fn answer_queued_typed(&mut self, id: &str) {
        let Some(card) = self.hub.store.entry(id) else { return };
        let store = &self.hub.store;
        let at = self.queue.iter().position(|queued| {
            matches!(queued, super::Queued::User { lane, entry_id, .. } if lane.chat == self.cfg.id
                && store.entry(entry_id).is_some_and(|e| e.seq > card.seq && written_by_user(&e)
                    && typed_answer(&card, &e).is_some()))
        });
        let Some((at, queued)) = at.and_then(|at| Some((at, self.queue.remove(at)?))) else { return };
        let super::Queued::User { entry_id, .. } = &queued else { return };
        let Some(entry) = self.hub.store.entry(entry_id) else { return };
        let text = entry.data["text"].as_str().unwrap_or_default().to_owned();
        if let Err(error) = self.decided(id, &text, Some(&entry), None) {
            tracing::warn!(error = format!("{error:#}"), "typed choice for a kept question was not acknowledged");
            // Never sent again once delivered; otherwise it stays the ordinary message it was.
            if self.hub.store.entry(entry_id).is_none_or(|e| e.data["from"] != "decision") {
                self.queue.insert(at, queued);
            }
        }
    }

    /// A press on the open card (by `picked`): answered, and the choice goes to the asker as the user's next message,
    /// quoting it, into the turn it finds running or else as one of its own (`answers`): in the chat; to a thread, in
    /// its thread, recorded in its bot's chat too.
    pub(super) fn answer_open_card(&mut self, id: &str, wanted: &str, picked: Picked) -> Result<Value> {
        let card = decision::pending_card(&self.hub.store, id)?;
        let (choice, via) =
            decision::answer_card(&card, wanted, false).ok_or_else(|| anyhow!("no such option on that card"))?;
        self.take_open_card();
        let mut data = json!({"text": choice, "from": "decision", "decisionId": id, "decisionChoice": choice,
            "replyTo": self.quote_card(&card)});
        if let Picked::App(by) = picked {
            by.mark(&mut data, &choice);
        }
        if self.cfg.cards_in_chat() {
            // The thread hears it as its next message, unless its task ended first: then the card goes with it.
            if let Err(error) = work::tell_choice(&self.hub, &self.cfg, data.clone()) {
                decision::expire(&self.hub, id);
                Expiry::TaskEnded.capture(&self.hub);
                return Err(error);
            }
            self.answered_open(card.clone(), &choice, via)?;
            // What the user chose shows under the card in the chat.
            data["status"] = "sent".into();
            self.hub.add_entry(&Lane { chat: card.bot_id.clone() }, EntryKind::User, card.turn, &data);
        } else {
            self.answered_open(card, &choice, via)?;
            crate::chat::messages::post(&self.hub, &self.cfg, data)?;
        }
        Ok(json!({"choice": choice}))
    }

    /// The user's message while the open card waits closes it. When it's their answer (`message_answer`) the card is
    /// answered and the message quotes its question, or keeps the quote the user gave it and says which card it
    /// answers: the prompt it then goes to the bot with comes back. Anything else expires it.
    fn close_open_card(&mut self, entry: &Entry) -> Option<String> {
        let id = self.take_open_card()?.id;
        let card = decision::pending_card(&self.hub.store, &id).ok()?;
        let Some((choice, via)) = message_answer(&card, entry) else {
            decision::expire(&self.hub, &id);
            Expiry::OtherMessage.capture(&self.hub);
            return None;
        };
        let mut data = entry.data.clone();
        data["decisionId"] = id.into();
        data["decisionChoice"] = choice.clone().into();
        if data["replyTo"].is_null() {
            data["replyTo"] = self.quote_card(&card);
        }
        let entry = self.hub.set_entry(&entry.id, &data)?;
        if let Err(error) = self.answered_open(card.clone(), &choice, via) {
            tracing::warn!(error = format!("{error:#}"), "typed choice was not saved on its card");
        }
        Some(self.answer_prompt(&card, &entry))
    }

    fn answer_prompt(&self, card: &Entry, entry: &Entry) -> String {
        answer_prompt(&self.hub, &self.cfg, card, entry)
    }

    /// The open card's question, as the late answer's `replyTo`.
    fn quote_card(&self, card: &Entry) -> Value {
        replies::quote_of(&card.id, &self.cfg.id, card.data["question"].as_str().unwrap_or_default())
    }

    fn answered_open(&self, mut card: Entry, choice: &str, via: Via) -> Result<()> {
        decision::mark_answered(&mut card.data, choice);
        ensure!(self.hub.set_entry(&card.id, &card.data).is_some(), "couldn't save the card");
        via.capture(&self.hub, self.cfg.chat_kind());
        Ok(())
    }
}

/// What the agent of `cfg` hears of the user's message `entry`, saved as the answer to `card`.
pub(crate) fn answer_prompt(hub: &Hub, cfg: &BotConfig, card: &Entry, entry: &Entry) -> String {
    let mut prompt = crate::chat::prompt::of_entry(hub, cfg, entry);
    // The bot gets the option even when the user typed its number.
    let typed = entry.data["text"].as_str().unwrap_or_default();
    if let Some((choice, Via::Text)) = decision::answer_card(card, typed, true) {
        prompt = format!("{prompt}\n{}", selected(&choice));
    }
    if entry.data["replyTo"]["id"] != card.id.as_str() {
        prompt = format!("{prompt}\n{}", answers(card.data["question"].as_str().unwrap_or_default()));
    }
    prompt
}

/// The activity of a chat whose card asks `question`.
fn asks(question: &str) -> String {
    format!("Asks: {question}")
}

/// What a typed message answers on `card`: plain text naming an option or its number, or the user's own words.
/// Speech from a call may name an option, but only typed words are the user's own answer.
fn typed_answer(card: &Entry, entry: &Entry) -> Option<(String, Via)> {
    let plain = entry.data["attachments"].as_array().is_none_or(Vec::is_empty) && entry.data["replyTo"].is_null();
    let text = entry.data["text"].as_str().unwrap_or_default();
    decision::answer_card(card, text, true)
        .filter(|(_, via)| plain && (*via != Via::Custom || entry.data["call"].is_null()))
}

/// What the user's message answers on the open `request_decision` card: an option or its number, else, when the user
/// wrote it, the message itself as their own words (its files named when it has no text), for the agent to read.
/// A `/command` runs as its own message, and what a call, an app or the host passes on answers only with an option.
pub(crate) fn message_answer(card: &Entry, entry: &Entry) -> Option<(String, Via)> {
    if !written_by_user(entry) {
        return typed_answer(card, entry).filter(|_| entry.data["from"].is_null());
    }
    let text = entry.data["text"].as_str().unwrap_or_default().trim();
    if crate::market::slash_command(text).is_some() {
        return None;
    }
    if let Some(answer) = decision::answer_card(card, text, true) {
        return Some(answer);
    }
    let words = files(entry);
    (!words.is_empty()).then_some((words, Via::Custom))
}

/// Whether the user wrote `entry` in the chat themselves: not passed on by the host, a call or an app.
fn written_by_user(entry: &Entry) -> bool {
    entry.data["from"].is_null() && entry.data["call"].is_null() && work::external::app(&entry.data).is_none()
}

/// The names of the files a message carries, for a card it answers with no text.
fn files(entry: &Entry) -> String {
    let names = entry.data["attachments"].as_array().into_iter().flatten();
    names.filter_map(|a| a["name"].as_str()).collect::<Vec<_>>().join(", ")
}

/// Which card a message answers when it quotes something else: a `<decision_answer>`.
fn answers(question: &str) -> String {
    crate::prompt::Element::new(crate::prompt::Tag::DecisionAnswer)
        .ours("Answers your card:")
        .data(question)
        .to_string()
}

/// The option a typed answer picks on a card, after the answer: a `<decision_answer>`.
fn selected(choice: &str) -> String {
    crate::prompt::Element::new(crate::prompt::Tag::DecisionAnswer).ours("Selected:").data(choice).to_string()
}
