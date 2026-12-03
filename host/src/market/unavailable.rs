//! A connector a bot has turned on that its chat goes without: its command isn't on this computer (the session
//! leaves it out), or `codync-host mcp local` couldn't start it (it answers with no tools instead). Either way the
//! chat says so, once in a while per connector (`agent::server_notice`), and the turn goes on with the rest.

use super::Connector;
use super::runtime::{self, Runtime};
use crate::agent::server_notice::{self, Server};
use crate::analytics::{self, Event};
use crate::hub::Hub;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};

/// Why a connector isn't in a chat (`connectorFailed`' `stage`, and the `connector_unavailable` event's).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    /// Its command isn't on this computer, so the session didn't get it.
    Missing,
    /// Its keys couldn't be read when it started.
    Credentials,
    /// Its command couldn't be started.
    Start,
    /// Its command started, then ended before it answered (`docker` with its daemon stopped, #713).
    Exited,
}

/// A local connector whose command isn't on this computer, which would stop some agents' whole turn (Antigravity):
/// `bot`'s session leaves it out, and its chat is told why.
pub fn left_out(hub: &Hub, bot: &str, connector: &Connector) -> bool {
    let missing = connector.command.as_deref().is_some_and(|c| runtime::missing(c) && !on_own_path(connector, c));
    if missing {
        tell(hub, bot, connector, Stage::Missing, None);
    }
    missing
}

/// A bare `command` of a connector that sets its own `PATH` may be found there: `codync-host mcp local` starts it with
/// that `PATH`, and serves no tools if it isn't there either, so it's left to that.
fn on_own_path(connector: &Connector, command: &str) -> bool {
    let bare = !(command.contains('/') || (cfg!(windows) && command.contains('\\')));
    bare && connector.env.keys().any(|k| if cfg!(windows) { k.eq_ignore_ascii_case("PATH") } else { k == "PATH" })
}

/// `connectorFailed`: `codync-host mcp local` couldn't start connector `id` for `bot`, or it ended before it answered.
pub fn failed(hub: &Hub, bot: &str, id: &str, stage: Stage, error: &str) -> Result<()> {
    hub.store.bot(bot)?.filter(|row| !row.deleted).context("unknown bot")?;
    let connector = super::connectors(&hub.store)?.into_iter().find(|c| c.id == id).context("unknown connector")?;
    tell(hub, bot, &connector, stage, Some(error));
    Ok(())
}

/// Tells `bot`'s chat that `connector` isn't there and why (`error`: what failed, read for `Start` and `Exited`).
fn tell(hub: &Hub, bot: &str, connector: &Connector, stage: Stage, error: Option<&str>) {
    let command = connector.command.as_deref().unwrap_or_default();
    let name = &connector.name;
    let text = match stage {
        Stage::Missing => format!(
            "The connector {name} isn't in this chat: it runs with {command}, which isn't installed on this computer. \
             Install {command}, or remove {name} and add it again another way in Extensions."
        ),
        Stage::Credentials => {
            format!("The connector {name} didn't start, so this chat goes on without it: its keys couldn't be read.")
        }
        Stage::Start | Stage::Exited => format!(
            "The connector {name} didn't start, so this chat goes on without it: {}",
            codync_agent::acp::truncate(error.unwrap_or_default(), 600)
        ),
    };
    if server_notice::tell(hub, bot, Server::Connector, &connector.id, &text) {
        let props = [("stage".to_owned(), json!(stage)), ("runtime".to_owned(), json!(Runtime::of(command)))];
        analytics::capture(hub, Event::ConnectorUnavailable, Map::from_iter(props));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::identity::Identity;
    use crate::store::Store;
    use serde_json::Value;
    use std::path::Path;

    fn notices(hub: &Hub, bot: &str) -> Vec<String> {
        let history = hub.store.history(bot, i64::MAX, 100).expect("history");
        let errors = history.into_iter().filter(|e| e.kind == "notice" && e.data["style"] == "error");
        errors.map(|e| e.data["text"].as_str().unwrap_or_default().to_owned()).collect()
    }

    #[test]
    fn a_connector_that_cant_run_is_told_in_its_chat_once_a_while() {
        let dir = std::env::temp_dir().join(format!("codync-unavailable-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let store = Store::open(Path::new(":memory:")).expect("store");
        let bot = format!("b-{}", uuid::Uuid::new_v4());
        let cfg = serde_json::from_value(
            json!({"id": bot, "name": "b", "backend": "fixture", "command": "true", "cwd": dir, "notify": false}),
        )
        .expect("bot config");
        store.save_bot(&cfg).expect("save bot");
        let connector = |id: &str, command: &str| -> Connector {
            serde_json::from_value(json!({"id": id, "name": id, "command": command})).expect("connector")
        };
        let path = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
        let (gone_path, here_path) = (path(dir.join("gone")), path(std::env::current_exe().expect("this test")));
        let (gone, broken, here) =
            (connector("gone", &gone_path), connector("broken", "./server.sh"), connector("here", &here_path));
        super::super::save_connectors(&store, &[gone.clone(), broken, here.clone()]).expect("save");
        let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).expect("identity"), "t".into(), 0);

        assert!(left_out(&hub, &bot, &gone) && left_out(&hub, &bot, &gone), "out of every session");
        assert!(!left_out(&hub, &bot, &here), "a command that's here stays");
        let mut own_path = connector("own-path", "codync-no-such-runner");
        own_path.env.insert("PATH".into(), path(dir.clone()));
        assert!(!left_out(&hub, &bot, &own_path), "its own PATH is the proxy's to search");
        let told = notices(&hub, &bot);
        assert_eq!(told.len(), 1, "once a while: {told:?}");
        assert!(told[0].contains(&format!("runs with {gone_path}")), "{told:?}");

        assert!(failed(&hub, "nobody", "broken", Stage::Start, "x").is_err(), "an unknown bot");
        assert!(failed(&hub, &bot, "nothing", Stage::Start, "x").is_err(), "an unknown connector");
        failed(&hub, &bot, "broken", Stage::Start, "couldn't start ./server.sh: not found").expect("told");
        let told = notices(&hub, &bot);
        assert!(told[1].contains("didn't start") && told[1].contains("not found"), "{told:?}");
        failed(&hub, &bot, "broken", Stage::Credentials, "x").expect("quiet");
        assert_eq!(notices(&hub, &bot).len(), 2, "the same connector isn't told again so soon");
        let stage: Value = json!(Stage::Credentials);
        assert_eq!(stage, "credentials", "the wire name `codync-host mcp local` sends");
        assert_eq!(json!(Stage::Exited), "exited");
        let _ = std::fs::remove_dir_all(dir);
    }
}
