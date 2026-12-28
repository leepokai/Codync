//! Show routine runs: whether the chats draw routines' run lines ("Routine · <name>", an automatic "Trying again").
//! This terminal's choice, never the host's; on by default. A run's reply, its failure that waits on the user and
//! "Created routine" show either way.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};

use crate::LockExt;

const FILE: &str = "tui-routine-runs";

/// One save at a time, each writing the latest state, so quick toggles can't leave an older one on disk.
static SAVING: Mutex<()> = Mutex::new(());

static SHOWN: LazyLock<AtomicBool> =
    LazyLock::new(|| AtomicBool::new(super::choice::read(FILE).is_none_or(|value| value.trim() != "off")));

pub(in crate::tui) fn shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

/// Shows or hides routine runs and keeps the choice for the next run, saved off the key handler; returns the new
/// state.
pub(in crate::tui) fn toggle() -> bool {
    let on = !SHOWN.fetch_xor(true, Ordering::Relaxed);
    tokio::task::spawn_blocking(|| {
        let _saving = SAVING.locked();
        if let Err(error) = super::choice::write(FILE, if shown() { "on" } else { "off" }) {
            tracing::warn!(error = format!("{error:#}"), "couldn't save the terminal's routine runs choice");
        }
    });
    on
}
