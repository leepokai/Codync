//! The user's consent that an agent with workspace trust (`codync_agent::trust`: Cursor) may trust a folder: asked on
//! a card the first time the agent refuses it (`market::folder_trust`), then kept per agent and folder, so the agent
//! starts there with its official trust flag from then on. Codync never trusts a folder for the user, apart from its
//! own empty folders ([`codync_owned`]).
//!
//! A thread in a worktree Codync made of a project counts as that project: the worktree is a checkout of the
//! repository the user trusted, made by Codync, and its source is read from the thread's task (never from the
//! worktree's own `.git` file, which is folder content). Any other folder counts as itself.

use crate::LockExt;
use crate::store::{BotConfig, Store};
use anyhow::Result;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Each agent's trusted folders: a JSON list of real paths under `folder_trust.<agent>`.
const KEY: &str = "folder_trust.";

/// Held for each read, change and write of a list.
static WRITES: Mutex<()> = Mutex::new(());

/// Whether bot `cfg`'s agent starts with its trust flag: the agent has one, and the user trusted the folder it works
/// in ([`subject`]) for it.
pub fn trusts(store: &Store, cfg: &BotConfig) -> bool {
    codync_agent::trust::flag(&cfg.backend).is_some() && trusted(store, &cfg.backend, &subject(store, cfg))
}

/// The folder whose consent counts for bot `cfg`: a thread's Codync worktree counts as the project its task names,
/// else the folder it works in.
pub fn subject(store: &Store, cfg: &BotConfig) -> PathBuf {
    let project = crate::chat::work::worktree_project(store, cfg);
    real(Path::new(project.as_deref().unwrap_or(&cfg.cwd)))
}

/// Whether the user trusted `folder` for agent `backend`.
pub fn trusted(store: &Store, backend: &str, folder: &Path) -> bool {
    let folder = real(folder);
    list(store, backend).iter().any(|f| Path::new(f) == folder)
}

/// Records that the user trusted `folder` for agent `backend`.
pub fn trust(store: &Store, backend: &str, folder: &Path) -> Result<()> {
    let _g = WRITES.locked();
    let folder = real(folder).to_string_lossy().into_owned();
    let mut folders = list(store, backend);
    if !folders.contains(&folder) {
        folders.push(folder);
        store.kv_set_json(&format!("{KEY}{backend}"), &folders)?;
    }
    Ok(())
}

/// Whether `folder` is one Codync made for itself and keeps empty of anyone's files: the agents' probe folder (model
/// lists, sign-in and usage checks) and the background jobs' folder. An agent started there finds no folder config
/// to load, so it gets its trust flag without asking.
pub fn codync_owned(folder: &Path) -> bool {
    let data = crate::service::data_dir();
    [crate::agent::auth::probe_dir(), data.join("background")].iter().any(|own| real(own) == real(folder))
}

fn list(store: &Store, backend: &str) -> Vec<String> {
    store.kv_get_json(&format!("{KEY}{backend}")).unwrap_or_default()
}

/// The folder's real path, as the agent sees it (`/private/tmp/…` for `/tmp/…` on macOS); as given when it's gone.
fn real(folder: &Path) -> PathBuf {
    dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new empty folder of the test's own.
    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-folder-trust-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_folder_is_trusted_per_agent_by_its_real_path() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let parent = folder();
        let folder = parent.join("repo");
        std::fs::create_dir(&folder).unwrap();
        assert!(!trusted(&store, "cursor", &folder));
        trust(&store, "cursor", &folder.join(".")).unwrap();
        trust(&store, "cursor", &folder).unwrap();
        assert!(trusted(&store, "cursor", &folder));
        assert!(!trusted(&store, "gemini", &folder), "per agent");
        assert!(!trusted(&store, "cursor", &parent), "not its parent");
        assert_eq!(list(&store, "cursor").len(), 1);
    }

    #[test]
    fn only_an_agent_with_a_trust_flag_starts_trusting() {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let dir = folder();
        let cwd = dir.to_string_lossy().into_owned();
        let bot = |backend: &str| -> BotConfig {
            serde_json::from_value(serde_json::json!({"id": "b", "name": "b", "backend": backend, "cwd": cwd})).unwrap()
        };
        assert!(!trusts(&store, &bot("cursor")), "not until the user agrees");
        trust(&store, "cursor", &dir).unwrap();
        trust(&store, "gemini", &dir).unwrap();
        assert!(trusts(&store, &bot("cursor")));
        assert!(!trusts(&store, &bot("gemini")), "Gemini has no trust flag");
    }

    #[test]
    fn the_probe_folder_is_codyncs_own() {
        assert!(codync_owned(&crate::agent::auth::probe_dir()));
        assert!(!codync_owned(&std::env::temp_dir()));
    }
}
