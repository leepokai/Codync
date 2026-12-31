//! `connectorDetails`: what an installed connector's page shows. How it was installed, how it signs in, whether it
//! needs Reconnect, and the tools a fresh start of it lists. Never a header or environment value, a token, a
//! command's arguments or a URL's query: any of them can hold a key.

use super::{Connector, composio, health, verify};
use crate::store::Store;
use anyhow::{Result, anyhow};
use serde::Serialize;
use serde_json::{Value, json};

/// The most tools a page lists, and how much of each description.
const MAX_TOOLS: usize = 100;
const MAX_DESCRIPTION: usize = 300;

/// How it was installed (`connector_details_opened`'s `source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// From the MCP Registry.
    Registry,
    /// Added by URL.
    Remote,
    /// Added as a command on this computer.
    Local,
    /// An app connected through Composio.
    Composio,
}

/// How it signs in (`connector_details_opened`'s `signIn`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SignIn {
    OAuth,
    /// Saved keys: header or environment values.
    Key,
    None,
}

impl Source {
    fn of(c: &Connector) -> Self {
        if c.registry_name.is_some() {
            Self::Registry
        } else if c.command.is_some() {
            Self::Local
        } else {
            Self::Remote
        }
    }
}

impl SignIn {
    fn of(c: &Connector) -> Self {
        if c.oauth.is_some() {
            Self::OAuth
        } else if c.env.is_empty() && c.headers.is_empty() {
            Self::None
        } else {
            Self::Key
        }
    }
}

/// Connector `id`'s page. Starts it to list its tools (as `connectorVerify` does); a start that fails is the
/// page's `error`, not this call's.
pub async fn details(store: &Store, id: &str, port: u16) -> Result<Value> {
    if let Some(toolkit) = id.strip_prefix(composio::PREFIX) {
        let app = composio::connections(store)?
            .into_iter()
            .find(|c| c.toolkit == toolkit)
            .ok_or_else(|| anyhow!("unknown connector"))?;
        return Ok(json!({
            "id": id, "name": app.name, "source": Source::Composio, "registryName": null, "url": null,
            "command": null, "signIn": SignIn::None, "keys": [], "auth": "none", "needsReconnect": !app.active(),
            "health": null, "tools": [], "toolCount": null, "error": null,
        }));
    }
    let c = super::connectors(store)?.into_iter().find(|c| c.id == id).ok_or_else(|| anyhow!("unknown connector"))?;
    let checked = verify::tools(store, &c, port).await;
    checked_page(store, c, checked)
}

/// The page of `c` after its check answered `checked`. The check may have renewed or ended an OAuth sign-in, so the
/// connector is read again and `auth` agrees with `health`.
fn checked_page(store: &Store, c: Connector, checked: Result<Vec<Value>>) -> Result<Value> {
    let (tools, error) = match checked {
        Ok(tools) => (tools, None),
        Err(e) => (vec![], Some(codync_agent::acp::truncate(&format!("{e:#}"), 300))),
    };
    let c = super::connectors(store)?.into_iter().find(|saved| saved.id == c.id).unwrap_or(c);
    let mut page = page(store, &c);
    page["toolCount"] = (error.is_none()).then_some(tools.len()).into();
    page["tools"] = tools.iter().take(MAX_TOOLS).map(tool).collect();
    page["error"] = error.into();
    Ok(page)
}

/// Everything but the tools, read as saved (health after the check above, which may have just recorded it).
fn page(store: &Store, c: &Connector) -> Value {
    let mut listed = c.public();
    health::annotate(store, c, &mut listed);
    json!({
        "id": c.id,
        "name": c.name,
        "description": c.description,
        "source": Source::of(c),
        "registryName": c.registry_name,
        "url": c.public_url(),
        "command": c.command,
        "signIn": SignIn::of(c),
        "keys": listed["keys"],
        "auth": listed["auth"],
        "canSignIn": listed["canSignIn"],
        "needsReconnect": listed["needsReconnect"],
        "health": listed["health"],
    })
}

/// A tool's name and the start of its description.
fn tool(t: &Value) -> Value {
    let description = t["description"].as_str().unwrap_or_default();
    json!({"name": t["name"].as_str().unwrap_or_default(), "description": codync_agent::acp::truncate(description, MAX_DESCRIPTION)})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn store_with(saved: &[Connector]) -> Store {
        let store = Store::open(Path::new(":memory:")).expect("store");
        super::super::save_connectors(&store, saved).expect("save");
        store
    }

    #[tokio::test]
    async fn a_page_never_carries_a_saved_value() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/credential_mcp.py");
        let local: Connector = serde_json::from_value(json!({
            "id": "local", "name": "Local", "command": if cfg!(windows) { "python" } else { "python3" },
            "args": [fixture, "--token=test-private-arg"], "env": {"API_KEY": "test-private-key"},
        }))
        .expect("local");
        let remote: Connector = serde_json::from_value(json!({
            "id": "remote", "name": "Remote", "url": "https://user:test-private-pass@example.invalid/mcp?key=test-private-query",
            "headers": {"Authorization": "Bearer test-private-header"},
        }))
        .expect("remote");
        let store = store_with(&[local, remote]);
        let now = std::time::Instant::now();
        for _ in 0..3 {
            super::super::unavailable::count_failure("local", now);
        }

        let page = details(&store, "local", 0).await.expect("local page");
        assert!(!super::super::unavailable::paused("local", now), "a page that lists its tools ends its pause");
        assert_eq!((page["source"].clone(), page["signIn"].clone()), (json!("local"), json!("key")));
        assert_eq!(page["keys"], json!(["API_KEY"]));
        assert_eq!((page["toolCount"].clone(), page["error"].clone()), (json!(0), Value::Null), "{page}");
        assert!(!page.to_string().contains("test-private"), "{page}");

        let page = page_of(&store, "remote");
        assert_eq!((page["source"].clone(), page["signIn"].clone()), (json!("remote"), json!("key")));
        assert_eq!(page["url"], "https://example.invalid/mcp");
        assert!(!page.to_string().contains("test-private"), "{page}");
    }

    fn page_of(store: &Store, id: &str) -> Value {
        let c = super::super::connectors(store).expect("read").into_iter().find(|c| c.id == id).expect("saved");
        page(store, &c)
    }

    #[test]
    fn a_sign_in_the_check_ended_shows_signed_out() {
        let c: Connector = serde_json::from_value(json!({
            "id": "notes", "name": "Notes", "url": "https://notes.example/mcp",
            "oauth": {"clientId": "ours", "accessToken": "old", "expiresAt": 1},
        }))
        .expect("connector");
        let store = store_with(std::slice::from_ref(&c));
        // As a renewal the server refused does during the check.
        super::super::update_connectors(&store, |all| {
            all[0].oauth.as_mut().expect("oauth").access_token.clear();
            Ok(())
        })
        .expect("sign out");
        let page = checked_page(&store, c, Err(anyhow!("Sign in to Notes in Marketplace first."))).expect("page");
        assert_eq!((page["auth"].clone(), page["needsReconnect"].clone()), (json!("signedOut"), json!(true)), "{page}");
    }

    #[test]
    fn a_refused_key_shows_on_the_page() {
        let c: Connector = serde_json::from_value(json!({
            "id": "posthog", "name": "PostHog", "url": "https://mcp.example.com/mcp",
            "headers": {"Authorization": "Bearer test-private-key"},
        }))
        .expect("connector");
        let store = store_with(&[c]);
        health::record(&store, "posthog", "", health::State::Rejected, Some(401)).expect("record");
        let page = page_of(&store, "posthog");
        assert_eq!((page["needsReconnect"].clone(), page["health"]["state"].clone()), (json!(true), json!("rejected")));
        let oauth: Connector = serde_json::from_value(
            json!({"id": "linear", "name": "Linear", "url": "https://mcp.linear.app/mcp", "oauth": {}}),
        )
        .expect("oauth");
        let store = store_with(&[oauth]);
        let page = page_of(&store, "linear");
        assert_eq!((page["signIn"].clone(), page["needsReconnect"].clone()), (json!("oauth"), json!(true)));
    }
}
