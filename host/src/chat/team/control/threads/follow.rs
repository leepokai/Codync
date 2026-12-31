//! `thread_wait`: follows a thread until it ends or needs the user, or (with a cursor) until anything of it changes.

use super::{needs, not_found, resolve, wait_secs};
use crate::chat::team::control::Caller;
use crate::chat::work::{self, external, external::Target};
use crate::hub::Hub;
use crate::store::Entry;
use anyhow::Result;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// The thread's newest entries a cursor covers: any of them changing (a tool's progress, a card answered) changes it.
const CURSOR_ENTRIES: i64 = 500;

/// Where a thread stands now.
pub(in crate::chat::team::control) struct Now {
    pub target: Target,
    /// What it does now, as its activity line says.
    pub activity: String,
    /// Its open approval and choice cards.
    pub needs: Vec<Value>,
    /// Changes whenever any of it does.
    pub cursor: String,
    /// When it last changed: its newest entry, or when it started or ended.
    pub updated: i64,
}

/// Where `task` of `bot` stands now.
pub(in crate::chat::team::control) fn state(hub: &Hub, bot: &str, task: &str) -> Option<Now> {
    let target = external::target(hub, bot, task)?;
    let activity = target.thread.as_deref().map(|t| hub.runtime(t).activity).unwrap_or_default();
    let needs = needs(hub, bot, target.thread.as_deref());
    let entries =
        target.thread.as_deref().and_then(|t| hub.store.history(t, i64::MAX, CURSOR_ENTRIES).ok()).unwrap_or_default();
    let cursor = cursor_of(target.status, &entries, &needs, &activity);
    let times = entries.iter().map(|e| e.created_at).chain(target.started_at).chain(target.ended_at);
    let updated = times.max().unwrap_or_default();
    Some(Now { target, activity, needs, cursor, updated })
}

/// A digest of every part of a thread's state an app waits on: its status, each entry's revision, what waits on the
/// user and the whole activity line.
fn cursor_of(status: work::Status, entries: &[Entry], needs: &[Value], activity: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(json!(status).to_string());
    for e in entries {
        h.update(format!("|{}:{}", e.id, e.rev));
    }
    for n in needs {
        h.update(format!("|{}", n["requestId"]));
    }
    h.update(format!("|{activity}"));
    crate::chat::files::digest_hex(&h.finalize()[..12])
}

pub async fn wait(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let (cfg, task, _) = resolve(hub, me.principal, args)?;
    let most = wait_secs(me.principal);
    let wait = Duration::from_secs(args["timeoutSecs"].as_u64().unwrap_or(most).min(most));
    let deadline = tokio::time::Instant::now() + wait;
    let since = args["cursor"].as_str().map(str::to_owned);
    // Subscribed before the first look, so no change between the look and the wait is missed.
    let mut events = hub.events.subscribe();
    loop {
        let Now { target, activity, needs, cursor, .. } = state(hub, &cfg.id, &task).ok_or_else(|| not_found(hub))?;
        let settled = !matches!(target.status, work::Status::Waiting | work::Status::Working);
        let changed = since.as_deref().is_some_and(|c| c != cursor);
        let timed_out = tokio::time::Instant::now() >= deadline;
        if changed || (since.is_none() && settled) || timed_out {
            let mut out = json!({"status": target.status, "activity": activity, "needsYou": needs, "cursor": cursor,
                "timedOut": timed_out && !changed && !(since.is_none() && settled)});
            if target.status.ended() {
                out["result"] = target.result.map(|r| codync_agent::acp::truncate(&r, 4000)).into();
            }
            if out["timedOut"] == true {
                out["next"] = "Still going: call thread_wait again without a cursor to wait for its end.".into();
            }
            return Ok(out);
        }
        // ponytail: wakes on every event the host sends; filter by bot if many apps wait at once.
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        let _ = tokio::time::timeout(left.min(Duration::from_secs(2)), events.recv()).await;
    }
}
