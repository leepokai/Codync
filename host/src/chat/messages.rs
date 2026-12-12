//! The user's messages in a chat: typed (`send`) or relayed from a voice call (`chat::calls`).

use crate::agent::bot::Cmd;
use crate::analytics;
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Result, anyhow};
use serde_json::Value;
use std::sync::Arc;

/// Posts `data` (the message's text and what it carries) as the user's newest message in `cfg`'s chat and hands it
/// on: to the bot's agent, or to a group's members.
pub fn post(hub: &Arc<Hub>, cfg: &BotConfig, data: Value) -> Result<Entry> {
    let e = save(hub, cfg, data)?;
    hand_on(hub, cfg, &e)?;
    Ok(e)
}

/// Whether `data` — a message in `cfg`'s chat — is the user's own `/side` question: answered by a throwaway agent,
/// not a turn of the bot's own, so it isn't queued behind one. Only the user's own typing in a bot's or group's
/// chat counts: what the host, a call or a card passes on (`from`) and a thread's messages (its brief, words that
/// reopen it) are never a command.
pub(crate) fn is_side(cfg: &BotConfig, data: &Value) -> bool {
    data["from"].is_null() && !cfg.is_thread() && data["text"].as_str().and_then(crate::chat::side::parse).is_some()
}

/// Whether `data` is the user's own `/plan` command in a bot's chat: it opens a plan thread, not a turn of the
/// bot's own. A group has none. What the host, a call or a card passes on (`from`) and a thread's messages are
/// never the command.
pub(crate) fn is_plan(cfg: &BotConfig, data: &Value) -> bool {
    data["from"].is_null()
        && !cfg.is_thread()
        && !cfg.is_group()
        && data["text"].as_str().and_then(crate::chat::work::plan::parse).is_some()
}

/// A draft that is only `/new`, the command that starts a new session when it is sent now. With words after it
/// (`/new fix the tests`) it is ordinary text; a thread and a group have no session to start.
pub(crate) fn is_new_session_text(text: &str) -> bool {
    text.trim() == "/new"
}

/// A bare `/new` starts a fresh session when it is sent now. A row held for later would only reach the agent as an
/// ordinary turn, so every path that writes or rewrites a scheduled row refuses it with this line.
pub(crate) const NEW_SESSION_SCHEDULE_REFUSAL: &str = "a /new command starts a new session now; it can't be scheduled";

/// The refusal, as a type, so a caller that reaches it through an actor can pass it on rather than flatten it into
/// a generic "not waiting" error.
#[derive(Debug)]
pub(crate) struct NewSessionScheduleRefusal;

impl std::fmt::Display for NewSessionScheduleRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(NEW_SESSION_SCHEDULE_REFUSAL)
    }
}

impl std::error::Error for NewSessionScheduleRefusal {}

/// Refuses `text` for a scheduled row of `cfg`'s chat: a bare `/new` is a session command, not a message to hold.
pub(crate) fn ensure_schedulable_text(cfg: &BotConfig, text: &str) -> Result<()> {
    if !cfg.is_thread() && !cfg.is_group() && is_new_session_text(text) {
        return Err(NewSessionScheduleRefusal.into());
    }
    Ok(())
}

/// [`post`]'s first half, `data` saved as the user's newest message in `cfg`'s chat: for a caller to whom a message
/// that was never saved differs from one that was saved and not taken.
pub fn save(hub: &Hub, cfg: &BotConfig, mut data: Value) -> Result<Entry> {
    if is_side(cfg, &data) {
        data["side"] = true.into();
    }
    // `/plan <topic>` opens a plan thread (`chat::work::plan`): like `/side`, never a turn of the bot's own.
    if is_plan(cfg, &data) {
        data["plan"] = true.into();
    }
    let aside = data["side"] == true || data["plan"] == true;
    // A group has no agent of its own to queue behind: its message is simply sent.
    data["status"] = (if cfg.is_group() || aside { "sent" } else { "queued" }).into();
    // An aside takes the turn the chat is on: a new one would read as the running turn to every client.
    let turn = if aside { hub.store.live_turn(&cfg.id) } else { hub.store.max_turn(&cfg.id) + 1 };
    let e = hub
        .add_entry(&Lane::main(&cfg.id), EntryKind::User, turn, &data)
        .ok_or_else(|| anyhow!("couldn't save the message"))?;
    // Before the turn starts, so its reply lands unread. Not a thread's: a message to one is posted under its box's
    // lock, which marking it seen takes (`work::mark_seen`); the app showing the thread marks it.
    if !cfg.is_thread()
        && let Err(error) = hub.mark_read(&cfg.id)
    {
        tracing::warn!(error = format!("{error:#}"), bot = %cfg.id, "couldn't mark bot read after send");
    }
    Ok(e)
}

/// [`post`]'s second half: the saved message `e` goes to the bot's agent, or to a group's members.
pub fn hand_on(hub: &Arc<Hub>, cfg: &BotConfig, e: &Entry) -> Result<()> {
    // A rewind hides the row without changing its status. Sending it would deliver words the user took back.
    if e.data["removed"] == true {
        return Ok(());
    }
    if e.data["side"] == true || e.data["plan"] == true {
        // `/side` is answered off to the side; `/plan` opens a plan thread. Neither is a turn of the bot's own.
        if e.data["side"] == true {
            crate::chat::side::handle(hub, cfg, e);
        } else {
            crate::chat::work::plan::handle_command(hub, cfg, e);
        }
        // A fired command is marked sent as its answer starts: no bot turn moves its row, and a later start does
        // not hand it on again (`scheduled_dispatched`, whose recovery runs through this same call).
        if e.data["status"] == "queued" {
            mark_sent(hub, e);
        }
        return Ok(());
    }
    report_skills(hub, cfg, e);
    let lane = Lane::main(&cfg.id);
    if cfg.is_group() {
        // Each member reads it in its room prompt (`chat::group`).
        crate::chat::group::start(hub, cfg, lane);
    } else {
        // `/skill …` reaches the agent as "read this skill first"; the chat keeps what was typed.
        let prompt = crate::chat::prompt::of_entry(hub, cfg, e);
        hub.send_cmd(&cfg.id, Cmd::Send { lane, entry_id: e.id.clone(), text: prompt })?;
    }
    Ok(())
}

/// At host start, before any actor runs or work is restored: the user's messages the last host left waiting, in the
/// order they were made. Read this early so a message this host posts and queues itself as it starts (a waiting
/// task's opening message) isn't handed on a second time by [`hand_on_queued`].
///
/// A schedule that fired before the last host stopped waits in its own outbox (`scheduledFired`), not in
/// `queued_at_start`; both lists are in delivery order, so they are merged and sorted here. Handing one list on and
/// then the other would deliver a later message before the earlier one it answers.
pub fn left_queued(hub: &Hub) -> Vec<Entry> {
    let mut waiting = hub.store.queued_at_start().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the queued messages");
        Vec::new()
    });
    match hub.store.scheduled_dispatched() {
        Ok(fired) => waiting.extend(fired),
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't read the fired schedules");
            crate::chat::schedule::count_deliver_failure(hub, "lookup");
        }
    }
    waiting.sort_by_key(|e| (e.turn, e.seq));
    waiting
}

/// At host start, once the bots' actors run: the messages [`left_queued`] read go to their bots again, oldest first,
/// each behind whatever its bot takes over or resumes. One with no chat to run in (its bot gone, a thread whose task
/// ended) is marked failed, as every queued message was before. A fired schedule goes through its own outbox path,
/// which leaves it held for the next start instead of failing it.
pub fn hand_on_queued(hub: &Arc<Hub>, queued: Vec<Entry>) {
    for e in queued {
        if e.data["scheduledFired"] == true {
            crate::chat::schedule::dispatch_one(hub, &e);
            continue;
        }
        let outcome = hand_on_again(hub, &e);
        if !matches!(outcome, analytics::QueuedRestore::Sent) {
            let mut data = e.data.clone();
            data["status"] = "failed".into();
            hub.set_entry(&e.id, &data);
        }
        analytics::queued_message_restored(hub, outcome);
    }
}

/// [`hand_on_queued`] for one message.
fn hand_on_again(hub: &Hub, e: &Entry) -> analytics::QueuedRestore {
    let Some(cfg) = hub.store.bot(&e.bot_id).ok().flatten().filter(|row| !row.deleted).map(|row| row.config) else {
        return analytics::QueuedRestore::NoBot;
    };
    if cfg.is_thread() && crate::chat::work::card_task(&hub.store, &cfg).is_none() {
        return analytics::QueuedRestore::TaskEnded;
    }
    let prompt = crate::chat::prompt::of_entry(hub, &cfg, e);
    let sent = hub.send_cmd(&cfg.id, Cmd::Send { lane: Lane::main(&cfg.id), entry_id: e.id.clone(), text: prompt });
    match sent {
        Ok(()) => analytics::QueuedRestore::Sent,
        Err(error) => {
            tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't hand on a queued message");
            analytics::QueuedRestore::NoBot
        }
    }
}

/// `skill_command_sent` for a user's message that names skills the bot (a group: any of its members) has on, or its
/// agent's own skills later in the text (a warning too when one's file is gone).
fn report_skills(hub: &Hub, cfg: &BotConfig, e: &Entry) {
    if e.data["from"] == "host" {
        return;
    }
    let text = e.data["text"].as_str().unwrap_or_default();
    let (enabled, agent) = if cfg.is_group() {
        (crate::chat::group::members_skills(hub, cfg), crate::agent::bot::NamedSkills::default())
    } else {
        (cfg.skills.clone(), crate::agent::bot::agent_skills(hub, cfg, text))
    };
    let skills = crate::market::Askable { enabled: &enabled, agent: &agent.found };
    let Some(asked) = crate::market::asked_skills(skills, &agent.gone, text, crate::market::Words::of(&e.data)) else {
        return;
    };
    if asked.agent_skills_missing > 0 {
        tracing::warn!(bot = %cfg.id, missing = asked.agent_skills_missing, "the agent's skill files are gone; sent as text");
    }
    analytics::skill_command_sent(hub, asked);
}

/// The fired aside `e` stops waiting: the current queued row is marked `sent`, as a `/side` typed now is. Fields
/// written since the flip, including a reaction, stay. A row that is no longer queued is left as it is.
fn mark_sent(hub: &Hub, e: &Entry) {
    if let Err(error) = hub.edit_entry(&e.id, |cur| {
        if cur.data["status"] != "queued" {
            return Ok(false);
        }
        cur.data["status"] = "sent".into();
        Ok(true)
    }) {
        tracing::warn!(error = format!("{error:#}"), entry = %e.id, "couldn't mark a delivered aside as sent");
    }
}

/// A message's new text (`updateScheduled`): what the user pasted stays marked only while it is still part of
/// the message.
pub fn set_text(data: &mut Value, text: &str) {
    data["text"] = text.into();
    merge_pasted(data, &[]);
}

/// The pasted blocks still inside `data`'s text, in a stable order so two lists compare equal.
fn pasted_marks(data: &Value) -> Vec<String> {
    let text = data["text"].as_str().unwrap_or("");
    let mut marks: Vec<String> = data["pasted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|block| !block.is_empty() && text.contains(block))
        .map(str::to_owned)
        .collect();
    marks.sort();
    marks.dedup();
    marks
}

/// Unions `incoming` onto the pasted marks `data` already has. An edit sheet sends only the blocks pasted
/// in that sheet, so this must not replace the stored list with that delta. Marks the current text no
/// longer contains are dropped, which is what keeps a copied sentence from being read as the user's own.
pub fn merge_pasted(data: &mut Value, incoming: &[&str]) {
    let text = data["text"].as_str().unwrap_or("").to_owned();
    let mut kept: Vec<String> = data["pasted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|block| !block.is_empty() && text.contains(block))
        .map(str::to_owned)
        .collect();
    for raw in incoming {
        let block = raw.trim();
        if block.is_empty() || !text.contains(block) || kept.iter().any(|have| have == block) {
            continue;
        }
        kept.push(block.to_owned());
    }
    if kept.is_empty() {
        if let Some(object) = data.as_object_mut() {
            object.remove("pasted");
        }
    } else {
        data["pasted"] = kept.into_iter().map(Into::into).collect::<Vec<Value>>().into();
    }
}

/// A later `scheduleSend` for a nonce that already has a row. The same words are that row, so a doubled
/// press is not a second message. Words the user changed after the answer was lost are written onto the
/// row while it is still scheduled, so the sheet cannot close over the first draft. A row that already
/// fired is not rewritten.
pub fn reconcile_nonce_schedule(
    hub: &Hub,
    cfg: &BotConfig,
    existing: Entry,
    data: &Value,
    not_before_ms: i64,
    expected_rev: Option<i64>,
) -> Result<Entry> {
    let text = data["text"].as_str().unwrap_or_default();
    // A retry whose draft was corrected after the answer was lost can rewrite the row's text: the correction must
    // pass the same session-command rule as the first save.
    ensure_schedulable_text(cfg, text)?;
    let mut requested = data.clone();
    requested["text"] = text.into();
    let same = existing.data["text"].as_str() == Some(text)
        && existing.data["notBefore"].as_i64() == Some(not_before_ms)
        && pasted_marks(&existing.data) == pasted_marks(&requested);
    // A rewind leaves the status scheduled and marks the row removed: it is no longer waiting to fire. Fired,
    // cancelled and rewound rows are all refused, so the sheet cannot close over a draft nothing will send.
    let waiting = existing.data["status"].as_str() == Some("scheduled") && existing.data["removed"] != true;
    if !waiting {
        return Err(anyhow!("that message isn't scheduled any more"));
    }
    if same {
        return Ok(existing);
    }
    if not_before_ms <= crate::store::now_ms() + SOONEST {
        return Err(anyhow!("the scheduled time must be at least {} seconds out", SOONEST / 1_000));
    }
    // A corrected retry only lands when it carries the revision the correction was based on. Without it -
    // or with a stale one - the retry is read-only: the row keeps what a newer window wrote, never the
    // old draft. A lost answer is exactly this case, so the retry must not rewrite the newer words.
    let base = expected_rev.filter(|rev| *rev == existing.rev);
    let Some(base) = base else {
        return Ok(existing);
    };
    let mut updated = existing.data.clone();
    updated["text"] = text.into();
    updated["notBefore"] = not_before_ms.into();
    // The retry carries the sheet's whole pasted list, not the delta an edit sends.
    let marks = pasted_marks(&requested);
    if marks.is_empty() {
        if let Some(object) = updated.as_object_mut() {
            object.remove("pasted");
        }
    } else {
        updated["pasted"] = marks.into_iter().map(Into::into).collect::<Vec<Value>>().into();
    }
    hub.flip_scheduled(&existing.id, None, &updated, base)?
        .ok_or_else(|| anyhow!("that message changed underneath you; take another look"))
}

/// A scheduled send (`scheduleSend`): the message is saved now, shown in the chat as scheduled, and delivered
/// later by the sweep (`chat::schedule`) through the ordinary [`post`] path. A group's sends are immediate, so
/// they can't be scheduled; the time must be at least half a minute out.
pub fn save_scheduled(
    hub: &Hub,
    cfg: &BotConfig,
    mut data: Value,
    not_before_ms: i64,
    expected_rev: Option<i64>,
) -> Result<Entry> {
    if cfg.is_group() {
        return Err(anyhow!("a group's messages send immediately; there is nothing to schedule"));
    }
    // A bare `/new` starts a fresh session when it is sent now. A time would only deliver its words to the agent
    // as an ordinary turn, so no client may create such a row.
    ensure_schedulable_text(cfg, data["text"].as_str().unwrap_or_default())?;
    if not_before_ms <= crate::store::now_ms() + SOONEST {
        return Err(anyhow!("the scheduled time must be at least {} seconds out", SOONEST / 1_000));
    }
    data["status"] = "scheduled".into();
    data["notBefore"] = not_before_ms.into();
    // The mark travels with it while it waits, so the fire knows to answer it off to the side instead of
    // queuing `/side <question>` behind the bot's running turn and into its own session.
    if is_side(cfg, &data) {
        data["side"] = true.into();
    }
    // The mark travels with it while it waits. The fire routes by the text it has then, the same way `/side` does.
    if is_plan(cfg, &data) {
        data["plan"] = true.into();
    }
    let turn = hub.store.max_turn(&cfg.id) + 1;
    // One message per `clientNonce`: the lookup and the save are one transaction, so two calls racing on the
    // same token (a retry whose answer was lost, a double press) cannot both be saved - and delivered twice.
    let nonce = data["clientNonce"].as_str().unwrap_or_default().to_owned();
    let (e, saved) = hub
        .add_entry_once_nonce(&Lane::main(&cfg.id), EntryKind::User, turn, &data, &nonce)
        .map_err(|error| anyhow!("couldn't save the message: {error:#}"))?;
    // A retry finds the message the first call saved: it is not a second one, so nothing is marked read again.
    // A draft the user corrected after the answer was lost is written onto that same row.
    if !saved {
        return reconcile_nonce_schedule(hub, cfg, e, &data, not_before_ms, expected_rev);
    }
    if let Err(error) = hub.mark_read(&cfg.id) {
        tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't mark bot read after scheduling a send");
    }
    Ok(e)
}

/// How far out a fire time must at least be: anything closer is a send, not a schedule.
pub const SOONEST: i64 = 30_000;

/// A scheduled message's time has come (`chat::schedule`): it takes its delivery-time place in the chat and
/// enters the ordinary queue exactly as a message typed now would — a `/side` question is answered off to the side
/// instead. Returns the entry, or `None` when something else (an edit, a cancel) moved it first.
pub fn fire_scheduled(hub: &Arc<Hub>, e: &Entry) -> Result<Option<Entry>> {
    let row = hub.store.bot(&e.bot_id)?.ok_or_else(|| anyhow!("unknown bot"))?;
    let mut data = e.data.clone();
    // Routed by what it says when it fires, not only by what it said when it was saved: `updateScheduled` can
    // edit the text, so a `/side` question scheduled then edited into an ordinary message (or the other way
    // round) goes where it now belongs.
    let side = is_side(&row.config, &data);
    if side {
        data["side"] = true.into();
    } else if let Some(o) = data.as_object_mut() {
        o.remove("side");
    }
    let plan = is_plan(&row.config, &data);
    if plan {
        data["plan"] = true.into();
    } else if let Some(o) = data.as_object_mut() {
        o.remove("plan");
    }
    // Queued for both: a `/side` question's row is moved to `sent` by `hand_on` as its answer starts, since no
    // turn of the bot's will ever move it, and until then the outbox below can hand it on after a restart.
    data["status"] = "queued".into();
    // The durable outbox mark: if this host stops between the flip and `hand_on`, the next start hands this
    // message on exactly once from the restart hand-on (`hand_on_queued`, through `schedule::dispatch_one`), which
    // sorts it with the ordinary queued messages (`queued_at_start` leaves it to this outbox).
    data["scheduledFired"] = true.into();
    // Remove the scheduling fields: the message is an ordinary queued send from here on.
    if let Some(o) = data.as_object_mut() {
        o.remove("notBefore");
        o.remove("scheduledAt");
    }
    // A side question or a plan command takes the turn the chat is on, as one typed now does.
    let turn = if side || plan { hub.store.live_turn(&e.bot_id) } else { hub.store.max_turn(&e.bot_id) + 1 };
    // One-way at the rev we read: a cancel, an edit — even one that kept it scheduled — that landed since
    // our snapshot moved the rev, so this refuses and the sweep re-reads and fires what was actually said.
    let Some(turned) = hub.flip_scheduled(&e.id, Some(turn), &data, e.rev)? else {
        return Ok(None);
    };
    if let Err(error) = hand_on(hub, &row.config, &turned) {
        // Back on its time rather than lost — the sweep tries again — but only while the queued row is
        // still the one we flipped: any write that landed in the failure window — an edit through
        // `Cmd::Hold`, or an unrelated one such as a reaction — moved the rev, so what it wrote stays
        // (a rev-blind rollback would stomp it) and the entry waits where that write left it. A queued row is
        // no longer expired at start, so the next host hands this stranded `scheduledFired` row on with the
        // queued messages (`hand_on_queued`). A rollback that fails outright is said, not swallowed.
        if let Err(rollback) = hub.edit_entry(&e.id, |cur| {
            Ok(cur.rev == turned.rev && cur.data["status"] == "queued" && {
                cur.data = e.data.clone();
                true
            })
        }) {
            tracing::warn!(error = format!("{rollback:#}"), entry = %e.id, "couldn't put a fired message back on its time");
        }
        return Err(error);
    }
    Ok(Some(turned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use serde_json::json;

    /// A message left queued whose chat can't take it any more (its bot gone, a thread whose task ended, a bot whose
    /// actor doesn't run) doesn't wait for ever: it reads failed, as every queued message did after a restart.
    #[test]
    fn a_queued_message_with_no_chat_to_run_in_fails_at_host_start() {
        let hub = hub();
        let owner = bot("b1", "Mika", "/tmp");
        hub.store.save_bot(&owner).expect("saved");
        let thread = BotConfig { id: "thread-1".into(), thread_of: Some("b1".into()), ..owner };
        hub.store.save_bot(&thread).expect("saved");
        let queued = |chat: &str| {
            let data = json!({"text": "later", "status": "queued"});
            hub.add_entry(&Lane::main(chat), EntryKind::User, 1, &data).expect("added").id
        };
        let ids = [queued("gone"), queued("thread-1"), queued("b1")];

        hand_on_queued(&hub, left_queued(&hub));
        for id in &ids {
            assert_eq!(hub.store.entry(id).expect("still there").data["status"], "failed", "{id}");
        }
        assert!(hub.store.queued_at_start().expect("read").is_empty());
    }

    /// A message this host posts and queues as it starts (a waiting task's opening message, already sent to its actor)
    /// isn't in what the last host left, so it isn't handed on, and run, a second time.
    #[test]
    fn a_message_queued_after_the_start_snapshot_isnt_handed_on_again() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let left = left_queued(&hub);
        let data = json!({"text": "opening", "status": "queued"});
        let id = hub.add_entry(&Lane::main("b1"), EntryKind::User, 1, &data).expect("added").id;

        hand_on_queued(&hub, left);
        assert_eq!(hub.store.entry(&id).expect("still there").data["status"], "queued");
    }

    /// A restart keeps the order messages were made in: a schedule that fired before the host stopped comes before
    /// a message queued after it, though the two wait in different outboxes (`scheduledFired` and `queued`).
    #[test]
    fn a_fired_schedule_is_handed_on_before_a_message_queued_after_it() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "Mika", "/tmp")).expect("saved");
        let chat = Lane::main("b1");
        let fired = hub
            .add_entry(&chat, EntryKind::User, 2, &json!({"text": "fired", "status": "queued", "scheduledFired": true}))
            .expect("added");
        let after =
            hub.add_entry(&chat, EntryKind::User, 3, &json!({"text": "after", "status": "queued"})).expect("added");

        let ids: Vec<String> = left_queued(&hub).into_iter().map(|e| e.id).collect();
        assert_eq!(ids, [fired.id, after.id], "delivery order across both outboxes");
    }
}
