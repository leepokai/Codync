//! Methods about this computer itself: host updates, hello/sync, agents and setup
//! terminals, usage, folders, voice and the remote screen.

use super::devices::Caller;
use super::str_arg;
use crate::LockExt;
use crate::hub::Hub;
use crate::usage;
use anyhow::{Context, Result, anyhow, bail};
use codync_agent::backends;
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "hostUpdateStatus" => crate::update::status()?,
        "checkHostUpdate" => crate::update::check().await?,
        "setHostAutomaticUpdates" => {
            crate::update::set_automatic(b["enabled"].as_bool().context("enabled must be a boolean")?)?
        }
        "installHostUpdate" => {
            let port = hub.port;
            let force = b["force"].as_bool().unwrap_or(false);
            if !force && hub.busy() {
                bail!("A bot is working on this computer. Update it once the bot is done.");
            }
            tokio::task::spawn_blocking(move || crate::update::request_install(port, force)).await??;
            json!({"scheduled": true})
        }
        "voiceStatus" => crate::voice::status(&hub.store)?,
        "setVoiceKey" => {
            let provider = crate::voice::Provider::parse(str_arg(&b, "provider")?)?;
            crate::voice::set_key(&hub.store, provider, b["key"].as_str().unwrap_or_default()).await?
        }
        // The agents come back checked again: a sign-in that used a deleted key is gone.
        "resetCredentials" => {
            let removed = crate::market::vault::reset(hub.clone()).await?;
            crate::agent::login_profiles::keys::forget_all(&hub.store)?;
            crate::market::agent_sign_in::refresh(hub).await;
            json!({"removed": removed, "backends": agents(hub).await?})
        }
        "setVoiceServer" => {
            let provider = crate::voice::Provider::parse(str_arg(&b, "provider")?)?;
            crate::voice::set_server(&hub.store, provider, b["url"].as_str().unwrap_or_default()).await?
        }
        "voiceSession" => {
            let provider = crate::voice::Provider::parse(str_arg(&b, "provider")?)?;
            crate::voice::session(&hub.store, provider, str_arg(&b, "model")?, str_arg(&b, "voice")?).await?
        }
        "voiceModels" => {
            crate::voice::models(&hub.store, crate::voice::Provider::parse(str_arg(&b, "provider")?)?).await?
        }
        "voiceTranscribe" => {
            let provider = crate::voice::Provider::parse(str_arg(&b, "provider")?)?;
            crate::voice::transcribe(&hub.store, provider, str_arg(&b, "model")?, str_arg(&b, "audio")?).await?
        }
        "voiceSpeak" => {
            let provider = crate::voice::Provider::parse(str_arg(&b, "provider")?)?;
            crate::voice::speak(
                &hub.store,
                provider,
                str_arg(&b, "model")?,
                str_arg(&b, "voice")?,
                str_arg(&b, "text")?,
            )
            .await?
        }
        "hello" => {
            let port = hub.port;
            let icons = crate::icons::snapshot(&hub.store)?;
            let mut hello = json!({
                "hostId": hub.host_id,
                "computerId": hub.identity.computer_id(),
                "signKey": hub.identity.sign_pub_b64(),
                "boxKey": hub.identity.box_pub_b64(),
                // Only where a phone may use it: in no account, phones go over Wi-Fi or Tailscale.
                "cloud": crate::remote::owner::url_for_phones(hub, caller.device_key()),
                "name": crate::remote::managed::computer_name(&hub.store),
                "version": env!("CARGO_PKG_VERSION"),
                "minApp": crate::compat::MIN_APP,
                // What a client's copy of the conversation was synced under; it holds across versions.
                "schema": crate::store::SCHEMA,
                // Whether `installHostUpdate` can update this computer, from here or a phone.
                "canUpdate": tokio::task::spawn_blocking(crate::update::installable).await?,
                // The latest release, so a phone can say whether this computer is current (null: unknown).
                "latestVersion": tokio::task::spawn_blocking(crate::update::latest_version).await?,
                "os": std::env::consts::OS,
                "device": crate::remote::managed::computer_device(&hub.store).await?,
                "home": dirs::home_dir().map(|p| p.to_string_lossy().into_owned()),
                "backends": agents(hub).await?,
                // Installs running on their own (or just ended), so the agent list shows them.
                "agentSetups": hub.terms.setups(),
                "icons": icons.icons,
                "iconsRevision": icons.icons_revision,
                "rev": hub.store.current_rev(),
                "screen": hub.screen.state(),
                "analytics": hub.analytics.state(),
                // The user can start a thread with a bot themselves (`startThread`).
                "startThread": true,
                // A thread may start without a bot, on an agent the user names (`startThread` without `botId`).
                "threadsWithoutBot": true,
                // A thread may be started to build one workflow (`startThread` with `setup.workflow`).
                "workflowThreads": true,
                // A thread may be started on a login of its agent (`startThread` with `setup.loginProfile`).
                "threadLogins": true,
                // A thread may start with files (`startThread` with `attachments`, uploaded without `botId` for one
                // without a bot).
                "threadFiles": true,
                // `updateBot` checks `expectedLoginProfile` against the saved bot under its write lock.
                "modelManagerApplyGuard": true,
                "routineFolder": true,
                // Bots have `projects` and `worktreeMode`, and `add_task` takes a folder.
                "projects": true,
                // `startThread`'s `setup.place` (`here` | `worktree`) picks where a thread works over its bot's worktree mode.
                "threadPlace": true,
                // A new worktree gets the main checkout's `.worktreeinclude` files and the bot's `sharedFolders` linked.
                "worktreeFill": true,
                // A thread without a bot and no folder picked works in a folder of its own: the app sends no `cwd`.
                "threadFolders": true,
                // Phones may list the apps given MCP access and revoke one (`mcpClients`, `mcpClientRevoke`).
                "mcpAccess": true,
                // A bot's `maxThreads` may be `null`: no limit on its threads at once (`updateBot`).
                "unlimitedThreads": true,
                // A thread's work row names its `model` (and `loginProfile`), which `setThreadModel` switches.
                "threadModel": true,
                // Whether a bot with a new message moves to the top of the roster (`setAutoOrder`).
                "autoOrder": hub.auto_order(),
                // How many days after it last ended a thread is deleted, 0 never, 30 until the user chooses
                // (`setThreadKeepDays`); a host that says it also lists older threads (`olderThreads`).
                "threadKeepDays": crate::chat::work::archive::keep_days(&hub.store),
                // `resetCredentials` can be used here (a Codync Cloud computer's keeper holds its credentials).
                "credentialsReset": !crate::remote::managed::is_managed(&hub.store),
                // Before 2.41.0, apps called `joinAccount` when this was true. It takes a certificate now, which they
                // don't send, so they aren't told to.
                "joinAccount": false,
                // A signed-in phone may offer to bring this computer into its account (`joinAccount`).
                "canJoinAccount": crate::remote::owner::can_join(hub),
                // Shells out to `tailscale`: keep it off the async workers.
                "urls": tokio::task::spawn_blocking(move || crate::service::addresses(port)).await?,
                "workflows": true,
            });
            // `setThreadModel` also takes the thread's agent and login (`backend`, `loginProfile`). Set apart:
            // the object above is as long as `json!` takes.
            // `registerDevice` takes `level`, `alert` events name the levels that sound, and a bot may set
            // `notificationLevel`.
            hello["notificationLevels"] = true.into();
            hello["threadAgent"] = true.into();
            // `exportBots` writes this computer's bots to a file Import bots… reads.
            hello["botExport"] = true.into();
            // The user may rename their threads (`renameWork`); a thread's work row carries how full its context is
            // (`context`) when its agent says. (Past `json!`'s recursion limit.)
            hello["renameThreads"] = true.into();
            // A routine's run takes the user's messages like any thread: its row's `talk` false means only that its
            // thread isn't there (yet), so a client says nothing about the routine (an older host's run takes none).
            hello["routineRunsTalk"] = true.into();
            // A bot's `maxThreads` may be any count up to this (`updateBot`); a host without it takes up to 6.
            hello["maxThreadsLimit"] = crate::store::MAX_THREADS.into();
            // Plan threads (`chat::work::plan`): `/plan`, `readPlan`, plan rows on `work`.
            hello["planThreads"] = true.into();
            // Bots' agents run under shims, so an update (or any restart) doesn't stop their turns.
            hello["keepsWork"] = crate::agent::shim::shim().is_some().into();
            // Whether the Threads lists show bot-started threads' status marks (`setBotThreadStatus`).
            hello["botThreadStatus"] = hub.bot_thread_status().into();
            // Fallbacks: a turn every agent rests for waits for the first to recover; picks in a chat
            // (`setChatModel`) and a thread's Follow the bot (`setThreadModel` with `follow`).
            hello["autoResend"] = hub.auto_resend().into();
            hello["chatModel"] = true.into();
            hello["threadFollow"] = true.into();
            // A thread's permissions, Fast mode and compaction change in its model panel (`setThreadOptions`), and
            // Thread settings have their own (`threadMode`, `threadFastMode`, `threadCompaction`).
            hello["threadOptions"] = true.into();
            hello
        }
        "refreshBackends" => {
            crate::agent::refresh_search_path(hub).await?;
            crate::market::agent_sign_in::refresh(hub).await;
            json!({"backends": agents(hub).await?})
        }
        // A new login profile for an agent, not signed in yet: `kind` is `account` (its sign-in follows:
        // `agentSetup` or `agentAuthenticate` with it) or `apiKey` (`setLoginProfileKeys` gives it its keys).
        "addLoginProfile" => {
            let kind = crate::agent::login_profiles::Kind::parse(&b["kind"])?;
            let profile = crate::agent::login_profiles::add(&hub.store, str_arg(&b, "backend")?, kind).await?;
            json!({"loginProfile": profile, "backends": agents(hub).await?})
        }
        // The user's name for a login profile, or with no `loginProfile` for the agent's default one; empty clears it.
        "renameLoginProfile" => {
            let name = b["name"].as_str().unwrap_or_default();
            let profile = b["loginProfile"].as_str();
            crate::agent::login_profiles::rename(&hub.store, str_arg(&b, "backend")?, profile, name)?;
            usage::login_profiles_changed(hub);
            json!({"backends": agents(hub).await?})
        }
        // An API key profile's variables: `vars` typed by the user (an empty value removes one), and `import`, names
        // whose values the host reads from the login shell now. Values never come back.
        "setLoginProfileKeys" => {
            let none = serde_json::Map::new();
            let typed = b["vars"].as_object().unwrap_or(&none);
            let import: Vec<String> = match &b["import"] {
                Value::Null => Vec::new(),
                names => serde_json::from_value(names.clone()).context("`import` is a list of variable names")?,
            };
            let id = str_arg(&b, "loginProfile")?;
            let mut status = crate::market::agent_sign_in::set_keys(hub, id, typed, &import).await?;
            status["backends"] = agents(hub).await?.into();
            status
        }
        // The names (never the values) of the login shell's variables an API key profile can import.
        "loginShellVariables" => json!({"names": crate::agent::login_profiles::keys::shell_names().await?}),
        "removeLoginProfile" => {
            crate::agent::login_profiles::remove(hub, str_arg(&b, "loginProfile")?).await?;
            usage::login_profiles_changed(hub);
            json!({"backends": agents(hub).await?})
        }
        "usage" => {
            if b["refresh"].as_bool().unwrap_or(false) {
                usage::refresh(hub).await;
            }
            serde_json::to_value(hub.usage.locked().visible())?
        }
        // Whether the Usage screens list this agent's limits.
        "setUsageShown" => {
            let id = str_arg(&b, "id")?.to_owned();
            let shown = b["shown"].as_bool().context("shown is required")?;
            let hub = hub.clone();
            let usage = tokio::task::spawn_blocking(move || {
                usage::set_shown(&hub, &id, shown)?;
                anyhow::Ok(hub.usage.locked().visible())
            })
            .await??;
            serde_json::to_value(usage)?
        }
        // The order the Usage screens list the agents in.
        "setUsageOrder" => {
            let ids: Vec<String> = serde_json::from_value(b["ids"].clone()).context("ids is required")?;
            let hub = hub.clone();
            let usage = tokio::task::spawn_blocking(move || {
                usage::set_order(&hub, &ids)?;
                anyhow::Ok(hub.usage.locked().visible())
            })
            .await??;
            serde_json::to_value(usage)?
        }
        "listDirs" => {
            let path = b["path"].as_str().map(std::path::PathBuf::from);
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || super::folders::listing(&hub.store, path)).await??
        }
        "selectWorkspace" => {
            let path = str_arg(&b, "path")?.to_owned();
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || super::folders::select(&hub.store, &path)).await??
        }
        "agentSetup" => {
            let step: crate::agent::term::Step =
                serde_json::from_value(b["step"].clone()).context("`step` is install or login")?;
            let (cols, rows) = term_size(&b);
            // Node.js belongs to the computer, not to one agent.
            let backend = if step == crate::agent::term::Step::Node { "" } else { str_arg(&b, "backend")? };
            let term = match b["loginProfile"].as_str().filter(|_| step == crate::agent::term::Step::Login) {
                Some(id) => {
                    let command = crate::agent::login_profiles::login_command(&hub.store, id).await?;
                    hub.terms.sign_in_account(backend, id, &command, cols, rows)?
                }
                None => hub.terms.start(backend, step, b["method"].as_str(), cols, rows).await?,
            };
            json!({"term": term})
        }
        "agentModels" if b["backend"] == "custom" => crate::agent::auth::custom_models(),
        "agentModels" => {
            use crate::agent::auth::ModelListWanted;
            let wanted = if b["refresh"] == true { ModelListWanted::New } else { ModelListWanted::Kept };
            let backend = str_arg(&b, "backend")?.to_owned();
            let login_profile = login_profile_arg(&b)?.map(str::to_owned);
            let bot_id = b["botId"].as_str().map(str::to_owned);
            let mut catalog =
                crate::agent::auth::shared_models(hub, &backend, login_profile.as_deref(), wanted).await?;
            if backend == "antigravity"
                && let Some(bot_id) = bot_id
            {
                let hub = hub.clone();
                let allowed = tokio::task::spawn_blocking(move || {
                    allow_turbo(&hub, &backend, login_profile.as_deref(), Some(&bot_id))
                })
                .await?;
                if allowed {
                    codync_agent::turbo::append_to(&mut catalog);
                }
            }
            catalog
        }
        // Whether `model` and its settings, applied on that computer and login, are ones the agent offers there: the
        // host's own judgement (`check_options`), so no client keeps its own copy of that rule. A custom command has
        // no catalog, and a plan with neither a model nor settings has nothing to check: both are ok unread.
        "checkModelOptions" => {
            use crate::agent::auth::ModelListWanted;
            let backend = str_arg(&b, "backend")?;
            let model = b["model"].as_str().filter(|m| !m.trim().is_empty());
            let options = b["modelOptions"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(id, value)| {
                    let value = value.as_str().with_context(|| format!("`modelOptions.{id}` must be a string"))?;
                    Ok((id.as_str(), value))
                })
                .collect::<Result<Vec<_>>>()?;
            if backend == "custom" || (model.is_none() && options.is_empty()) {
                json!({"ok": true})
            } else {
                // A fresh list: a model or value the agent added or dropped since an old one was read is judged by
                // what it offers now.
                let catalog =
                    crate::agent::auth::shared_models(hub, backend, login_profile_arg(&b)?, ModelListWanted::New)
                        .await?;
                model_options_verdict(&catalog, model, &options)
            }
        }
        // What an agent brings on one login: the account's MCP servers and the shared ones, each with its state.
        "agentMcp" => {
            let backend = str_arg(&b, "backend")?;
            crate::agent::mcp_status::agent_mcp(hub, backend, login_profile_arg(&b)?, b["refresh"] == true).await?
        }
        // A login profile's own sign-in state: `{signedIn, loginProfile}`, and the agent list it changed.
        "agentAuth" if b["loginProfile"].is_string() => {
            let id = str_arg(&b, "loginProfile")?;
            let mut status = crate::market::agent_sign_in::check_login_profile(hub, id).await?;
            status["backends"] = agents(hub).await?.into();
            status
        }
        // An account login profile whose agent signs itself in (a browser on this computer): the same answer once
        // it's done.
        "agentAuthenticate" if b["loginProfile"].is_string() => {
            let mut status = crate::market::agent_sign_in::sign_in_account(hub, str_arg(&b, "loginProfile")?).await?;
            status["backends"] = agents(hub).await?.into();
            status
        }
        "agentAuth" | "agentAuthenticate" | "setAgentEnv" => {
            let backend = str_arg(&b, "backend")?;
            let status = match method {
                "agentAuth" => crate::agent::auth::check(&hub.store, backend).await?,
                "agentAuthenticate" => crate::agent::auth::authenticate(hub, backend, str_arg(&b, "method")?).await?,
                _ => {
                    let vars = b["vars"].as_object().ok_or_else(|| anyhow!("`vars` is required"))?;
                    crate::agent::auth::set_env(&hub.store, backend, vars).await?
                }
            };
            // Chats that asked the user to sign in get their messages answered now.
            if status["signedIn"] == true {
                crate::market::agent_sign_in::agent_signed_in(hub, backend)?;
            }
            status
        }
        "termInput" => {
            hub.terms.write(str_arg(&b, "term")?, str_arg(&b, "data")?)?;
            json!({})
        }
        "termResize" => {
            let (cols, rows) = term_size(&b);
            hub.terms.resize(str_arg(&b, "term")?, cols, rows)?;
            json!({})
        }
        "termClose" => {
            hub.terms.close(str_arg(&b, "term")?);
            json!({})
        }
        "screenStatus" => hub.screen.state(),
        "requestScreenPermission" => hub.screen.request_permission(&b).await?,
        "screenPrepare" => {
            if !hub.screen.enabled() {
                bail!("Remote screen is turned off on this computer.");
            }
            let ice = if b["relay"].as_bool().unwrap_or(false) {
                crate::remote::cloud::screen_ice(hub, caller.device_key()).await?
            } else {
                crate::screen::IceConfig::default()
            };
            let result = hub.screen.prepare(caller.device_key(), ice, b["trickle"].as_bool().unwrap_or(false))?;
            let session = result["session"].as_str().context("missing screen session")?.to_owned();
            tokio::spawn(crate::screen::watch_viewer(hub.clone(), session, caller.device_key().to_owned()));
            result
        }
        "screenOffer" => {
            let display = b["display"].as_u64().and_then(|d| u32::try_from(d).ok());
            hub.screen.offer(caller.device_key(), str_arg(&b, "sdp")?, str_arg(&b, "session")?, display).await?
        }
        "screenCandidate" => {
            let candidate = serde_json::from_value(b["candidate"].clone())?;
            hub.screen.candidate(str_arg(&b, "session")?, caller.device_key(), candidate).await?;
            json!({})
        }
        "screenClose" => {
            let session = str_arg(&b, "session")?;
            if hub.screen.owns_session(session, caller.device_key()) {
                hub.screen.close(session).await?;
            }
            json!({})
        }
        "screenTakeover" => {
            hub.screen.takeover(caller.device_key(), b["on"].as_bool().unwrap_or(false));
            hub.screen.state()
        }
        "setAnalytics" => {
            hub.analytics.set_enabled(&hub.store, b["enabled"].as_bool().unwrap_or(false))?;
            crate::remote::managed::share_analytics(hub);
            json!({"enabled": hub.analytics.state()})
        }
        "track" => {
            crate::analytics::track(hub, &b)?;
            json!({})
        }
        "reportError" => {
            crate::analytics::errors::report(hub, &b)?;
            json!({})
        }
        "setComputerName" => {
            crate::remote::managed::rename(hub, b["name"].as_str().unwrap_or_default())?;
            json!({"name": crate::remote::managed::computer_name(&hub.store)})
        }
        "setThreadKeepDays" => {
            let days = b["days"].as_u64().and_then(|d| u32::try_from(d).ok()).context("days must be a whole number")?;
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || crate::chat::work::archive::set_keep_days(&hub, days)).await??;
            json!({"days": days})
        }
        "setAutoOrder" => {
            hub.set_auto_order(b["enabled"].as_bool().context("enabled must be a boolean")?)?;
            json!({"enabled": hub.auto_order()})
        }
        "setBotThreadStatus" => {
            hub.set_bot_thread_status(b["enabled"].as_bool().context("enabled must be a boolean")?)?;
            json!({"enabled": hub.bot_thread_status()})
        }
        "setAutoResend" => {
            hub.set_auto_resend(b["enabled"].as_bool().context("enabled must be a boolean")?)?;
            json!({"enabled": hub.auto_resend()})
        }
        "setScreenEnabled" => {
            hub.screen.set_enabled(&hub.store, b["enabled"].as_bool().unwrap_or(false)).await?;
            hub.screen.state()
        }
        "computerTools" => crate::screen::computer_tools(hub, b["botId"].as_str().unwrap_or_default()).await,
        "computerCall" => {
            let args = b.get("arguments").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({}));
            crate::screen::computer(hub, str_arg(&b, "botId")?, str_arg(&b, "name")?, args).await?
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

/// Whether a model and its settings are ones the agent offers on that login, judged here so no client restates the
/// rule: `{ok: true}`, or the model manager's own kind for the refusal - `modelMissing` (that agent doesn't list the
/// model) or `settingsRejected` (it lists the model, not those values).
fn model_options_verdict(catalog: &Value, model: Option<&str>, options: &[(&str, &str)]) -> Value {
    let refused = |kind: &str| json!({"ok": false, "refusal": kind});
    // The model alone first, so an unlisted model is `modelMissing` whatever settings come with it.
    if codync_agent::acp::models::check_options(catalog, model, std::iter::empty()).is_err() {
        return refused("modelMissing");
    }
    match codync_agent::acp::models::check_options(catalog, model, options.iter().copied()) {
        Ok(()) => json!({"ok": true}),
        Err(_) => refused("settingsRejected"),
    }
}

/// The agents this computer can run, each with its login profiles.
async fn agents(hub: &Hub) -> Result<Vec<Value>> {
    let mut agents = backends::list_async().await?;
    crate::agent::login_profiles::annotate(&hub.store, &mut agents);
    crate::agent::mcp_status::annotate(&mut agents);
    Ok(agents)
}

pub(super) fn term_size(b: &Value) -> (u16, u16) {
    let dim = |k: &str, default: u16| b[k].as_u64().and_then(|v| u16::try_from(v).ok()).unwrap_or(default);
    (dim("cols", 80), dim("rows", 24))
}

fn allow_turbo(hub: &Hub, backend: &str, login_profile: Option<&str>, bot_id: Option<&str>) -> bool {
    if backend != "antigravity" {
        return false;
    }
    let Some(row) = bot_id.and_then(|id| hub.store.bot(id).ok().flatten()).filter(|row| !row.deleted) else {
        return false;
    };
    let own_command =
        row.config.backend == backend && row.config.command.as_deref().is_some_and(|c| !c.trim().is_empty());
    let thread_restricted =
        row.config.is_thread() && crate::chat::work::access_of(hub, &row.config) != codync_network::Access::Allow;
    !row.config.is_group()
        && !row.config.plan
        && !own_command
        && !thread_restricted
        && hub.ceilings.allows_automatic_approval(&row.config.id)
        && crate::agent::bot::antigravity_cli_usable(&hub.store, login_profile)
}

fn login_profile_arg(b: &Value) -> Result<Option<&str>> {
    match &b["loginProfile"] {
        Value::Null => Ok(None),
        Value::String(s) => Ok((!s.is_empty()).then_some(s.as_str())),
        _ => bail!("`loginProfile` must be a string"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_models_login_profile_arg_is_backward_compatible() {
        assert_eq!(login_profile_arg(&json!({"backend": "gemini"})).unwrap(), None);
        assert_eq!(login_profile_arg(&json!({"backend": "gemini", "loginProfile": null})).unwrap(), None);
        assert_eq!(login_profile_arg(&json!({"backend": "gemini", "loginProfile": ""})).unwrap(), None);
        assert_eq!(login_profile_arg(&json!({"backend": "gemini", "loginProfile": "prof-1"})).unwrap(), Some("prof-1"));
        assert!(login_profile_arg(&json!({"backend": "gemini", "loginProfile": 123})).is_err());
    }

    /// The model manager's per-row verdict: the host's own check, told apart so its rows can say which it was.
    #[test]
    fn a_models_verdict_names_whether_the_model_or_its_settings_were_refused() {
        let catalog = json!({"currentModelId": "opus", "models": [
            {"id": "opus", "options": [{"id": "effort", "values": [{"id": "low"}, {"id": "high"}]}]},
            {"id": "haiku", "options": []}]});
        assert_eq!(model_options_verdict(&catalog, None, &[]), json!({"ok": true}));
        assert_eq!(model_options_verdict(&catalog, Some("opus"), &[("effort", "high")]), json!({"ok": true}));
        // A model that login's agent doesn't list, with or without settings.
        assert_eq!(model_options_verdict(&catalog, Some("gpt"), &[]), json!({"ok": false, "refusal": "modelMissing"}));
        assert_eq!(
            model_options_verdict(&catalog, Some("gpt"), &[("effort", "high")]),
            json!({"ok": false, "refusal": "modelMissing"})
        );
        // A listed model whose options don't include the value, or the setting at all.
        assert_eq!(
            model_options_verdict(&catalog, Some("opus"), &[("effort", "max")]),
            json!({"ok": false, "refusal": "settingsRejected"})
        );
        assert_eq!(
            model_options_verdict(&catalog, Some("haiku"), &[("effort", "low")]),
            json!({"ok": false, "refusal": "settingsRejected"})
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn allow_turbo_gates_on_bot_eligibility_and_resolved_server() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = std::env::temp_dir().join(format!("codync-allow-turbo-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let agy = dir.join("agy");
        std::fs::write(&agy, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 1.5.25; fi\n").expect("stub agy");
        std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).expect("chmod stub");
        let _search = backends::TestSearchPath::set(dir.clone());

        let hub = crate::chat::calls::context::tests::hub();
        let mut bot = crate::chat::calls::context::tests::bot("b1", "Bot", "/tmp");
        bot.backend = "antigravity".into();
        hub.store.save_bot(&bot).expect("save bot");

        assert!(!allow_turbo(&hub, "antigravity", None, None), "unscoped requests never get Turbo");
        assert!(!allow_turbo(&hub, "claude", None, Some("b1")), "only Antigravity gets Turbo");
        assert!(allow_turbo(&hub, "antigravity", None, Some("b1")), "eligible bot with CLI gets Turbo");

        // A custom command on Antigravity disqualifies Turbo.
        let mut custom = bot.clone();
        custom.command = Some("my-agy acp".into());
        hub.store.save_bot(&custom).expect("save custom");
        assert!(!allow_turbo(&hub, "antigravity", None, Some("b1")));

        // An owner bot on Claude whose Thread settings point at Antigravity is still eligible (`botId` checks owner).
        let mut owner = crate::chat::calls::context::tests::bot("owner", "Owner", "/tmp");
        owner.backend = "claude".into();
        hub.store.save_bot(&owner).expect("save owner");
        assert!(allow_turbo(&hub, "antigravity", None, Some("owner")));

        // A plan thread or Ask/Auto ceiling or external-restricted thread never gets Turbo.
        hub.store.save_bot(&bot).expect("restore bot");
        hub.ceilings.set("b1", codync_network::Access::Ask);
        assert!(!allow_turbo(&hub, "antigravity", None, Some("b1")));
        hub.ceilings.set("b1", codync_network::Access::Allow);

        let mut plan = bot.clone();
        plan.id = "plan-th".into();
        plan.thread_of = Some("b1".into());
        plan.plan = true;
        hub.store.save_bot(&plan).expect("save plan");
        assert!(!allow_turbo(&hub, "antigravity", None, Some("plan-th")));

        let mut ext = bot.clone();
        ext.id = "ext-th".into();
        ext.thread_of = Some("b1".into());
        hub.store.save_bot(&ext).expect("save ext");
        let task = json!({
            "id": "t-ext", "title": "Ext", "brief": "x", "status": "working", "order": 0, "createdAt": 0,
            "startedAt": 1, "thread": "ext-th", "startedBy": {"client": "external", "label": "App", "level": "auto"}
        });
        hub.store.kv_set("work.b1", &Value::Array(vec![task]).to_string()).expect("save work");
        assert!(!allow_turbo(&hub, "antigravity", None, Some("ext-th")));

        // A login profile signed in only through the registry build suppresses Turbo without spawning agy.
        let profile =
            crate::agent::login_profiles::add(&hub.store, "antigravity", crate::agent::login_profiles::Kind::Account)
                .await
                .expect("add profile");
        let pid = profile["id"].as_str().expect("id").to_owned();
        let slot = crate::service::data_dir().join("login-profiles/antigravity").join(&pid);
        let server_dir = slot.join("antigravity-acp");
        std::fs::create_dir_all(&server_dir).expect("slot");
        std::fs::write(server_dir.join("acp_token.json"), "{}").expect("registry token");
        assert!(!allow_turbo(&hub, "antigravity", Some(&pid), Some("b1")));
        std::fs::write(server_dir.join("antigravity-oauth-token"), "tok").expect("agy token");
        assert!(allow_turbo(&hub, "antigravity", Some(&pid), Some("b1")));

        // An observed fallback to Registry on the default login also suppresses Turbo.
        backends::antigravity::note_launch(
            None,
            Some(&backends::LaunchReport {
                server: Some(backends::Server::Registry),
                fallback: Some(backends::antigravity::Fallback::SignedInWithRegistry),
            }),
        );
        assert!(!allow_turbo(&hub, "antigravity", None, Some("b1")));
        backends::antigravity::forget_server(None);
        assert!(allow_turbo(&hub, "antigravity", None, Some("b1")));

        let _ = std::fs::remove_dir_all(&slot);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
