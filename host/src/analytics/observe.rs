//! What an API call stands for: `api::dispatch` reports each successful call as one event.
//! Values come from a request only when they are fixed names, booleans, counts or catalog ids.

use super::{Event, platform_of};
use crate::api::devices::Caller;
use crate::chat::work::Steer;
use crate::hub::Hub;
use crate::store::BotConfig;
use codync_mem::compaction::Threshold;
use serde::Deserialize;
use serde_json::{Map, Value};

/// Methods that stand for one event with one fixed property.
const FIXED: [(&str, Event, &str, &str); 19] = [
    ("previewWorkflowFile", Event::WorkflowFileReviewed, "outcome", "preview"),
    ("approveWorkflowFile", Event::WorkflowFileReviewed, "outcome", "approved"),
    ("retryWorkflowStep", Event::WorkflowStepRetried, "outcome", "accepted"),
    ("editHandoff", Event::HandoffAnswered, "action", "edit"),
    ("keepConversation", Event::HandoffAnswered, "action", "keep"),
    ("credentialSaveLogin", Event::CredentialSaved, "kind", "login"),
    ("credentialSetOnePassword", Event::CredentialSaved, "kind", "onepassword"),
    ("credentialUpdateConnector", Event::CredentialSaved, "kind", "connector"),
    ("setComposioKey", Event::CredentialSaved, "kind", "composio"),
    ("setVoiceKey", Event::CredentialSaved, "kind", "voice"),
    ("setAgentEnv", Event::CredentialSaved, "kind", "agent_env"),
    ("resetCredentials", Event::CredentialsReset, "outcome", "done"),
    // Never the computer's name, the invite or the recovery code.
    ("networkInvite", Event::NetworkChanged, "action", "invite"),
    ("networkInviteCloud", Event::NetworkChanged, "action", "invite_cloud"),
    ("networkPromote", Event::NetworkChanged, "action", "promote"),
    ("networkRemove", Event::NetworkChanged, "action", "remove"),
    ("networkRecover", Event::NetworkChanged, "action", "recover"),
    ("setNetworkRules", Event::NetworkChanged, "action", "rules"),
    ("networkLeave", Event::NetworkChanged, "action", "leave"),
];

/// Switches the host owns (`setting_changed`): the method and the setting it names.
const SETTINGS: [(&str, &str); 9] = [
    ("setSessionWakes", "session_wakes"),
    ("setCloud", "remote_access"),
    ("setApproval", "approval"),
    ("setHostAutomaticUpdates", "automatic_updates"),
    ("setScreenEnabled", "remote_screen"),
    ("setAssistants", "cloud_assistants"),
    ("setAutoOrder", "auto_order"),
    ("setBotThreadStatus", "bot_thread_status"),
    ("setAutoResend", "auto_resend"),
];

/// `setVoiceServer`'s setting, the one switch whose failure is reported (`failed`).
const VOICE_SERVER: &str = "voice_server";

/// The event an API call stands for, with its properties, read before the call runs.
pub fn observe(caller: &Caller, method: &str, b: &Value) -> Option<(Event, Map<String, Value>)> {
    let mut p = Map::new();
    let event = if let Some(&(_, event, key, value)) = FIXED.iter().find(|f| f.0 == method) {
        // An empty key or token removes the saved one.
        let cleared = matches!(method, "setComposioKey" | "setVoiceKey" | "credentialSetOnePassword")
            && ["key", "token"].iter().all(|k| b[*k].as_str().is_none_or(|v| v.trim().is_empty()));
        if cleared {
            return None;
        }
        // How many rules there are now is `access_rules_changed`'s.
        p.insert(key.into(), value.into());
        event
    } else if let Some(&(_, setting)) = SETTINGS.iter().find(|s| s.0 == method) {
        let on = match method {
            "setApproval" => b["approval"] == "auto",
            "setSessionWakes" => b["on"] == true,
            _ => b["enabled"] == true,
        };
        p.insert("setting".into(), setting.into());
        p.insert("on".into(), on.into());
        if let Some(at) = b["at"].as_u64().filter(|_| method == "setSessionWakes") {
            p.insert("at".into(), at.into());
        }
        Event::SettingChanged
    } else if let Some(steer) = Steer::of_method(method) {
        p.insert("how".into(), serde_json::json!(steer));
        p.insert("by".into(), "user".into());
        if b["via"] == "doubleEsc" {
            p.insert("via".into(), "double_esc".into());
        }
        Event::WorkSteered
    } else {
        call_event(method, b, &mut p)?
    };
    if event == Event::AgentSetupStarted && b["step"] == "login" {
        p.insert("loginMode".into(), serde_json::json!(crate::agent::term::LoginMode::asked(caller, b)));
    }
    let client = if matches!(caller, Caller::Local) { "local" } else { "remote" };
    p.insert("client".into(), client.into());
    Some((event, p))
}

/// The rest of `observe`: one arm per method.
fn call_event(method: &str, b: &Value, p: &mut Map<String, Value>) -> Option<Event> {
    Some(match method {
        "workflowStepEntries" if b["opened"] == true => {
            p.insert("outcome".into(), "loaded".into());
            Event::WorkflowActivityOpened
        }
        "setCloudUrl" | "setVoiceServer" => {
            // The address itself stays off the event. `on` is only whether one of the user's own was saved.
            let on = b["url"].as_str().is_some_and(|url| !url.trim().is_empty());
            let setting = if method == "setCloudUrl" { "remote_access_url" } else { VOICE_SERVER };
            p.insert("setting".into(), setting.into());
            p.insert("on".into(), on.into());
            Event::SettingChanged
        }
        // Reported only when it fails (`failed`). Never the audio, the text, the model or the voice.
        "voiceTranscribe" | "voiceSpeak" => {
            let provider = crate::voice::Provider::parse(b["provider"].as_str()?).ok()?;
            p.insert("provider".into(), serde_json::json!(provider));
            p.insert("kind".into(), (if method == "voiceSpeak" { "speech" } else { "transcription" }).into());
            Event::VoiceRequestFailed
        }
        "createBot" => {
            let group = b["kind"] == "group";
            p.insert("kind".into(), (if group { "group" } else { "bot" }).into());
            if group {
                p.insert("members".into(), b["members"].as_array().map_or(0, Vec::len).into());
            } else {
                p.insert("agent".into(), b["backend"].clone());
                p.insert("model".into(), b["model"].clone());
                if codync_agent::turbo::is_mode(b["backend"].as_str().unwrap_or_default(), b["mode"].as_str()) {
                    p.insert("turbo".into(), true.into());
                }
            }
            Event::BotCreated
        }
        "setUsageShown" => {
            // A successful call names one of the host's own agents.
            p.insert("setting".into(), "usage_shown".into());
            p.insert("agent".into(), b["id"].clone());
            p.insert("on".into(), (b["shown"] == true).into());
            Event::SettingChanged
        }
        "setThreadKeepDays" => {
            p.insert("setting".into(), "thread_keep_days".into());
            p.insert("on".into(), (b["days"].as_u64().unwrap_or(0) > 0).into());
            p.insert("days".into(), b["days"].as_u64().unwrap_or(0).into());
            Event::SettingChanged
        }
        "setUsageOrder" => {
            p.insert("setting".into(), "usage_order".into());
            p.insert("on".into(), true.into());
            Event::SettingChanged
        }
        "updateBot" => Event::BotUpdated,
        "reorderBots" => Event::BotsReordered,
        "setLead" | "removeLead" => {
            p.insert("action".into(), (if method == "setLead" { "picked" } else { "removed" }).into());
            p.insert("outcome".into(), "changed".into());
            Event::LeadChanged
        }
        "renameSection" => {
            // Whether it took the section away; the names never leave the computer.
            p.insert("removed".into(), b["to"].as_str().is_none_or(|t| t.trim().is_empty()).into());
            Event::SectionRenamed
        }
        "setComputerName" => {
            // Whether it went back to the hostname; never the name.
            p.insert("removed".into(), b["name"].as_str().is_none_or(|n| n.trim().is_empty()).into());
            p.insert("outcome".into(), "renamed".into());
            Event::ComputerRenamed
        }
        "deleteBot" => Event::BotDeleted,
        // To a task's thread: what came of it is the answer's to say (`answered`). Never the text.
        "send" if b["taskId"].is_string() => {
            p.insert("attachments".into(), b["attachments"].as_array().map_or(0, Vec::len).into());
            Event::WorkMessaged
        }
        // Never the model's name: whether it went back to the agent's default, and how many settings it carries.
        "setThreadModel" => {
            // Follow the bot: the thread drops its own pick.
            p.insert("follow".into(), (b["follow"] == true).into());
            p.insert("default".into(), b["model"]["id"].as_str().is_none_or(str::is_empty).into());
            p.insert("options".into(), b["model"]["options"].as_object().map_or(0, Map::len).into());
            Event::ThreadModelSwitched
        }
        // What changed (the mode as the agent's own word for it, never content), or `follow`: its bot's again.
        "setThreadOptions" => {
            p.insert("follow".into(), (b["follow"] == true).into());
            if let Some(mode) = b["mode"].as_str() {
                p.insert("mode".into(), mode.into());
            }
            if let Some(fast) = b["fastMode"].as_bool() {
                p.insert("fastMode".into(), fast.into());
            }
            if !b["compaction"].is_null() {
                p.insert(
                    "compaction".into(),
                    Threshold::deserialize(&b["compaction"]).unwrap_or_default().kind().into(),
                );
            }
            Event::ThreadOptionsSet
        }
        // Never the name: only how long it is.
        "renameWork" => {
            p.insert("length".into(), b["title"].as_str().map_or(0, |t| t.trim().chars().count()).into());
            p.insert("by".into(), "user".into());
            Event::ThreadRenamed
        }
        // Send now and Remove on a message that waits in a task's thread.
        "steer" | "unqueue" if b["taskId"].is_string() => {
            p.insert("how".into(), (if method == "steer" { "sendNow" } else { "remove" }).into());
            p.insert("by".into(), "user".into());
            Event::WorkSteered
        }
        "send" => {
            let reply = b["replyTo"].as_str().is_some_and(|t| !t.is_empty());
            p.insert("reply".into(), reply.into());
            // A reply to a part of the message the user selected.
            p.insert(
                "replyPart".into(),
                (reply && b["replyPart"].as_str().is_some_and(|t| !t.trim().is_empty())).into(),
            );
            p.insert("attachments".into(), b["attachments"].as_array().map_or(0, Vec::len).into());
            Event::MessageSent
        }
        "stop" => {
            // How the user stopped it: a press on Stop, or Esc twice in the chat (`doubleEsc`). A fixed name only.
            let via = if b["via"] == "doubleEsc" { "double_esc" } else { "button" };
            p.insert("via".into(), via.into());
            Event::TurnStopped
        }
        "unqueue" => Event::QueuedMessageRemoved,
        "newSession" => {
            // Where the user started it: the bot's menu, or `/new` typed in its chat. A fixed name only.
            let via = if b["via"] == "command" { "command" } else { "menu" };
            p.insert("via".into(), via.into());
            Event::SessionReset
        }
        "respondPermission" => Event::PermissionAnswered,
        "react" => Event::ReactionAdded,
        "saveRoutine" => Event::RoutineSaved,
        "setRoutineEnabled" => {
            p.insert("enabled".into(), b["enabled"].as_bool()?.into());
            Event::RoutineToggled
        }
        "deleteRoutine" => Event::RoutineDeleted,
        "runRoutine" => Event::RoutineRun,
        "retryRoutineRun" => Event::RoutineRetried,
        "continueChain" => Event::ChainContinued,
        // ✕ on a waiting follow-up; the bot's own cancel and its Stop report from `routines::follow_up`.
        "cancelFollowUp" => {
            p.insert("by".into(), serde_json::json!(crate::routines::Cancelled::User));
            Event::FollowUpCancelled
        }
        "botTerminal" => Event::BotTerminalOpened,
        "devServerStop" | "devServerRestart" | "devServerRemove" | "devServerLogs" => {
            let action = method.trim_start_matches("devServer").to_ascii_lowercase();
            p.insert("action".into(), action.into());
            Event::DevServerAction
        }
        "logCall" | "endCall" => {
            p.insert("seconds".into(), b["seconds"].as_u64().unwrap_or(0).into());
            Event::VoiceCallFinished
        }
        "screenPrepare" => Event::RemoteScreenOpened,
        // Handing the screen back is not a takeover.
        "screenTakeover" if b["on"] == true => Event::ScreenTakenOver,
        "installConnector" => {
            // A catalog name is public; a custom connector's URL or command is not.
            let catalog = b["registryName"].as_str().unwrap_or("custom");
            p.insert("connector".into(), catalog.into());
            Event::ConnectorInstalled
        }
        // A Composio app: counted once its connection is active (`answered`).
        "composioConnection" | "composioConnectFields" => {
            p.insert("connector".into(), "composio".into());
            Event::ConnectorInstalled
        }
        // An app card's Connect: an event only when its sign-in couldn't start (`failed`).
        "composioConnect" => Event::AppConnectFailed,
        // A request card's answer: an event only when it didn't complete the card (`failed`).
        "connectorRequestFinish" if b["cancel"] != true => Event::ConnectionRequestFailed,
        "importConnectors" => Event::ConnectorsImported,
        "importBots" => Event::BotsImported,
        "exportBots" => Event::BotsExported,
        "removeConnector" => Event::ConnectorRemoved,
        "updateConnector" => Event::ConnectorUpdated,
        "connectorSignIn" => Event::ConnectorSigninStarted,
        // Asked before every message a remote connector's bridge sends: an event only when the sign-in ended (`failed`).
        "connectorTarget" => Event::ConnectorSignInEnded,
        "connectorDetails" => Event::ConnectorDetailsOpened,
        // Sent only on a change, and recorded only when it is one (`answered`).
        "connectorHealth" => Event::ConnectorHealthChanged,
        "installSkill" => {
            p.insert("custom".into(), (!b["source"].is_string()).into());
            Event::SkillInstalled
        }
        "removeSkill" => Event::SkillRemoved,
        // A bot's `save_skill`: a new skill, or new text for one (`id`).
        "chatCall" if b["name"] == crate::chat::skills::TOOL => {
            let rewrite = crate::chat::skills::rewritten_id(&b["arguments"]).is_some();
            p.insert("change".into(), (if rewrite { "update" } else { "new" }).into());
            Event::SkillWritten
        }
        // A manager's `create_bot` / `update_bot`: the settings it passes, by name, never their values.
        "manageCall" if matches!(b["name"].as_str(), Some("create_bot" | "update_bot")) => {
            let tool = if b["name"] == "create_bot" { "create" } else { "update" };
            p.insert("tool".into(), tool.into());
            let passed = crate::chat::manage::arguments().iter().filter(|k| b["arguments"].get(k.as_str()).is_some());
            p.insert("fields".into(), passed.cloned().collect::<Vec<_>>().into());
            Event::TeamManaged
        }
        // A bot's `publish_artifact`: a new artifact, or a new version of one (`artifact`); never its title.
        "chatCall" if b["name"] == "publish_artifact" => {
            let update = b["arguments"]["artifact"].as_str().is_some_and(|id| !id.is_empty());
            p.insert("change".into(), (if update { "update" } else { "new" }).into());
            Event::ArtifactPublished
        }
        // A bot's `send_file` with text: a voice note inside its message; never the file or the text.
        "chatCall" if b["name"] == "send_file" && b["arguments"]["text"].is_string() => Event::VoiceNoteSent,
        // A bot's message quoting another (`reply_to`; a quoted voice note counts as the voice note); never the id.
        "chatCall"
            if (b["name"] == "send_file" && crate::chat::outbox::reply_to(&b["arguments"]).is_some())
                || (b["name"] == "send_message"
                    && b["arguments"]["to"] == "user"
                    && b["arguments"]["quote"].is_string()) =>
        {
            p.insert("tool".into(), (if b["name"] == "send_file" { "file" } else { "message" }).into());
            Event::BotQuoted
        }
        "agentSetup" | "agentAuthenticate" | "agentAuth" => {
            // Checking the computer's own login is no event; a login profile's check is its sign-in (`answered`).
            let on_profile = b["loginProfile"].is_string();
            if method == "agentAuth" && !on_profile {
                return None;
            }
            // An agent's catalog id; Node.js setup names none.
            if let Some(agent) = b["backend"].as_str().filter(|a| !a.is_empty()) {
                p.insert("agent".into(), agent.into());
            }
            if on_profile {
                p.insert("loginProfile".into(), true.into());
            }
            if method == "agentSetup" { Event::AgentSetupStarted } else { Event::AgentSignedIn }
        }
        // Never the profile's name or id.
        "addLoginProfile" | "renameLoginProfile" | "removeLoginProfile" => {
            let action = method.strip_suffix("LoginProfile").unwrap_or(method);
            p.insert("action".into(), action.into());
            if let Some(agent) = b["backend"].as_str().filter(|a| !a.is_empty()) {
                p.insert("agent".into(), agent.into());
            }
            // A kind the host doesn't know fails the call, and isn't reported.
            if method == "addLoginProfile"
                && let Ok(kind) = crate::agent::login_profiles::Kind::parse(&b["kind"])
            {
                p.insert("kind".into(), serde_json::json!(kind));
            }
            Event::LoginProfileChanged
        }
        // An API key profile's keys: how many were typed and how many came from the login shell, never their
        // names or values.
        "setLoginProfileKeys" => {
            p.insert("action".into(), "keys".into());
            p.insert("typed".into(), b["vars"].as_object().map_or(0, Map::len).into());
            p.insert("imported".into(), b["import"].as_array().map_or(0, Vec::len).into());
            Event::LoginProfileChanged
        }
        // Choices are counted by the actor after publication/delivery, including legacy text replies.
        "installHostUpdate" => {
            p.insert("keeps_work".into(), crate::agent::shim::shim().is_some().into());
            Event::HostUpdateInstalled
        }
        // Never the computer's name, the connector's address or the invite.
        "networkCreate" | "networkJoin" => {
            p.insert("via".into(), (if method == "networkCreate" { "create" } else { "invite" }).into());
            Event::NetworkJoined
        }
        "pairing" => Event::PairingCodeCreated,
        // Approving is `device_paired`, from `cloud::decide`.
        "decideAccessRequest" if b["approve"] == false => Event::AccessRequestDenied,
        "revokeDevice" => Event::DeviceRevoked,
        _ => return None,
    })
}

/// `observe` plus what only the store knows: a resent message (same `clientNonce`) is
/// not a new one, a message names its bot's agent, an edit the settings it changes, a
/// permission answer the kind of option picked, and a phone its platform.
pub fn observe_call(hub: &Hub, caller: &Caller, method: &str, b: &Value) -> Option<(Event, Map<String, Value>)> {
    let (event, mut p) = observe(caller, method, b)?;
    match event {
        // Which chat of the bot's published it: its own, a group's or a thread's.
        Event::ArtifactPublished => {
            let chat = hub.store.bot(b["botId"].as_str().unwrap_or_default()).ok().flatten();
            let source = chat.map_or("chat", |row| row.config.chat_kind());
            p.insert("source".into(), source.into());
        }
        // What the card asks for, and where it is: the bot's own chat, a group's room or a thread.
        Event::ConnectionRequestFailed => {
            let card = hub.store.entry(b["entryId"].as_str()?)?;
            let chat = hub.store.bot(&card.bot_id).ok()??.config;
            p.insert("kind".into(), card.data["connectionRequest"]["kind"].clone());
            p.insert("source".into(), (if chat.is_group() { "group" } else { chat.chat_kind() }).into());
        }
        Event::MessageSent => {
            let bot = b["botId"].as_str().unwrap_or_default();
            let nonce = b["clientNonce"].as_str().unwrap_or_default();
            if !nonce.is_empty() && hub.store.find_by_nonce(bot, nonce).is_some() {
                return None;
            }
            if let Ok(Some(row)) = hub.store.bot(bot) {
                p.insert("kind".into(), (if row.config.is_group() { "group" } else { "bot" }).into());
                if !row.config.is_group() {
                    p.insert("agent".into(), row.config.backend.into());
                }
            }
        }
        Event::BotUpdated => {
            if let Ok(Some(row)) = hub.store.bot(b["id"].as_str().unwrap_or_default()) {
                let mut fields = changed_fields(&row.config, b);
                // The worktree mode picked, an older app's `threadWorktrees` included.
                let mode = crate::hub::patched(&row.config, b).ok().map(|after| after.worktree_mode);
                if let Some(mode) = mode.filter(|mode| *mode != row.config.worktree_mode) {
                    p.insert("worktreeMode".into(), serde_json::json!(mode));
                    if !fields.iter().any(|f| f == "worktreeMode") {
                        fields.push("worktreeMode".into());
                        fields.sort();
                    }
                }
                // Whether the pick turned Antigravity's Turbo on or off (its threads' mode too).
                if let Ok(after) = crate::hub::patched(&row.config, b) {
                    let turbo = |cfg: &BotConfig, mode: Option<&str>| codync_agent::turbo::is_mode(&cfg.backend, mode);
                    let (was, is) =
                        (turbo(&row.config, row.config.mode.as_deref()), turbo(&after, after.mode.as_deref()));
                    if fields.iter().any(|f| f == "mode") && was != is {
                        p.insert("turbo".into(), is.into());
                    }
                    let was = turbo(&row.config, row.config.thread_mode.as_deref());
                    let is = turbo(&after, after.thread_mode.as_deref());
                    if fields.iter().any(|f| f == "threadMode") && was != is {
                        p.insert("threadTurbo".into(), is.into());
                    }
                    // *Compact while idle*'s time (minutes) and size (tokens): the user's own, or the recommended again.
                    let own = |picked: Option<u64>| picked.map_or_else(|| "recommended".into(), Value::from);
                    if after.idle_compaction_after != row.config.idle_compaction_after {
                        p.insert("idleCompactionAfter".into(), own(after.idle_compaction_after.map(u64::from)));
                    }
                    if after.idle_compaction_size != row.config.idle_compaction_size {
                        p.insert("idleCompactionSize".into(), own(after.idle_compaction_size));
                    }
                }
                // Which kind of threshold the user picked, never its size.
                if fields.iter().any(|f| f == "compaction") {
                    let picked = Threshold::deserialize(&b["compaction"]).unwrap_or_default();
                    p.insert("compaction".into(), picked.kind().into());
                }
                // Thread settings turned on or off, and the agent its threads run on.
                if fields.iter().any(|f| f == "threadAgent") {
                    let agent = b["threadAgent"]["backend"].as_str();
                    p.insert("advisorMode".into(), agent.is_some().into());
                    if let Some(agent) = agent {
                        p.insert("threadAgent".into(), agent.into());
                    }
                }
                // The threads at once picked: a count, or `unlimited`.
                if fields.iter().any(|f| f == "maxThreads") {
                    let picked = b["maxThreads"].as_u64().map_or_else(|| "unlimited".into(), Value::from);
                    p.insert("maxThreads".into(), picked);
                }
                // Memory settings: what each was set to (`dreamAgent`: `follow` or the fixed agent's id; `dreamModels`: the
                // agents a model is picked for, never the models).
                let c = &row.config;
                for (key, was) in [("rememberPerson", c.remember_person), ("codyncMemory", c.codync_memory)] {
                    if let Some(on) = b[key].as_bool().filter(|on| *on != was) {
                        p.insert(key.into(), on.into());
                    }
                }
                for key in ["dreamIdleMinutes", "dreamBatch"] {
                    if fields.iter().any(|f| f == key) {
                        p.insert(key.into(), b[key].as_u64().map_or_else(|| "default".into(), Value::from));
                    }
                }
                if fields.iter().any(|f| f == "dreamAgent") {
                    let agent = b["dreamAgent"]["backend"].as_str().map_or("follow", codync_agent::backends::agent_id);
                    p.insert("dreamAgent".into(), agent.into());
                }
                if fields.iter().any(|f| f == "dreamModelRule") {
                    p.insert("dreamModelRule".into(), b["dreamModelRule"].as_str().unwrap_or("cheapest").into());
                }
                if fields.iter().any(|f| f == "dreamModels") {
                    let agents: Vec<String> =
                        b["dreamModels"].as_object().into_iter().flatten().map(|(a, _)| a.clone()).collect();
                    p.insert("dreamModels".into(), agents.into());
                }
                // A usage brake turned on or off, or its percent moved (Usage limits).
                for (key, was) in [
                    ("slowNearLimit", c.slow_near_limit),
                    ("pauseNearLimit", c.pause_near_limit),
                    // The agent's own session messaging allowed or closed again (Limits).
                    ("agentMessaging", c.agent_messaging),
                    ("harnessMcp", c.harness_mcp),
                    // *Compact while idle* and *Keep the cache warm*, beside Summarize long chats.
                    ("idleCompaction", c.idle_compaction),
                    ("cacheWarming", c.cache_warming),
                ] {
                    if let Some(on) = b[key].as_bool().filter(|on| *on != was) {
                        p.insert(key.into(), on.into());
                    }
                }
                let percents = [
                    ("slowNearLimitPercent", c.slow_near_limit_percent),
                    ("pauseNearLimitPercent", c.pause_near_limit_percent),
                ];
                for (key, was) in percents {
                    if let Some(at) = b[key].as_u64().filter(|at| *at != u64::from(was)) {
                        p.insert(key.into(), at.into());
                    }
                }
                // A limit turned on or off (`<key>`), or its number moved (`<key>At`) (Limits).
                for (key, sent) in b["limits"].as_object().into_iter().flatten() {
                    let Some(limit) = crate::store::LimitKey::from_wire(key) else { continue };
                    let was = c.limits.get(limit);
                    if let Some(on) = sent["on"].as_bool().filter(|on| *on != was.on) {
                        p.insert(key.clone(), on.into());
                    }
                    if let Some(at) = sent["at"].as_u64().filter(|at| *at != u64::from(was.at)) {
                        p.insert(format!("{key}At"), at.into());
                    }
                }
                // A save that cleared the bot's own command on the built-in agent it keeps (#786: an app before 2.58.3).
                let kept_agent = b["backend"].as_str().is_none_or(|agent| agent == c.backend);
                let cleared = b.get("command").is_some_and(Value::is_null);
                if c.command.is_some() && c.backend != "custom" && kept_agent && cleared {
                    p.insert("ownCommandCleared".into(), true.into());
                }
                p.insert("fields".into(), fields.into());
            }
        }
        Event::PermissionAnswered => {
            let card = hub.store.entry(b["entryId"].as_str().unwrap_or_default());
            p.insert("choice".into(), choice(card.as_ref().map(|e| &e.data), &b["optionId"]).into());
        }
        _ => {}
    }
    if let Caller::Device { key, .. } = caller {
        p.insert("platform".into(), platform_of(hub, key).into());
    }
    Some((event, p))
}

/// What only the answer tells: how many connectors or bots an import added, whether a Composio app is
/// connected yet (its sign-in is polled until the connection is active), whether a published
/// artifact's card went into its bot's chat, whether a connector edit needed a check, whether a follow-up was
/// still there to cancel, and whether the bot asked to give up the lead role still had it. `None`: not an event.
pub fn answered(event: Event, mut p: Map<String, Value>, answer: &Value) -> Option<Map<String, Value>> {
    match event {
        Event::ConnectorsImported => {
            p.insert("count".into(), answer["items"].as_array().map_or(0, Vec::len).into());
        }
        // The file names its app: only the ones Codync reads leave the computer.
        Event::BotsImported => {
            let source = answer["source"].as_str().filter(|s| matches!(*s, "grok-bot" | "openbot"));
            p.insert("source".into(), source.unwrap_or("other").into());
            for key in ["bots", "groups"] {
                p.insert(key.into(), answer[key].as_array().map_or(0, Vec::len).into());
            }
        }
        Event::BotsExported => {
            for key in ["bots", "groups"] {
                p.insert(key.into(), answer[key].as_u64().unwrap_or(0).into());
            }
        }
        // A bot request gets no card (`card` says why); a quiet update refreshes the card it has.
        Event::ArtifactPublished => {
            let quiet = answer["quiet"] == true;
            p.insert("card".into(), (answer["card"].is_null() && !quiet).into());
            p.insert("quiet".into(), quiet.into());
        }
        Event::ConnectorUpdated => {
            p.insert("outcome".into(), if answer["verify"].is_null() { "saved" } else { "ready" }.into());
        }
        // Whether the saved routine names a folder of its own (kept or just set), never the path.
        Event::RoutineSaved => {
            p.insert("folder".into(), (!answer["routine"]["folder"].is_null()).into());
        }
        // An id it couldn't quote: the message went out without the quote.
        Event::BotQuoted => {
            p.insert("outcome".into(), if answer["warning"].is_null() { "quoted" } else { "unquoted" }.into());
        }
        // A message sent before (the same `clientNonce`) is not a new one.
        Event::WorkMessaged if answer["reopened"].is_null() => return None,
        // Whether it moved to another agent, or another login of the same one; never which.
        Event::ThreadModelSwitched => {
            p.insert("outcome".into(), "switched".into());
            p.insert("agentChanged".into(), (answer["agentChanged"] == true).into());
            p.insert("loginChanged".into(), (answer["loginChanged"] == true).into());
            // A thread on a fallback: its step's model switched, or the thread went back to the login picked.
            p.insert("onFallback".into(), answer["onFallback"].as_str().unwrap_or("no").into());
            // With Thread settings on, the pick leads the threads' chain now.
            p.insert("threadSettings".into(), (answer["threadSettings"] == true).into());
        }
        Event::ThreadRenamed => {
            p.insert("outcome".into(), "renamed".into());
        }
        // Whether it went to the thread alone or to the bot's Thread settings.
        Event::ThreadOptionsSet => {
            p.insert("outcome".into(), "set".into());
            p.insert("applied".into(), answer["applied"].clone());
        }
        Event::WorkMessaged => {
            p.insert("outcome".into(), "sent".into());
            for key in ["reopened", "queued"] {
                p.insert(key.into(), answer[key].clone());
            }
        }
        Event::ConnectorSignInEnded
        | Event::VoiceRequestFailed
        | Event::AppConnectFailed
        | Event::ConnectionRequestFailed => return None,
        Event::ConnectorHealthChanged if answer["changed"] != true => return None,
        Event::ConnectorHealthChanged => {
            for key in ["state", "from", "status", "connector"] {
                p.insert(key.into(), answer[key].clone());
            }
        }
        // Fixed names and a flag only: never the URL, command, keys or tool names.
        Event::ConnectorDetailsOpened => {
            for key in ["source", "signIn", "needsReconnect"] {
                p.insert(key.into(), answer[key].clone());
            }
            p.insert("tools".into(), answer["error"].is_null().into());
        }
        // Another app picked a different lead first: nothing was taken away.
        Event::LeadChanged if answer["removed"] == false => return None,
        // A follow-up that began or was cancelled before the user's ✕ arrived: nothing was dropped.
        Event::FollowUpCancelled if answer["gone"] == true => return None,
        // A login profile's check that still finds it signed out is no sign-in.
        Event::AgentSignedIn if p.contains_key("loginProfile") && answer["signedIn"] != true => return None,
        Event::ConnectorInstalled
            if p.get("connector").and_then(Value::as_str) == Some("composio") && answer["status"] != "active" =>
        {
            return None;
        }
        // Connect again rebuilt an install left with a set value's `{name}` parts unfilled (issue #711).
        Event::ConnectorInstalled if answer["connector"]["rebuilt"] == true => {
            p.insert("outcome".into(), "rebuilt".into());
        }
        _ => {}
    }
    Some(p)
}

/// What a failed call reports: a `network*` call's failure keeps what it was (`via` or
/// `action`) as `network_failed` with `stage` `action`, a registry or custom connector install as `connector_install_failed`, an app card's sign-in that couldn't start as `app_connect_failed`, a request card's answer that didn't complete it as `connection_request_failed`, a connector edit, a login profile, a voice server, a voice request (`voice_request_failed`), a team
/// change, a change of lead, an artifact publish and a message to a task's thread report their category and a credentials reset or a computer rename `other`, never the message; other
/// failures report nothing.
pub fn failed(event: Event, mut p: Map<String, Value>, error: &anyhow::Error) -> Option<(Event, Map<String, Value>)> {
    match event {
        Event::NetworkJoined | Event::NetworkChanged => {
            p.insert("stage".into(), "action".into());
            Some((Event::NetworkFailed, p))
        }
        Event::CredentialsReset | Event::ComputerRenamed | Event::BotsExported => Some(refused(event, p, "other")),
        Event::ConnectorSignInEnded => {
            let ended = error.downcast_ref::<crate::market::oauth::SignInEnded>()?;
            p.insert("connector".into(), ended.connector.clone().into());
            p.insert("reason".into(), serde_json::json!(ended.reason));
            Some((event, p))
        }
        // Its own event, so `connector_installed` keeps counting only installs.
        Event::ConnectorInstalled if p.get("connector").and_then(Value::as_str) != Some("composio") => {
            let category = error.downcast_ref::<crate::market::InstallRefused>().map_or("other", |e| e.category);
            p.insert("error".into(), category.into());
            Some((Event::ConnectorInstallFailed, p))
        }
        // `no_key` (`market::composio`), or what it ran into (`actor_gone`: the chat that asked couldn't go on); never
        // which app or connector.
        Event::AppConnectFailed | Event::ConnectionRequestFailed => {
            p.insert("error".into(), crate::analytics::category(error).into());
            Some((event, p))
        }
        Event::ConnectorUpdated => {
            let category =
                error.downcast_ref::<crate::market::connector_update::EditFailed>().map_or("other", |e| e.category());
            Some(refused(event, p, category))
        }
        // A login profile's `in_use` (removing one bots still run on), `unsupported` (an account for an agent that
        // keeps one sign-in).
        // `read_only`: a plan thread's permissions. `not_started`, `gone`: no thread to write to.
        // `unsupported`: a quote or a call.
        // `not_installed`, `signed_out`: a thread switched to an agent or login that can't run it.
        // `empty`, `too_long`: the name it was given.
        // An artifact's `input` (no path or title), `unknown_artifact` (an id it doesn't have), `unreadable` (the HTML
        // file).
        // A voice request's `timeout`, `unreachable`, `busy` (503 or 429), `refused` (another error).
        // A host update's `bot_working`, `setup_running` (`hub::cut_off::CutOff`): what it would cut off.
        Event::LoginProfileChanged
        | Event::HostUpdateInstalled
        | Event::LeadChanged
        | Event::WorkMessaged
        | Event::ThreadModelSwitched
        | Event::ThreadOptionsSet
        | Event::ThreadRenamed
        | Event::ArtifactPublished
        | Event::VoiceRequestFailed
        | Event::WorkflowFileReviewed
        | Event::WorkflowActivityOpened
        | Event::WorkflowStepRetried
        | Event::TeamManaged => Some(refused(event, p, crate::analytics::category(error))),
        Event::SettingChanged if p.get("setting").and_then(Value::as_str) == Some(VOICE_SERVER) => {
            Some(refused(event, p, crate::analytics::category(error)))
        }
        _ => None,
    }
}

/// A failed call's event: `outcome` `failed`, why in `error`.
fn refused(event: Event, mut p: Map<String, Value>, category: &str) -> (Event, Map<String, Value>) {
    p.insert("outcome".into(), "failed".into());
    p.insert("error".into(), category.into());
    (event, p)
}

/// The bot settings a patch changes, by name (never their values), sorted.
fn changed_fields(stored: &BotConfig, patch: &Value) -> Vec<String> {
    let Ok(Value::Object(before)) = serde_json::to_value(stored) else { return vec![] };
    let mut merged = before.clone();
    for (k, v) in patch.as_object().into_iter().flatten() {
        merged.insert(k.clone(), v.clone());
    }
    // Read back as a bot: unknown keys fall away, and a value written another way (`null` for
    // `false`, `""` for the bot's own workspace) counts as unchanged.
    let Ok(mut after) = serde_json::from_value::<BotConfig>(Value::Object(merged)) else { return vec![] };
    if !after.is_group() && after.cwd.is_empty() {
        after.cwd = crate::agent::workspace::path(&after.id).to_string_lossy().into_owned();
    }
    let Ok(Value::Object(after)) = serde_json::to_value(after) else { return vec![] };
    let mut fields: Vec<String> = patch
        .as_object()
        .into_iter()
        .flatten()
        .map(|(k, _)| k)
        .filter(|k| !matches!(k.as_str(), "id" | "createdAt") && after.get(*k) != before.get(*k))
        .cloned()
        .collect();
    fields.sort();
    fields
}

/// The kind of option a permission answer picked (ACP's `kind`), from its card.
fn choice(card: Option<&Value>, option: &Value) -> &'static str {
    let kind = card
        .and_then(|c| c["options"].as_array())
        .and_then(|o| o.iter().find(|o| !option.is_null() && o["optionId"] == *option))
        .and_then(|o| o["kind"].as_str());
    match kind {
        Some("allow_once") => "allow_once",
        Some("allow_conversation") => "allow_conversation",
        Some("allow_always") => "allow_always",
        Some("reject_once") => "reject_once",
        Some("reject_always") => "reject_always",
        _ => "other",
    }
}

#[cfg(test)]
mod tests;
