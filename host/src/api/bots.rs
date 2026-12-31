//! Bot and chat methods: roster, messages, uploads, memory, artifacts, routines and the bots' own MCP calls.

use super::devices::Caller;
use super::str_arg;
use crate::agent::bot::Cmd;
use crate::chat::group::across;
use crate::chat::team::conclusion::timeline;
use crate::chat::work::{self, Steer};
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

/// The methods a bot's MCP servers call the host's tools through.
const BOT_TOOL_CALLS: [&str; 6] = ["routineCall", "memoryCall", "chatCall", "teamCall", "manageCall", "remoteCall"];
/// Those of the servers that are the agent's own tools, which its mode holds.
const AGENT_TOOL_CALLS: [&str; 5] = ["workflowCall", "computerCall", "browserCall", "connectorCall", "composioCall"];

/// Whether a bot's agent calls a tool of Codync's by `method`, in the turn of its `botId`.
pub(super) fn calls_tool(method: &str) -> bool {
    BOT_TOOL_CALLS.contains(&method) || AGENT_TOOL_CALLS.contains(&method)
}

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
            Steer::Start => work::cut_in(&hub, &bot, named()?, instead_of.as_deref()),
            Steer::Anyway => work::start_anyway(&hub, &bot, named()?),
            Steer::Drop => work::drop_task(&hub, &bot, named()?),
            Steer::Retry => work::retry(&hub, &bot, named()?),
            // One task, or every one that is working or waiting.
            Steer::Stop => work::stop(&hub, &bot, task.as_deref()),
        }
    })
    .await??;
    Ok(json!({}))
}

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    if let Some(steer) = Steer::of_method(method) {
        return Ok(ControlFlow::Break(steer_task(hub, steer, &b).await?));
    }
    // A turn a network rule holds to a ceiling calls only the host's tools that read or answer the user. `botId`
    // is whoever's turn calls, a thread included. The computer and connector servers are the agent's own tools, which
    // its mode holds. A thread's own `work_status` lists only threads at its level or below
    // (`work::asks::level`), the level its ceiling comes from, so a ceiling doesn't hold it.
    if BOT_TOOL_CALLS.contains(&method) {
        let (bot, name) = (str_arg(&b, "botId")?, str_arg(&b, "name")?);
        if !(method == "chatCall" && work::asks::takes(hub, bot, name)?) {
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
        "remoteCall" => {
            let (bot, name) = (str_arg(&b, "botId")?, str_arg(&b, "name")?);
            let session = b["session"].as_str().unwrap_or_default();
            let id = b["callId"].as_str().map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
            crate::remote_work::home::tool_call(hub, bot, name, &b["arguments"], session, &id).await
        }
        "memoryCall" => {
            crate::chat::memory::tool_call(hub, str_arg(&b, "botId")?, str_arg(&b, "name")?, &b["arguments"]).await?
        }
        "chatCall" => {
            let (bot, name) = (str_arg(&b, "botId")?, str_arg(&b, "name")?);
            // A thread's `work_status` is its own, of its siblings (`work::asks`).
            let peer = work::asks::takes(hub, bot, name)?;
            if !peer {
                work::refuse_chat_only(hub, bot, name)?;
            }
            if peer {
                work::asks::status(hub, bot).await?
            } else if work::TOOLS.contains(&name) {
                work::call(hub, bot, name, &b["arguments"]).await?
            } else if work::plan::tools::is_plan_tool(name) {
                work::plan::tools::call(hub, bot, name, &b["arguments"])?
            } else if name == "report_conclusion" {
                crate::chat::team::conclusion::submission::submit(hub, bot, &b["arguments"])?
            } else if name == "send_message" {
                crate::chat::send::call(hub, bot, &b["arguments"]).await?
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
            if name != "list_bots" {
                bail!("use chat.send_message with a recipient");
            }
            let bot = work::acting_as(hub, caller, name)?;
            crate::chat::team::list_bots(hub, &bot, caller, &b["arguments"]).await?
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
        // What a task was handed out with and what was said about it since, for its details (`opened`: as they open).
        "taskWords" => work::words(hub, str_arg(&b, "botId")?, str_arg(&b, "taskId")?, b["opened"] == true)?,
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
            if let Some(row) = hub.store.bot(bot)?.filter(|row| !row.deleted && row.config.owned_by.is_some()) {
                let entries = across::reading::history(hub, &row.config, before, limit).await?;
                return Ok(ControlFlow::Break(json!({"entries": entries})));
            }
            let entries = hub.store.history(bot, before, limit)?;
            let shown: Vec<_> = entries.iter().map(|e| timeline::wire(&hub.store, e)).collect();
            json!({"entries":shown})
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
        // The user's answer on a folder trust card (`market::folder_trust`): `trust` true lets the bot's agent trust
        // the folder from now on, false is Not now.
        "answerFolderTrust" => {
            let id = str_arg(&b, "entryId")?.to_owned();
            let trust = b["trust"].as_bool().context("`trust` is required")?;
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || crate::market::folder_trust::answer(&hub, &id, trust)).await??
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
        // A bot as it is now, its agent's own settings read again: they change without the host (a settings page opening).
        "botSandbox" => {
            let (hub, id) = (hub.clone(), str_arg(&b, "botId")?.to_owned());
            let bot = tokio::task::spawn_blocking(move || hub.bot_value(&id)).await?;
            json!({"bot": bot.context("unknown bot")?})
        }
        // The user's change of the bot's Sandbox setting (`hold`, `writable`, `isolateApps`; one left out stays). Only
        // their own clients send it: no sandboxed session's token may (`sandbox::Grant`), and no tool does.
        "setBotSandbox" => {
            let id = str_arg(&b, "botId")?.to_owned();
            let change = serde_json::from_value(b["change"].clone()).context("a Sandbox change")?;
            let hub = hub.clone();
            json!({"bot": tokio::task::spawn_blocking(move || crate::sandbox::set(&hub, &id, change)).await??})
        }
        // The user makes this bot the lead, in place of the one before.
        "setLead" => {
            crate::chat::lead::set(hub, str_arg(&b, "botId")?)?;
            json!({})
        }
        // The user takes the role from this bot, and the computer has no lead. `removed` is false when it no longer led.
        "removeLead" => {
            json!({"removed": crate::chat::lead::remove(hub, str_arg(&b, "botId")?)?})
        }
        "markRead" => {
            let bot = str_arg(&b, "botId")?;
            hub.mark_read(bot)?;
            across::reading::seen(hub, bot);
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
            let upload = id.clone();
            let here = move || crate::chat::uploads::read(&root, &upload, offset, crate::chat::files::CHUNK_SIZE);
            let (data, size) = match tokio::task::spawn_blocking(here).await? {
                Ok(here) => here,
                // One of another computer's group is there, unless it waits here to be sent.
                Err(error) => {
                    let Some((_, owner)) = across::reading::row(hub, str_arg(&b, "botId")?) else { return Err(error) };
                    let which = across::files::Which::Upload(&id);
                    across::files::get(hub, &owner, &owner.group, which, offset).await?
                }
            };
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
                return Ok(ControlFlow::Break(json!({"entry": timeline::wire(&hub.store, &e)})));
            }
            // A thread is written to through its bot and task (`taskId`), never by its own id: what a thread's card's
            // own words did in older apps, counted so a later version shows whether any client still does.
            let Some(row) = hub.store.bot(bot)?.filter(|r| !r.deleted) else { bail!("unknown bot") };
            if row.config.is_thread() {
                crate::analytics::capture(hub, crate::analytics::Event::ThreadMessageMisrouted, serde_json::Map::new());
                bail!("unknown bot");
            }
            if row.config.owned_by.is_some() {
                let entry = send_elsewhere(hub, &row.config, &b).await?;
                return Ok(ControlFlow::Break(json!({"entry": timeline::wire(&hub.store, &entry)})));
            }
            // `replyTo`: the message of this chat it answers, and `replyPart` the text selected in it (`chat::replies`).
            let reply = match b["replyTo"].as_str().filter(|id| !id.is_empty()) {
                Some(id) => Some(crate::chat::replies::quote(&hub.store, bot, id, b["replyPart"].as_str())?),
                None => None,
            };
            let attachments = crate::chat::uploads::resolve_all(&crate::chat::uploads::root(&row.config), &uploads)?;
            let mut data = json!({"text": text, "clientNonce": nonce, "attachments": attachments});
            let pasted = pasted_in(&b, text);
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
                Some(row) if row.config.owned_by.is_some() => {
                    across::writing::act(hub, &row.config, across::writing::Act::Stop).await?;
                }
                Some(row) if row.config.is_group() => crate::chat::rounds::stop(hub, bot),
                _ => hub.stop_bot(bot)?,
            }
            json!({})
        }
        // A message of the user's waiting for its turn: handled now (`steer`, also by the card it answers) or taken back
        // (`unqueue`).
        "steer" | "unqueue" => {
            let (bot, entry_id) = (str_arg(&b, "botId")?, str_arg(&b, "entryId")?.to_owned());
            // One for a group that is away has nothing to be sent now to.
            if across::reading::row(hub, bot).is_some() {
                if method == "steer" || across::writing::take_back(hub, bot, &entry_id, None).is_err() {
                    bail!("that message isn't waiting any more");
                }
                return Ok(ControlFlow::Break(json!({})));
            }
            // `taskId`: the message waits in the thread of one of the bot's own tasks. The caller names the task,
            // never its thread.
            let thread = b["taskId"].as_str().map(|task| work::thread_of(hub, bot, task)).transpose()?;
            // *Send now* on a choice card whose answer waits: that answer, with whoever asked, wherever its card is.
            let on_card =
                if method == "steer" { crate::chat::decision::waiting_answer(&hub.store, &entry_id) } else { None };
            if on_card.is_none() && thread.is_none() && crate::store::is_side_id(bot) {
                bail!("unknown bot");
            }
            let (bot, entry_id) = match on_card {
                Some(answer) => (answer.bot_id, answer.id),
                None => (thread.unwrap_or_else(|| bot.to_owned()), entry_id),
            };
            let queued = hub
                .store
                .entry(&entry_id)
                .filter(|e| e.bot_id == bot && e.kind == EntryKind::User.as_str() && e.data["status"] == "queued");
            if queued.is_none() {
                bail!("that message isn't waiting any more");
            }
            let cmd = if method == "steer" { Cmd::Steer { entry_id } } else { Cmd::Unqueue { entry_id } };
            hub.send_cmd(&bot, cmd)?;
            json!({})
        }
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
            if across::reading::row(hub, bot).is_some() {
                let answer = match across::writing::take_back(hub, bot, &entry_id, Some(ask)) {
                    Ok(recalled) => serde_json::to_value(recalled)?,
                    Err(refused) => json!({"refused": refused}),
                };
                return Ok(ControlFlow::Break(answer));
            }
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
        // The mode the user picked is put in effect now: the running turn, the bot's chat's or with `taskId` that task's
        // thread's, stops and goes on in it (`agent::bot::apply_mode`).
        "applyModeNow" => {
            let bot = str_arg(&b, "botId")?;
            let chat = match b["taskId"].as_str() {
                Some(task) => work::thread_of_task(&hub.store, bot, task).context("this task has no thread")?,
                None => bot.to_owned(),
            };
            // One no actor runs has no turn either.
            if hub.has_actor(&chat) {
                hub.send_cmd(&chat, Cmd::ApplyMode)?;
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
            hub.send_cmd(str_arg(&b, "botId")?, Cmd::NewSession)?;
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
            let (id, emoji) = (str_arg(&b, "entryId")?, str_arg(&b, "emoji")?);
            // A message of another computer's group, by its id here.
            if let Some((row, _)) = id.split_once('@').and_then(|(_, row)| across::reading::row(hub, row)) {
                let act = across::writing::Act::React { message: id, emoji };
                return Ok(ControlFlow::Break(json!({"entry": across::writing::act(hub, &row, act).await?})));
            }
            let e = hub.react(id, emoji)?;
            json!({"entry": timeline::wire(&hub.store, &e)})
        }
        // A press on a decision card (`request_decision`): the choice is the bot's answer and the user's message.
        "respondDecision" => {
            crate::chat::decision::respond(hub, str_arg(&b, "entryId")?, str_arg(&b, "option")?, None).await?
        }
        // The bridge asks what a call whose answer broke off did (`crate::actions`).
        crate::actions::AWAIT => crate::actions::await_call(hub, str_arg(&b, "botId")?, str_arg(&b, "callId")?).await?,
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

/// What `b`, a `send`, says the user pasted of `text` rather than typed: memory never takes it as the user's own words.
fn pasted_in<'a>(b: &'a Value, text: &str) -> Vec<&'a str> {
    let pasted = b["pasted"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::trim);
    pasted.filter(|p| !p.is_empty() && text.contains(p)).collect()
}

/// A `send` to `row`, a group of another computer: the message as that one has it, or as it waits here.
async fn send_elsewhere(hub: &Arc<Hub>, row: &BotConfig, b: &Value) -> Result<Entry> {
    if !b["call"].is_null() {
        bail!("a call with a group works on the computer that has it");
    }
    let text = b["text"].as_str().unwrap_or_default().trim();
    let attachments = crate::chat::uploads::resolve_all(&crate::chat::uploads::root(row), &attachment_ids(b))?;
    let mut data = json!({"text": text, "clientNonce": b["clientNonce"], "attachments": attachments,
        "pasted": pasted_in(b, text)});
    if let Some(id) = b["replyTo"].as_str().filter(|id| !id.is_empty()) {
        data["replyTo"] = across::writing::quote(hub, row, id, b["replyPart"].as_str()).await?;
    }
    across::writing::send(hub, row, data).await
}

#[cfg(test)]
mod tests;
