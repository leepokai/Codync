//! A request that ends without an answer on its card (docs/features/marketplace/request-cards.md): its connector works
//! by now, its bot asked again or took it back, or nobody waits for it any more.

use super::{MUTATION, RequestKind, RequestStatus, close, finish_with, is_for, text};
use crate::chat::work;
use crate::hub::Hub;
use crate::market::{Connector, composio::is_entry, connectors, health, verify};
use crate::store::{Entry, Store};
use anyhow::{Result, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// Why a request ended with no answer (`connection_request_expired`'s `reason`).
#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Why {
    /// Nobody answered it for a day ([`super::MAX_AGE`]).
    Age,
    /// The user removed the connector or app it was for.
    ConnectorRemoved,
    /// Its bot is gone, or left the group it asked in.
    AskerGone,
    /// Its bot asked for the same again.
    AskedAgain,
    /// Its bot took it back (`cancel_request`).
    TakenBack,
}

/// Whether a connector the user set up was checked already.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// It just passed.
    Passed,
    /// Nobody checked it yet.
    Due,
}

/// The user set up connector `id` somewhere: in Extensions, in a bot's settings, on another bot's card, on another
/// device, or in a browser the app no longer waited for. The requests to connect it complete with no tap on their cards,
/// once it passes its check (#1900). Only what the user does calls this, never a timer: a bot that keeps asking for a
/// connector it has would be sent on again and again.
pub fn connected(hub: &Arc<Hub>, id: &str, check: Check) {
    let (hub, id) = (Arc::clone(hub), id.to_owned());
    tokio::spawn(async move {
        if let Err(error) = answer(&hub, &id, check).await {
            tracing::info!(connector = id, error = format!("{error:#}"), "its requests still wait for the user");
        }
    });
}

async fn answer(hub: &Arc<Hub>, id: &str, check: Check) -> Result<()> {
    if answered_by(&hub.store, id)?.is_empty() {
        return Ok(());
    }
    if check == Check::Due {
        // Before the lock: a card the user answers meanwhile makes this check itself, and says what it found.
        verify::verify(&hub.store, id, hub.port).await?;
    }
    let _guard = MUTATION.lock().await;
    for card in answered_by(&hub.store, id)? {
        if let Err(error) = finish_with(hub, &card, id) {
            tracing::warn!(connector = id, card = card.id, error = format!("{error:#}"), "a request didn't complete");
        }
    }
    Ok(())
}

/// The cards that wait for nothing but connector `id`, which works.
fn answered_by(store: &Store, id: &str) -> Result<Vec<Entry>> {
    let Some(connector) = connectors(store)?.into_iter().find(|c| c.id == id) else { return Ok(Vec::new()) };
    let mut cards = Vec::new();
    for card in store.requests_waiting_since_before(i64::MAX)? {
        if answers(store, &connector, &card)? {
            cards.push(card);
        }
    }
    Ok(cards)
}

/// Whether request `card` waits though its connector works and is on for its bot.
pub(super) fn missed(store: &Store, card: &Entry) -> Result<bool> {
    for connector in connectors(store)? {
        if answers(store, &connector, card)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `c` is the connector `card` asks for, needs no sign-in any more and is on for the bot that asked. One that is
/// off for the bot is turned on by the card's Connect alone. A new key says nothing here: whether it is the one the bot
/// asked for, the connector can't tell.
fn answers(store: &Store, c: &Connector, card: &Entry) -> Result<bool> {
    let request = &card.data["connectionRequest"];
    if request["kind"] != json!(RequestKind::Connection)
        || !is_for(request, &c.id, |entry| is_entry(c, entry))
        || health::needs_reconnect(c, health::of(store, c).as_ref())
    {
        return Ok(false);
    }
    let bot = store.bot(&work::owner(store, text(request, "botId")?))?;
    Ok(bot.is_some_and(|row| row.config.connectors.contains(&c.id)))
}

/// Whether nobody waits for request `card` any more: its bot is gone, or left the group it asked in. A thread waits on
/// after its task ended: the answer takes it up again.
pub(super) fn abandoned(store: &Store, card: &Entry) -> Result<bool> {
    let asker = text(&card.data["connectionRequest"], "botId")?;
    if store.bot(asker)?.is_none_or(|row| row.deleted) {
        return Ok(true);
    }
    let chat = store.bot(&card.bot_id)?.map(|row| row.config);
    // A page between two agents lists its sides, which can be a thread of the bot's.
    let group = chat.filter(|chat| chat.is_group() && chat.conversation.is_none());
    Ok(group.is_some_and(|group| !group.members.iter().any(|member| member == asker)))
}

/// `card` is new: an older one of the same bot's for the same thing makes way for it, or it would wait on after this one
/// is answered.
pub(super) fn asked_again(hub: &Hub, card: &Entry) -> Result<()> {
    let request = &card.data["connectionRequest"];
    for older in hub.store.waiting_cards(&card.bot_id)? {
        if older.id != card.id && same(&older.data["connectionRequest"], request) {
            close(hub, &older, Why::AskedAgain)?;
        }
    }
    Ok(())
}

/// Whether requests `a` and `b` ask the user for the same thing, for the same bot.
fn same(a: &Value, b: &Value) -> bool {
    let (id, other) = (&a["connectorId"], &b["connectorId"]);
    // One to install a connector names only the registry's; installed since, it is asked for by its id.
    (id == other || id.is_null() || other.is_null())
        && ["kind", "botId", "registryName", "field", "location", "site", "toolkit"].iter().all(|key| a[key] == b[key])
}

/// `cancel_request`: bot `asker` takes back one of its own requests that still waits. Never a card of Codync's own (an
/// agent's sign-in, a folder to trust), which isn't among them.
pub(super) fn take_back(hub: &Hub, asker: &str, args: &Value) -> Result<Value> {
    let id = text(args, "requestId")?;
    let mut own = hub.store.requests_waiting_since_before(i64::MAX)?;
    own.retain(|card| card.data["connectionRequest"]["botId"] == asker);
    let Some(card) = own.iter().find(|card| card.id == id) else {
        let titled = |card: &Entry| {
            let title = card.data["connectionRequest"]["title"].as_str().unwrap_or_default();
            format!("{title} ({})", card.id)
        };
        let waiting = own.iter().map(titled).collect::<Vec<_>>().join(", ");
        bail!(
            "no request of yours waits under that id; waiting: {}",
            if waiting.is_empty() { "none" } else { &waiting }
        );
    };
    close(hub, card, Why::TakenBack)?;
    Ok(json!({"requestId": id, "status": RequestStatus::Cancelled}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::requests::tests::{fixture, unstarted};
    use crate::market::requests::{MAX_AGE, call, expire_old};
    use crate::market::{oauth::OAuth, save_connectors, update_connectors};
    use crate::store::{EntryKind, Lane, now_ms};

    #[test]
    fn a_request_to_install_a_connector_and_one_for_it_installed_are_the_same() {
        let request = |id: Option<&str>, registry: Option<&str>, bot: &str| json!({"kind": "connection", "botId": bot, "connectorId": id, "registryName": registry});
        let github = Some("io.github.github/github-mcp-server");
        let install = request(None, github, "bot");
        assert!(same(&install, &request(Some("github"), github, "bot")));
        assert!(!same(&install, &request(None, Some("com.notion/mcp"), "bot")), "another connector");
        assert!(!same(&install, &request(None, github, "other")), "another bot's");
        assert!(!same(&request(Some("notes"), None, "bot"), &request(Some("files"), None, "bot")), "added by hand");
        let login = |site: &str| json!({"kind": "login", "botId": "bot", "site": site});
        assert!(same(&login("github.com"), &login("github.com")));
        assert!(!same(&login("github.com"), &login("gitlab.com")));
    }

    /// Turning a connector on for a bot that has it off is the user's to do, on the card or in the bot's settings.
    #[tokio::test]
    async fn only_a_working_connector_that_is_on_for_the_bot_answers_its_request() {
        let (hub, dir) = fixture();
        let args = json!({"connectorId": "fixture", "reason": "to test"});
        let asked = call(&hub, "bot", "request_connection", &args).await.expect("asked");
        let secret = json!({"connectorId": "fixture", "field": "API_KEY", "location": "env", "reason": "to test"});
        call(&hub, "bot", "request_secret", &secret).await.expect("asked");
        let answered =
            |id: &str| answered_by(&hub.store, id).expect("read").into_iter().map(|card| card.id).collect::<Vec<_>>();
        assert_eq!(answered("fixture"), [] as [String; 0], "off for the bot");
        hub.update_bot(&json!({"id": "bot", "connectors": ["fixture"]})).expect("on");
        assert_eq!(answered("fixture"), [asked["requestId"].as_str().expect("card")], "not the one for its key");
        assert_eq!(answered("other"), [] as [String; 0]);
        update_connectors(&hub.store, |all| {
            all[0].oauth = Some(OAuth::default());
            Ok(())
        })
        .expect("saved");
        assert_eq!(answered("fixture"), [] as [String; 0], "it waits for a sign-in");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The card names the registry's entry, which one added by hand was never installed from.
    #[tokio::test]
    async fn composio_added_by_its_url_answers_the_card_to_install_it() {
        let (hub, dir) = fixture();
        let args = json!({"toolkit": "gmail", "reason": "to test"});
        let asked = call(&hub, "bot", "request_app", &args).await.expect("asked");
        let at = |id: &str, url: &str| -> Connector {
            serde_json::from_value(json!({"id": id, "name": id, "url": url})).expect("connector")
        };
        let added = [at("mine", "https://connect.composio.dev/mcp"), at("other", "https://example.com/mcp")];
        save_connectors(&hub.store, &added).expect("added");
        let card = hub.store.entry(asked["requestId"].as_str().expect("card")).expect("card");
        let answers = |c: &Connector| answers(&hub.store, c, &card).expect("read");
        assert!(!answers(&added[0]), "off for the bot");
        hub.update_bot(&json!({"id": "bot", "connectors": ["mine", "other"]})).expect("on");
        assert!(answers(&added[0]));
        assert!(!answers(&added[1]));
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The failure event of #1900: a card that ran out its day though its connector worked for the bot.
    #[tokio::test]
    async fn an_expired_request_says_whether_its_connector_worked_all_along() {
        let (hub, dir) = unstarted();
        for on in [json!([]), json!(["fixture"])] {
            hub.update_bot(&json!({"id": "bot", "connectors": on})).expect("saved");
            let args = json!({"connectorId": "fixture", "reason": "to test"});
            call(&hub, "bot", "request_connection", &args).await.expect("asked");
            expire_old(&hub, now_ms() + MAX_AGE + 1000).await.expect("expired");
        }
        let events = hub.analytics.take_events();
        let expired = events.iter().filter(|e| e["event"] == "connection_request_expired").map(|e| &e["properties"]);
        let expired: Vec<_> = expired.map(|p| (p["reason"].clone(), p["connected"].clone())).collect();
        assert_eq!(expired, [(json!("age"), json!(false)), (json!("age"), json!(true))]);
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Its task ends with the turn that asked (docs/features/work.md), and the answer takes it up again.
    #[tokio::test]
    async fn the_request_of_a_thread_waits_on_after_its_task() {
        let (hub, dir) = fixture();
        let thread = json!({"id": "thread-1", "name": "bot", "backend": "fixture", "threadOf": "bot"});
        hub.store.save_bot(&serde_json::from_value(thread).expect("a thread")).expect("saved");
        let args = json!({"site": "github.com", "reason": "to test"});
        call(&hub, "thread-1", "request_login", &args).await.expect("asked");
        let waiting = || hub.store.badge("thread-1", i64::MAX).waiting;
        expire_old(&hub, now_ms()).await.expect("looked");
        assert_eq!(waiting(), 1);
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_request_its_bot_takes_back_waits_no_more() {
        let (hub, dir) = unstarted();
        let args = json!({"site": "github.com", "reason": "to test"});
        let asked = call(&hub, "bot", "request_login", &args).await.expect("asked");
        let waiting = || hub.store.badge("bot", i64::MAX).waiting;
        assert_eq!(waiting(), 1);
        let args = json!({"requestId": asked["requestId"]});
        let taken = call(&hub, "bot", "cancel_request", &args).await.expect("its own");
        assert_eq!(taken["status"], "cancelled");
        let card = hub.store.entry(asked["requestId"].as_str().expect("card")).expect("card");
        assert_eq!((&card.data["connectionRequest"]["status"], waiting()), (&json!("cancelled"), 0));
        let events = hub.analytics.take_events();
        let gone = events.iter().find(|e| e["event"] == "connection_request_expired").expect("counted");
        assert_eq!(gone["properties"]["reason"], "taken_back");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_bot_takes_back_only_requests_of_its_own() {
        let (hub, dir) = fixture();
        let args = json!({"site": "github.com", "reason": "to test"});
        let asked = call(&hub, "bot", "request_login", &args).await.expect("asked");
        let id = asked["requestId"].as_str().expect("card");
        let data = json!({"text": "Sign in", "connectionRequest": {"kind": RequestKind::Agent, "botId": "bot",
            "status": RequestStatus::Pending, "title": "Claude Code"}});
        let ours = hub.add_entry(&Lane::main("bot"), EntryKind::Notice, 0, &data).expect("added").id;
        for (asker, id) in [("other", id), ("bot", ours.as_str())] {
            take_back(&hub, asker, &json!({"requestId": id})).expect_err("not its own request");
        }
        let error = take_back(&hub, "bot", &json!({"requestId": "forgotten"})).expect_err("unknown").to_string();
        assert!(error.contains("github.com") && error.contains(id), "it hears which ones wait: {error}");
        assert!(!error.contains("Claude Code"), "{error}");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
