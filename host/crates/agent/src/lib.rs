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
pub mod mcp_timeout;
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
