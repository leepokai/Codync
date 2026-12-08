//! Following tasks as they change, for `subscriptions/listen`: `tasks_watch` waits for any of some tasks to change
//! (the stdio server's listen calls it again and again, as `thread_wait` waits on a thread), and `tasks_listen` has
//! this computer push each change of a cloud assistant's tasks to Codync's cloud (`assistant.task` on the relay
//! socket), which holds the assistant's stream: the cloud renews it every minute, and a watch it stopped renewing ends.

use super::{MAX_WATCHED, changed, ended, named_tasks};
use crate::LockExt;
use crate::chat::team::control::threads::wait_secs;
use crate::chat::team::control::{Caller, invalid, text};
use crate::hub::Hub;
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::time::Instant;

/// How long a cloud listen lasts past its last renewal.
const RENEWED_FOR: Duration = Duration::from_mins(3);
/// The longest a watch waits between two looks at its tasks when nothing happens.
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// How long a push waits after an event before it looks, so a busy thread costs one look a second.
const SETTLE: Duration = Duration::from_secs(1);
/// Cloud listens one computer serves at once.
const MAX_LISTENS: usize = 64;

/// The cloud's listens this computer serves, and the frames it pushes for them over the relay socket.
pub struct Listens {
    /// By subscription: until when it lasts and the tasks it follows.
    live: Mutex<HashMap<String, Listen>>,
    /// `{"t": "assistant.task", "sub", "task"}`, sent on whichever relay connection is up (`remote::relay`).
    pub pushes: broadcast::Sender<Value>,
}

struct Listen {
    until: Instant,
    tasks: Vec<(String, Option<String>)>,
}

impl Default for Listens {
    fn default() -> Self {
        Self { live: Mutex::default(), pushes: broadcast::channel(256).0 }
    }
}

/// `tasks_watch`: the tasks of `tasks` that changed since their cursors (all of them without one), waiting up to
/// `waitSecs` for one to; and those that aren't the caller's tasks (`gone`).
pub async fn watch(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let wanted = named_tasks(args)?;
    let most = wait_secs(me.principal);
    let wait = Duration::from_secs(args["waitSecs"].as_u64().unwrap_or(most).min(most));
    let deadline = Instant::now() + wait;
    // Subscribed before the first look, so no change between the look and the wait is missed.
    let mut events = hub.events.subscribe();
    loop {
        let (tasks, gone) = changed(hub, me.principal, &wanted);
        if !tasks.is_empty() || !gone.is_empty() || Instant::now() >= deadline {
            return Ok(json!({"tasks": tasks, "gone": gone}));
        }
        // ponytail: wakes on every event the host sends, as thread_wait does.
        let left = deadline.saturating_duration_since(Instant::now());
        let _ = tokio::time::timeout(left.min(Duration::from_secs(2)), events.recv()).await;
    }
}

/// `tasks_listen` (cloud assistants only): follows `tasks` for subscription `sub` (the cloud's, for one assistant
/// stream), pushing each change as it happens, and answers where each stands now. Called again to renew it; the
/// cloud dedupes what it already sent.
pub async fn listen(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let p = me.principal;
    let Some(client) = p.via.clone().filter(|_| p.is_cloud()) else {
        return Err(invalid("tasks_listen is the cloud's: on this computer, call tasks_watch"));
    };
    let user = text(args, "user")?.to_owned();
    let sub = text(args, "sub")?;
    if sub.len() > 100 {
        return Err(invalid("sub is at most 100 characters"));
    }
    let wanted = named_tasks(args)?;
    let (tasks, gone) = changed(hub, p, &wanted);
    let live: Vec<(String, Option<String>)> = tasks
        .iter()
        .filter(|t| !ended(&t["task"]))
        .filter_map(|t| Some((t["task"]["taskId"].as_str()?.to_owned(), t["cursor"].as_str().map(str::to_owned))))
        .collect();
    let key = format!("{}/{sub}", p.id);
    let started = {
        let mut all = hub.control.listens.live.locked();
        all.retain(|_, l| l.until > Instant::now());
        if !all.contains_key(&key) && all.len() >= MAX_LISTENS {
            return Err(invalid(format!("{MAX_LISTENS} task streams are open on this computer: close one")));
        }
        let until = Instant::now() + RENEWED_FOR;
        match all.get_mut(&key) {
            Some(l) => {
                l.until = until;
                for (id, cursor) in &live {
                    if l.tasks.len() < MAX_WATCHED && !l.tasks.iter().any(|(t, _)| t == id) {
                        l.tasks.push((id.clone(), cursor.clone()));
                    }
                }
                false
            }
            None if live.is_empty() => false,
            None => {
                all.insert(key.clone(), Listen { until, tasks: live });
                true
            }
        }
    };
    if started {
        super::counted(hub, p, "listened", None);
        tokio::spawn(push(hub.clone(), key, sub.to_owned(), user, client));
    }
    let tasks: Vec<Value> = tasks.into_iter().map(|t| t["task"].clone()).collect();
    Ok(json!({"tasks": tasks, "gone": gone}))
}

/// Pushes the changes of listen `key`'s tasks until it isn't renewed, its tasks have all ended, or the assistant may
/// no longer reach this computer.
async fn push(hub: Arc<Hub>, key: String, sub: String, user: String, client: String) {
    let mut events = hub.events.subscribe();
    loop {
        let wanted = {
            let all = hub.control.listens.live.locked();
            match all.get(&key) {
                Some(l) if l.until > Instant::now() && !l.tasks.is_empty() => l.tasks.clone(),
                _ => break,
            }
        };
        // Its access is looked at again each time: turning cloud assistants off ends what it may follow.
        let Ok(p) = crate::chat::team::assistant::cloud_principal(&hub, &user, &client) else { break };
        let (tasks, gone) = changed(&hub, &p, &wanted);
        for t in &tasks {
            let _ = hub.control.listens.pushes.send(json!({"t": "assistant.task", "sub": sub, "task": t["task"]}));
        }
        {
            let mut all = hub.control.listens.live.locked();
            if let Some(l) = all.get_mut(&key) {
                for t in &tasks {
                    let id = t["task"]["taskId"].as_str().unwrap_or_default();
                    if let Some(slot) = l.tasks.iter_mut().find(|(t, _)| t == id) {
                        slot.1 = t["cursor"].as_str().map(str::to_owned);
                    }
                }
                let over: Vec<&str> =
                    tasks.iter().filter(|t| ended(&t["task"])).filter_map(|t| t["task"]["taskId"].as_str()).collect();
                l.tasks.retain(|(id, _)| !over.contains(&id.as_str()) && !gone.contains(id));
            }
        }
        if tokio::time::timeout(LOOK_EVERY, events.recv()).await.is_ok() {
            // A turn sends many events: one look a second is enough.
            tokio::time::sleep(SETTLE).await;
        }
    }
    hub.control.listens.live.locked().remove(&key);
}
