//! Coding agents on one computer, for an app that runs them: which are installed and how to install, start and
//! sign in to each ([`backends`], [`registry`], [`node`]), ACP over stdio ([`acp`]) with what they say as typed
//! [`events`] and the process tree each one starts ([`process`]), the proxy variables each starts with, their
//! permission modes ([`modes`]), the command each compacts its session with ([`compaction`]), where the skills they list keep their files ([`skill_files`]), which models to
//! try when one model's own limit is used up ([`models_chain`]), more than one login per agent ([`accounts`]), and how each one's own messaging between sessions is closed ([`session_messaging`]), and each one's own keep-warm pings ([`warming`]). With the `usage` feature, `usage`
//! reads each agent's plan limits.
//!
//! The app calls [`init`] once at start, before any agent runs.

pub mod accounts;
pub mod acp;
pub mod backends;
pub mod codex_app;
pub mod compaction;
pub mod config;
pub mod events;
pub mod footprint;
pub mod idle_compaction;
pub mod mcp_names;
pub mod models_chain;
pub mod modes;
pub mod native;
pub mod network;
pub mod node;
#[cfg(feature = "usage")]
pub mod opencode;
pub mod own_memory;
pub mod own_sandbox;
pub mod own_servers;
pub mod pi;
pub mod process;
pub mod project_config;
pub mod project_hooks;
pub mod project_mcp;
pub mod proxy;
pub mod real_agents;
pub mod registry;
pub mod session_messaging;
mod setup;
pub mod shell;
pub mod shim;
pub mod skill_files;
pub mod trust;
pub mod turbo;
#[cfg(feature = "usage")]
pub mod usage;
mod user_config;
pub mod warming;

#[cfg(unix)]
mod process_unix;
#[cfg(windows)]
mod process_windows;

pub use setup::{Setup, init};

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Locks a std mutex even after a panic poisoned it: what it guards stays usable.
trait LockExt<T> {
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T> LockExt<T> for Mutex<T> {
    #[expect(clippy::disallowed_methods, reason = "the one place that locks a std mutex directly")]
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
pub(crate) use test_tempdir::TempDir;

#[cfg(test)]
mod test_tempdir {
    use std::ops::Deref;
    use std::path::{Path, PathBuf};

    pub(crate) struct TempDir(PathBuf);

    impl TempDir {
        pub(crate) fn new(prefix: &str) -> Self {
            Self::create_in(&std::env::temp_dir(), prefix, || format!("{:016x}", uuid::Uuid::new_v4().as_u128() >> 64))
        }

        fn create_in(base: &Path, prefix: &str, mut next_id: impl FnMut() -> String) -> Self {
            for attempt in 0..64 {
                let path = base.join(format!("{prefix}-{}", next_id()));
                match std::fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(e) if attempt == 0 && e.kind() == std::io::ErrorKind::NotFound => {
                        std::fs::create_dir_all(base).expect("create temp dir base");
                    }
                    Err(e) => panic!("create temp dir {}: {e}", path.display()),
                }
            }
            panic!("create temp dir under {} with prefix {prefix}: exhausted unique names", base.display());
        }
    }

    impl Deref for TempDir {
        type Target = Path;

        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }

    impl AsRef<Path> for TempDir {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // Cleanup must not hide the test result when the directory is already gone.
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn temp_dir_is_removed_when_test_panics() {
        let mut created = PathBuf::new();
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let dir = TempDir::new("codync-raii-panic");
            std::fs::write(dir.join("marker.txt"), "data").expect("write marker");
            created = dir.to_path_buf();
            assert!(created.is_dir());
            panic!("simulated test failure");
        }));
        assert!(outcome.is_err());
        assert!(!created.exists(), "RAII TempDir should be removed on panic: {}", created.display());
    }

    #[test]
    fn temp_dir_retries_on_collision_without_taking_ownership_of_existing_dir() {
        let base = TempDir::new("codync-raii-base");
        let existing = base.join("sample-dup");
        std::fs::create_dir(&existing).expect("pre-existing dir");
        std::fs::write(existing.join("keep.txt"), "important").expect("keep marker");

        let mut seq = ["dup", "dup", "unique"].into_iter();
        let created_path = {
            let unique = TempDir::create_in(&base, "sample", || seq.next().expect("id").to_owned());
            assert_eq!(unique.as_ref(), base.join("sample-unique"));
            assert!(unique.is_dir());
            unique.to_path_buf()
        };

        assert!(!created_path.exists(), "owned temp dir should be cleaned up on drop");
        assert!(existing.join("keep.txt").is_file(), "pre-existing colliding dir must never be deleted");
    }
}
