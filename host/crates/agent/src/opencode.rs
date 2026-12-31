//! OpenCode's files: where it keeps its data, whether a login folder holds a login, and the logins its version 2 has yet
//! to import ([`reimport_new_logins`]).
//!
//! And the background service OpenCode 2 runs most of its commands through (`auth list`, `auth login`): one per
//! computer, on a fixed port (49374). One started in a login folder keeps that port, so the user's own OpenCode and
//! every other login fail to start theirs. Codync starts none there: it reads a login folder's files ([`signed_in`])
//! and signs in with a server of the command's own ([`own_server_flag`]).

#[cfg(feature = "usage")]
mod database;
/// Without the `usage` feature nothing here reads SQLite, so whose logins a database holds stays unknown.
#[cfg(not(feature = "usage"))]
mod database {
    pub(super) fn logins(_: &std::path::Path) -> anyhow::Result<std::collections::HashSet<String>> {
        anyhow::bail!("the `usage` feature reads OpenCode 2's logins")
    }
}

#[cfg(feature = "usage")]
pub use database::{IMPORT, Reimport, ReimportFailure, reimport_new_logins};

use crate::backends;
use anyhow::{Context as _, Result};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// OpenCode's data folder (`auth.json`, its database) for an agent started with `env`: under its `XDG_DATA_HOME`, else
/// this process's, else `~/.local/share` (an empty value counts as unset).
pub fn data_dir(env: &[(String, String)]) -> Option<PathBuf> {
    let base = env
        .iter()
        .find(|(name, _)| name == "XDG_DATA_HOME")
        .map(|(_, folder)| PathBuf::from(folder))
        .or_else(|| std::env::var_os("XDG_DATA_HOME").map(PathBuf::from))
        .filter(|folder| !folder.as_os_str().is_empty())
        .or_else(|| dirs::home_dir().map(|home| home.join(".local/share")))?;
    Some(base.join("opencode"))
}

/// Whether the login folder whose data is in `data` (its `XDG_DATA_HOME`) holds a model provider's login. Blocking.
pub fn signed_in(data: &Path) -> Result<bool> {
    holds_login(&data.join("opencode"), |id| !of_mcp(id))
}

/// Whether an OpenCode started with `env` has a key or account of `provider` saved with its own sign-in. Blocking.
pub(crate) fn signed_in_to(provider: &str, env: &[(String, String)]) -> Result<bool> {
    // OpenCode 2 trims a trailing `/` off the name OpenCode 1 saved.
    data_dir(env).map_or(Ok(false), |folder| holds_login(&folder, |id| id.trim_end_matches('/') == provider))
}

/// Whether OpenCode's data folder `folder` holds a login `wanted` takes by its name: in the `auth.json` OpenCode 1
/// writes, or in a database of OpenCode 2, its own or the one of the registry build standing in for a 1.x (`registry`).
fn holds_login(folder: &Path, wanted: impl Fn(&str) -> bool) -> Result<bool> {
    if read_logins(&folder.join("auth.json"))?.is_some_and(|logins| logins.keys().any(|id| wanted(id))) {
        return Ok(true);
    }
    for db in [folder.join("opencode.db"), folder.join("registry/opencode.db")] {
        if db.is_file() && database::logins(&db)?.iter().any(|id| wanted(id)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `integration` is an MCP server's login, which OpenCode 2 keeps beside its providers' (`mcp_` and 16 hex
/// digits of a hash).
fn of_mcp(integration: &str) -> bool {
    integration.strip_prefix("mcp_").is_some_and(|hash| hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The logins in `auth` (OpenCode 1's `auth.json`), by provider; `None` while there is no such file. Fails with an I/O
/// error only where it can't be read. Blocking.
fn read_logins(auth: &Path) -> Result<Option<Map<String, Value>>> {
    let text = match std::fs::read_to_string(auth) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context("read auth.json"),
    };
    Ok(Some(serde_json::from_str(&text).context("auth.json isn't a JSON object")?))
}

/// What makes `opencode auth login` run on a server of its own instead of the background service, for as long as it
/// runs: ` --standalone` where the installed OpenCode's help names it, else nothing (1.x has no service, and refuses a
/// flag it doesn't know).
pub async fn own_server_flag() -> &'static str {
    let Some(opencode) = backends::harness("opencode") else { return "" };
    let help = backends::run_cli(opencode, "auth login --help", &[]).await;
    let named = help.is_some_and(|out| String::from_utf8_lossy(&out.stdout).contains("--standalone"));
    if named { " --standalone" } else { "" }
}

/// Ends the background service left in the login folder whose state is in `state` (its `XDG_STATE_HOME`): it looks at
/// its registration there every few seconds and leaves once that is gone. Whether there was one. Blocking.
pub fn end_service(state: &Path) -> std::io::Result<bool> {
    match std::fs::remove_file(state.join("opencode/service.json")) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_folder_follows_the_agents_xdg_data_home() {
        let env = |folder: &str| [("XDG_DATA_HOME".to_owned(), folder.to_owned())];
        assert_eq!(data_dir(&env("/slot/data")), Some(PathBuf::from("/slot/data/opencode")));
        let home = dirs::home_dir().map(|home| home.join(".local/share/opencode"));
        assert_eq!(data_dir(&env("")), home, "an empty value counts as unset");
    }

    /// A login folder's data or state, empty.
    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("codync-opencode-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(folder.join("opencode")).unwrap();
        folder
    }

    #[test]
    fn a_login_folder_is_signed_in_by_any_number_of_logins() {
        let data = scratch("signed-in");
        assert!(!signed_in(&data).unwrap(), "nobody signed in");
        let auth = data.join("opencode/auth.json");
        for logins in [0, 1, 10, 20, 21] {
            let held: Map<String, Value> = (0..logins).map(|n| (format!("account{n}"), Value::Null)).collect();
            std::fs::write(&auth, Value::Object(held).to_string()).unwrap();
            assert_eq!(signed_in(&data).unwrap(), logins > 0, "{logins} logins");
        }
        std::fs::write(&auth, "half a fi").unwrap();
        assert!(signed_in(&data).is_err(), "a file it can't read says nothing");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_service_left_in_a_login_folder_loses_its_registration_once() {
        let state = scratch("service");
        assert!(!end_service(&state).unwrap(), "none was left");
        std::fs::write(state.join("opencode/service.json"), "{}").unwrap();
        assert!(end_service(&state).unwrap());
        assert!(!end_service(&state).unwrap());
        let _ = std::fs::remove_dir_all(&state);
    }
}
