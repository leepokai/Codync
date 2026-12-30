//! A connector a bot has turned on that its chat goes without: its command isn't on this computer (the session
//! leaves it out), or `codync-host mcp local` couldn't start it (it answers with no tools instead). Either way the
//! chat says so, once in a while per connector (`agent::server_notice`), and the turn goes on with the rest. One that
//! failed [`MAX_FAILURES`] times in a row is left out of new sessions for [`PAUSE`] (`docker` with its daemon stopped
//! was started again for every session, all day; a start that answers ends the run), and each connector and stage is reported once while the host runs.

use super::Connector;
use super::runtime::{self, Runtime};
use crate::LockExt;
use crate::agent::server_notice::{self, Server};
use crate::analytics::{self, Event};
use crate::hub::Hub;
use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Failures in a row after which a connector is left out of new sessions for [`PAUSE`].
const MAX_FAILURES: u32 = 3;
/// How long a connector that keeps failing is left out before it's tried again.
const PAUSE: Duration = Duration::from_hours(1);
/// Failures further apart than this start the count over.
const FORGET_AFTER: Duration = Duration::from_hours(24);

/// A connector's failures in a row (by id, for the whole computer: what stops it, like Docker's daemon, stops it for
/// every bot), and the last one's time.
static FAILURES: Mutex<Option<HashMap<String, (u32, Instant)>>> = Mutex::new(None);
/// The connectors and stages reported while this host runs.
static REPORTED: Mutex<Option<HashSet<(String, Stage)>>> = Mutex::new(None);

/// Why a connector isn't in a chat (`connectorFailed`' `stage`, and the `connector_unavailable` event's).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
    /// The host's own: it failed [`MAX_FAILURES`] times in a row, so sessions go without it for [`PAUSE`].
    Paused,
}

/// The shape of a missing connector's command (`connector_unavailable`'s `program`, never the command itself): a
/// drive-relative Windows path such as `C:Toolsx.exe` is what a command line split with POSIX rules made of
/// `C:\Tools\x.exe` before 2.65.0 (#1267), so its count is that bug.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Program {
    /// A name looked up on the search path.
    Name,
    /// A path with a separator in it.
    Path,
    /// A drive letter and a colon with no separator after it.
    DriveRelative,
}

impl Program {
    fn of(command: &str) -> Self {
        let bytes = command.as_bytes();
        let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        if command.contains(['/', '\\']) {
            Self::Path
        } else if drive {
            Self::DriveRelative
        } else {
            Self::Name
        }
    }
}

/// A local connector whose command isn't on this computer, which would stop some agents' whole turn (Antigravity):
/// `bot`'s session leaves it out, and its chat is told why.
pub fn left_out(hub: &Hub, bot: &str, connector: &Connector) -> bool {
    let missing = missing(connector);
    if missing {
        tell(hub, bot, connector, Stage::Missing, None);
    } else if paused(&connector.id, Instant::now()) {
        tell(hub, bot, connector, Stage::Paused, None);
        return true;
    }
    missing
}

/// Whether `connector` is local and its command isn't on this computer: sessions go without it.
pub fn missing(connector: &Connector) -> bool {
    connector.command.as_deref().is_some_and(|c| runtime::missing(c) && !on_own_path(connector, c))
}

/// Whether connector `id` failed [`MAX_FAILURES`] times in a row, the last less than [`PAUSE`] before `now`.
pub(super) fn paused(id: &str, now: Instant) -> bool {
    FAILURES
        .locked()
        .as_ref()
        .and_then(|all| all.get(id))
        .is_some_and(|&(count, last)| count >= MAX_FAILURES && now.saturating_duration_since(last) < PAUSE)
}

/// Whether connector `id` is left out of new sessions now (its pause hasn't ended).
pub fn paused_now(id: &str) -> bool {
    paused(id, Instant::now())
}

/// Counts a failure of connector `id` at `now`.
pub(super) fn count_failure(id: &str, now: Instant) {
    let mut all = FAILURES.locked();
    let entry = all.get_or_insert_with(HashMap::new).entry(id.to_owned()).or_insert((0, now));
    let count = if now.saturating_duration_since(entry.1) > FORGET_AFTER { 1 } else { entry.0 + 1 };
    *entry = (count, now);
}

/// Connector `id` just ran (a check in Marketplace listed its tools, or it answered a session through
/// `codync-host mcp local`, `connectorRan`): its failures start over, and sessions take it again at once.
pub fn ran(id: &str) {
    if let Some(all) = FAILURES.locked().as_mut() {
        all.remove(id);
    }
}

/// Whether `id` at `stage` is reported for the first time while this host runs.
fn first_report(id: &str, stage: Stage) -> bool {
    REPORTED.locked().get_or_insert_with(HashSet::new).insert((id.to_owned(), stage))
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
    count_failure(id, Instant::now());
    Ok(())
}

/// Tells `bot`'s chat that `connector` isn't there and why (`error`: what failed, read for `Start` and `Exited`).
fn tell(hub: &Hub, bot: &str, connector: &Connector, stage: Stage, error: Option<&str>) {
    let command = connector.command.as_deref().unwrap_or_default();
    let name = &connector.name;
    let text = match stage {
        Stage::Missing => format!(
            "The connector {name} isn't in this chat: it runs with {command}, which isn't installed on this computer. \
             Install {command}, or remove {name} and add it again another way in Marketplace."
        ),
        Stage::Credentials => {
            format!("The connector {name} didn't start, so this chat goes on without it: its keys couldn't be read.")
        }
        Stage::Start | Stage::Exited => format!(
            "The connector {name} didn't start, so this chat goes on without it: {}",
            codync_agent::acp::truncate(error.unwrap_or_default(), 600)
        ),
        Stage::Paused => format!(
            "The connector {name} isn't in this chat: it failed to start {MAX_FAILURES} times in a row. Codync tries it \
             again in an hour, or as soon as checking it in Marketplace works."
        ),
    };
    // The pause is quieted on its own: the failure notices that led to it were told minutes before, and would hide it.
    let quiet_key = if stage == Stage::Paused { format!("{}#paused", connector.id) } else { connector.id.clone() };
    server_notice::tell(hub, bot, Server::Connector, &quiet_key, &text);
    if first_report(&connector.id, stage) {
        let mut props =
            Map::from_iter([("stage".to_owned(), json!(stage)), ("runtime".to_owned(), json!(Runtime::of(command)))]);
        if stage == Stage::Missing {
            props.insert("program".to_owned(), json!(Program::of(command)));
        }
        analytics::capture(hub, Event::ConnectorUnavailable, props);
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

        for _ in 0..MAX_FAILURES {
            failed(&hub, &bot, "here", Stage::Exited, "it ended before it answered").expect("told");
        }
        assert!(left_out(&hub, &bot, &here), "a connector that keeps failing waits out its pause");
        let told = notices(&hub, &bot);
        assert!(told.last().is_some_and(|t| t.contains("failed to start 3 times")), "the pause is told: {told:?}");
        ran("here");
        assert!(!left_out(&hub, &bot, &here), "a check that lists its tools brings it back at once");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_connector_that_keeps_failing_is_tried_again_after_its_pause_and_reported_once() {
        let id = format!("c-{}", uuid::Uuid::new_v4());
        let now = Instant::now();
        for _ in 1..MAX_FAILURES {
            count_failure(&id, now);
        }
        assert!(!paused(&id, now), "fewer than the limit");
        count_failure(&id, now);
        assert!(paused(&id, now));
        assert!(!paused(&id, now + PAUSE), "tried again after the pause");
        count_failure(&id, now + PAUSE);
        assert!(paused(&id, now + PAUSE), "a retry that fails again pauses again");
        let later = now + PAUSE + FORGET_AFTER + Duration::from_secs(1);
        count_failure(&id, later);
        assert!(!paused(&id, later), "failures a day apart start over");
        for _ in 1..MAX_FAILURES {
            count_failure(&id, later);
            ran(&id);
        }
        count_failure(&id, later);
        assert!(!paused(&id, later), "a start that answered between failures ends the run");

        assert!(first_report(&id, Stage::Exited));
        assert!(!first_report(&id, Stage::Exited), "once while the host runs");
        assert!(first_report(&id, Stage::Paused), "each stage once");
    }

    #[test]
    fn a_missing_command_reports_only_its_shape() {
        assert_eq!(json!(Program::of("C:Toolsx.exe")), "drive_relative", "#1267's leftover");
        assert_eq!(Program::of(r"C:\Tools\x.exe"), Program::Path);
        assert_eq!(Program::of("/opt/x"), Program::Path);
        assert_eq!(Program::of("server"), Program::Name);
        assert_eq!(Program::of("C:"), Program::Name, "a drive alone names nothing");
    }
}
