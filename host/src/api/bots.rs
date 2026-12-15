//! Bot and chat methods: roster, messages, uploads, memory, artifacts, routines and the bots' own MCP calls.

use super::devices::Caller;
use super::str_arg;
use crate::agent::bot::Cmd;
use crate::chat::work::{self, Steer};
use crate::hub::Hub;
use crate::store::{EntryKind, Lane};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

/// The methods a bot's MCP servers call the host's tools through.
const BOT_TOOL_CALLS: [&str; 5] = ["routineCall", "memoryCall", "chatCall", "teamCall", "manageCall"];

/// Where a message's files go and are read back from: `bot`'s chat, or with `task` the thread of that task of the
/// bot's, which the thread's agent reads them from.
fn uploads_root(hub: &Hub, bot: &str, task: Option<&str>) -> Result<std::path::PathBuf> {
    let id = match task {
        Some(task) => work::thread_of(hub, bot, task)?,
        None => bot.to_owned(),
    };
    // A thread that ended over a week ago is parked: its files are still read back.
    let cfg = match hub.store.bot(&id)?.filter(|r| !r.deleted) {
        Some(row) => row.config,
        None => hub.store.parked_thread(&id)?.ok_or_else(|| anyhow!("unknown bot"))?,
    };
    Ok(crate::chat::uploads::root(&cfg))
}

/// A message's `attachments`: upload ids.
/// The app's terminal tab `tab` names (`terminal:<id>`), when given: short, of letters, digits, `:`, `-` and `_`.
fn tab_arg(b: &Value) -> Result<Option<&str>> {
    let tab = b["tab"].as_str();
    if tab.is_some_and(|t| {
        t.is_empty() || t.len() > 64 || !t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | '_'))
    }) {
        bail!("not a terminal tab");
    }
    Ok(tab)
}

fn attachment_ids(b: &Value) -> Vec<&str> {
    b["attachments"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

/// What the user does to a task of a bot's box.
async fn steer_task(hub: &Arc<Hub>, steer: Steer, b: &Value) -> Result<Value> {
    let (hub, bot) = (hub.clone(), str_arg(b, "botId")?.to_owned());
    let task = b["taskId"].as_str().map(str::to_owned);
    let instead_of = b["insteadOf"].as_str().map(str::to_owned);
    tokio::task::spawn_blocking(move || {
        let named = || task.as_deref().ok_or_else(|| anyhow!("taskId required"));
        match steer {
            Steer::First => work::first(&hub, &bot, named()?),
            Steer::Now => work::cut_in(&hub, &bot, named()?, instead_of.as_deref()),
            Steer::Anyway => work::start_anyway(&hub, &bot, named()?),
            Steer::Drop => work::drop_task(&hub, &bot, named()?),
            Steer::Retry => work::retry(&hub, &bot, named()?),
            // One task, or every one that is working or waiting.
            Steer::Stop => work::stop(&hub, &bot, task.as_deref()),
            // No method asks for it.
            Steer::Replace => bail!("only the bot replaces a brief"),
        }
    })
    .await??;
    Ok(json!({}))
}

/// Pasted blocks on an edit. Empty when the caller sent none: stored marks are kept, not cleared.
fn pasted_blocks(b: &Value) -> Vec<&str> {
    b["pasted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|block| !block.is_empty())
        .collect()
}

/// A message scheduled for later (`scheduleSend`): saved now, delivered by the sweep (`chat::schedule`) when its
/// time comes. Files and voice-call sends are immediate-only through this entry point (a queued message carrying
/// files can still be held for a time by `updateScheduled`, and delivers them then); groups send immediately; and a
/// thread is written to through its bot and task, never by its own id — the sweep never visits one.
fn schedule_send(hub: &Hub, b: &Value) -> Result<Value> {
    let bot = str_arg(b, "botId")?;
    let nonce = str_arg(b, "clientNonce")?;
    let row =
        hub.store.bot(bot)?.filter(|r| !r.deleted && !r.config.is_thread()).ok_or_else(|| anyhow!("unknown bot"))?;
    let text = str_arg(b, "text")?.trim();
    if text.is_empty() {
        bail!("the message is empty");
    }
    if b["attachments"].as_array().is_some_and(|a| !a.is_empty()) {
        bail!("scheduled messages can't carry files yet; send them now instead");
    }
    if b["call"].as_str().is_some() {
        bail!("a call's messages send immediately; there is nothing to schedule");
    }
    let not_before = b["notBefore"].as_i64().ok_or_else(|| anyhow!("notBefore must be a time"))?;
    let mut data = json!({"text": text, "clientNonce": nonce});
    let pasted: Vec<&str> = b["pasted"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty() && text.contains(p))
        .collect();
    if !pasted.is_empty() {
        data["pasted"] = json!(pasted);
    }
    // `replyTo`: the validated quote of this chat, as `send` takes it — never a bare id.
    if let Some(id) = b["replyTo"].as_str().filter(|id| !id.is_empty()) {
        data["replyTo"] = crate::chat::replies::quote(&hub.store, bot, id, b["replyPart"].as_str())?;
    }
    // One message per nonce. A retry whose answer was lost finds that row; a draft corrected since then
    // is written onto it instead of being thrown away when the first save comes back - but a retry is
    // read-only unless the correction carries the revision it was based on, so a newer edit from another
    // window can never be overwritten by a stale draft.
    if !nonce.is_empty()
        && let Some(e) = hub.store.find_by_nonce(bot, nonce)
    {
        return Ok(
            json!({"entry": crate::chat::messages::reconcile_nonce_schedule(hub, &row.config, e, &data, not_before, b["expectedRev"].as_i64())?}),
        );
    }
    Ok(
        json!({"entry": crate::chat::messages::save_scheduled(hub, &row.config, data, not_before, b["expectedRev"].as_i64())?}),
    )
}

/// Edits a message that hasn't gone out (`updateScheduled`): one held for a later time takes a new text and/or time;
/// one waiting in the live queue can be edited too, and a time holds it for then (it leaves the queue and fires at its
/// time). Once it has gone out, neither applies.
async fn update_scheduled(hub: &Hub, b: &Value) -> Result<Value> {
    let bot = str_arg(b, "botId")?;
    // A thread is written to through its bot and task, never by its own id — the sweep never visits one, so a time
    // held here would never come.
    if hub.store.bot(bot)?.is_some_and(|r| r.config.is_thread()) {
        bail!("a thread takes its messages through its bot and task, never by its own id");
    }
    let entry_id = str_arg(b, "entryId")?;
    let text = match b["text"].as_str() {
        Some(text) if text.trim().is_empty() => bail!("the message is empty"),
        text => text.map(str::trim),
    };
    let not_before = match b["notBefore"].as_i64() {
        Some(at) if at <= crate::store::now_ms() + crate::chat::messages::SOONEST => {
            bail!("the scheduled time must be at least {} seconds out", crate::chat::messages::SOONEST / 1_000)
        }
        at => at,
    };
    if text.is_none() && not_before.is_none() {
        bail!("nothing to change");
    }
    let mut e = hub
        .store
        .entry(entry_id)
        .filter(|e| e.bot_id == bot && e.kind == EntryKind::User.as_str())
        .ok_or_else(|| anyhow!("that message isn't waiting any more"))?;
    // Holding a message for later must not make a session command into a scheduled one: it would fire as the
    // agent's ordinary next turn, which is not what `/new` does. The words being scheduled are the edit's when it
    // carries one, otherwise what the row already says, so a queued `/new` held for later is refused too. A queued
    // row edited to `/new` without a time is left to the actor, which hands it on exactly as the typed command would.
    let becomes_scheduled = not_before.is_some() || e.data["status"].as_str() == Some("scheduled");
    if becomes_scheduled {
        let cfg = hub.store.bot(bot)?.ok_or_else(|| anyhow!("unknown bot"))?.config;
        let scheduling = text.or_else(|| e.data["text"].as_str());
        crate::chat::messages::ensure_schedulable_text(&cfg, scheduling.unwrap_or_default())?;
    }
    // The sheet sends the rev it opened at. A newer edit in another window is refused rather than overwritten. A
    // caller that omits expectedRev keeps the old behavior.
    let expected_rev = b["expectedRev"].as_i64();
    if expected_rev.is_some_and(|rev| rev != e.rev) {
        bail!("that message changed underneath you; take another look");
    }
    Ok(match e.data["status"].as_str() {
        // The live queue is the actor's: it moves the message, as `steer` and `unqueue` do. The entry it hands back
        // follows in the store's events; a hold that finds the message already with the agent or off the queue
        // changes nothing, and the store's next entry event replaces the caller's optimistic text.
        Some("queued") => {
            let (reply, answered) = tokio::sync::oneshot::channel();
            hub.send_cmd(
                bot,
                Cmd::Hold {
                    entry_id: entry_id.to_owned(),
                    text: text.map(str::to_owned),
                    not_before,
                    expected_rev,
                    pasted: pasted_blocks(b).into_iter().map(str::to_owned).collect(),
                    reply,
                },
            )?;
            // The actor refuses a stale revision, a message already with the agent, or one that left the
            // queue. Waiting here is what lets that refusal reach the caller instead of an empty success.
            match tokio::time::timeout(std::time::Duration::from_secs(10), answered).await {
                Ok(Ok(Ok(()))) => json!({}),
                Ok(Ok(Err(error))) => return Err(error),
                Ok(Err(_)) => bail!("the bot stopped before acknowledging the edit"),
                Err(_) => bail!("the bot did not acknowledge the edit"),
            }
        }
        Some("scheduled") => {
            if let Some(text) = text {
                crate::chat::messages::set_text(&mut e.data, text);
            }
            if let Some(at) = not_before {
                e.data["notBefore"] = at.into();
            }
            // The sheet sends only blocks pasted during this edit. Markers already on the row stay while
            // the text still contains them.
            crate::chat::messages::merge_pasted(&mut e.data, &pasted_blocks(b));
            // One-way at the rev we read: a fire, a cancel — even an edit that kept it scheduled — that landed first
            // refuses this.
            let entry = hub
                .flip_scheduled(entry_id, None, &e.data, e.rev)?
                .ok_or_else(|| anyhow!("that message changed underneath you; take another look"))?;
            json!({"entry": entry})
        }
        _ => bail!("that message isn't waiting any more"),
    })
}

/// Takes a scheduled message back before it fires (`cancelScheduled`): never delivered, and its files leave the bot's
/// folder, as `unqueue`'s removal does.
fn cancel_scheduled(hub: &Hub, b: &Value) -> Result<Value> {
    let bot = str_arg(b, "botId")?;
    let entry_id = str_arg(b, "entryId")?;
    let row = hub.store.bot(bot)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
    let mut e = hub
        .store
        .entry(entry_id)
        .filter(|e| e.bot_id == bot && e.kind == EntryKind::User.as_str() && e.data["status"] == "scheduled")
        .ok_or_else(|| anyhow!("that message isn't scheduled any more"))?;
    e.data["status"] = "cancelled".into();
    e.data["removed"] = true.into();
    // One-way at the rev we read: a fire that lands first wins and this refuses.
    if hub.flip_scheduled(entry_id, None, &e.data, e.rev)?.is_none() {
        bail!("that message changed underneath you; take another look");
    }
    // A held message can carry files (a queued one with files can be given a time): they leave with it rather than
    // orphaning in the folder.
    let ids: Vec<String> = e.data["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["id"].as_str().map(str::to_owned))
        .collect();
    if !ids.is_empty() {
        let root = crate::chat::uploads::root(&row.config);
        let entry_id = entry_id.to_owned();
        tokio::task::spawn_blocking(move || {
            for id in ids {
                if let Err(error) = crate::chat::uploads::remove(&root, &id) {
                    tracing::warn!(entry = %entry_id, error = format!("{error:#}"), "couldn't delete a removed message's file");
                }
            }
        });
    }
    hub.emit_bot(bot);
    Ok(json!({}))
}

/// Delivers a scheduled message right now (`sendScheduledNow`): it takes its place in the ordinary queue.
fn send_scheduled_now(hub: &Arc<Hub>, b: &Value) -> Result<Value> {
    let bot = str_arg(b, "botId")?;
    let entry_id = str_arg(b, "entryId")?;
    let mut e = hub
        .store
        .entry(entry_id)
        .filter(|e| e.bot_id == bot && e.kind == EntryKind::User.as_str() && e.data["status"] == "scheduled")
        .ok_or_else(|| anyhow!("that message isn't scheduled any more"))?;
    // The sheet sends the rev it was opened at: a save made in another window since then is newer than this text, so
    // the fire refuses rather than sending the older words over it.
    if b["expectedRev"].as_i64().is_some_and(|rev| rev != e.rev) {
        bail!("that message changed underneath you; take another look");
    }
    // The sheet's "Clear the time" sends the text the user just edited, not the saved draft.
    if let Some(text) = b["text"].as_str() {
        let text = text.trim();
        if text.is_empty() {
            bail!("the message is empty");
        }
        crate::chat::messages::set_text(&mut e.data, text);
    }
    // Sending it now is an ordinary immediate send, so a bare `/new` is refused here as well: as text it would reach
    // the agent as its next turn instead of starting a session (see `chat::messages::ensure_schedulable_text`).
    {
        let cfg = hub.store.bot(bot)?.ok_or_else(|| anyhow!("unknown bot"))?.config;
        crate::chat::messages::ensure_schedulable_text(&cfg, e.data["text"].as_str().unwrap_or_default())?;
    }
    crate::chat::messages::merge_pasted(&mut e.data, &pasted_blocks(b));
    Ok(json!({"entry": crate::chat::messages::fire_scheduled(hub, &e)?
        .ok_or_else(|| anyhow!("that message changed underneath you; take another look"))?}))
}

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    if let Some(steer) = Steer::of_method(method) {
        return Ok(ControlFlow::Break(steer_task(hub, steer, &b).await?));
    }
    // A turn a network rule holds to a ceiling calls only the host's tools that read or answer the user. `botId`
    // is whoever's turn calls, a thread included. The computer and connector servers are the agent's own tools, which
    // its mode holds. A thread's own `tell_thread` and `work_status` reach only threads at its level or below
    // (`work::peer::level`), the level its ceiling comes from, so a ceiling doesn't hold them.
    if BOT_TOOL_CALLS.contains(&method) {
        let (bot, name) = (str_arg(&b, "botId")?, str_arg(&b, "name")?);
        if !(method == "chatCall" && work::peer::takes(hub, bot, name)?) {
            hub.ceilings.check_tool(bot, name)?;
        }
    }
    Ok(ControlFlow::Break(match method {
        "routineSchedule" => crate::routines::schedule_preview(&b, crate::store::now_ms())?,
        "routines" => hub.routines.list(str_arg(&b, "botId")?),
        "saveRoutine" => {
            let saved = hub.routines.save(hub, str_arg(&b, "botId")?, &b)?;
            work::routines_changed(hub, str_arg(&b, "botId")?);
            saved
        }
        "setRoutineEnabled" | "deleteRoutine" => {
            let (bot, id) = (str_arg(&b, "botId")?, str_arg(&b, "id")?);
            let answer = if method == "deleteRoutine" {
                hub.routines.remove(hub, bot, id)?
            } else {
                hub.routines.set_enabled(&hub.store, bot, id, b["enabled"].as_bool().context("enabled is required")?)?
            };
            work::routines_changed(hub, bot);
            answer
        }
        "runRoutine" => hub.routines.enqueue(
            &hub.store,
            str_arg(&b, "botId")?,
            str_arg(&b, "id")?,
            json!({"source":"test"}),
            None,
            true,
        )?,
        "continueChain" => crate::chat::team::limit::continue_chain(hub, str_arg(&b, "entryId")?)?,
        "retryRoutineRun" => hub.routines.retry(hub, str_arg(&b, "botId")?, str_arg(&b, "runId")?)?,
        "routineWebhook" => hub.routines.credentials(
            hub,
            str_arg(&b, "botId")?,
            str_arg(&b, "id")?,
            b["rotate"].as_bool().unwrap_or(false),
        )?,
        "cancelFollowUp" => hub.routines.cancel_follow_up(
            hub,
            str_arg(&b, "botId")?,
            str_arg(&b, "id")?,
            crate::routines::Cancelled::User,
        )?,
        "routineCall" => {
            let (caller, name) = (str_arg(&b, "botId")?, str_arg(&b, "name")?);
            let bot = work::acting_as(hub, caller, name)?;
            let answer = crate::routines::call(hub, &bot, caller, name, &b["arguments"])?;
            if matches!(name, "save_routine" | "set_routine_enabled" | "delete_routine") {
                work::routines_changed(hub, &bot);
            }
            answer
        }
        "memoryCall" => {
            crate::chat::memory::tool_call(hub, str_arg(&b, "botId")?, str_arg(&b, "name")?, &b["arguments"]).await?
        }
        "chatCall" => {
            let (bot, name) = (str_arg(&b, "botId")?, str_arg(&b, "name")?);
            // A thread's `tell_thread` and `work_status` are its own, to its siblings (`work::peer`).
            let peer = work::peer::takes(hub, bot, name)?;
            if !peer {
                work::refuse_chat_only(hub, bot, name)?;
            }
            if peer {
                work::peer::call(hub, bot, name, &b["arguments"]).await?
            } else if work::TOOLS.contains(&name) {
                work::call(hub, bot, name, &b["arguments"]).await?
            } else if work::plan::tools::is_plan_tool(name) {
                work::plan::tools::call(hub, bot, name, &b["arguments"])?
            } else if name == work::ask_chat::TOOL {
                work::ask_chat::ask(hub, bot, &b["arguments"]).await?
            } else if crate::chat::profile::TOOLS.contains(&name) {
                // A group chat's call changes its bot, as one from the bot's own chat does.
                crate::chat::profile::call(hub, &work::chat_owner(hub, bot), name, &b["arguments"]).await?
            } else if name == crate::chat::decision::TOOL {
                crate::chat::decision::ask(hub, bot, &b["arguments"]).await?
            } else if name == crate::chat::skills::TOOL {
                crate::chat::skills::call(hub, &work::chat_owner(hub, bot), &b["arguments"]).await?
            } else if crate::chat::fallbacks::TOOLS.contains(&name) {
                crate::chat::fallbacks::call(hub, &work::chat_owner(hub, bot), name, &b["arguments"]).await?
            } else if crate::chat::artifacts::TOOLS.contains(&name) {
                crate::chat::artifacts::call(hub, bot, name, &b["arguments"]).await?
            } else if crate::dev_servers::TOOLS.contains(&name) {
                crate::dev_servers::call(hub, bot, name, &b["arguments"]).await?
            } else {
                crate::chat::outbox::call(hub, bot, name, &b["arguments"]).await?
            }
        }
        // A coding agent's session on this computer that isn't a bot (`codync-host mcp network`).
        "agentCall" => {
            let caller: crate::network::sessions::Caller =
                serde_json::from_value(b["agent"].clone()).context("agent is {kind, session, process, cwd}")?;
            // A cloud assistant's mailbox shares the sessions' keys: no session here is one.
            if caller.kind == codync_network::AgentKind::Cloud {
                bail!("a session on this computer can't be a cloud assistant");
            }
            // An outside app's token, when the session brought one (`codync-host mcp network --token`).
            let token = b["mcpToken"].as_str();
            // Whether its client takes tasks on this call (the Tasks extension), as its MCP server says.
            let shape = crate::chat::team::control::tasks::Shape::of(b["tasks"] == true);
            let (name, args) = (str_arg(&b, "name")?, &b["arguments"]);
            crate::chat::team::assistant::local_call(hub, &caller, token, name, args, shape).await?
        }
        // The turn tier: a coding agent's hook asks whether letters wait (`codync-host network hook`).
        "networkHook" => {
            use crate::network::sessions;
            let kind: codync_network::AgentKind = serde_json::from_value(b["kind"].clone()).context("kind")?;
            if kind == codync_network::AgentKind::Cloud {
                bail!("a session on this computer can't be a cloud assistant");
            }
            let ask = crate::chat::team::mailbox::HookAsk {
                told: b["told"].as_str(),
                failed: b["failed"].as_str(),
                tier: if b["push"] == true { sessions::Tier::Push } else { sessions::Tier::Turn },
                wait: std::time::Duration::from_secs(b["waitSecs"].as_u64().unwrap_or(0)),
            };
            crate::chat::team::mailbox::hook(hub, kind, str_arg(&b, "session")?, ask).await?
        }
        "teamCall" => {
            let (caller, name) = (str_arg(&b, "botId")?, str_arg(&b, "name")?);
            let bot = work::acting_as(hub, caller, name)?;
            crate::chat::team::call_async(hub, &bot, caller, name, &b["arguments"]).await?
        }
        "manageCall" => {
            let (bot, name) = (str_arg(&b, "botId")?, str_arg(&b, "name")?);
            crate::chat::manage::call(hub, bot, name, &b["arguments"]).await?
        }
        // A thread the user starts themselves: its first message, as a task of the bot's box, or with no `botId`
        // of the computer's box of threads without a bot, on the agent its setup names.
        "startThread" => {
            let text = str_arg(&b, "text")?.to_owned();
            // One that can't be read is refused: a thread never starts on other approvals than the user chose.
            let setup: work::Setup = match &b["setup"] {
                Value::Null => work::Setup::default(),
                setup => serde_json::from_value(setup.clone()).context("a thread's setup")?,
            };
            let bot = match b["botId"].as_str() {
                Some(bot) => bot.to_owned(),
                None if setup.backend.is_some() => work::plain::owner(hub).await?,
                None => bail!("a thread without a bot names its agent"),
            };
            // Its files, uploaded to that bot (or the box) first.
            let uploads: Vec<String> = attachment_ids(&b).into_iter().map(str::to_owned).collect();
            let (hub, owner) = (hub.clone(), bot.clone());
            let id =
                tokio::task::spawn_blocking(move || work::add_thread(&hub, &owner, &text, &uploads, setup)).await??;
            // The box a thread without a bot went to is named, so the app can show it.
            json!({"botId": bot, "taskId": id})
        }
        // What the last thread without a bot started on (`{setup}`, null when none or it can't run now): the next one
        // starts on it.
        "lastPlainThread" => {
            let hub = hub.clone();
            json!({"setup": tokio::task::spawn_blocking(move || work::plain::last(&hub)).await??})
        }
        // The user switches what one of their threads runs on (`model`: `{id, options}`), as a bot's in its chat, and
        // with `backend` the agent and login (`loginProfile`, none or empty: the agent's default) too.
        "setThreadModel" => {
            let (bot, task) = (str_arg(&b, "botId")?.to_owned(), str_arg(&b, "taskId")?.to_owned());
            // `follow`: the bot's own agent heads the thread's chain again.
            let pick = if b["follow"] == true {
                work::ThreadPick::Follow
            } else {
                let model: work::Model = serde_json::from_value(b["model"].clone()).context("a thread's model")?;
                let agent = b["backend"].as_str().map(|backend| work::ThreadAgent {
                    backend: backend.to_owned(),
                    login_profile: b["loginProfile"].as_str().filter(|p| !p.is_empty()).map(str::to_owned),
                });
                work::ThreadPick::Model(model, agent)
            };
            let hub = hub.clone();
            let switched =
                tokio::task::spawn_blocking(move || work::set_thread_model(&hub, &bot, &task, &pick)).await??;
            json!({"agentChanged": switched.agent, "loginChanged": switched.login, "onFallback": switched.on_fallback.as_str(),
                "threadSettings": switched.thread_settings})
        }
        // The user changes one of their threads' permissions (`mode`), Fast mode (`fastMode`) or compaction
        // (`compaction`) from its model panel: its own, or with Thread settings on the bot's threads'. `follow`: what
        // it keeps of its own goes, and it follows its bot's threads again.
        "setThreadOptions" => {
            let (bot, task) = (str_arg(&b, "botId")?.to_owned(), str_arg(&b, "taskId")?.to_owned());
            let options = work::ThreadOptions {
                mode: b["mode"].as_str().map(str::to_owned),
                fast_mode: b["fastMode"].as_bool(),
                compaction: if b["compaction"].is_null() {
                    None
                } else {
                    Some(serde_json::from_value(b["compaction"].clone())?)
                },
                follow: b["follow"] == true,
            };
            let hub = hub.clone();
            let applied =
                tokio::task::spawn_blocking(move || work::set_thread_options(&hub, &bot, &task, &options)).await??;
            json!({"applied": applied.as_str()})
        }
        // The user renames one of their threads (`title`), from its ⋯ menu.
        "renameWork" => {
            let (bot, task) = (str_arg(&b, "botId")?.to_owned(), str_arg(&b, "taskId")?.to_owned());
            let (hub, title) = (hub.clone(), str_arg(&b, "title")?.to_owned());
            tokio::task::spawn_blocking(move || work::rename(&hub, &bot, &task, &title)).await??;
            json!({})
        }
        // Ended threads older than the bots' `work` carries (of `botId`, else of every bot), newest first, a page at a
        // time: `before` the `endedAt` of the oldest the app has.
        "olderThreads" => {
            let (before, only) = (b["before"].as_i64(), b["botId"].as_str().map(str::to_owned));
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || work::archive::older(&hub, only.as_deref(), before)).await??
        }
        // A plan thread's plan: the latest, or `version`, with every version listed.
        "readPlan" => {
            let (bot, task) = (str_arg(&b, "botId")?.to_owned(), str_arg(&b, "taskId")?.to_owned());
            let (hub, version) = (hub.clone(), b["version"].as_i64());
            tokio::task::spawn_blocking(move || work::plan::read(&hub.store, &bot, &task, version)).await??
        }
        // A thread's transcript, for its details: no chat an app holds has it.
        "threadEntries" => work::entries(hub, str_arg(&b, "botId")?, str_arg(&b, "threadId")?, 500)?,
        // An app shows a thread: its pull request is looked up again (at most once a minute), and comes in its
        // `work[].pr` and in the answer (`{pr}`), which is how an older thread, past `work`, gets it.
        "refreshThreadPr" => {
            let pr = work::pull::shown(hub, str_arg(&b, "botId")?, str_arg(&b, "threadId")?).await;
            json!({"pr": pr})
        }
        "history" => {
            let bot = str_arg(&b, "botId")?;
            let before = b["beforeSeq"].as_i64().unwrap_or(i64::MAX);
            let limit = b["limit"].as_i64().unwrap_or(100).clamp(1, 500);
            json!({"entries": hub.store.history(bot, before, limit)?})
        }
        // Notices between a bot and one peer (the newest 200), for the read-only bot conversation sheet.
        "createBot" => {
            let mut b = b;
            // Only a bot's `create_bot` records who made one.
            b["createdBy"] = Value::Null;
            let cfg = crate::agent::new_bot::with_defaults(hub, b).await?;
            let hub = hub.clone();
            json!({"bot": tokio::task::spawn_blocking(move || hub.create_bot(cfg)).await??})
        }
        // Bots from another app's export file on this computer (`import`).
        "previewImport" => crate::import::preview(&b).await?,
        "importBots" => crate::import::apply(hub, &b).await?,
        "exportBots" => crate::import::export(hub, &b).await?,
        "importSkill" => json!({"name": "codync-export", "text": crate::import::EXPORT_SKILL}),
        "updateBot" => {
            let hub = hub.clone();
            let updated = tokio::task::spawn_blocking(move || {
                let bot = hub.save_bot_form(&b)?;
                // Its `maxThreads` may have made room.
                work::dispatch(&hub, b["id"].as_str().unwrap_or_default());
                anyhow::Ok(bot)
            });
            json!({"bot": updated.await??})
        }
        // The roster as the user dragged it, top first.
        "reorderBots" => {
            let ids: Vec<String> = serde_json::from_value(b["ids"].clone()).context("ids is required")?;
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || hub.reorder_bots(&ids)).await??;
            json!({})
        }
        // Every bot in section `from` moves to `to`; `null` or an empty name removes the section.
        "renameSection" => {
            const TO: &str = "`to` must be a section name or null";
            let from = str_arg(&b, "from")?.to_owned();
            // A missing `to` is refused, not read as null: a client bug must not strip every section.
            let to: Option<String> = serde_json::from_value(b.get("to").cloned().context(TO)?).context(TO)?;
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || hub.rename_section(&from, to.as_deref())).await??;
            json!({})
        }
        // A terminal where the bot's code work is (its default project, else its own folder): the user's own shell there (`termInput` / `termResize` / `termClose` and
        // `/term/<id>` as for a setup terminal), one per app tab (`tab`, optional). Opening it again while it runs returns the same one.
        "botTerminal" => {
            let bot_id = str_arg(&b, "botId")?;
            let cfg = hub.store.bot(bot_id)?.filter(|row| !row.deleted).map(|row| row.config).context("unknown bot")?;
            let (cols, rows) = super::host::term_size(&b);
            let folder = std::path::Path::new(crate::agent::workspace::work_folder(&cfg));
            json!({"term": hub.terms.shell(bot_id, tab_arg(&b)?, folder, cols, rows)?})
        }
        // The app closed terminal tab `tab`: its shells end, on every bot it was shown for.
        "botTerminalClose" => {
            hub.terms.close_shells(tab_arg(&b)?.context("`tab` is required")?);
            json!({})
        }
        // The apps name a dev server, and never send a command.
        "devServerStop" => {
            crate::dev_servers::stop(hub, str_arg(&b, "botId")?, str_arg(&b, "id")?, "user").await?;
            json!({})
        }
        "devServerRestart" => {
            crate::dev_servers::restart(hub, str_arg(&b, "botId")?, str_arg(&b, "id")?).await?;
            json!({})
        }
        "devServerRemove" => {
            crate::dev_servers::remove(hub, str_arg(&b, "botId")?, str_arg(&b, "id")?)?;
            json!({})
        }
        "devServerLogs" => {
            json!({"text": crate::dev_servers::shown_logs(hub, str_arg(&b, "botId")?, str_arg(&b, "id")?).await?})
        }
        "deleteBot" => {
            hub.delete_bot(str_arg(&b, "botId")?)?;
            json!({})
        }
        // The user's answer about using the bot's default project's own agent config in its chat (`on`), from the
        // chat's offer (`via` `offer`) or its settings.
        "setProjectSettings" => {
            let id = str_arg(&b, "botId")?.to_owned();
            let on = b["on"].as_bool().context("`on` is required")?;
            let via = if b["via"].is_null() {
                crate::agent::project_settings::Via::Settings
            } else {
                serde_json::from_value(b["via"].clone()).context("`via` is `offer` or `settings`")?
            };
            let hub = hub.clone();
            let bot = tokio::task::spawn_blocking(move || crate::agent::project_settings::set(&hub, &id, on, via));
            json!({"bot": bot.await??})
        }
        // A server of a bot's project `.mcp.json` didn't start (`agent::project_settings::run`): the chat says so.
        "projectMcpFailed" => {
            crate::agent::project_settings::mcp_failed(
                hub,
                str_arg(&b, "botId")?,
                str_arg(&b, "name")?,
                serde_json::from_value(b["stage"].clone()).context("`stage` is `start` or `exit`")?,
                str_arg(&b, "error")?,
            )?;
            json!({})
        }
        // The user makes this bot the lead, in place of the one before.
        "setLead" => {
            crate::chat::lead::set(hub, str_arg(&b, "botId")?)?;
            json!({})
        }
        "markRead" => {
            hub.mark_read(str_arg(&b, "botId")?)?;
            json!({})
        }
        // One chunk of a file for a later `send` (`attachments`); base64 `data` at `offset`.
        "upload" => {
            use base64::Engine as _;
            // Without a bot: a file a thread without one starts with, in the computer's box of them.
            let bot = match b["botId"].as_str() {
                Some(bot) => bot.to_owned(),
                None => work::plain::owner(hub).await?,
            };
            // A file for an archived thread's message: the thread comes back first, as the message brings it.
            if let Some(task) = b["taskId"].as_str() {
                work::archive::bring_back(hub, &bot, task)?;
            }
            let root = uploads_root(hub, &bot, b["taskId"].as_str())?;
            let (id, name) = (str_arg(&b, "uploadId")?.to_owned(), str_arg(&b, "name")?.to_owned());
            let data =
                base64::engine::general_purpose::STANDARD.decode(str_arg(&b, "data")?).context("invalid data")?;
            let (offset, done) = (b["offset"].as_u64().unwrap_or(0), b["done"] == true);
            let attachment = tokio::task::spawn_blocking(move || {
                crate::chat::uploads::append(&root, &id, &name, offset, &data, done)
            })
            .await??;
            json!({"attachment": attachment})
        }
        // A sent file, back in chunks (chat previews on other devices).
        "readUpload" => {
            use base64::Engine as _;
            let root = uploads_root(hub, str_arg(&b, "botId")?, b["taskId"].as_str())?;
            let id = str_arg(&b, "uploadId")?.to_owned();
            let offset = b["offset"].as_u64().unwrap_or(0);
            let (data, size) =
                tokio::task::spawn_blocking(move || crate::chat::uploads::read(&root, &id, offset, 384 * 1024))
                    .await??;
            json!({"data": base64::engine::general_purpose::STANDARD.encode(data), "size": size})
        }
        "send" => {
            let bot = str_arg(&b, "botId")?;
            let text = b["text"].as_str().unwrap_or_default().trim();
            let uploads = attachment_ids(&b);
            if text.is_empty() && uploads.is_empty() {
                bail!("empty message");
            }
            let nonce = b["clientNonce"].as_str().unwrap_or_default();
            // `taskId`: to the thread of one of the bot's own tasks, where a running turn makes it wait as here.
            if let Some(task) = b["taskId"].as_str() {
                if !b["replyTo"].is_null() || !b["call"].is_null() {
                    return Err(work::ThreadRefused::error("unsupported", "a thread takes no quotes or calls"));
                }
                let hub = hub.clone();
                let (bot, task, text, nonce) = (bot.to_owned(), task.to_owned(), text.to_owned(), nonce.to_owned());
                let uploads: Vec<String> = uploads.into_iter().map(str::to_owned).collect();
                let sent =
                    tokio::task::spawn_blocking(move || work::message(&hub, &bot, &task, &text, &uploads, &nonce));
                return Ok(ControlFlow::Break(sent.await??));
            }
            if !nonce.is_empty()
                && let Some(e) = hub.store.find_by_nonce(bot, nonce)
            {
                return Ok(ControlFlow::Break(json!({"entry": e})));
            }
            // A thread is written to through its bot and task (`taskId`), never by its own id.
            let row = hub.store.bot(bot)?.filter(|r| !r.deleted && !r.config.is_thread());
            let row = row.ok_or_else(|| anyhow!("unknown bot"))?;
            // `replyTo`: the message of this chat it answers, and `replyPart` the text selected in it (`chat::replies`).
            let reply = match b["replyTo"].as_str().filter(|id| !id.is_empty()) {
                Some(id) => Some(crate::chat::replies::quote(&hub.store, bot, id, b["replyPart"].as_str())?),
                None => None,
            };
            let attachments = crate::chat::uploads::resolve_all(&crate::chat::uploads::root(&row.config), &uploads)?;
            let mut data = json!({"text": text, "clientNonce": nonce, "attachments": attachments});
            // What the user pasted rather than typed: memory never takes it as the user's own words.
            let pasted: Vec<&str> = b["pasted"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|p| !p.is_empty() && text.contains(p))
                .collect();
            if !pasted.is_empty() {
                data["pasted"] = json!(pasted);
            }
            if let Some(reply) = reply {
                data["replyTo"] = reply;
            }
            // Said on a voice call (on-device or speech to text): the apps show it in the call's conversation.
            if let Some(call) = b["call"].as_str() {
                data["call"] = crate::chat::calls::checked(call)?.into();
                crate::chat::calls::heard(hub, bot, call, caller.device_key())?;
            }
            json!({"entry": crate::chat::messages::post(hub, &row.config, data)?})
        }
        // A voice call is on (its audio flows): the lead speaks first.
        "callStarted" => {
            let call = b["callId"].as_str().map(crate::chat::calls::checked).transpose()?;
            crate::chat::lead::call_started(hub, str_arg(&b, "botId")?, call)?;
            json!({})
        }
        // A finished voice call from an app older than `endCall`, as a line in the chat ("Voice chat · 0:16").
        "logCall" => {
            let bot = str_arg(&b, "botId")?;
            hub.store.bot(bot)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
            let seconds = b["seconds"].as_u64().unwrap_or(0);
            let data = json!({"text": crate::chat::calls::UNTITLED, "callSeconds": seconds});
            let e = hub.add_entry(&Lane::main(bot), EntryKind::Notice, hub.store.max_turn(bot), &data);
            json!({"entry": e})
        }
        // A voice call, owned by the host (`chat::calls`); only the device that starts it hears what its voice should
        // say.
        "startCall" => crate::chat::calls::start(hub, &b, caller.device_key()).await?,
        // `lines`: what was said on the call that the app hadn't sent yet, which the tool may hand on.
        "callTool" => {
            let call = crate::chat::calls::checked(str_arg(&b, "callId")?)?;
            let result = crate::chat::calls::tools::call(hub, call, str_arg(&b, "name")?, &b["arguments"], &b["lines"]);
            json!({"result": result.await})
        }
        "callLines" => {
            crate::chat::calls::add_lines(hub, crate::chat::calls::checked(str_arg(&b, "callId")?)?, &b["lines"])?;
            json!({})
        }
        // What a call carried, for its conversation: the chat an app holds may not reach back that far.
        "callEntries" => {
            let bot = str_arg(&b, "botId")?;
            let call = crate::chat::calls::checked(str_arg(&b, "callId")?)?;
            json!({"entries": hub.store.call_entries(bot, call, crate::chat::calls::CALL_ENTRIES)?})
        }
        "endCall" => {
            let call = crate::chat::calls::checked(str_arg(&b, "callId")?)?;
            let seconds = b["seconds"].as_u64().unwrap_or(0);
            json!({"entry": crate::chat::calls::end(hub, str_arg(&b, "botId")?, call, seconds, &b["lines"])?})
        }
        "stop" => {
            let bot = str_arg(&b, "botId")?;
            match hub.store.bot(bot)? {
                Some(row) if row.config.is_group() => crate::chat::group::stop(hub, bot),
                _ => hub.send_cmd(bot, Cmd::Stop)?,
            }
            json!({})
        }
        // A message of the user's waiting for its turn: handled now (`steer`) or taken back (`unqueue`).
        "steer" | "unqueue" => {
            let (bot, entry_id) = (str_arg(&b, "botId")?, str_arg(&b, "entryId")?.to_owned());
            // `taskId`: the message waits in the thread of one of the bot's own tasks. The caller names the task,
            // never its thread.
            let thread = b["taskId"].as_str().map(|task| work::thread_of(hub, bot, task)).transpose()?;
            if thread.is_none() && crate::store::is_side_id(bot) {
                bail!("unknown bot");
            }
            let bot = thread.as_deref().unwrap_or(bot);
            let queued = hub
                .store
                .entry(&entry_id)
                .filter(|e| e.bot_id == bot && e.kind == EntryKind::User.as_str() && e.data["status"] == "queued");
            if queued.is_none() {
                bail!("that message isn't waiting any more");
            }
            let cmd = if method == "steer" { Cmd::Steer { entry_id } } else { Cmd::Unqueue { entry_id } };
            hub.send_cmd(bot, cmd)?;
            json!({})
        }
        "scheduleSend" => schedule_send(hub, &b)?,
        "updateScheduled" => update_scheduled(hub, &b).await?,
        "cancelScheduled" => cancel_scheduled(hub, &b)?,
        "sendScheduledNow" => send_scheduled_now(hub, &b)?,
        // Edit on a queued message: it comes back for the message box, unless the agent has it (`refused`). The bot's
        // actor decides, so a message its turn takes meanwhile is never both sent and recalled.
        "recallQueued" => {
            let (bot, entry_id) = (str_arg(&b, "botId")?, str_arg(&b, "entryId")?.to_owned());
            let thread = b["taskId"].as_str().map(|task| work::thread_of(hub, bot, task)).transpose()?;
            if thread.is_none() && crate::store::is_side_id(bot) {
                bail!("unknown bot");
            }
            let ask = crate::agent::bot::RecallAsk {
                via: serde_json::from_value(b["via"].clone()).unwrap_or_default(),
                draft_merged: b["draftMerged"] == true,
            };
            let (reply, answer) = tokio::sync::oneshot::channel();
            let sent = hub.send_cmd(thread.as_deref().unwrap_or(bot), Cmd::Recall { entry_id, ask, reply });
            let answer = match sent {
                Ok(()) => answer.await.map_err(|_| anyhow!("the bot stopped before it answered")),
                Err(error) => Err(error),
            };
            match answer {
                Ok(Ok(recalled)) => serde_json::to_value(recalled)?,
                Ok(Err(refused)) => json!({"refused": refused}),
                Err(error) => {
                    crate::analytics::queued_message_recalled(
                        hub,
                        crate::analytics::Recall::Failed,
                        0,
                        thread.is_some(),
                        ask,
                    );
                    return Err(error);
                }
            }
        }
        // ↑ in the empty box right after a Stop: the stopped turn's message comes back for the box, by a rewind of the
        // bot's own chat that leaves its folder (`agent::bot::rewind`); `refused` once anything followed the Stop.
        "recallStopped" => {
            let bot = str_arg(&b, "botId")?;
            let row = hub.store.bot(bot)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
            if crate::store::is_side_id(bot) || row.config.is_group() {
                bail!("only a bot's own chat brings a stopped message back");
            }
            let ask = crate::agent::bot::RecallAsk {
                via: crate::agent::bot::RecallVia::Key,
                draft_merged: b["draftMerged"] == true,
            };
            let (reply, answer) = tokio::sync::oneshot::channel();
            hub.send_cmd(bot, Cmd::RecallStopped { ask, reply })?;
            match answer.await.map_err(|_| anyhow!("the bot stopped before it answered"))? {
                Ok(recalled) => serde_json::to_value(recalled)?,
                Err(refused) => json!({"refused": refused}),
            }
        }
        // Back to the agent heading the chain: the bot's chat's own agent, or with `taskId` that task's thread's head.
        "switchBack" => {
            match b["taskId"].as_str() {
                Some(task) => {
                    let (hub, bot, task) = (hub.clone(), str_arg(&b, "botId")?.to_owned(), task.to_owned());
                    tokio::task::spawn_blocking(move || work::switch_back(&hub, &bot, &task)).await??;
                }
                None => hub.send_cmd(str_arg(&b, "botId")?, Cmd::SwitchBack)?,
            }
            json!({})
        }
        // What the user picks in a bot chat's message box (`chat::chat_model`): its own agent, login and model.
        "setChatModel" => {
            let model: work::Model = serde_json::from_value(b["model"].clone()).context("a model")?;
            let pick = crate::chat::chat_model::Pick {
                backend: str_arg(&b, "backend")?.to_owned(),
                login_profile: b["loginProfile"].as_str().filter(|p| !p.is_empty()).map(str::to_owned),
                model: model.id,
                options: model.options,
            };
            let (hub, id) = (hub.clone(), str_arg(&b, "botId")?.to_owned());
            json!({"bot": tokio::task::spawn_blocking(move || crate::chat::chat_model::set(&hub, &id, &pick)).await??})
        }
        // A turn waiting for a limit to reset (`resend` on its notice) stays as it is: its messages don't go out again.
        "cancelResend" => {
            let (hub, bot) = (hub.clone(), str_arg(&b, "botId")?.to_owned());
            let task = b["taskId"].as_str().map(str::to_owned);
            tokio::task::spawn_blocking(move || crate::agent::fallback::resend::cancel(&hub, &bot, task.as_deref()))
                .await??;
            json!({})
        }
        // Takes the chat back to one of the user's messages (`agent::bot::rewind`); `taskId` for one in a task's
        // thread. The message's text comes back for the message box.
        "rewind" | "rewindPoint" => {
            let (bot, entry_id) = (str_arg(&b, "botId")?, str_arg(&b, "entryId")?.to_owned());
            let thread = b["taskId"].as_str().map(|task| work::thread_of(hub, bot, task)).transpose()?;
            let row = hub.store.bot(bot)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
            if thread.is_none() && (crate::store::is_side_id(bot) || row.config.is_group()) {
                bail!("only a bot's own chat or a task's thread can be rewound");
            }
            if method == "rewindPoint" {
                // Only a bot's own folder goes back, never a thread's.
                json!({"folder": thread.is_none() && crate::agent::bot::rewind_point(hub, &row.config, &entry_id)})
            } else {
                // A thread whose task ended has no actor: it runs for the rewind, then rests again.
                let woke = thread.as_deref().map(|t| work::wake(hub, t)).transpose()?.unwrap_or(false);
                let (reply, answer) = tokio::sync::oneshot::channel();
                let to = thread.as_deref().unwrap_or(bot);
                let sent = hub.send_cmd(to, Cmd::Rewind { entry_id, folder: b["folder"] == true, reply });
                let done = match sent {
                    Ok(()) => answer.await.map_err(|_| anyhow!("the bot stopped before it rewound")),
                    Err(error) => Err(error),
                };
                if woke {
                    work::rest(hub, bot, to);
                }
                serde_json::to_value(done??)?
            }
        }
        "newSession" => {
            hub.send_cmd(str_arg(&b, "botId")?, Cmd::NewSession(crate::agent::bot::StartedBy::User))?;
            json!({})
        }
        "memory"
        | "memoryFile"
        | "saveMemoryFile"
        | "renameMemoryFile"
        | "deleteMemoryFile"
        | "restoreMemoryFile"
        | "memoryImportSources"
        | "importMemory" => crate::chat::memory::call(hub, method, &b).await?,
        "library" => crate::chat::library::list(hub, str_arg(&b, "botId")?)?,
        "readArtifact" | "renameArtifact" => crate::chat::artifacts::api(hub, method, &b).await?,
        "editHandoff" | "keepConversation" => crate::chat::handoff::call(hub, method, &b)?,
        "react" => {
            let e = hub.react(str_arg(&b, "entryId")?, str_arg(&b, "emoji")?)?;
            json!({"entry": e})
        }
        // A press on a decision card (`request_decision`): the choice is the bot's answer and the user's message.
        "respondDecision" => {
            crate::chat::decision::respond(hub, str_arg(&b, "entryId")?, str_arg(&b, "option")?, None).await?
        }
        "respondPermission" => {
            let entry_id = str_arg(&b, "entryId")?;
            let e = hub.store.entry(entry_id).ok_or_else(|| anyhow!("unknown card"))?;
            let option_id = b["optionId"].as_str().map(str::to_owned);
            crate::chat::side::cards::press(hub, &e, option_id)?;
            json!({})
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}
