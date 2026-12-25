//! An MCP server a bot's chat should have and hasn't (a project's `.mcp.json` server that didn't start, a connector
//! that can't run here), told in that chat once in [`QUIET`] per server, so one that keeps failing doesn't fill it.

use crate::LockExt;
use crate::hub::Hub;
use crate::store::{EntryKind, Lane};
use serde_json::json;
use std::collections::HashMap;
use std::process::ExitStatus;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The same server is told in a chat once in this long.
const QUIET: Duration = Duration::from_mins(10);

/// The kinds of server told about, so a connector and a project server of one name stay apart.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Server {
    Project,
    Connector,
}

/// When each server was last told in each chat: (bot, kind, name).
type Told = HashMap<(String, Server, String), Instant>;

/// Why a server's `program` didn't run.
pub fn not_started(program: &str, error: &std::io::Error) -> String {
    format!("couldn't start {program}: {error}")
}

/// How a server that never answered ended: with `code`.
pub fn exited(code: i32) -> String {
    format!("it exited with code {code}")
}

/// The same for one a signal may have ended.
pub fn ended(status: ExitStatus) -> String {
    status.code().map_or_else(|| format!("it ended before it answered ({status})"), exited)
}

/// Puts `text` in `bot`'s chat as an error notice unless `server` `name` was told there in the last [`QUIET`];
/// whether it did.
pub fn tell(hub: &Hub, bot: &str, server: Server, name: &str, text: &str) -> bool {
    static TOLD: Mutex<Option<Told>> = Mutex::new(None);
    {
        let mut told = TOLD.locked();
        let told = told.get_or_insert_with(HashMap::new);
        let key = (bot.to_owned(), server, name.to_owned());
        if told.get(&key).is_some_and(|at| at.elapsed() < QUIET) {
            return false;
        }
        told.insert(key, Instant::now());
    }
    let data = json!({"text": text, "style": "error"});
    hub.add_entry(&Lane::main(bot), EntryKind::Notice, hub.store.max_turn(bot), &data);
    true
}
