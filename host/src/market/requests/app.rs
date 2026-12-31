//! An app a bot asks for (`request_app`: Gmail, Slack). Composio connects it, and its own connector is how a computer
//! gets Composio, so what the bot is told depends on that connector: use its tools, or wait for a card that asks the
//! user for Composio. Only a computer that still keeps a Composio key gets a card for the app itself. Before 2.67.1
//! every computer did, and without the key nothing could complete it (#1907).

use super::{RequestKind, post, text};
use crate::hub::Hub;
use crate::market::{Connector, composio, health};
use crate::store::Store;
use anyhow::{Result, bail};
use serde_json::{Value, json};

/// How an app gets connected for a bot.
#[derive(Debug, PartialEq)]
enum Way {
    /// With this computer's Composio key: a card for the app, whose sign-in the host starts.
    Key,
    /// With the tools of Composio's connector, which works for the bot: nothing to ask the user.
    Tools(Connector),
    /// Composio comes first: its connector (none installed: a new one) waits for the user, or is off for the bot.
    Composio(Option<Connector>),
}

/// The way for a bot that has the connectors `on`.
fn way(store: &Store, on: &[String]) -> Result<Way> {
    if composio::has_key(store)? {
        return Ok(Way::Key);
    }
    let mut installed = composio::installed(store)?;
    Ok(match installed.iter().position(|c| on.contains(&c.id) && !health::needs_reconnect(store, c)) {
        Some(at) => Way::Tools(installed.swap_remove(at)),
        None => Way::Composio(installed.into_iter().next()),
    })
}

/// `request_app` from `bot`'s chat, for the bot `asker`.
pub(super) async fn request(hub: &Hub, bot: &str, asker: &str, args: &Value) -> Result<Value> {
    let toolkit = text(args, "toolkit")?.to_ascii_lowercase();
    if toolkit.len() > 100 || !toolkit.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') {
        bail!("invalid app identifier");
    }
    let on = hub.store.bot(asker)?.map(|row| row.config.connectors).unwrap_or_default();
    match way(&hub.store, &on)? {
        Way::Key => post(hub, bot, asker, args, for_app(&hub.store, &toolkit).await),
        Way::Tools(c) => Ok(json!({
            "status": "ready",
            "connectorId": c.id,
            // interface-text-ok: the agent reads it
            "next": format!("Composio is connected, so there is no card to wait for. Go on now: connect {toolkit} with the tools of the `{}` connector.", c.id),
        })),
        Way::Composio(c) => {
            let mut asked = post(hub, bot, asker, args, for_composio(c.as_ref()))?;
            // interface-text-ok: the agent reads it
            asked["next"] = format!("The card asks the user to connect Composio first. Once you are resumed, connect {toolkit} with the Composio connector's tools.").into();
            Ok(asked)
        }
    }
}

/// The request for `toolkit` itself, with the app's own name and logo when Composio lists it.
async fn for_app(store: &Store, toolkit: &str) -> Value {
    let listed = composio::toolkits(store, toolkit, "")
        .await
        .ok()
        .and_then(|v| v["items"].as_array()?.iter().find(|t| t["slug"] == toolkit).cloned());
    let title = listed.as_ref().and_then(|t| t["name"].as_str()).unwrap_or(toolkit);
    let logo = listed.as_ref().map_or(Value::Null, |t| t["logo"].clone());
    json!({"kind": RequestKind::App, "title": title, "logo": logo, "toolkit": toolkit,
        "connectorId": format!("{}{toolkit}", composio::PREFIX)})
}

/// The request for Composio's connector: to sign in to `installed` or turn it on for the bot, or to install it.
fn for_composio(installed: Option<&Connector>) -> Value {
    let registry = installed.map_or(Some(composio::REGISTRY_NAME), |c| c.registry_name.as_deref());
    json!({"kind": RequestKind::Connection, "title": installed.map_or("Composio", |c| &c.name),
        "registryName": registry, "connectorId": installed.map(|c| &c.id)})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::{self, Event};
    use crate::api::devices::Caller;
    use crate::market::{requests, save_connectors, vault};

    fn composio_connector(mut set_up: Value) -> Connector {
        set_up["id"] = "composio".into();
        set_up["name"] = "Composio".into();
        set_up["url"] = "https://connect.composio.dev/mcp".into();
        serde_json::from_value(set_up).expect("connector")
    }

    #[test]
    fn the_way_to_an_app_follows_the_composio_connector() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("store");
        let way_with = |c: &Connector, on: &[String]| {
            save_connectors(&store, std::slice::from_ref(c)).expect("save");
            way(&store, on).expect("way")
        };
        let on = ["composio".to_owned()];
        assert_eq!(way(&store, &on).expect("way"), Way::Composio(None), "not installed");
        let signed_in =
            json!({"registryName": composio::REGISTRY_NAME, "oauth": {"clientId": "ours", "accessToken": "t"}});
        let signed_in = composio_connector(signed_in);
        assert_eq!(way_with(&signed_in, &on), Way::Tools(signed_in.clone()));
        assert_eq!(way_with(&signed_in, &[]), Way::Composio(Some(signed_in.clone())), "off for this bot");
        let signed_out = json!({"registryName": composio::REGISTRY_NAME, "oauth": {"clientId": "ours"}});
        let signed_out = composio_connector(signed_out);
        assert_eq!(way_with(&signed_out, &on), Way::Composio(Some(signed_out.clone())));
        // Added by its URL, with a consumer key.
        let keyed = composio_connector(json!({"headers": {"x-consumer-api-key": "ck_test"}}));
        assert_eq!(way_with(&keyed, &on), Way::Tools(keyed.clone()));
        health::record(&store, "composio", "", health::State::Rejected, Some(401)).expect("record");
        assert_eq!(way_with(&keyed, &on), Way::Composio(Some(keyed.clone())), "its key was refused");
        let saved = json!({"key": "ak_test", "userId": "codync-test"}).to_string();
        vault::write(&store, composio::SLOT, &saved).expect("save");
        assert_eq!(way_with(&keyed, &on), Way::Key, "a computer with a key goes on as it did");
    }

    #[tokio::test]
    async fn without_composio_the_card_asks_for_it_under_the_bots_own_reason() {
        let (hub, dir) = requests::tests::fixture();
        let args = json!({"toolkit": "Gmail", "reason": "Connect Gmail to send the report"});
        let asked = requests::call(&hub, "bot", "request_app", &args).await.expect("asked");
        assert_eq!(asked["status"], "waitingForUser");
        assert!(asked["next"].as_str().is_some_and(|next| next.contains("connect gmail")), "{asked}");
        let card = hub.store.entry(asked["requestId"].as_str().expect("card")).expect("saved");
        assert_eq!(card.data["text"], "Connect Gmail to send the report");
        let expected = json!({"kind": "connection", "status": "pending", "title": "Composio", "botId": "bot",
            "registryName": composio::REGISTRY_NAME, "connectorId": null});
        assert_eq!(card.data["connectionRequest"], expected);
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_app_card_that_cannot_start_reports_why_and_never_the_app() {
        let (hub, dir) = requests::tests::fixture();
        let asked = json!({"toolkit": "gmail"});
        let watched = || analytics::observe_call(&hub, &Caller::Local, "composioConnect", &asked).expect("watched");
        let (event, p) = watched();
        assert_eq!(
            analytics::answered(event, p, &json!({"status": "redirect"})),
            None,
            "one that starts is no failure"
        );
        let (event, p) = watched();
        let error = composio::connect(&hub.store, "gmail").await.expect_err("no key");
        let (event, p) = analytics::failed(event, p, &error).expect("reported");
        assert_eq!(event, Event::AppConnectFailed);
        assert_eq!(Value::Object(p), json!({"client": "local", "error": "no_key"}));
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
