//! OpenCode's files: where it keeps its data, and the logins OpenCode 2 copies from `auth.json` into its database
//! only once, when it creates it (its `import_legacy_credentials` migration). An OpenCode 1.x signed in beside it keeps
//! writing `auth.json`, so a login made after that database (an OpenCode Go or Zen key) never reaches it.

use anyhow::{Context as _, Result};
use rusqlite::{Connection, OptionalExtension as _};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// OpenCode 2's migration that copies `auth.json` into the database; it adds only the integrations the database lacks.
pub const IMPORT: &str = "20260805200742_import_legacy_credentials";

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

/// What [`reimport_new_logins`] did about a login `auth.json` holds and the database lacks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reimport {
    /// Its import migration was forgotten, so OpenCode's next start imports `auth.json` again.
    Reimported,
    /// The import migration's row wasn't there (OpenCode renamed it).
    MigrationMissing,
}

/// Why [`reimport_new_logins`] couldn't look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReimportFailure {
    /// `auth.json` couldn't be read.
    Unreadable,
    /// `auth.json` isn't a JSON object.
    NotJson,
    /// OpenCode's database couldn't be read or changed.
    Database,
}

/// Has OpenCode 2 on the database `db` import `auth.json` again on its next start when it holds a login `db` lacks, by
/// forgetting that its import ran. `None`: nothing to import (a database OpenCode hasn't made yet imports by itself).
/// Run it while no OpenCode starts on `db`: OpenCode runs a migration once per start, not under a lock.
pub fn reimport_new_logins(db: &Path, auth: &Path) -> Result<Option<Reimport>, (ReimportFailure, anyhow::Error)> {
    if !db.is_file() {
        return Ok(None);
    }
    let text = match std::fs::read_to_string(auth) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err((ReimportFailure::Unreadable, anyhow::Error::new(e).context("read auth.json"))),
    };
    let logins: Map<String, Value> = serde_json::from_str(&text)
        .map_err(|e| (ReimportFailure::NotJson, anyhow::Error::new(e).context("auth.json isn't a JSON object")))?;
    reimport_missing(db, &logins).map_err(|e| (ReimportFailure::Database, e))
}

fn reimport_missing(db: &Path, logins: &Map<String, Value>) -> Result<Option<Reimport>> {
    let conn = Connection::open(db).context("open OpenCode's database")?;
    conn.busy_timeout(Duration::from_secs(2))?;
    let has_table = conn
        .query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'credential'", [], |_| Ok(()))
        .optional()?
        .is_some();
    if !has_table {
        return Ok(None);
    }
    let mut stmt = conn.prepare("SELECT integration_id FROM credential WHERE integration_id IS NOT NULL")?;
    let held: HashSet<String> = stmt.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
    // OpenCode trims a trailing `/` off an integration's name as it imports it.
    let missing = logins
        .iter()
        .filter(|(_, login)| importable(login))
        .map(|(id, _)| id.trim_end_matches('/'))
        .any(|id| !id.is_empty() && !held.contains(id));
    if !missing {
        return Ok(None);
    }
    let forgotten = conn.execute("DELETE FROM migration WHERE id = ?1", [IMPORT])? > 0;
    Ok(Some(if forgotten { Reimport::Reimported } else { Reimport::MigrationMissing }))
}

/// Whether OpenCode's import takes `login`: it skips one that isn't a well-formed oauth, api or wellknown login.
fn importable(login: &Value) -> bool {
    let text = |key| login.get(key).is_some_and(Value::is_string);
    match login.get("type").and_then(Value::as_str) {
        Some("oauth") => text("refresh") && text("access") && login.get("expires").is_some_and(Value::is_number),
        Some("api") => text("key"),
        Some("wellknown") => text("key") && text("token"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Makes the OpenCode 2 database `path` with its import done and the logins `held`.
    fn database(path: &Path, held: &[&str]) {
        let _ = std::fs::remove_file(path);
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE migration (id TEXT PRIMARY KEY, time_completed INTEGER NOT NULL);
             CREATE TABLE credential (id TEXT PRIMARY KEY, integration_id TEXT);",
        )
        .unwrap();
        conn.execute("INSERT INTO migration VALUES (?1, 1)", [IMPORT]).unwrap();
        for id in held {
            conn.execute("INSERT INTO credential VALUES (?1, ?1)", [id]).unwrap();
        }
    }

    fn imported(db: &Path) -> bool {
        let conn = Connection::open(db).unwrap();
        conn.query_row("SELECT COUNT(*) FROM migration WHERE id = ?1", [IMPORT], |row| row.get::<_, i64>(0)).unwrap()
            == 1
    }

    #[test]
    fn the_data_folder_follows_the_agents_xdg_data_home() {
        let env = |folder: &str| [("XDG_DATA_HOME".to_owned(), folder.to_owned())];
        assert_eq!(data_dir(&env("/slot/data")), Some(PathBuf::from("/slot/data/opencode")));
        let home = dirs::home_dir().map(|home| home.join(".local/share/opencode"));
        assert_eq!(data_dir(&env("")), home, "an empty value counts as unset");
    }

    #[test]
    fn a_login_the_database_lacks_is_imported_again() {
        let dir = std::env::temp_dir().join(format!("codync-opencode-logins-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (auth, path) = (dir.join("auth.json"), dir.join("opencode.db"));
        let oauth = r#""openai": {"type": "oauth", "refresh": "r", "access": "a", "expires": 1}"#;
        std::fs::write(&auth, format!(r#"{{{oauth}, "opencode-go/": {{"type": "api", "key": "k"}}}}"#)).unwrap();

        database(&path, &["openai", "opencode-go"]);
        assert_eq!(reimport_new_logins(&path, &auth).unwrap(), None, "every login is already in");
        assert!(imported(&path));

        database(&path, &["openai"]);
        assert_eq!(reimport_new_logins(&path, &auth).unwrap(), Some(Reimport::Reimported));
        assert!(!imported(&path), "OpenCode runs its import again on its next start");
        assert_eq!(
            reimport_new_logins(&path, &auth).unwrap(),
            Some(Reimport::MigrationMissing),
            "a login still missing with no migration row to forget"
        );

        database(&path, &["openai"]);
        std::fs::write(&auth, format!(r#"{{{oauth}, "foo": "bar", "x": {{"type": "api"}}}}"#)).unwrap();
        assert_eq!(reimport_new_logins(&path, &auth).unwrap(), None, "logins OpenCode's import skips");

        assert_eq!(reimport_new_logins(&dir.join("none.db"), &auth).unwrap(), None, "a new database imports by itself");
        assert_eq!(reimport_new_logins(&path, &dir.join("none.json")).unwrap(), None, "no auth.json");
        std::fs::write(&auth, "[]").unwrap();
        assert_eq!(reimport_new_logins(&path, &auth).unwrap_err().0, ReimportFailure::NotJson);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
