//! An app a bot asks for (`request_app`: Gmail, Slack). Composio connects it, and its own connector is how a computer
//! gets Composio, so what the bot is told depends on that connector: use its tools (from its next turn, when its
//! session opened without them), or wait for a card that asks the user for Composio. Only a computer that still keeps
//! a Composio key gets a card for the app itself. Before 2.67.1 every computer did, and without the key nothing could
//! complete it (#1907).

use super::{RequestKind, ack_id, go_on, post, set_up, text};
use crate::agent::bot::{Cmd, Refresh};
use crate::chat::work;
use crate::hub::Hub;
use crate::market::{Connector, composio, health, told};
use crate::prompt::NoteKind;
use crate::store::{Lane, Store};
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
    let installed = composio::installed(store)?;
    let works = |c: &&Connector| on.contains(&c.id) && !health::needs_reconnect(c, health::of(store, c).as_ref());
    Ok(match installed.iter().find(works) {
        Some(c) => Way::Tools(c.clone()),
        None => Way::Composio(installed.into_iter().next()),
    })
}

/// `request_app` from `bot`'s chat, for the bot `asker`.
pub(super) async fn request(hub: &Hub, bot: &str, asker: &str, args: &Value) -> Result<Value> {
    let toolkit = text(args, "toolkit")?.to_ascii_lowercase();
    if toolkit.len() > 100 || !toolkit.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') {
        bail!("invalid app identifier");
    }
    // A thread's sessions get its bot's connectors (`Actor::home`), never its own row's.
    let owner = hub.store.bot(&work::owner(&hub.store, bot))?;
    let on = owner.map(|row| row.config.connectors).unwrap_or_default();
    let composio = match way(&hub.store, &on)? {
        Way::Key => return post(hub, bot, asker, args, for_app(&hub.store, &toolkit).await),
        Way::Tools(c) => match tools(hub, bot, &c, &toolkit)? {
            Some(answer) => return Ok(answer),
            None => Some(c),
        },
        Way::Composio(c) => c,
    };
    let mut asked = post(hub, bot, asker, args, for_composio(&hub.store, composio.as_ref()))?;
    // interface-text-ok: the agent reads it
    asked["next"] = format!("The card asks the user to connect Composio first. Once you are resumed, connect {toolkit} with the Composio connector's tools.").into();
    Ok(asked)
}

/// Sends `chat`'s bot to the tools of Composio's connector `c`, which works for it. A session that opened without them
/// (Composio was connected since) gets them now, on every agent: the agent restarts into it before the chat's next
/// turn, which starts by itself, once. None when that turn came without them too, in whichever session the agent is by
/// then: the user looks at the connector.
fn tools(hub: &Hub, chat: &str, c: &Connector, toolkit: &str) -> Result<Option<Value>> {
    let running = hub.runtime(chat);
    let without = running.session.is_some_and(|session| !told::has_tools(&hub.store, chat, &session, &c.id));
    let (status, next) = if without {
        let id = ack_id(&told::ask(&hub.store, chat, &c.id)?);
        let lane = running.lane.unwrap_or_else(|| Lane::main(chat));
        if let Some(go_on) = go_on(hub, &id, lane, NoteKind::Connection, &set_up(&c.name))? {
            hub.send_cmd(chat, Cmd::RefreshTools(Refresh::Asked))?;
            hub.send_cmd(chat, go_on)?;
        } else if hub.store.entry(&id).is_none_or(|sent| sent.data["status"] != "queued") {
            tracing::warn!(chat, connector = c.id, "a session still has no Composio tools after its restart");
            return Ok(None);
        }
        // interface-text-ok: the agent reads it
        (
            "readyNextTurn",
            format!(
                "Composio is connected, but this conversation started without its tools: they come with your next turn, which Codync starts by itself. Nothing is asked of the user, so end this turn now, then connect {toolkit} with the tools of the `{}` connector.",
                c.id
            ),
        )
    } else {
        // interface-text-ok: the agent reads it
        (
            "ready",
            format!(
                "Composio is connected, so there is no card to wait for. Go on now: connect {toolkit} with the tools of the `{}` connector.",
                c.id
            ),
        )
    };
    Ok(Some(json!({"status": status, "connectorId": c.id, "next": next})))
}

/// The request for `toolkit` itself, with the app's own name and logo when Composio lists it.
async fn for_app(store: &Store, toolkit: &str) -> Value {
    let listed = composio::toolkits(store, toolkit, "")
        .await
        .ok()
        .and_then(|v| v["items"].as_array()?.iter().find(|t| t["slug"] == toolkit).cloned())
        .unwrap_or_default();
    json!({"kind": RequestKind::App, "title": listed["name"].as_str().unwrap_or(toolkit), "logo": listed["logo"],
        "toolkit": toolkit, "connectorId": format!("{}{toolkit}", composio::PREFIX)})
}

/// The request for Composio's connector: to sign in to `installed`, give it a new key or turn it on for the bot, or to
/// install it.
fn for_composio(store: &Store, installed: Option<&Connector>) -> Value {
    let Some(c) = installed else {
        return json!({"kind": RequestKind::Connection, "title": "Composio", "registryName": composio::REGISTRY_NAME,
            "connectorId": null});
    };
    let refused = refused_key(store, c);
    let kind = if refused.is_some() { RequestKind::Secret } else { RequestKind::Connection };
    json!({"kind": kind, "title": c.name, "registryName": c.registry_name, "connectorId": c.id,
        "field": refused, "location": refused.map(|_| "header")})
}

/// The header `c` sends its key in, once its server refused that key: only a new one helps, and a card of the kind
/// that signs in or turns on would check the old one again.
fn refused_key<'a>(store: &Store, c: &'a Connector) -> Option<&'a str> {
    let refused = health::of(store, c).is_some_and(|health| health.state == health::State::Rejected);
    if !refused || c.oauth.is_some() {
        return None;
    }
    let mut names = c.headers.keys().map(String::as_str);
    let key = names.clone().find(|name| name.eq_ignore_ascii_case(composio::KEY_HEADER));
    key.or_else(|| names.next().filter(|_| c.headers.len() == 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::{self, Event};
    use crate::api::{devices::Caller, dispatch};
    use crate::hub::ActorGone;
    use crate::market::{connectors, requests, save_connectors, update_connectors, vault};
    use crate::store::BotConfig;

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

    /// Through 2.67.0 "Composio MCP" got the id `composio-mcp`, which starts as a connected app's does.
    #[tokio::test]
    async fn a_composio_connector_named_like_a_connected_app_can_be_completed_and_removed() {
        let (hub, dir) = requests::tests::fixture();
        update_connectors(&hub.store, |all| {
            all[0].id = "composio-mcp".into();
            all[0].registry_name = Some(composio::REGISTRY_NAME.into());
            all[0].env.insert("API_KEY".into(), "test-private-key".into());
            Ok(())
        })
        .expect("installed");
        let args = json!({"toolkit": "gmail", "reason": "Connect Gmail to send the report"});
        let asked = requests::call(&hub, "bot", "request_app", &args).await.expect("asked");
        let its = json!({"id": "composio-mcp"});
        for (method, body) in [
            ("connectorRequestFinish", json!({"entryId": asked["requestId"]})),
            ("connectorDetails", its.clone()),
            ("removeConnector", its),
        ] {
            dispatch(&hub, &Caller::Local, method, body).await.unwrap_or_else(|e| panic!("{method}: {e:#}"));
        }
        assert_eq!(connectors(&hub.store).expect("connectors"), []);
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_apps_card_is_not_completed_by_a_connector_that_has_the_apps_id() {
        let (hub, dir) = requests::tests::fixture();
        update_connectors(&hub.store, |all| {
            all[0].id = "composio-gmail".into();
            all[0].env.insert("API_KEY".into(), "test-private-key".into());
            Ok(())
        })
        .expect("installed, and it works");
        let args = json!({"reason": "Connect Gmail to send the report"});
        let asked = post(&hub, "bot", "bot", &args, for_app(&hub.store, "gmail").await).expect("asked");
        let finished = requests::finish(&hub, &json!({"entryId": asked["requestId"]})).await;
        let error = finished.expect_err("Gmail isn't connected");
        assert_eq!(error.to_string(), "Set up Composio in Extensions first.");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The card's Connect only checks a connector set up with a key again, which its server had just refused.
    #[tokio::test]
    async fn a_composio_key_that_was_refused_is_asked_for_on_the_card() {
        let (hub, dir) = requests::tests::fixture();
        let headers = json!({"Accept-Language": "en", "x-consumer-api-key": "ck_old"});
        save_connectors(&hub.store, &[composio_connector(json!({"headers": headers}))]).expect("save");
        health::record(&hub.store, "composio", "", health::State::Rejected, Some(401)).expect("record");
        let args = json!({"toolkit": "gmail", "reason": "Connect Gmail to send the report"});
        let asked = requests::call(&hub, "bot", "request_app", &args).await.expect("asked");
        let card = hub.store.entry(asked["requestId"].as_str().expect("card")).expect("saved");
        let expected = json!({"kind": "secret", "status": "pending", "title": "Composio", "botId": "bot",
            "registryName": null, "connectorId": "composio", "field": "x-consumer-api-key", "location": "header"});
        assert_eq!(card.data["connectionRequest"], expected);
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A turn of `chat` runs in a session that opened with the tools of `connectors`.
    fn turn_with(hub: &Hub, chat: &str, connectors: &[String]) {
        turn_in(hub, chat, "s", connectors);
    }

    fn turn_in(hub: &Hub, chat: &str, session: &str, connectors: &[String]) {
        told::opened(&hub.store, chat, session, connectors, connectors);
        hub.set_runtime(chat, |r| r.session = Some(session.into()));
    }

    /// Composio was connected in Extensions while the chat went on, whose session gets no tools as it runs.
    #[tokio::test]
    async fn composio_connected_since_the_chat_opened_comes_with_its_next_turn() {
        let (hub, dir) = requests::tests::fixture();
        let on = ["fixture".to_owned()];
        update_connectors(&hub.store, |all| {
            all[0].registry_name = Some(composio::REGISTRY_NAME.into());
            Ok(())
        })
        .expect("installed");
        hub.update_bot(&json!({"id": "bot", "connectors": on})).expect("on for the bot");
        let mut commands = hub.attach_bot_for_test("bot");
        let ask = async |toolkit: &str| {
            let args = json!({"toolkit": toolkit, "reason": "Connect it to send the report"});
            requests::call(&hub, "bot", "request_app", &args).await.expect("asked")
        };
        turn_with(&hub, "bot", &[]);
        for toolkit in ["gmail", "slack"] {
            assert_eq!(ask(toolkit).await["status"], "readyNextTurn");
        }
        let mut sent = Vec::new();
        while let Ok(cmd) = commands.try_recv() {
            sent.push(cmd);
        }
        let [Cmd::RefreshTools(Refresh::Asked), Cmd::Send { entry_id, .. }] = &sent[..] else {
            panic!("its tools come, and it goes on once: {} commands", sent.len())
        };
        assert_eq!(hub.store.badge("bot", i64::MAX).waiting, 0, "nothing to ask the user");

        // That turn came without them all the same: the user is asked, and the chat doesn't go round by itself.
        let mut taken = hub.store.entry(entry_id).expect("the message it goes on with").data;
        taken["status"] = "sent".into();
        hub.set_entry(entry_id, &taken).expect("taken");
        assert_eq!(ask("gmail").await["status"], "waitingForUser");
        assert!(commands.try_recv().is_err(), "it waits for the user");

        turn_with(&hub, "bot", &on);
        assert_eq!(ask("gmail").await["status"], "ready", "opened again with them");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An agent that can't reopen a session is in a new one after each restart. Each of them went on once for the
    /// tools, so while they stayed away the chat went round by itself and the user was never asked.
    #[tokio::test]
    async fn a_chat_whose_new_sessions_get_no_composio_tools_either_asks_the_user() {
        let (hub, dir) = requests::tests::fixture();
        let on = ["fixture".to_owned()];
        update_connectors(&hub.store, |all| {
            all[0].registry_name = Some(composio::REGISTRY_NAME.into());
            Ok(())
        })
        .expect("installed");
        hub.update_bot(&json!({"id": "bot", "connectors": on})).expect("on for the bot");
        let mut commands = hub.attach_bot_for_test("bot");
        let mut ask_in = async |session: &str, connectors: &[String]| {
            turn_in(&hub, "bot", session, connectors);
            let args = json!({"toolkit": "gmail", "reason": "Connect Gmail to send the report"});
            let asked = requests::call(&hub, "bot", "request_app", &args).await.expect("asked");
            let mut goes_on = false;
            while let Ok(cmd) = commands.try_recv() {
                if let Cmd::Send { entry_id, .. } = cmd {
                    let mut taken = hub.store.entry(&entry_id).expect("the message it goes on with").data;
                    taken["status"] = "sent".into();
                    hub.set_entry(&entry_id, &taken).expect("its next turn begins");
                    goes_on = true;
                }
            }
            (asked["status"].as_str().expect("status").to_owned(), goes_on)
        };
        let answer = |status: &str, goes_on: bool| (status.to_owned(), goes_on);
        assert_eq!(ask_in("s1", &[]).await, answer("readyNextTurn", true));
        assert_eq!(ask_in("s2", &[]).await, answer("waitingForUser", false));
        assert_eq!(ask_in("s3", &on).await, answer("ready", false));
        assert_eq!(ask_in("s3", &[]).await, answer("readyNextTurn", true), "turned off and on again since");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A thread of the bot's at work on a task.
    fn thread_at_work(hub: &Hub) -> BotConfig {
        let mut thread = hub.store.bot("bot").expect("read").expect("the bot").config;
        (thread.id, thread.thread_of) = ("thread-1".into(), Some("bot".into()));
        // Its own row says so, but its sessions get its bot's connectors.
        thread.connectors = vec!["fixture".into()];
        hub.store.save_bot(&thread).expect("saved");
        work::put_working_for_test(&hub.store, "bot", "thread-1");
        thread
    }

    /// The turn that asked is over before the one the tools come with begins. The work ending with it stopped the
    /// thread's agent in the middle of that next turn.
    #[tokio::test]
    async fn a_threads_work_is_not_over_before_the_turn_that_brings_composio() {
        let (hub, dir) = requests::tests::fixture();
        update_connectors(&hub.store, |all| {
            all[0].registry_name = Some(composio::REGISTRY_NAME.into());
            Ok(())
        })
        .expect("installed");
        hub.update_bot(&json!({"id": "bot", "connectors": ["fixture"]})).expect("on for the bot");
        let thread = thread_at_work(&hub);
        let _commands = hub.attach_bot_for_test("thread-1");
        turn_with(&hub, "thread-1", &[]);
        let args = json!({"toolkit": "gmail", "reason": "Connect Gmail to send the report"});
        let asked = requests::call(&hub, "thread-1", "request_app", &args).await.expect("asked");
        assert_eq!(asked["status"], "readyNextTurn");
        work::finished(&hub, &thread, work::Outcome::Done(Some("I go on once the tools are here.".into())));
        assert!(work::thread_works(&hub.store, "bot", "thread-1"));
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The work ended with the turn that asked, and the thread's agent with it.
    #[tokio::test]
    async fn a_threads_card_turns_composio_on_for_its_bot_and_takes_its_work_up_again() {
        let (hub, dir) = requests::tests::fixture();
        update_connectors(&hub.store, |all| {
            all[0].registry_name = Some(composio::REGISTRY_NAME.into());
            all[0].env.insert("API_KEY".into(), "test-private-key".into());
            Ok(())
        })
        .expect("installed");
        let thread = thread_at_work(&hub);
        // The servers its session opened with, which it opens with again while its cache is warm.
        let opened = "context.servers.thread-1.s";
        hub.store.kv_set(opened, "[]").expect("saved");
        let args = json!({"toolkit": "gmail", "reason": "Connect Gmail to send the report"});
        let asked = requests::call(&hub, "thread-1", "request_app", &args).await.expect("asked");
        assert_eq!(asked["status"], "waitingForUser", "off for its bot, so off in the thread");
        work::finished(&hub, &thread, work::Outcome::Done(Some("It needs Composio first.".into())));
        assert!(!work::thread_works(&hub.store, "bot", "thread-1") && !hub.has_actor("thread-1"));

        requests::finish(&hub, &json!({"entryId": asked["requestId"]})).await.expect("the card can be completed");
        assert_eq!(hub.store.bot("bot").expect("read").expect("the bot").config.connectors, ["fixture"]);
        assert!(work::thread_works(&hub.store, "bot", "thread-1") && hub.has_actor("thread-1"), "it goes on");
        let id = ack_id(asked["requestId"].as_str().expect("card"));
        assert_eq!(hub.store.entry(&id).expect("what it goes on with").bot_id, "thread-1");
        for _ in 0..500 {
            if hub.store.kv_get(opened).is_none() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(hub.store.kv_get(opened), None, "its session opens with Composio's tools");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_card_whose_chat_cannot_go_on_reports_where_and_never_the_connector() {
        let (hub, dir) = requests::tests::fixture();
        thread_at_work(&hub);
        let args = json!({"connectorId": "fixture", "reason": "Connect the test service"});
        let asked = requests::call(&hub, "thread-1", "request_connection", &args).await.expect("asked");
        let answer = json!({"entryId": asked["requestId"]});
        let watched = |answer| analytics::observe_call(&hub, &Caller::Local, "connectorRequestFinish", answer);
        let (event, p) = watched(&answer).expect("watched");
        assert_eq!(analytics::answered(event, p.clone(), &json!({"entry": {}})), None, "a completed one is no failure");
        let (event, p) = analytics::failed(event, p, &ActorGone::Unknown.into()).expect("reported");
        assert_eq!(event, Event::ConnectionRequestFailed);
        let expected = json!({"client": "local", "kind": "connection", "source": "thread", "error": "actor_gone"});
        assert_eq!(Value::Object(p), expected);
        assert_eq!(watched(&json!({"entryId": asked["requestId"], "cancel": true})), None, "nor is a cancelled one");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_app_card_that_cannot_start_reports_why_and_never_the_app() {
        let (hub, dir) = requests::tests::fixture();
        let asked = json!({"toolkit": "gmail"});
        let (event, p) = analytics::observe_call(&hub, &Caller::Local, "composioConnect", &asked).expect("watched");
        let started = analytics::answered(event, p.clone(), &json!({"status": "redirect"}));
        assert_eq!(started, None, "one that starts is no failure");
        let error = composio::connect(&hub.store, "gmail").await.expect_err("no key");
        let (event, p) = analytics::failed(event, p, &error).expect("reported");
        assert_eq!(event, Event::AppConnectFailed);
        assert_eq!(Value::Object(p), json!({"client": "local", "error": "no_key"}));
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(dir);
    }
}
