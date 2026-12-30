//! Choice cards are additive notice entries. Older clients display their text and can answer through normal send.
//! `request_decision` is asynchronous (docs/architecture/conversation-runtime.md): the call posts the card and returns
//! at once, and the user's choice reaches the asker later as a message of its own. The actor keeps the card open,
//! validates every answer and records it.

use crate::agent::bot::{Cmd, Handed, hand_over};
use crate::hub::Hub;
use crate::store::{Entry, Store};
use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt::Write;
use std::sync::Arc;
use std::time::Duration;

pub const TOOL: &str = "request_decision";
const MAX_OPTIONS: usize = 12;
/// The longest question a card asks, in characters.
pub(crate) const MAX_QUESTION: usize = 2000;

// interface-text-ok: the agent reads it
pub const INSTRUCTIONS: &str = "When the user should pick among a few ways forward, use request_decision(question, \
options, recommended?) instead of repeating the question in a message. The call puts the card up and returns at \
once; it never waits for the answer. The user's button, typed choice or own words come back later as their next \
message, quoting the question (their own words, not one of the options, say so). One card waits at a time. Go on \
with what doesn't depend on the choice, or end your turn. Do not ask again or choose the suggested option on the \
user's behalf.";

/// What the call returns: the card is up, and the choice comes later (`agent::bot::decisions`).
// interface-text-ok: the agent reads it
const ASKED: &str = "The card is up. When the user chooses, their choice comes to you as a message of its own, \
quoting this question. Don't ask it again or choose for them; go on with what doesn't depend on it, or end your \
turn.";

/// What a thread's call returns: its task waits for the choice if its turn ends first.
// interface-text-ok: the agent reads it
const ASKED_THREAD: &str = "The card is up in your chat. When the user chooses, their choice comes to you as a \
message of its own, quoting this question. Don't ask it again or choose for them; go on with what doesn't depend on \
it, or end your turn: your task waits for the choice and goes on with it.";

/// What a call on a page returns: whoever asked waits along, and the talk rests meanwhile.
// interface-text-ok: the agent reads it
const ASKED_ON_PAGE: &str = "The card is up here. When the user chooses, you get a turn here that \
says what they chose, and whoever asked you here waits for that. Don't ask it again or choose for them; go on with \
what doesn't depend on it, or end your turn.";

/// A choice card's lifecycle, stored lowercase in `data.status`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pending,
    Answered,
    Expired,
}

impl Status {
    /// A card's status from its data; `None` for a value this host doesn't know.
    pub fn of(data: &Value) -> Option<Self> {
        Self::deserialize(&data["status"]).ok()
    }
}

/// On a card that reads answered, why its answer waits for a turn of its own (an [`AnswerWait`]); absent once the asker
/// has it. The apps say so on the card, and never list an answer pressed there as a queued message.
pub const ANSWER_WAITS: &str = "answerWaits";

/// Why the answer to a `request_decision` card isn't with the agent yet, though a turn runs ([`ANSWER_WAITS`]; the `why`
/// of `decision_answer_waited`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerWait {
    /// The agent takes no message mid-turn.
    Agent,
    /// The running turn doesn't answer the user there (a compaction, a report, a room's turn), or it is being stopped.
    OtherTurn,
    /// The answer's level is stricter than the running turn's: an outside app picked it.
    Held,
    /// The agent left it for its next turn.
    Next,
    /// The agent refused it, or didn't say whether it took it.
    Failed,
    /// Nothing says why: the turn it came in ended and was never asked to take it (`mark_missed_answers`).
    Missed,
}

// interface-text-ok: what the agent reads of the tool
pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": "Ask the user to choose on a card in your own chat or, from a conversation of two, there and in your own chat. The call puts the card up and returns at once; the user's choice (or their own words instead) comes back later as their next message, quoting the question. Ask one question at a time; do not repeat it in a message, ask again or choose for them. Older clients can reply with the full option or its number.",
        "inputSchema": {"type": "object", "properties": {
            "question": {"type": "string", "minLength": 1, "maxLength": MAX_QUESTION},
            "options": {"type": "array", "minItems": 2, "maxItems": MAX_OPTIONS,
                "items": {"type": "string", "minLength": 1, "maxLength": 200}},
            "recommended": {"type": "string", "description": "Optional suggested option, exactly as written in options. Never selected automatically."}
        }, "required": ["question", "options"]},
        "annotations": {"readOnlyHint": false, "idempotentHint": false}
    })
}

fn card_data(args: &Value) -> Result<Value> {
    let question = args["question"].as_str().unwrap_or_default().trim();
    ensure!(
        !question.is_empty() && question.chars().count() <= MAX_QUESTION,
        "question must have 1 to {MAX_QUESTION} characters"
    );
    let raw = args["options"].as_array().ok_or_else(|| anyhow!("options must be an array of strings"))?;
    let choices = options(raw.iter().map(Value::as_str))?;
    let recommended = match args.get("recommended").filter(|v| !v.is_null()) {
        Some(value) => Some(
            choices
                .iter()
                .position(|c| Some(c.as_str()) == value.as_str())
                .ok_or_else(|| anyhow!("recommended must exactly name an option"))?,
        ),
        None => None,
    };
    Ok(card(question, &choices, recommended, Answers::OptionsOrOwnWords))
}

/// A card's options, checked: 2 to 12 different strings of 1 to 200 characters (`None`: not a string).
pub(crate) fn options<'a>(raw: impl ExactSizeIterator<Item = Option<&'a str>>) -> Result<Vec<String>> {
    ensure!((2..=MAX_OPTIONS).contains(&raw.len()), "options must hold 2 to {MAX_OPTIONS} different choices");
    let mut choices = Vec::new();
    for value in raw {
        let choice = value.ok_or_else(|| anyhow!("each option must be a string"))?.trim();
        ensure!(!choice.is_empty() && choice.chars().count() <= 200, "each option must have 1 to 200 characters");
        ensure!(
            !choices.iter().any(|old: &String| old.to_lowercase() == choice.to_lowercase()),
            "options must be different"
        );
        choices.push(choice.to_owned());
    }
    Ok(choices)
}

/// What answers a card besides a press on one of its options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answers {
    /// An option, its number, or the user's own words (`request_decision`; an agent's free-text question has no
    /// options, so only the user's words answer it).
    OptionsOrOwnWords,
    /// Only an option or its number: an agent's question whose answer must be one of them (`agent::elicitation`).
    OptionsOnly,
}

impl Answers {
    /// How a card's text tells a client without buttons to answer.
    fn hint(self, has_options: bool) -> &'static str {
        match (self, has_options) {
            (Self::OptionsOrOwnWords, true) => TYPED_HINT,
            (Self::OptionsOrOwnWords, false) => OWN_WORDS_HINT,
            (Self::OptionsOnly, _) => OPTIONS_HINT,
        }
    }

    /// What a card with `data` takes; a card without the field takes own words, as every card did before it.
    pub fn of(data: &Value) -> Self {
        if data["ownWords"] == false { Self::OptionsOnly } else { Self::OptionsOrOwnWords }
    }
}

/// A pending card's data: the question, its numbered options and the suggested one, and how to answer it in a
/// message, for clients that show only its text.
// interface-text-ok: every app since the card draws its question and choices, not this text
pub(crate) fn card(question: &str, choices: &[String], recommended: Option<usize>, answers: Answers) -> Value {
    let mut text = question.to_owned();
    for (i, choice) in choices.iter().enumerate() {
        let _ = write!(text, "\n{}. {choice}", i + 1);
    }
    if let Some(choice) = recommended.and_then(|i| choices.get(i)) {
        let _ = write!(text, "\n\nSuggested: {choice}");
    }
    text.push_str(answers.hint(!choices.is_empty()));
    let mut data = json!({"decision": true, "text": text, "question": question, "choices": choices,
        "recommended": recommended, "status": Status::Pending, "selected": Value::Null});
    if answers == Answers::OptionsOnly {
        data["ownWords"] = false.into();
    }
    data
}

/// How a card's text tells a client without buttons to answer it: options or own words, own words alone, options alone.
// interface-text-ok: every app since the card draws its question and choices, not this text
const TYPED_HINT: &str =
    "\n\nReply with the full option, its number or your own answer. Exact option text takes priority over a number.";
// interface-text-ok: every app since the card draws its question and choices, not this text
const OWN_WORDS_HINT: &str = "\n\nReply with your answer.";
// interface-text-ok: every app since the card draws its question and choices, not this text
const OPTIONS_HINT: &str = "\n\nReply with the full option or its number.";

/// A card's data for a card only a press answers (a thread's, in its bot's chat): its text doesn't ask for a typed
/// reply, which would go to the bot in the chat.
pub fn pressed_only(mut data: Value) -> Value {
    let text = data["text"].as_str().unwrap_or_default();
    if let Some(text) = [TYPED_HINT, OWN_WORDS_HINT, OPTIONS_HINT].iter().find_map(|hint| text.strip_suffix(hint)) {
        data["text"] = text.to_owned().into();
    }
    data
}

/// Whether a side of a conversation put `card` up on its page, or it is the copy of such a one (`chat::rounds`).
pub fn is_on_page(card: &Entry) -> bool {
    crate::chat::rounds::card_place(&card.data).is_some()
}

pub fn is_card(card: &Entry) -> bool {
    card.kind == "notice" && card.data["decision"] == true
}

/// Whether choice card `card` stays open across a host restart: `request_decision`'s (no call waits on it: its answer
/// is its asker's next message) and a plan's start, which the host answers alone. An agent's question waits on its
/// request, which the next host gets again only from an agent it takes over (`Kept::cards`).
pub fn outlives_host(card: &Entry) -> bool {
    is_card(card)
        && (card.data["asker"] == "tool" || !card.data["planStart"].is_null() || card.data["planOpen"].is_object())
}

/// `request_decision`'s cards thread `thread` of `bot` left open (in the bot's chat, or a plan thread's in its own),
/// when the thread's actor doesn't start with this host (its task was cut off or had ended): no one would take their
/// press, so they expire as every card did before these outlived the host.
pub fn expire_idle(hub: &Hub, bot: &str, thread: &str) {
    let in_chat = hub.store.open_cards(bot, thread).unwrap_or_default();
    let own = hub.store.waiting_cards(thread).unwrap_or_default();
    let asked = |card: &Entry| is_card(card) && card.data["asker"] == "tool" && card.data["status"] == "pending";
    for mut card in in_chat.into_iter().chain(own).filter(asked) {
        mark_expired(&mut card.data, Expiry::Restart.text());
        hub.set_entry(&card.id, &card.data);
        Expiry::Restart.capture(hub);
    }
}

/// The choice card `id` while a press or reply can still answer it.
pub fn pending_card(store: &Store, id: &str) -> Result<Entry> {
    let card = store.entry(id).filter(is_card).ok_or_else(|| anyhow!("unknown decision card"))?;
    ensure!(Status::of(&card.data) == Some(Status::Pending), "that card is already answered or expired");
    Ok(card)
}

/// The card the message `answer` answers, while it reads answered: that message is its answer.
pub fn answered_card(store: &Store, answer: &Value) -> Option<Entry> {
    let card = store.entry(answer["decisionId"].as_str()?).filter(is_card)?;
    (Status::of(&card.data) == Some(Status::Answered) && card.data["removed"] != true).then_some(card)
}

/// The answer to card `id` that still waits for its turn, in the chat of whoever asked (*Send now* on the card).
pub fn waiting_answer(store: &Store, id: &str) -> Option<Entry> {
    let card = store.entry(id).filter(is_card)?;
    let asker = crate::chat::work::card_actor(&card);
    store.answer_to(&asker, &card).filter(|answer| answer.data["status"] == "queued")
}

/// Says on the card of message `answer` why that answer waits, or (`None`) that it no longer does. What it said before.
pub fn answer_waits(hub: &Hub, answer: &Value, why: Option<AnswerWait>) -> Option<AnswerWait> {
    let mut card = answered_card(&hub.store, answer)?;
    let before = AnswerWait::deserialize(&card.data[ANSWER_WAITS]).ok();
    if before != why {
        set_answer_waits(&mut card.data, why);
        hub.set_entry(&card.id, &card.data);
    }
    before
}

/// Has a card's data say why its answer waits, or (`None`) that it doesn't.
pub fn set_answer_waits(data: &mut Value, why: Option<AnswerWait>) {
    let Some(fields) = data.as_object_mut() else { return };
    match why {
        Some(why) => fields.insert(ANSWER_WAITS.into(), json!(why)),
        None => fields.remove(ANSWER_WAITS),
    };
}

/// The asker never hears message `answer` (a Stop dropped it, no one is left to take it): its card expires (`why`),
/// rather than read answered.
pub fn unanswered(hub: &Hub, answer: &Entry, why: Expiry) {
    let Some(mut card) = without_answer(hub, answer) else { return };
    mark_expired(&mut card.data, why.text());
    hub.set_entry(&card.id, &card.data);
    why.capture(hub);
}

/// The user took message `answer` back before the asker had it: its card asks again, as it did before. That card.
pub fn ask_again(hub: &Hub, answer: &Entry) -> Option<Entry> {
    let mut card = without_answer(hub, answer)?;
    card.data["status"] = json!(Status::Pending);
    let card = hub.set_entry(&card.id, &card.data)?;
    crate::analytics::capture(hub, crate::analytics::Event::DecisionReopened, serde_json::Map::new());
    Some(card)
}

/// The card of message `answer` with that answer taken off, to be saved. What the user pressed for a thread also leaves
/// its bot's chat, where it shows under the card.
fn without_answer(hub: &Hub, answer: &Entry) -> Option<Entry> {
    let mut card = answered_card(&hub.store, &answer.data)?;
    if let Some(mut shown) = hub.store.answer_to(&card.bot_id, &card).filter(|shown| shown.id != answer.id) {
        shown.data["removed"] = true.into();
        hub.set_entry(&shown.id, &shown.data);
    }
    take_answer_off(&mut card.data);
    Some(card)
}

/// Takes the answer off a card's data, where it has one.
pub fn take_answer_off(data: &mut Value) {
    let line = answered_line(data["selected"].as_str().unwrap_or_default());
    if let Some(asked) = data["text"].as_str().and_then(|text| text.strip_suffix(&line)) {
        data["text"] = asked.to_owned().into();
    }
    data["selected"] = Value::Null;
    set_answer_waits(data, None);
}

pub fn choices(card: &Entry) -> Vec<String> {
    card.data["choices"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Exact text wins, including numeric labels. Only typed replies may also select a one-based position.
pub fn pick(choices: &[String], wanted: &str, numbered: bool) -> Option<String> {
    let wanted = wanted.trim();
    if let Some(choice) = choices.iter().find(|c| c.to_lowercase() == wanted.to_lowercase()) {
        return Some(choice.clone());
    }
    if numbered {
        let i = wanted.parse::<usize>().ok()?.checked_sub(1)?;
        return choices.get(i).cloned();
    }
    None
}

/// Who asked a card's question; the `asker` of `decision_asked`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Asker {
    /// The bot's `request_decision` tool call.
    Tool,
    /// The agent's own question, `elicitation/create` (`agent::elicitation`).
    Agent,
}

/// How the user answered a card; the `via` of `decision_answered` (never which option or the words).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// A press on an option.
    Button,
    /// A typed option or its number.
    Text,
    /// The user's own words, typed instead of an option.
    Custom,
}

impl Via {
    /// Records the answer, content-free; `chat`: where it was given (`BotConfig::chat_kind`: `chat` or `thread`).
    pub fn capture(self, hub: &Hub, chat: &str) {
        crate::analytics::capture(
            hub,
            crate::analytics::Event::DecisionAnswered,
            serde_json::Map::from_iter([("via".into(), json!(self)), ("chat".into(), chat.into())]),
        );
    }
}

/// A press must name an option. A typed reply may also give its number, or else is the user's own words where the
/// card takes them, unless it is empty or a `/command`, which runs as its own message.
fn answer(choices: &[String], answers: Answers, wanted: &str, typed: bool) -> Option<(String, Via)> {
    if let Some(choice) = pick(choices, wanted, typed) {
        return Some((choice, if typed { Via::Text } else { Via::Button }));
    }
    let own = wanted.trim();
    (typed && answers == Answers::OptionsOrOwnWords && !own.is_empty() && crate::market::slash_command(own).is_none())
        .then(|| (own.to_owned(), Via::Custom))
}

/// `answer` on `card`, with its options and what else it takes.
pub fn answer_card(card: &Entry, wanted: &str, typed: bool) -> Option<(String, Via)> {
    answer(&choices(card), Answers::of(&card.data), wanted, typed)
}

/// How long `request_decision` waits for its bot's actor to put the card up: only that actor's queue, well under the
/// 30 s chat-call budget in `mcp.rs`.
const POSTED: Duration = Duration::from_secs(10);

/// `request_decision`: posts the card in the running turn's own chat, or on its page, and returns at once (`{asked: true, note}`).
pub async fn ask(hub: &Arc<Hub>, bot: &str, args: &Value) -> Result<Value> {
    post_question(hub, bot, args, true).await
}

/// Only host code can mute a card's push. The card and its answer still follow the usual path.
pub(crate) async fn post_question(hub: &Arc<Hub>, bot: &str, args: &Value, notify: bool) -> Result<Value> {
    let cfg = hub.store.bot(bot)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?.config;
    ensure!(!cfg.is_group(), "request_decision works only in a bot's own chat");
    let rt = hub.runtime(&cfg.id);
    let page = crate::chat::team::conversation::at(hub, &cfg.id);
    let here = page.as_ref().map_or(cfg.id.as_str(), |page| page.id.as_str());
    ensure!(
        rt.lane.is_some_and(|lane| lane.chat == here || (page.is_none() && lane.workflow_log())),
        "request_decision works only in your own chat, or on a page you take part in"
    );
    let started_at = rt.started_at.ok_or_else(|| anyhow!("no running turn to ask from"))?;
    let mut data = card_data(args)?;
    if !notify {
        data["quietBrowserRequest"] = true.into();
    }
    let asked = |reply| Cmd::Ask { data, started_at, reply };
    let card = hand_over(hub, &cfg.id, Handed::Decision, POSTED, asked).await?;
    let note = if page.is_some() {
        ASKED_ON_PAGE
    } else if cfg.cards_in_chat() {
        ASKED_THREAD
    } else {
        ASKED
    };
    Ok(json!({"asked": true, "decisionId": card, "note": note}))
}

/// An API success means the actor took the answer: to the agent's waiting question, or as the asker's next message.
/// `by`: the outside app that picked it, whose choice is marked as its own (never the user's words).
pub async fn respond(
    hub: &Arc<Hub>,
    entry_id: &str,
    option: &str,
    by: Option<crate::chat::work::external::StartedBy>,
) -> Result<Value> {
    let card = pending_card(&hub.store, entry_id)?;
    // The host's own plan cards: no call waits on them.
    if crate::chat::work::plan::start::is_plan_card(&card) {
        return crate::chat::work::plan::start::answer(hub, &card, option);
    }
    if is_on_page(&card) {
        ensure!(by.is_none(), "only the user answers a card in a conversation");
        return crate::chat::rounds::choose(hub, card, option);
    }
    let owner = crate::chat::work::card_actor(&card);
    crate::chat::work::reopen_for_answer(hub, &card, option)?;
    let pressed = |reply| Cmd::Decision { entry_id: entry_id.to_owned(), choice: option.to_owned(), by, reply };
    let within = Duration::from_secs(10);
    let taken = hand_over(hub, &owner, Handed::Choice, within, pressed).await;
    if taken.as_ref().is_err_and(anyhow::Error::is::<crate::hub::ActorGone>) {
        let reason = serde_json::Map::from_iter([("reason".into(), "asker_gone".into())]);
        crate::analytics::capture(hub, crate::analytics::Event::DecisionFailed, reason);
    }
    taken
}

/// Why a choice card stopped waiting; the `reason` of `decision_expired` (never the question or its options).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Expiry {
    /// The agent cancelled its question.
    Cancelled,
    /// The user stopped the turn.
    Stopped,
    /// The turn ended with the card unanswered.
    TurnEnded,
    /// The user sent a message the card can't take as an answer: with files or a quote, a `/command`, or call speech
    /// that names no option.
    OtherMessage,
    /// The host restarted while the card waited.
    Restart,
    /// The bot asked a new question while an open card waited.
    AskedAgain,
    /// The thread's task ended or was stopped while its card waited.
    TaskEnded,
    /// A rewind of the bot's chat took back a thread's card that waited there.
    TakenBack,
}

impl Expiry {
    /// What the agent's waiting question is told.
    pub fn text(self) -> &'static str {
        match self {
            Self::Cancelled => "the call was cancelled",
            Self::Stopped => "the user stopped the turn",
            Self::TurnEnded => "the turn ended",
            Self::OtherMessage => "the user sent a different message",
            Self::Restart => "the host restarted",
            Self::AskedAgain => "the bot asked again",
            Self::TaskEnded => "its task ended",
            Self::TakenBack => "the user rewound the chat past it",
        }
    }

    /// Records the expiry, content-free.
    pub fn capture(self, hub: &Hub) {
        crate::analytics::capture(
            hub,
            crate::analytics::Event::DecisionExpired,
            serde_json::Map::from_iter([("reason".into(), json!(self))]),
        );
    }
}

pub fn expire(hub: &Hub, entry_id: &str) {
    let Some(mut card) = hub.store.entry(entry_id).filter(is_card) else { return };
    if Status::of(&card.data) == Some(Status::Pending) {
        mark_expired(&mut card.data, "the bot moved on");
        hub.set_entry(entry_id, &card.data);
    }
}

/// Marks a card's data answered with `choice`, also in the text older clients show.
pub fn mark_answered(data: &mut Value, choice: &str) {
    data["status"] = json!(Status::Answered);
    data["selected"] = choice.into();
    append_text(data, &answered_line(choice));
}

/// The line an answer adds to its card's text.
fn answered_line(choice: &str) -> String {
    format!("\n\nAnswered: {choice}")
}

/// Marks a card's data expired, saying why in the text older clients show.
// interface-text-ok: every app since the card says how it ended in its own words, not in this text
pub fn mark_expired(data: &mut Value, why: &str) {
    data["status"] = json!(Status::Expired);
    append_text(data, &format!("\n\nNo answer — {why}."));
}

// interface-text-ok: every app since the card says how it ended in its own words, not in this text
fn append_text(data: &mut Value, line: &str) {
    let text = data["text"].as_str().unwrap_or_default();
    data["text"] = format!("{text}{line}").into();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_clients_get_notice_text_without_retyping_permission_options() {
        let card = card_data(&json!({"question":"Ship?","options":["Ship","Wait"],"recommended":"Wait"})).unwrap();
        assert_eq!(card["choices"], json!(["Ship", "Wait"]));
        assert!(card.get("options").is_none(), "old phone decoders expect object options");
        assert_eq!(card["recommended"], 1);
        assert!(card["text"].as_str().unwrap().contains("2. Wait"));
        assert_eq!(card["status"], "pending", "the wire value stays lowercase");
    }

    #[test]
    fn numeric_labels_win_and_invalid_numbers_never_choose() {
        let choices = vec!["2".into(), "4".into()];
        assert_eq!(pick(&choices, "2", true), Some("2".into()));
        assert_eq!(pick(&choices, "4", false), Some("4".into()));
        assert_eq!(pick(&choices, "1", true), Some("2".into()));
        for value in ["0", "3", "-1", "", "a"] {
            assert_eq!(pick(&choices, value, true), None);
        }
        assert_eq!(pick(&choices, "1", false), None, "button API accepts labels only");
    }

    #[test]
    fn typed_choices_do_not_guess_partial_text() {
        let choices = vec!["Ship now".into(), "Ship later".into()];
        assert_eq!(pick(&choices, "ship", true), None);
        assert_eq!(pick(&choices, "SHIP NOW", true), Some("Ship now".into()));
        assert_eq!(pick(&choices, "2", true), Some("Ship later".into()));
    }

    #[test]
    fn typed_words_that_name_no_option_are_the_users_own_answer() {
        let choices = vec!["Left".into(), "Right".into()];
        let any = Answers::OptionsOrOwnWords;
        assert_eq!(answer(&choices, any, "Right", false), Some(("Right".into(), Via::Button)));
        assert_eq!(answer(&choices, any, "2", true), Some(("Right".into(), Via::Text)));
        assert_eq!(answer(&choices, any, " Neither, go up ", true), Some(("Neither, go up".into(), Via::Custom)));
        assert_eq!(answer(&choices, any, "Neither", false), None, "a press must name an option");
        for value in ["", "  ", "/pdf merge these", "/compact"] {
            assert_eq!(answer(&choices, any, value, true), None, "{value:?} runs as its own message");
        }
    }

    #[test]
    fn a_card_that_takes_only_its_options_leaves_other_words_to_the_chat() {
        let choices = vec!["Left".into(), "Right".into()];
        let only = Answers::OptionsOnly;
        assert_eq!(answer(&choices, only, "left", true), Some(("Left".into(), Via::Text)));
        assert_eq!(answer(&choices, only, "2", true), Some(("Right".into(), Via::Text)));
        assert_eq!(answer(&choices, only, "Neither, go up", true), None, "own words are an ordinary message");
        let data = card("Which way?", &choices, None, only);
        assert_eq!(data["ownWords"], false);
        assert!(data["text"].as_str().unwrap().ends_with(OPTIONS_HINT));
        assert!(!pressed_only(data)["text"].as_str().unwrap().contains("Reply"));
    }

    #[test]
    fn a_card_without_options_is_answered_in_the_users_own_words() {
        let data = card("What should the release be called?", &[], None, Answers::OptionsOrOwnWords);
        assert_eq!(data["choices"], json!([]));
        assert!(data.get("ownWords").is_none(), "clients and older hosts read a missing field as own words");
        assert!(data["text"].as_str().unwrap().ends_with(OWN_WORDS_HINT));
        let any = Answers::OptionsOrOwnWords;
        assert_eq!(answer(&[], any, "1", true), Some(("1".into(), Via::Custom)), "a number names no option here");
        assert_eq!(answer(&[], any, "Aurora", true), Some(("Aurora".into(), Via::Custom)));
        assert_eq!(answer(&[], any, "Aurora", false), None, "there is nothing to press");
    }

    #[test]
    fn invalid_options_and_recommendations_are_not_silently_changed() {
        for options in [json!(["a"]), json!(["a", "A"]), json!(["a", 4, "b"]), json!(["a", "", "b"]), json!([])] {
            assert!(card_data(&json!({"question":"Q", "options":options})).is_err());
        }
        assert!(card_data(&json!({"question":"Q", "options":["a","b"],"recommended":"c"})).is_err());
        assert!(card_data(&json!({"question":"Q", "options":["a", "b".repeat(201)]})).is_err());
        let options: Vec<_> = (1..=12).map(|i| i.to_string()).collect();
        assert!(card_data(&json!({"question":"Q","options":options})).is_ok());
    }
}
