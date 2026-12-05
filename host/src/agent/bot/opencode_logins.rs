//! The logins of the registry OpenCode 2 that stands in for an installed 1.x
//! ([OpenCode](../../../../docs/upstream-agents/opencode.md)): the 1.x the user signs in with keeps writing
//! `auth.json`, which 2.x reads only when it makes its database ([`codync_agent::opencode`]).

use crate::LockExt as _;
use crate::hub::Hub;
use codync_agent::opencode::{self, Reimport};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use tokio::sync::OwnedMutexGuard;

/// One lock per registry database, held from the import check until the OpenCode started on it has run its
/// migrations: a start beside it would otherwise find the same login missing, or run the import alongside it.
static STARTING: LazyLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> = LazyLock::new(Mutex::default);

/// Has the registry build at `db` import the logins added to its `auth.json` since that database was made; a failure
/// only logs and reports, and the agent starts with the logins it has. Hold the guard it returns until that start
/// returns.
pub(super) async fn import_new(hub: &Hub, db: &Path, env: &[(String, String)]) -> OwnedMutexGuard<()> {
    let lock = STARTING.locked().entry(db.to_path_buf()).or_default().clone();
    let guard = lock.lock_owned().await;
    let Some(auth) = opencode::data_dir(env).map(|dir| dir.join("auth.json")) else { return guard };
    let db = db.to_path_buf();
    match tokio::task::spawn_blocking(move || opencode::reimport_new_logins(&db, &auth)).await {
        Ok(Ok(None)) => {}
        Ok(Ok(Some(outcome))) => {
            match outcome {
                Reimport::Reimported => {
                    tracing::info!("OpenCode 1.x: the registry build imports the logins added since");
                }
                Reimport::MigrationMissing => {
                    tracing::warn!("OpenCode 1.x: a login is missing and the import can't run again");
                }
            }
            crate::analytics::opencode_logins_imported(hub, outcome);
        }
        Ok(Err((outcome, e))) => {
            tracing::warn!(?outcome, error = format!("{e:#}"), "OpenCode 1.x: the new logins weren't imported");
            crate::analytics::opencode_logins_imported(hub, outcome);
        }
        Err(e) => tracing::warn!(error = format!("{e:#}"), "OpenCode 1.x: the login import didn't run"),
    }
    guard
}
