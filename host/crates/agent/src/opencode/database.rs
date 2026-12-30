//! OpenCode 2's database: whose logins it holds, and the import that hands it the ones an OpenCode 1.x beside it added
//! to `auth.json` later. OpenCode 2 copies them only once, when it creates the database (its `import_legacy_credentials`
//! migration), so a login made after that (an OpenCode Go or Zen key) never reaches it.

use anyhow::{Context as _, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension as _};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

/// OpenCode 2's migration that copies `auth.json` into the database; it adds only the integrations the database lacks.
pub const IMPORT: &str = "20260805200742_import_legacy_credentials";

/// Whether the database `db` holds a model provider's login. One of OpenCode 1 holds none. Blocking.
pub(super) fn holds_a_providers_login(db: &Path) -> Result<bool> {
    let held = logins_in(&open(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?)?;
    Ok(held.is_some_and(|held| held.iter().any(|id| !of_mcp(id))))
}

/// Whether `integration` is an MCP server's login, which OpenCode 2 keeps beside its providers' (`mcp_` and 16 hex
/// digits of a hash).
fn of_mcp(integration: &str) -> bool {
    integration.strip_prefix("mcp_").is_some_and(|hash| hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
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

fn open(db: &Path, flags: OpenFlags) -> Result<Connection> {
    let conn = Connection::open_with_flags(db, flags).context("open OpenCode's database")?;
    conn.busy_timeout(Duration::from_secs(2))?;
    Ok(conn)
}

/// The integrations (`openai`) `conn` holds a login of; `None` in a database without logins, OpenCode 1's.
fn logins_in(conn: &Connection) -> Result<Option<HashSet<String>>> {
    let has_table = conn
        .query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'credential'", [], |_| Ok(()))
        .optional()?
        .is_some();
    if !has_table {
        return Ok(None);
    }
    let mut stmt = conn.prepare("SELECT integration_id FROM credential WHERE integration_id IS NOT NULL")?;
    Ok(Some(stmt.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?))
}

fn reimport_missing(db: &Path, logins: &Map<String, Value>) -> Result<Option<Reimport>> {
    let conn = open(db, OpenFlags::default())?;
    let Some(held) = logins_in(&conn)? else { return Ok(None) };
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
    use super::super::signed_in;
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
    fn a_login_folder_is_signed_in_by_a_providers_login_in_either_database() {
        let data = std::env::temp_dir().join(format!("codync-opencode-database-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(data.join("opencode/registry")).unwrap();
        for db in ["opencode/opencode.db", "opencode/registry/opencode.db"] {
            let db = data.join(db);
            Connection::open(&db).unwrap().execute_batch("CREATE TABLE session (id TEXT PRIMARY KEY);").unwrap();
            assert!(!signed_in(&data).unwrap(), "OpenCode 1's database holds no logins");
            database(&db, &[]);
            assert!(!signed_in(&data).unwrap(), "OpenCode 2 ran there, signed out");
            database(&db, &["mcp_0123456789abcdef"]);
            assert!(!signed_in(&data).unwrap(), "an MCP server's login runs no model");
            database(&db, &["mcp_0123456789abcdef", "openai"]);
            assert!(signed_in(&data).unwrap());
            std::fs::remove_file(&db).unwrap();
        }
        let _ = std::fs::remove_dir_all(&data);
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
