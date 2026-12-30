//! Marketplace methods: connectors, credentials, Composio, skills, and an agent's own gear.

use super::devices::Caller;
use super::str_arg;
use crate::agent::bot::{Cmd, Refresh};
use crate::hub::Hub;
use crate::market;
use crate::market::{Installed, connector_ids, enable_new};
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::ops::ControlFlow;
use std::sync::Arc;

pub(super) async fn call(hub: &Arc<Hub>, caller: &Caller, method: &str, b: Value) -> Result<ControlFlow<Value, Value>> {
    Ok(ControlFlow::Break(match method {
        "credentialUpdateConnector" => {
            let id = str_arg(&b, "id")?;
            let fields = b["fields"].as_object().ok_or_else(|| anyhow!("credential fields are required"))?;
            let rotated = market::update_connectors(&hub.store, |all| {
                let c = all.iter_mut().find(|c| c.id == id).ok_or_else(|| anyhow!("unknown connector"))?;
                let remote = c.command.is_none();
                let values = if remote { &mut c.headers } else { &mut c.env };
                let mut changed = false;
                for (key, value) in fields {
                    if !values.contains_key(key) {
                        bail!("unknown credential field");
                    }
                    let value = value
                        .as_str()
                        .filter(|s| !s.is_empty() && s.len() <= market::MAX_CREDENTIAL_BYTES)
                        .ok_or_else(|| anyhow!("invalid credential value"))?;
                    changed |= values.get(key).is_none_or(|old| old != value);
                    values.insert(key.clone(), value.to_owned());
                }
                if remote && changed {
                    c.new_auth_revision();
                }
                Ok(remote && changed)
            })?;
            // A new key starts over: the check below (or the next message) says how it goes.
            market::health::clear(&hub.store, id);
            let ready = market::verify::verify(&hub.store, id, hub.port).await;
            // A new revision already stopped the bots' running proxies, even when the check fails.
            if ready.is_ok() || rotated {
                refresh_tools_for_bots_using(hub, id, Refresh::Edited);
            }
            ready?
        }
        "credentialStatus" => market::passwords::status(&hub.store)?,
        "credentialLogins" => market::logins::list(&hub.store)?,
        "credentialSaveLogin" => {
            let login = market::logins::save(
                &hub.store,
                str_arg(&b, "site")?,
                b["username"].as_str().unwrap_or_default(),
                str_arg(&b, "password")?,
            )?;
            json!({"login": login.public()})
        }
        "credentialRemoveLogin" => {
            market::logins::remove(&hub.store, str_arg(&b, "id")?)?;
            json!({})
        }
        "credentialSetOnePassword" => {
            market::passwords::set_token(&hub.store, b["token"].as_str().unwrap_or_default()).await?
        }
        "connectorRuntime" => {
            let id = str_arg(&b, "id")?;
            // Registry-backed packages may advance between background checks;
            // refresh just before launch so the new version applies next run.
            market::refresh_connector(&hub.store, id).await;
            let c = market::connectors(&hub.store)?
                .into_iter()
                .find(|c| c.id == id)
                .ok_or_else(|| anyhow!("unknown connector"))?;
            let mut env = serde_json::Map::new();
            for (k, v) in &c.env {
                env.insert(k.clone(), market::passwords::resolve(&hub.store, v).await?.into());
            }
            json!({"command":c.command,"args":c.args,"env":env})
        }
        // `codync-host mcp local` couldn't start a connector for a bot's chat, or it ended before it answered: the chat says so.
        "connectorFailed" => {
            // `paused` is the host's own stage, never sent.
            let stage = serde_json::from_value(b["stage"].clone())
                .ok()
                .filter(|stage| *stage != market::unavailable::Stage::Paused)
                .ok_or_else(|| anyhow!("`stage` is `credentials`, `start` or `exited`"))?;
            market::unavailable::failed(hub, str_arg(&b, "botId")?, str_arg(&b, "id")?, stage, str_arg(&b, "error")?)?;
            json!({})
        }
        // `codync-host mcp local`'s connector answered a session: its failures in a row start over.
        "connectorRan" => {
            market::unavailable::ran(str_arg(&b, "id")?);
            json!({})
        }
        // A relay of the bot's chat recorded what a server lists; a sandboxed session reads it (`mcp::listed`).
        "mcpListed" => {
            crate::mcp::listed::record(&hub.store, &b)?;
            json!({})
        }
        "mcpListing" => crate::mcp::listed::listing(&hub.store, &b)?,
        "connectorCall" => {
            market::requests::call(hub, str_arg(&b, "botId")?, str_arg(&b, "name")?, &b["arguments"]).await?
        }
        "connectorInfo" => market::connector_info(&hub.store, str_arg(&b, "registryName")?).await?,
        "connectorRequestFinish" => market::requests::finish(hub, &b).await?,
        "connectorDetails" => {
            let id = str_arg(&b, "id")?;
            ending_pause(hub, id, market::details::details(&hub.store, id, hub.port)).await?
        }
        // `codync-host mcp remote` telling what the server answered, when that differs from what's recorded.
        "connectorHealth" => {
            let state = serde_json::from_value(b["state"].clone())
                .map_err(|_| anyhow!("`state` is `ok`, `rejected` or `failed`"))?;
            let status = b["status"].as_u64().and_then(|s| u16::try_from(s).ok());
            let id = str_arg(&b, "id")?;
            let change = market::health::record_in(
                &hub.store,
                id,
                str_arg(&b, "authRevision")?,
                b["epoch"].as_u64(),
                state,
                status,
            )?;
            // Analytics names a catalog connector, `custom` for one added by hand: never its URL.
            let connector = market::connectors(&hub.store)?
                .into_iter()
                .find(|c| c.id == id)
                .and_then(|c| c.registry_name)
                .unwrap_or_else(|| "custom".into());
            json!({"changed": change.is_some(), "from": change.and_then(|c| c.from), "state": state, "status": status, "connector": connector})
        }
        "connectorVerify" => {
            let id = str_arg(&b, "id")?;
            ending_pause(hub, id, market::verify::verify(&hub.store, id, hub.port)).await?
        }
        "composioCall" => {
            json!({"result": market::composio::call(&hub.store, str_arg(&b, "botId")?, str_arg(&b, "name")?, &b["arguments"]).await?})
        }
        "composioStatus" => market::composio::status(&hub.store)?,
        "setComposioKey" => market::composio::set_key(&hub.store, b["key"].as_str().unwrap_or_default()).await?,
        "composioToolkits" => {
            market::composio::toolkits(
                &hub.store,
                b["search"].as_str().unwrap_or_default(),
                b["cursor"].as_str().unwrap_or_default(),
            )
            .await?
        }
        "composioConnect" => market::composio::connect(&hub.store, str_arg(&b, "toolkit")?).await?,
        "composioConnectFields" => {
            let fields = b["fields"].as_object().ok_or_else(|| anyhow!("`fields` is required"))?;
            let before = connector_ids(&hub.store)?;
            let r = market::composio::connect_with_fields(
                &hub.store,
                str_arg(&b, "toolkit")?,
                str_arg(&b, "mode")?,
                fields,
            )
            .await?;
            enable_new(hub, Installed::Connectors, &before)?;
            r
        }
        "composioConnection" => {
            let before = connector_ids(&hub.store)?;
            let r = market::composio::connection(&hub.store, str_arg(&b, "id")?).await?;
            enable_new(hub, Installed::Connectors, &before)?;
            r
        }
        "marketConnectors" => {
            market::browse_connectors(
                &hub.store,
                b["search"].as_str().unwrap_or_default(),
                b["cursor"].as_str().unwrap_or_default(),
            )
            .await?
        }
        "marketSkills" => market::browse_skills(&hub.store).await?,
        "connectors" => market::list_connectors(&hub.store)?,
        "importConnectors" => {
            let before = connector_ids(&hub.store)?;
            let added = market::import_connectors(&hub.store, str_arg(&b, "config")?).await?;
            enable_new(hub, Installed::Connectors, &before)?;
            added
        }
        "installConnector" => {
            let before = connector_ids(&hub.store)?;
            let c = if b["registryName"].is_string() {
                market::install_connector(
                    &hub.store,
                    str_arg(&b, "registryName")?,
                    str_arg(&b, "option")?,
                    &b["inputs"],
                )
                .await?
            } else {
                market::add_custom_connector(&hub.store, &b).await?
            };
            enable_new(hub, Installed::Connectors, &before)?;
            json!({"connector": c})
        }
        "setConnectorTimeout" => set_connector_timeout(hub, &b)?,
        "updateConnector" => {
            let id = str_arg(&b, "id")?.trim();
            let revision = auth_revision(hub, id);
            let updated = market::update_connector(&hub.store, id, &b, hub.port).await;
            // Without a check how it runs didn't change, so no bot has anything to pick up. A remote
            // edit is saved before its check: a new revision stopped the bots' proxies even if it failed.
            let refresh = match &updated {
                Ok(updated) => !updated["verify"].is_null(),
                Err(_) => auth_revision(hub, id) != revision,
            };
            if refresh {
                refresh_tools_for_bots_using(hub, id, Refresh::Edited);
            }
            updated?
        }
        "connectorSignIn" => {
            // The browser can only reach this host's loopback page when it runs on this computer.
            let callback = if matches!(caller, Caller::Local) {
                market::oauth::Callback::Host
            } else {
                market::oauth::Callback::App
            };
            market::oauth::start(hub, str_arg(&b, "id")?, callback, b["showsCode"] == true).await?
        }
        "connectorSignInFinish" => {
            let c = market::oauth::finish(&hub.store, str_arg(&b, "state")?, b["code"].as_str(), b["error"].as_str())
                .await?;
            json!({"connector": c.public()})
        }
        "connectorTarget" => {
            market::oauth::target(&hub.store, str_arg(&b, "id")?, b["stale"].as_bool().unwrap_or(false)).await?
        }
        "removeConnector" => {
            let id = str_arg(&b, "id")?;
            let registry = match id.strip_prefix(market::composio::PREFIX) {
                Some(toolkit) => {
                    market::composio::disconnect(&hub.store, toolkit).await?;
                    None
                }
                None => market::remove_connector(&hub.store, id)?,
            };
            market::requests::connector_removed(hub, id, registry.as_deref())?;
            json!({})
        }
        "skills" => market::list_skills(&hub.store),
        // What this agent already has in the user's home. Codync's own skills and connectors stay on the bot.
        "agentGear" => crate::agent::gear::list(hub, b["backend"].as_str().unwrap_or("")).await,
        // Where the agent comes from on this computer: its CLI and version, or the registry build Codync runs.
        "agentInstall" => codync_agent::backends::install_info(b["backend"].as_str().unwrap_or("")).await,
        "skillDetails" => market::skill_details(&hub.store, &b).await?,
        "installSkill" => {
            let before = Installed::Skills.ids(&hub.store)?;
            let s = if b["source"].is_string() {
                market::install_skill(&hub.store, str_arg(&b, "source")?).await?
            } else {
                let text = |k: &str| b[k].as_str().unwrap_or_default();
                market::add_custom_skill(&hub.store, text("name"), text("description"), text("instructions"), None)?
                    .public()
            };
            enable_new(hub, Installed::Skills, &before)?;
            json!({"skill": s})
        }
        "removeSkill" => {
            market::remove_skill(&hub.store, str_arg(&b, "id")?)?;
            json!({})
        }
        _ => return Ok(ControlFlow::Continue(b)),
    }))
}

fn set_connector_timeout(hub: &Hub, b: &Value) -> Result<Value> {
    use market::connector_update::EditFailure::Invalid;

    let id = str_arg(b, "id").map_err(|e| Invalid.error(e))?;
    let value = b.get("toolTimeoutSec").ok_or_else(|| Invalid.error("`toolTimeoutSec` is required"))?;
    let timeout = market::parse_tool_timeout(value).map_err(|e| Invalid.error(e))?;
    let (connector, changed) = market::update_connectors(&hub.store, |all| {
        let c = all.iter_mut().find(|c| c.id == id).ok_or_else(|| Invalid.error("Unknown connector"))?;
        let old = std::mem::replace(&mut c.tool_timeout_sec, timeout);
        Ok((c.public(), old != timeout))
    })?;
    if changed {
        refresh_tools_for_bots_using(hub, id, Refresh::Edited);
    }
    Ok(json!({"connector": connector}))
}

/// A connector reaches an agent as part of its tools, so a bot that has it turned on asks for them
/// again. An agent that can resume restarts whole before its next turn; one that can't starts again
/// once its turn ends, in a new session told the conversation so far (`why` says which changes wait while the cache
/// is warm: `Cmd::RefreshTools`). No other bot is touched. The
/// change is already saved, so a bot that can't hear of it is logged and doesn't stop the others.
fn refresh_tools_for_bots_using(hub: &Hub, id: &str, why: Refresh) {
    let bots = match market::bots_using(&hub.store, id) {
        Ok(bots) => bots,
        Err(error) => {
            tracing::warn!(connector = id, error = format!("{error:#}"), "couldn't list the bots using a connector");
            return;
        }
    };
    // A bot's group chats have its connectors too; one without an actor takes them at its next room turn.
    let rooms = crate::chat::group::chats::all(&hub.store);
    let rooms = rooms
        .into_iter()
        .filter(|room| bots.iter().any(|row| Some(row.config.id.as_str()) == room.thread_of.as_deref()));
    for room in rooms {
        let _ = hub.send_cmd(&room.id, Cmd::RefreshTools(why));
    }
    for row in bots {
        if let Err(error) = hub.send_cmd(&row.config.id, Cmd::RefreshTools(why)) {
            tracing::warn!(bot = %row.config.id, error = format!("{error:#}"), "couldn't refresh a bot's tools");
        }
    }
}

/// Runs `check` of connector `id`. One that ends its pause (it listed its tools, `unavailable::ran`) brings it back to
/// the chats already open too: a session started while it was paused went without it, and keeps going without it
/// until its bot asks for its tools again.
async fn ending_pause<T>(hub: &Hub, id: &str, check: impl Future<Output = Result<T>>) -> Result<T> {
    let paused = market::unavailable::paused_now(id);
    let checked = check.await;
    if paused && !market::unavailable::paused_now(id) {
        refresh_tools_for_bots_using(hub, id, Refresh::Back);
    }
    checked
}

fn auth_revision(hub: &Hub, id: &str) -> Option<String> {
    market::connectors(&hub.store).ok()?.into_iter().find(|c| c.id == id).map(|c| c.auth_revision)
}

#[cfg(test)]
#[path = "connector_credentials_tests.rs"]
mod credential_tests;
