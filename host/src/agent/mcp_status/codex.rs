//! Codex's MCP servers on one login, from its `app-server` run on it: `app/list` is the ChatGPT apps the account
//! connected (not in `config.toml`), `mcpServerStatus/list` the servers from the user's setup and plugins.

use super::{Failure, Group, Server, State, public_detail};
use crate::agent::CODEX_CLIENT;
use anyhow::{Context, Result, anyhow};
use codync_agent::acp::Acp;
use codync_agent::codex_app;
use serde_json::{Value, json};
use std::time::Duration;

/// The apps list alone takes about 45 s on a login with many apps; the screen shows a kept answer meanwhile.
const TIMEOUT: Duration = Duration::from_secs(120);
/// Pages asked of each list.
const MAX_PAGES: usize = 20;
/// The server that carries the account's apps, and the ids of the vendor's own tools among them.
const APPS_SERVER: &str = "codex_apps";
const OPENAI_OWN: &str = "connector_openai_";
const APPS_ORIGIN: &str = "https://chatgpt.com";

pub(super) async fn read(env: Vec<(String, String)>) -> Result<Vec<Server>, (Failure, anyhow::Error)> {
    let start = move || codex_app::start(&env);
    match codex_app::session(start, CODEX_CLIENT, TIMEOUT, ask).await {
        Ok(Some(servers)) => Ok(servers),
        Ok(None) => Err((Failure::Unavailable, anyhow!("Codex isn't installed"))),
        Err(e) => Err((Failure::Failed, e)),
    }
}

async fn ask(client: &Acp) -> Result<Vec<Server>> {
    // `toolsAndAuthOnly`: each server's tools and sign-in, not the resources (3 MB for 10 servers).
    let status = json!({"detail": "toolsAndAuthOnly"});
    let (listed, configured_servers) =
        tokio::try_join!(pages(client, "app/list", json!({})), pages(client, "mcpServerStatus/list", status))?;
    let mut servers = apps(&listed);
    servers.extend(configured(&configured_servers));
    Ok(servers)
}

/// Every `data` entry of a paged list.
async fn pages(client: &Acp, method: &str, mut params: Value) -> Result<Vec<Value>> {
    let mut data = Vec::new();
    for _ in 0..MAX_PAGES {
        let page = client.request(method, params.clone()).await.with_context(|| format!("asking Codex `{method}`"))?;
        data.extend(page["data"].as_array().into_iter().flatten().cloned());
        params["cursor"] = page["nextCursor"].clone();
        if params["cursor"].is_null() {
            break;
        }
    }
    Ok(data)
}

/// The apps the account connected: reachable ones, the vendor's own tools left out; one switched off is `Disabled`.
fn apps(data: &[Value]) -> Vec<Server> {
    data.iter()
        .filter(|app| app["isAccessible"] == true)
        .filter(|app| !app["id"].as_str().is_some_and(|id| id.starts_with(OPENAI_OWN)))
        .filter_map(|app| {
            let name = app["name"].as_str().filter(|n| !n.is_empty())?;
            let state = if app["isEnabled"] == false { State::Disabled } else { State::Connected };
            Some(Server {
                name: name.to_owned(),
                group: Group::Account,
                state,
                detail: public_detail(APPS_ORIGIN),
                reason: None,
            })
        })
        .collect()
}

/// The servers of the user's setup and plugins, without the account's own apps server.
fn configured(data: &[Value]) -> Vec<Server> {
    data.iter()
        .filter(|server| server["name"] != APPS_SERVER)
        .filter_map(|server| {
            let name = server["name"].as_str().filter(|n| !n.is_empty())?;
            let reason = server["toolsError"].as_str().filter(|e| !e.is_empty()).map(str::to_owned);
            let state = if reason.is_some() {
                State::Failed
            } else if server["authStatus"] == "notLoggedIn" {
                State::NeedsAuth
            } else {
                State::Connected
            };
            let detail = public_detail(server["httpOrigin"].as_str().unwrap_or_default());
            Some(Server { name: name.to_owned(), group: Group::Shared, state, detail, reason })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_and_servers_read_into_groups() {
        let apps = apps(&[
            json!({"id": "asdk_app_gh", "name": "GitHub", "isAccessible": true, "isEnabled": true}),
            json!({"id": "asdk_app_x", "name": "Gmail", "isAccessible": true, "isEnabled": false}),
            json!({"id": "asdk_app_y", "name": "Slack", "isAccessible": false, "isEnabled": true}),
            json!({"id": "connector_openai_pages", "name": "ChatGPT Space", "isAccessible": true, "isEnabled": true}),
        ]);
        let named: Vec<_> = apps.iter().map(|s| (s.name.as_str(), s.state)).collect();
        assert_eq!(named, [("GitHub", State::Connected), ("Gmail", State::Disabled)]);

        let servers = configured(&[
            json!({"name": "codex_apps", "httpOrigin": "https://chatgpt.com", "authStatus": "bearerToken"}),
            json!({"name": "zernio", "httpOrigin": "https://mcp.zernio.com/path?k=1", "authStatus": "oAuth"}),
            json!({"name": "linear", "authStatus": "notLoggedIn"}),
            json!({"name": "broken", "toolsError": "spawn failed"}),
        ]);
        let named: Vec<_> = servers.iter().map(|s| (s.name.as_str(), s.state)).collect();
        assert_eq!(named, [("zernio", State::Connected), ("linear", State::NeedsAuth), ("broken", State::Failed)]);
        assert_eq!(servers[0].detail, "https://mcp.zernio.com");
        assert_eq!(servers[2].reason.as_deref(), Some("spawn failed"));
    }
}
