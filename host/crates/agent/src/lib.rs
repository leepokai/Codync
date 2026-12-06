//! Coding agents on one computer, for an app that runs them: which are installed and how to install, start and
//! sign in to each ([`backends`], [`registry`], [`node`]), ACP over stdio ([`acp`]) with what they say as typed
//! [`events`] and the process tree each one starts ([`process`]), the proxy variables each starts with, their
//! permission modes ([`modes`]), where the skills they list keep their files ([`skill_files`]), which models to
//! try when one model's own limit is used up ([`models_chain`]), and more than one login per agent ([`accounts`]). With the `usage` feature, `usage`
//! reads each agent's plan limits.
//!
//! The app calls [`init`] once at start, before any agent runs.

pub mod accounts;
pub mod acp;
pub mod backends;
pub mod codex_app;
pub mod config;
pub mod events;
pub mod mcp_names;
pub mod models_chain;
pub mod modes;
pub mod native;
pub mod node;
#[cfg(feature = "usage")]
pub mod opencode;
pub mod own_memory;
pub mod pi;
pub mod process;
pub mod project_config;
pub mod project_mcp;
pub mod proxy;
pub mod readonly;
pub mod registry;
mod setup;
pub mod shell;
pub mod shim;
pub mod skill_files;
#[cfg(feature = "usage")]
pub mod usage;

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
            let id = uuid::Uuid::new_v4().as_u128() >> 64;
            let path = std::env::temp_dir().join(format!("{prefix}-{id:016x}"));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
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
}
