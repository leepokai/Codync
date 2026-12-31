//! Codync's own actions a bot asks for and the user allows on an approval card: starting a dev server, a team change,
//! a workflow's save, creation or run (`docs/architecture/agent-shim/stored-actions.md`). Each is a row
//! (`Store::insert_action`) holding everything its execution needs, so a card outlives the host that showed it: a press
//! after a restart still works, an approved action runs once, and the bridge (`codync-host mcp`) asks for the result
//! of a call whose answer broke off (`awaitAction`).

mod exec;

use crate::agent::bot::{Cmd, Handed, hand_over};
use crate::analytics::Refused;
use crate::chat::own_action::{self, Approved, MAX_CARD_DETAIL, OwnAction};
use crate::hub::Hub;
use crate::store::{ActionRow, ActionState, BotConfig, Entry, Move, now_ms};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

pub use exec::{Kind, is_request};

/// The host method the bridge asks for a call's result with.
pub const AWAIT: &str = "awaitAction";
/// What `awaitAction` answers for a call that made no action.
pub const NO_ACTION: &str = "no action has this call's key";
/// The payloads' format, raised when a kind's payload changes.
const VERSION: i64 = 1;
/// How long the bot's actor has to post the card.
const POSTED: Duration = Duration::from_secs(10);
/// How long an ended action is kept, for a bridge that asks after a restart.
const KEPT_MS: i64 = 24 * 60 * 60 * 1000;

const DENIED: &str = "the user didn't allow this change; nothing changed";
const TIMED_OUT: &str = "the user didn't answer the approval card in time; nothing changed";
const RESTARTED: &str = "the Codync host restarted and this call ended before the user answered; nothing changed";
const CANCELLED: &str = "the call stopped waiting before the user answered; nothing changed";
const TURN_ENDED: &str = "the turn ended before the user answered; nothing changed";
const INTERRUPTED: &str = "interrupted by a host restart; check before retrying";
const NO_ACCESS: &str = "the access level this was asked under couldn't be read, so it wasn't done";

/// The `Refused` categories an ended action's error can carry back (`Refused::category` is static).
const CATEGORIES: [&str; 7] = ["denied", "cancelled", "expired", "interrupted", "stale", "limit", "invalid"];

tokio::task_local! {
    /// The key the bridge gave the tool call being answered (`callId`).
    static CALL: Option<String>;
}

/// Runs `call` (a tool call through the API) with the key its bridge gave it, for an action it asks for.
pub async fn with_call<F: Future>(key: Option<String>, call: F) -> F::Output {
    CALL.scope(key, call).await
}

fn call_key() -> Option<String> {
    CALL.try_with(Clone::clone).ok().flatten()
}

/// Wakes whoever waits on an action when any changes.
#[derive(Default)]
pub struct Actions(Notify);

/// Whether a card shows first.
pub enum Gate<'a> {
    /// Unless `source`'s mode asks nothing (`Ceilings::own_action`).
    Own(OwnAction, &'a BotConfig),
    /// Whatever the mode (a canvas thread or a remote request).
    Always,
}

/// What a bot asks for.
pub struct Ask<'a> {
    pub kind: Kind,
    /// Everything its execution needs (`exec`).
    pub payload: Value,
    pub title: String,
    pub detail: String,
    pub gate: Gate<'a>,
    /// The call's whole budget, at most `APPROVAL_TIMEOUT` from its start.
    pub deadline: Instant,
}

/// `caller`'s turn asks for `ask`: done at once where the gate lets it, else on the user's Allow on a card in its chat.
/// What it did, or why not. A call asked again with its key (after a restart) waits on the row it made.
pub async fn ask(hub: &Arc<Hub>, caller: &str, ask: Ask<'_>) -> Result<Value> {
    let call = call_key();
    // Before the gate: ceilings are memory, so a host started since could find this mode asks nothing.
    if let Some(row) = call.as_deref().map(|call| hub.store.action_by_call(call)).transpose()?.flatten() {
        return wait(hub, &row).await;
    }
    if let Gate::Own(action, source) = ask.gate {
        let how = hub.ceilings.own_action(source);
        crate::analytics::own_action_approval(hub, action, how);
        if how == Approved::Mode {
            let notice = match action {
                OwnAction::Workflow => Some(crate::workflows::approval_notice(&ask.title, &ask.payload)?),
                OwnAction::DevServer | OwnAction::Team => None,
            };
            let result = exec::run(hub, ask.kind, &ask.payload, false).await?;
            if let Some(text) = notice.filter(|_| result["ok"] != false) {
                own_action::notice(hub, caller, &json!({"text": text}));
            }
            return Ok(result);
        }
    }
    let posted = post(hub, caller, call, ask)?;
    shown(hub, caller, posted).await
}

/// An action saved as pending, its card not up yet ([`shown`] puts it up and waits for it).
pub struct Posted {
    row: ActionRow,
    kind: Kind,
    title: String,
    detail: String,
}

/// Saves `caller`'s `ask` as a pending action (`call`: the call's key, when it has one), with no gate: what makes
/// the card ([`shown`]) can follow later, while the row already counts as waiting.
pub fn post(hub: &Hub, caller: &str, call: Option<String>, ask: Ask<'_>) -> Result<Posted> {
    if ask.detail.encode_utf16().count() > MAX_CARD_DETAIL {
        return Err(Refused::error(
            "too_long",
            format!(
                "this change is too long for its approval card to show in full (at most {MAX_CARD_DETAIL} characters): \
                 shorten the instructions or routines, or make it in smaller changes"
            ),
        ));
    }
    let now = now_ms();
    let left = ask.deadline.saturating_duration_since(Instant::now());
    let row = ActionRow {
        id: uuid::Uuid::new_v4().to_string(),
        bot: caller.to_owned(),
        call,
        kind: ask.kind.as_str().to_owned(),
        version: VERSION,
        payload: ask.payload,
        // Its word only: a restart never re-derives it.
        access: hub.ceilings.held(caller).access().word().to_owned(),
        state: ActionState::Pending,
        card: None,
        result: None,
        created: now,
        updated: now,
        deadline: now + i64::try_from(left.as_millis()).unwrap_or(i64::MAX),
    };
    hub.store.insert_action(&row)?;
    Ok(Posted { row, kind: ask.kind, title: ask.title, detail: ask.detail })
}

/// Puts up the card of a [`post`]ed action in `caller`'s chat and answers what it did once it ended.
pub async fn shown(hub: &Arc<Hub>, caller: &str, posted: Posted) -> Result<Value> {
    let Posted { row, kind, title, detail } = posted;
    // From here a call dropped (even before its card is up) takes its row with it.
    let mut abandoned = Abandoned { hub, row: Some(&row) };
    let (kind, action) = (kind.as_str(), row.id.clone());
    let posted = hand_over(hub, caller, Handed::Approval, POSTED, |reply| Cmd::ShowAction {
        kind,
        title,
        detail,
        action,
        reply,
    })
    .await;
    if let Err(e) = posted {
        let ended = ended_with(&e);
        let failed =
            Move { id: &row.id, from: ActionState::Pending, to: ActionState::Failed, result: Some(&ended), card: None };
        hub.move_action(&failed)?;
        return Err(e);
    }
    let answer = until_ended(hub, &row).await;
    abandoned.row = None;
    answer
}

/// Waits for `row` to end and answers what it did. A pending one past its deadline expires, and so does one whose
/// call stopped waiting (the agent cancelled it, or its MCP server gave up), unless the host is on its way out: then
/// the next host keeps it for a kept agent.
async fn wait(hub: &Hub, row: &ActionRow) -> Result<Value> {
    let mut abandoned = Abandoned { hub, row: Some(row) };
    let answer = until_ended(hub, row).await;
    abandoned.row = None;
    answer
}

async fn until_ended(hub: &Hub, row: &ActionRow) -> Result<Value> {
    loop {
        let changed = hub.actions.0.notified();
        tokio::pin!(changed);
        changed.as_mut().enable();
        let row = hub.store.action(&row.id)?.context("this action is gone")?;
        if row.state.ended() {
            return answer(&row);
        }
        if row.state == ActionState::Pending {
            let left = u64::try_from(row.deadline - now_ms()).unwrap_or(0);
            if left == 0 {
                expire(hub, &row, "denied", TIMED_OUT);
                continue;
            }
            let _ = tokio::time::timeout(Duration::from_millis(left), changed).await;
        } else {
            changed.await;
        }
    }
}

/// A call dropped while it waited on its card.
struct Abandoned<'a> {
    hub: &'a Hub,
    /// None once the call heard how it ended.
    row: Option<&'a ActionRow>,
}

impl Drop for Abandoned<'_> {
    fn drop(&mut self) {
        let Some(row) = self.row.filter(|_| !self.hub.is_stopping()) else { return };
        if let Ok(Some(row)) = self.hub.store.action(&row.id) {
            expire(self.hub, &row, "cancelled", CANCELLED);
        }
    }
}

/// `awaitAction`: what the call `call` of `bot` did, once its action ends; refused (`no_action`) when it made none,
/// so the bridge says the call may or may not have been done.
pub async fn await_call(hub: &Hub, bot: &str, call: &str) -> Result<Value> {
    let row = hub.store.action_by_call(call)?.filter(|row| row.bot == bot);
    let row = row.ok_or_else(|| Refused::error("no_action", NO_ACTION))?;
    wait(hub, &row).await
}

/// The user's press on `card`, an action's (`data.action`): Allow approves it and starts it, anything else denies it.
/// A card whose action ended already changes nothing.
pub fn press(hub: &Arc<Hub>, card: &Entry, option: Option<&str>) -> Result<()> {
    let id = card.data["action"].as_str().context("not an action's card")?;
    let row = hub.store.action(id)?.context("this approval is gone")?;
    let allowed = option == Some("allow");
    let mut data = card.data.clone();
    data["status"] = if option.is_some() { "answered" } else { "cancelled" }.into();
    data["selected"] = option.filter(|o| matches!(*o, "allow" | "deny")).into();
    let (to, result) =
        if allowed { (ActionState::Approved, None) } else { (ActionState::Denied, Some(error("denied", DENIED))) };
    let change = Move { id, from: ActionState::Pending, to, result: result.as_ref(), card: Some((&card.id, &data)) };
    if hub.move_action(&change)? {
        crate::analytics::stored_action(hub, &row.kind, if allowed { "approved" } else { "denied" }, false);
        // `card`, not the row's: the press may come before the actor linked it (`link_card`).
        let _ = hub.send_cmd(&row.bot, Cmd::CardSettled { entry_id: card.id.clone() });
        if allowed {
            tokio::spawn(execute(hub.clone(), row.id, false));
        }
    }
    Ok(())
}

/// Tells the asking actor its card no longer waits, for its status line.
fn settled(hub: &Hub, row: &ActionRow) {
    if let Some(card) = &row.card {
        let _ = hub.send_cmd(&row.bot, Cmd::CardSettled { entry_id: card.clone() });
    }
}

/// Runs an approved action once, and keeps what it did in its row.
async fn execute(hub: Arc<Hub>, id: String, restored: bool) {
    let Ok(Some(row)) = hub.store.action(&id) else { return };
    let start = Move { id: &id, from: ActionState::Approved, to: ActionState::Executing, result: None, card: None };
    if !hub.move_action(&start).unwrap_or(false) {
        return;
    }
    let done = match (kind_of(&row), readable(&row.access)) {
        (Some(kind), true) => exec::run(&hub, kind, &row.payload, true).await,
        (None, _) => Err(Refused::error("invalid", format!("this host can't do this {} action", row.kind))),
        (_, false) => Err(Refused::error("invalid", NO_ACCESS)),
    };
    finish(&hub, &row, &done, restored);
}

/// The kind of `row`, when this host can do it (its kind and payload format).
fn kind_of(row: &ActionRow) -> Option<Kind> {
    Kind::parse(&row.kind).filter(|_| row.version == VERSION)
}

/// Whether `access` is a level this host reads and lets a press go ahead under: unreadable, or Deny, isn't.
fn readable(access: &str) -> bool {
    serde_json::from_value::<codync_network::Access>(json!(access))
        .is_ok_and(|access| access != codync_network::Access::Deny)
}

/// An executing action ends with `done`.
fn finish(hub: &Hub, row: &ActionRow, done: &Result<Value>, restored: bool) {
    let (to, result, outcome) = match done {
        Ok(value) => (ActionState::Done, json!({"ok": value}), "done"),
        Err(e) => (ActionState::Failed, ended_with(e), "failed"),
    };
    let change = Move { id: &row.id, from: ActionState::Executing, to, result: Some(&result), card: None };
    if let Err(e) = hub.move_action(&change) {
        tracing::warn!(action = %row.id, error = format!("{e:#}"), "couldn't record what an action did");
    }
    crate::analytics::stored_action(hub, &row.kind, outcome, restored);
    // Nobody may wait on it any more, and nobody here ever does on a request from another computer: the chat says what
    // became of it.
    if let (true, Err(e)) = (restored || is_request(&row.kind), done) {
        notice(hub, row, &format!("{e:#}"));
    }
}

/// Links the card the bot's actor just posted to its action, while it still waits or once the user pressed that card
/// already (it shows before this runs); a row that ended before the card was up (its call dropped meanwhile) gets the
/// card closed instead, so no card waits on an ended action.
pub fn link_card(hub: &Hub, action: &str, card: &str) -> Result<()> {
    if hub.store.set_action_card(action, card)? {
        return Ok(());
    }
    // The user allowed it, yet its caller is about to hear it was refused: never, since a press links its card.
    let ran = |row: &ActionRow| matches!(row.state, ActionState::Approved | ActionState::Executing | ActionState::Done);
    if let Some(row) = hub.store.action(action)?.filter(ran) {
        crate::analytics::stored_action(hub, &row.kind, "allowed_unlinked", false);
    }
    close_card(hub, card, "expired");
    bail!("this approval ended before its card was up")
}

/// Shows `status` on an action's card that no longer waits.
fn close_card(hub: &Hub, card: &str, status: &str) {
    if let Some(entry) = hub.store.entry(card) {
        let mut data = entry.data;
        data["status"] = status.into();
        hub.set_entry(card, &data);
    }
}

/// A pending `row` expires with its card: `why`, the call's answer.
fn expire(hub: &Hub, row: &ActionRow, category: &str, why: &str) {
    close(hub, row, ActionState::Expired, "expired", &error(category, why));
}

/// A pending `row` ends `to` unanswered, its card showing `status`; `result`, the call's answer.
fn close(hub: &Hub, row: &ActionRow, to: ActionState, status: &str, result: &Value) {
    let card = row.card.as_deref().and_then(|id| hub.store.entry(id));
    let data = card.as_ref().map(|card| {
        let mut data = card.data.clone();
        data["status"] = status.into();
        data
    });
    let change = Move {
        id: &row.id,
        from: ActionState::Pending,
        to,
        result: Some(result),
        card: card.as_ref().zip(data.as_ref()).map(|(card, data)| (card.id.as_str(), data)),
    };
    match hub.move_action(&change) {
        Ok(true) => {
            crate::analytics::stored_action(hub, &row.kind, to.as_str(), false);
            // A card linked after `row` was read (`link_card` links only a pending row) is closed here.
            let now = card.is_none().then(|| hub.store.action(&row.id).ok().flatten()).flatten();
            let row = now.as_ref().filter(|now| now.card.is_some()).unwrap_or(row);
            if let (None, Some(late)) = (&card, &row.card) {
                close_card(hub, late, status);
            }
            settled(hub, row);
        }
        Ok(false) => {}
        Err(e) => tracing::warn!(action = %row.id, error = format!("{e:#}"), "couldn't expire an action"),
    }
}

/// `bot`'s turn ended (or its agent went with the host): its pending actions expire.
pub fn turn_ended(hub: &Hub, bot: &str, restarted: bool) {
    let why = if restarted { RESTARTED } else { TURN_ENDED };
    for row in pending_of(hub, bot) {
        expire(hub, &row, "expired", why);
    }
}

/// The user stopped `bot`'s turn: its pending actions are refused, their cards cancelled, as a press on Deny would.
pub fn turn_stopped(hub: &Hub, bot: &str) {
    for row in pending_of(hub, bot) {
        close(hub, &row, ActionState::Denied, "cancelled", &error("denied", DENIED));
    }
}

/// `bot`'s actions waiting on the user, but another computer's requests, which no turn of its asked for.
pub fn pending_of(hub: &Hub, bot: &str) -> Vec<ActionRow> {
    let pending = hub.store.actions_in(ActionState::Pending).unwrap_or_default();
    pending.into_iter().filter(|row| row.bot == bot && !is_request(&row.kind)).collect()
}

/// Takes back an action still waiting on its card (`why`: what its caller hears), as a press on Deny would.
pub fn withdraw(hub: &Hub, row: &ActionRow, why: &str) {
    close(hub, row, ActionState::Denied, "cancelled", &error("denied", why));
}

/// At host start, after the old host's cards closed (`Store::expire_pending`, which leaves actions' cards): a pending
/// action stays open while its agent is kept for this host to take over (the bridge waits for it), else expires. The
/// approved and executing ones the last host left are read now, before a press can move any, and run by
/// [`Resume::run`] once the bots' actors are up.
#[must_use]
pub fn restore(hub: &Arc<Hub>) -> Resume {
    if let Err(e) = hub.store.forget_actions(now_ms() - KEPT_MS) {
        tracing::warn!(error = format!("{e:#}"), "couldn't clear old actions");
    }
    let [pending, approved, executing] = [ActionState::Pending, ActionState::Approved, ActionState::Executing]
        .map(|state| hub.store.actions_in(state).unwrap_or_default());
    for row in pending {
        // A request from another computer waits for its day whatever the host does: no turn holds it.
        if crate::agent::shim::left_running(&hub.store, &row.bot) || is_request(&row.kind) {
            let hub = hub.clone();
            tokio::spawn(async move { wait(&hub, &row).await });
        } else {
            expire(hub, &row, "expired", RESTARTED);
        }
    }
    // A card the last host posted but stopped before linking (`link_card`) is linked to its action now, or closed when
    // the action no longer waits.
    for (card, action) in hub.store.open_action_cards().unwrap_or_default() {
        let _ = link_card(hub, &action, &card);
    }
    Resume { approved, executing }
}

/// The last host's approved and executing actions, as [`restore`] found them.
pub struct Resume {
    approved: Vec<ActionRow>,
    executing: Vec<ActionRow>,
}

impl Resume {
    /// An approved action runs; one that was executing is checked by its key, else fails.
    pub fn run(self, hub: &Arc<Hub>) {
        for row in self.approved {
            let hub = hub.clone();
            tokio::spawn(async move {
                if let Some(kind) = Kind::parse(&row.kind) {
                    exec::loaded(&hub, kind).await;
                }
                execute(hub, row.id, true).await;
            });
        }
        for row in self.executing {
            let hub = hub.clone();
            tokio::spawn(async move {
                let found = match kind_of(&row) {
                    Some(kind) => {
                        exec::loaded(&hub, kind).await;
                        exec::check(&hub, kind, &row.payload).await
                    }
                    None => None,
                };
                let done = found.unwrap_or_else(|| Err(Refused::error("interrupted", INTERRUPTED)));
                finish(&hub, &row, &done, true);
            });
        }
    }
}

impl Actions {
    pub(crate) fn changed(&self) {
        self.0.notify_waiters();
    }
}

fn error(category: &str, message: &str) -> Value {
    // interface-text-ok: what the asking call hears, its card shows how it ended in the apps' words
    json!({"error": message, "category": category})
}

fn ended_with(e: &anyhow::Error) -> Value {
    let category = e.downcast_ref::<Refused>().map(|r| r.category);
    json!({"error": format!("{e:#}"), "category": category})
}

/// What an ended action answers its call.
fn answer(row: &ActionRow) -> Result<Value> {
    let result = row.result.as_ref().ok_or_else(|| anyhow!("this action ended without a result"))?;
    if let Some(ok) = result.get("ok") {
        return Ok(ok.clone());
    }
    let message = result["error"].as_str().unwrap_or("this action failed").to_owned();
    Err(match CATEGORIES.iter().find(|c| result["category"] == **c) {
        Some(category) => Refused::error(category, message),
        None => anyhow!(message),
    })
}

/// A line where its card is (else in the asking bot's chat) about an action nobody waits on any more.
fn notice(hub: &Hub, row: &ActionRow, why: &str) {
    let card = row.card.as_deref().and_then(|id| hub.store.entry(id));
    let title = card.as_ref().and_then(|card| card.data["title"].as_str()).unwrap_or("An approved action");
    let chat = card.as_ref().map_or(row.bot.as_str(), |card| card.bot_id.as_str());
    let data = json!({"text": format!("{title}\n{why}"), "style": "error"});
    hub.add_entry(&crate::store::Lane::main(chat), crate::store::EntryKind::Notice, hub.store.max_turn(chat), &data);
}

/// `own_action::APPROVAL_TIMEOUT` from now: the deadline of a call that starts now.
pub fn deadline() -> Instant {
    Instant::now() + own_action::APPROVAL_TIMEOUT
}

#[cfg(test)]
mod tests;
