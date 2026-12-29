//! A browser a coding agent drives: Chrome for Testing, started on a pipe only this process holds ([`chrome`]), which
//! several clients share through the [`switchboard`]: Vercel Labs' agent-browser, which does what an agent asks
//! ([`command`]), and the live view. No port anyone could open is left: the switchboard's address is a secret.
//!
//! What it knows is the browser. Whose it is, who may use it and when it closes are the caller's rules.

pub mod chrome;
pub mod command;
pub mod downloads;
pub mod install;
mod rules;
pub mod switchboard;
pub mod view;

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
