//! Codex's MCP servers on one login, from its `app-server` run on it: `app/list` is the ChatGPT apps the account
//! connected (not in `config.toml`), `mcpServerStatus/list` the servers from the user's setup and plugins.

use super::{Failure, Group, Server, State, public_detail, public_reason};
use crate::agent::CODEX_CLIENT;
use anyhow::{Context, Result, anyhow};
use codync_agent::acp::Acp;
use codync_agent::codex_app;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

/// The apps list alone takes about 45 s on a login with many apps; the screen shows a kept answer meanwhile.
const TIMEOUT: Duration = Duration::from_secs(120);
/// Pages asked of each list.
const MAX_PAGES: usize = 20;
/// The server that carries the account's apps, and the ids of the vendor's own tools among them.
const APPS_SERVER: &str = "codex_apps";
const OPENAI_OWN: &str = "connector_openai_";
const APPS_ORIGIN: &str = "https://chatgpt.com";

/// The servers, and whether the account's list was read (false: `app/list` failed, its group is missing).
pub(super) async fn read(
    env: Vec<(String, String)>,
    include_account: bool,
) -> Result<(Vec<Server>, bool), (Failure, anyhow::Error)> {
    if codync_agent::backends::agent_checks_off() {
        return Err((Failure::Unavailable, anyhow!("agent checks are off")));
    }
    let start = move || codex_app::start(&env);
    let result = if include_account {
        codex_app::session(start, CODEX_CLIENT, TIMEOUT, ask_all).await
    } else {
        codex_app::session(start, CODEX_CLIENT, TIMEOUT, ask_shared).await
    };
    match result {
        Ok(Some(servers)) => Ok(servers),
        Ok(None) => Err((Failure::Unavailable, anyhow!("Codex isn't installed"))),
        Err(e) => Err((Failure::Failed, e)),
    }
}

async fn ask_all(client: &Acp) -> Result<(Vec<Server>, bool)> {
    ask(client, true).await
}

async fn ask_shared(client: &Acp) -> Result<(Vec<Server>, bool)> {
    ask(client, false).await
}

async fn ask(client: &Acp, include_account: bool) -> Result<(Vec<Server>, bool)> {
    // `toolsAndAuthOnly`: each server's tools and sign-in, not the resources (3 MB for 10 servers).
    let status = json!({"detail": "toolsAndAuthOnly"});
    if !include_account {
        let configured_servers = pages(client, "mcpServerStatus/list", status).await?;
        return Ok((configured(&configured_servers), true));
    }
    let (listed, configured_servers) =
        tokio::join!(pages(client, "app/list", json!({})), pages(client, "mcpServerStatus/list", status));
    let configured_servers = configured(&configured_servers?);
    match listed {
        Ok(listed) => Ok((apps(&listed).into_iter().chain(configured_servers).collect(), true)),
        Err(error) => {
            tracing::info!(error = format!("{error:#}"), "Codex app/list failed; the account's last list stays");
            Ok((configured_servers, false))
        }
    }
}

/// Every `data` entry of a paged list.
async fn pages(client: &Acp, method: &str, mut params: Value) -> Result<Vec<Value>> {
    let mut data = Vec::new();
    let mut seen = HashSet::new();
    for _ in 0..MAX_PAGES {
        let page = client.request(method, params.clone()).await.with_context(|| format!("asking Codex `{method}`"))?;
        data.extend(page["data"].as_array().into_iter().flatten().cloned());
        let Some(next) = next_cursor(&page, &mut seen) else {
            break;
        };
        params["cursor"] = json!(next);
    }
    Ok(data)
}

fn next_cursor(page: &Value, seen: &mut HashSet<String>) -> Option<String> {
    let next = page["nextCursor"].as_str().filter(|c| !c.is_empty())?;
    seen.insert(next.to_owned()).then(|| next.to_owned())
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
            let reason = server["toolsError"].as_str().map(public_reason).filter(|e| !e.is_empty());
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

    #[test]
    fn empty_or_repeated_cursors_stop_paging_and_errors_are_scrubbed() {
        let mut seen = HashSet::new();
        assert_eq!(next_cursor(&json!({"nextCursor": null}), &mut seen), None);
        assert_eq!(next_cursor(&json!({"nextCursor": ""}), &mut seen), None);
        assert_eq!(next_cursor(&json!({"nextCursor": "c1"}), &mut seen).as_deref(), Some("c1"));
        assert_eq!(next_cursor(&json!({"nextCursor": "c1"}), &mut seen), None);

        let servers = configured(&[json!({
            "name": "bad",
            "toolsError": "failed at https://u:pw@api.example.com/secret/path?k=1 Bearer tok99"
        })]);
        let reason = servers[0].reason.as_deref().unwrap_or_default();
        assert!(reason.contains("https://api.example.com"), "{reason}");
        assert!(!reason.contains("pw") && !reason.contains("secret") && !reason.contains("tok99"), "{reason}");
    }
}
