//! The user changes a thread's permissions, Fast mode and compaction (`setThreadOptions`) from the footer of its model
//! panel, the same controls as a bot chat's. The bot's chat never changes. Where they go:
//!
//! - **Thread settings off**: the thread keeps them as its own (`Setup` on each of its tasks, as a thread the user
//!   started with approvals of its own keeps them), so the bot's other threads stay as they are and a later change of
//!   the bot's passes it by (`tasks::own_of`).
//! - **Thread settings on**: they are the bot's threads' (`threadMode`, `threadFastMode`, `threadCompaction`, saved
//!   with `updateBot`), so every thread that keeps none of its own, this one included, and every new one takes them.
//!   Fast mode picked in a thread on another agent than the threads' stays that thread's own: the threads' Fast mode
//!   never reaches it.
//!
//! **Follow the bot** (`follow`) drops what the thread keeps of its own. The thread switches at once (`work::follow` and
//! `Cmd::Reconfigure`, as a change of the bot's reaches it: a running turn from its next tool call where the agent can).

use super::tasks::{self, Kind, MAX_MODEL_TEXT, Setup, Task};
use super::thread::{Refused, writable};
use super::{archive, follow};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::hub::Hub;
use anyhow::{Result, ensure};
use codync_mem::compaction::Threshold;
use serde_json::json;
use std::sync::Arc;

/// What the user changes in a thread's footer; what is left out stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// A mode id of the agent it runs on.
    pub mode: Option<String>,
    pub fast_mode: Option<bool>,
    pub compaction: Option<Threshold>,
    /// Drop what the thread keeps of its own: its bot's threads' again.
    pub follow: bool,
}

/// Where a change went, for analytics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    /// To the thread alone.
    Thread,
    /// To the bot's Thread settings.
    ThreadSettings,
}

impl Applied {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Thread => "thread",
            Self::ThreadSettings => "threadSettings",
        }
    }
}

/// Changes the thread of `bot`'s task `id` as `options` say: its own, or with Thread settings on the bot's threads'.
pub fn set_options(hub: &Arc<Hub>, bot: &str, id: &str, options: &Options) -> Result<Applied> {
    if let Some(mode) = &options.mode {
        ensure!(!mode.is_empty() && mode.len() <= MAX_MODEL_TEXT, "a mode is a short word");
    }
    let Some(owner) = hub.store.bot(bot)?.filter(|row| !row.deleted).map(|row| row.config) else {
        anyhow::bail!("unknown bot")
    };
    // Refused before anything is saved: a task there is none of, work the user can't write to, and a plan thread
    // (one in the archive stays there).
    archive::bring_back_if(hub, bot, id, check)?;
    let mut saved = tasks::load(&hub.store, bot);
    let task = tasks::find(&mut saved, id)?;
    check(task)?;
    let settings = owner.thread_agent.is_some() && !options.follow;
    let whose = Whose { mine: !settings, fast_mine: !settings || !on_threads_agent(hub, &owner, task)? };
    let mut patch = json!({"id": bot});
    if settings {
        if let Some(mode) = &options.mode {
            patch["threadMode"] = mode.clone().into();
        }
        if let Some(fast) = options.fast_mode.filter(|_| !whose.fast_mine) {
            patch["threadFastMode"] = fast.into();
        }
        if let Some(compaction) = options.compaction {
            patch["threadCompaction"] = json!(compaction);
        }
    }
    // Fast mode alone, picked in a thread on another agent, changes that thread only.
    let applied = if patch.as_object().is_some_and(|patch| patch.len() > 1) {
        hub.update_bot(&patch)?;
        Applied::ThreadSettings
    } else {
        Applied::Thread
    };
    // Under the box's lock, which a thread starts under from its row as saved then (`dispatch::begin`).
    tasks::change(hub, bot, |tasks| {
        let task = tasks::find(tasks, id)?;
        check(task)?;
        let thread = task.thread.clone();
        put(tasks, id, thread.as_deref(), |setup| own(setup, options, whose));
        let Some(thread) = thread else { return Ok(()) };
        let Some(mut row) = hub.store.bot(&thread)?.filter(|row| !row.deleted) else { return Ok(()) };
        // Saved and sent under one lock, as `work::bot_changed` does, so a later change reaches it after this one;
        // the bot is read under it too, so a change saved since (this one's `update_bot` or another's) isn't undone.
        let _g = hub.emit_lock.locked();
        let owner = hub.store.bot(bot)?.filter(|row| !row.deleted).map_or_else(|| owner.clone(), |row| row.config);
        follow(&owner, tasks, &mut row.config);
        hub.store.save_bot(&row.config)?;
        if hub.has_actor(&thread) {
            hub.send_cmd(&thread, Cmd::Reconfigure(Box::new(row.config)))?;
        }
        Ok(())
    })?;
    hub.emit_bot(bot);
    Ok(applied)
}

/// Refused: work the user can't write to (`writable`), and a plan thread, whose permissions are Read only.
fn check(task: &Task) -> Result<()> {
    writable(task)?;
    if task.kind == Kind::Plan {
        return Err(Refused::error("read_only", "a plan thread is read only"));
    }
    Ok(())
}

/// Whether a change is the thread's own or, with Thread settings on, its bot's threads'.
#[derive(Clone, Copy)]
struct Whose {
    /// Permissions and compaction.
    mine: bool,
    /// Fast mode: the threads' reaches only threads on the threads' agent (`work::follow`), so picked in a thread on
    /// another agent it is that thread's own, where it works.
    fast_mine: bool,
}

/// Whether `task`'s thread runs now (on the fallback step it is on, `thread_model::running`) or, waiting, will run on
/// the agent `owner`'s threads run on.
fn on_threads_agent(hub: &Hub, owner: &crate::store::BotConfig, task: &Task) -> Result<bool> {
    let threads = crate::agent::fallback::threads(owner);
    let thread = match &task.thread {
        Some(thread) => {
            hub.store.bot(thread)?.filter(|row| !row.deleted).map(|row| super::thread_model::running(hub, &row.config))
        }
        None => None,
    };
    Ok(thread.unwrap_or_else(|| task.setup.over(&threads)).backend == threads.backend)
}

/// `setup` as `options` leave it: what they name becomes its own, or stops being its own so the thread follows Thread
/// settings (`whose`); everything of its own goes with `follow`.
fn own(setup: &mut Setup, options: &Options, whose: Whose) {
    if options.follow {
        (setup.approval, setup.fast_mode, setup.compaction) = (None, None, None);
        return;
    }
    if let Some(mode) = &options.mode {
        setup.approval = whose.mine.then(|| tasks::Approval { mode: Some(mode.clone()) });
    }
    if options.fast_mode.is_some() {
        setup.fast_mode = options.fast_mode.filter(|_| whose.fast_mine);
    }
    if options.compaction.is_some() {
        setup.compaction = options.compaction.filter(|_| whose.mine);
    }
}

/// Changes with `change` the setup of task `id` and every other task of its `thread`, so the thread reads the same
/// whichever of them `tasks::own_of` finds first.
fn put(tasks: &mut [Task], id: &str, thread: Option<&str>, change: impl Fn(&mut Setup)) {
    let ours = |t: &Task| t.id == id || thread.is_some_and(|thread| t.thread.as_deref() == Some(thread));
    for task in tasks.iter_mut().filter(|t| ours(t)) {
        change(&mut task.setup);
    }
}

#[cfg(test)]
mod tests;
