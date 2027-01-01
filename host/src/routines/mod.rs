//! Durable bot routines, shared by API clients and the built-in MCP server.
mod check;
pub use check::{Checked, Folder};
mod editor;
pub use editor::{ScheduleDraft, preview as schedule_preview};
mod follow_up;
pub use follow_up::{Cancelled, FollowUp};
pub mod hooks;
use hooks::Refused;
mod kept;
mod mcp;
pub use mcp::{BRIEF, INSTRUCTIONS, call, tools};
mod progress;
mod report;
pub use report::left_for_a_deleted_chat;
mod retry;
mod runner;
use codync_schedule as schedule;
pub mod setup;
pub use runner::{Ran, STOPPED_BY_USER, TIMED_OUT, could_not_start, start};
pub use schedule::{Trigger, local_zone};

use crate::{
    LockExt,
    hub::Hub,
    store::{EntryKind, Lane, Store, now_ms},
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const STATE_KEY: &str = "routines.v1";
const MAX_FINISHED_RUNS: usize = 1000;
fn default_timeout() -> u64 {
    3600
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: String,
    pub bot_id: String,
    pub name: String,
    pub instruction: String,
    pub triggers: Vec<Trigger>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub next_runs: Vec<Option<i64>>,
    pub webhook_key: String,
    pub deleted: bool,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub last_error: Option<String>,
    /// Where its runs stand, for the next one (`progress.rs`).
    #[serde(default)]
    pub progress: Option<String>,
    /// The folder its runs work in, an absolute path; none: the bot's. A run with one always works in a thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Its agent needs the user (a sign-in, an install): it waits for it (`setup.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_wait: Option<setup::Wait>,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Pending,
    Starting,
    /// A run an earlier host was resuming in its bot's chat reads as running (`from_the_chat`).
    #[serde(alias = "recovering")]
    Running,
    Succeeded,
    Failed,
    Interrupted,
    Cancelled,
}

impl Status {
    pub(crate) fn active(self) -> bool {
        matches!(self, Self::Pending | Self::Starting | Self::Running)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub routine_id: String,
    pub bot_id: String,
    pub status: Status,
    pub created_at: i64,
    pub finished_at: Option<i64>,
    pub detail: Option<String>,
    pub event: Value,
    pub delivery_id: Option<String>,
    #[serde(default)]
    pub started_at: Option<i64>,
    #[serde(default)]
    report_pending: bool,
    #[serde(default)]
    result: Option<String>,
    /// How many earlier tries of the same work failed before acting (`retry.rs`).
    #[serde(default)]
    pub attempt: u32,
    /// A queued retry waits until then.
    #[serde(default)]
    pub not_before: Option<i64>,
    /// This failed run is tried again automatically then.
    #[serde(default)]
    pub retry_at: Option<i64>,
    /// This failed run can be retried by the user, so it keeps its event until then.
    #[serde(default)]
    pub retryable: bool,
    /// The scheduler has put it in its bot's box (`chat::work`), which says where it stands; an unboxed pending run is
    /// queued again by `due`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub boxed: bool,
    /// Its turn failed because its agent needs the user (`setup.rs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<setup::Need>,
    /// It failed as above and its routine started waiting then: its notice tells the user once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left_waiting: bool,
}

impl Run {
    /// What it came to, once it ended: the bot's reply, or why it failed.
    pub fn result(&self) -> Option<&str> {
        self.result.as_deref().or(self.detail.as_deref())
    }

    /// A retry still waiting for its time: it holds nothing up and nothing takes it yet.
    fn waiting(&self, now: i64) -> bool {
        self.status == Status::Pending && self.not_before.is_some_and(|at| at > now)
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct State {
    routines: Vec<Routine>,
    runs: Vec<Run>,
    #[serde(default)]
    follow_ups: Vec<FollowUp>,
}

pub struct Routines {
    state: Mutex<State>,
    scheduler: Mutex<Option<tokio::task::JoinHandle<()>>>,
    stopping: std::sync::atomic::AtomicBool,
    /// Bumped whenever the webhook set the relay registers (`hooks()`) changes.
    hooks_rev: tokio::sync::watch::Sender<u64>,
    following: follow_up::Following,
    /// Waits for setup that ended, for the scheduler to report.
    resumed: Mutex<Vec<setup::Resumed>>,
    /// When `setup::check_agents` last looked.
    agents_checked_at: std::sync::atomic::AtomicI64,
    failing: report::Failing,
}

impl Default for Routines {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            scheduler: Mutex::default(),
            stopping: std::sync::atomic::AtomicBool::default(),
            hooks_rev: tokio::sync::watch::channel(0).0,
            following: follow_up::Following::default(),
            resumed: Mutex::default(),
            agents_checked_at: std::sync::atomic::AtomicI64::default(),
            failing: report::Failing::default(),
        }
    }
}

/// One routine's public webhook as the cloud stores it.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Hook {
    pub id: String,
    pub key: String,
    pub enabled: bool,
}

fn hook_set(state: &State) -> Vec<Hook> {
    state
        .routines
        .iter()
        .filter(|r| !r.deleted && r.triggers.iter().any(|t| matches!(t, Trigger::Webhook | Trigger::Event { .. })))
        .map(|r| Hook { id: r.id.clone(), key: r.webhook_key.clone(), enabled: r.enabled })
        .collect()
}

fn webhook_key() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

/// The stored routines.
fn stored(store: &Store) -> Result<State> {
    let Some(raw) = store.kv_read(STATE_KEY)? else { return Ok(State::default()) };
    serde_json::from_str(&raw).context("reading routines")
}

/// The stored routines of `bots`, deleted ones too (`hub::projects::migrate`'s backup).
pub fn of_bots(store: &Store, bots: &[&str]) -> Result<Vec<Routine>> {
    Ok(stored(store)?.routines.into_iter().filter(|r| bots.contains(&r.bot_id.as_str())).collect())
}

/// Before `Routines::restore` reads them (`hub::projects::migrate`): `bot`'s routines that name no folder are stamped
/// with `folder` in the stored state.
pub fn stamp_folder(store: &Store, bot: &str, folder: &str) -> Result<()> {
    let mut state = stored(store)?;
    let unstamped = |r: &&mut Routine| r.bot_id == bot && !r.deleted && r.folder.is_none();
    let mut stamped = false;
    for routine in state.routines.iter_mut().filter(unstamped) {
        routine.folder = Some(folder.to_owned());
        stamped = true;
    }
    if stamped {
        store.kv_set(STATE_KEY, &serde_json::to_string(&state)?)?;
    }
    Ok(())
}

const UNREADABLE_SCHEDULE: &str =
    "Its schedule no longer reads as a cron expression. Edit its schedule to turn it back on.";

/// Pauses the enabled routines whose cron the scheduler can no longer read (a form croner 3 took that croner 5 rejects,
/// such as a weekday name in another field), so the user sees why instead of the routine silently never firing.
/// Returns each with why, for analytics.
fn pause_unreadable(routines: &mut [Routine], now: i64) -> Vec<(Routine, &'static str)> {
    let mut paused = Vec::new();
    for routine in routines.iter_mut().filter(|r| !r.deleted && r.enabled) {
        if let Some(category) = routine.triggers.iter().find_map(|t| t.unreadable(now)) {
            routine.enabled = false;
            routine.last_error = Some(UNREADABLE_SCHEDULE.into());
            paused.push((routine.clone(), category));
        }
    }
    paused
}

/// Tells each paused routine's bot chat why it stopped (`restore`), and counts it (`routine_schedule_unreadable`).
pub fn report_paused(hub: &Hub, paused: Vec<(Routine, &'static str)>) {
    for (routine, category) in paused {
        let text = format!("Paused routine: {}\n{UNREADABLE_SCHEDULE}", routine.name);
        let notice = json!({"text": text, "routineId": routine.id, "style": crate::agent::bot::NoticeStyle::Error});
        hub.add_entry(&Lane::main(&routine.bot_id), EntryKind::Notice, 0, &notice);
        let p = json!({"error": category});
        crate::analytics::capture(
            hub,
            crate::analytics::Event::RoutineScheduleUnreadable,
            p.as_object().cloned().unwrap_or_default(),
        );
    }
}

/// A run the last host worked as a turn in its bot's chat (before every run was a task in the box), cut off by the
/// restart: it is settled as a run the box lost (`chat::work::sources::settle_runs`: interrupted, then tried again or
/// offered a retry as its routine's rules say), and the chat neither resumes that turn nor keeps the run's session.
fn from_the_chat(store: &Store, run: &mut Run) {
    run.boxed = true;
    let session = crate::store::run_session_key(&run.bot_id, &format!("routine-{}", run.id));
    let forgotten = crate::agent::bot::forget_running_turn(store, &run.bot_id).and_then(|()| store.kv_delete(&session));
    if let Err(error) = forgotten {
        tracing::warn!(run = run.id, error = format!("{error:#}"), "couldn't clear a chat run's turn");
    }
}

impl Routines {
    /// Loads the stored routines at host start; returns the ones paused because their cron no longer reads, for
    /// `report_paused` once the hub can post to their chats.
    pub fn restore(&self, store: &Store) -> Result<Vec<(Routine, &'static str)>> {
        let mut state = stored(store)?;
        let paused = pause_unreadable(&mut state.routines, now_ms());
        for run in &mut state.runs {
            match run.status {
                Status::Starting => run.status = Status::Pending,
                // A run in the box is its thread's to resume (`chat::work::restore`).
                Status::Running if !run.boxed => from_the_chat(store, run),
                _ => {}
            }
        }
        store.kv_set(STATE_KEY, &serde_json::to_string(&state)?)?;
        *self.state.locked() = state;
        self.hooks_rev.send_modify(|v| *v += 1);
        Ok(paused)
    }

    /// The webhook routines the relay registers with the cloud.
    pub fn hooks(&self) -> Vec<Hook> {
        hook_set(&self.state.locked())
    }

    pub fn subscribe_hooks(&self) -> tokio::sync::watch::Receiver<u64> {
        self.hooks_rev.subscribe()
    }

    fn change<T>(&self, store: &Store, update: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        let mut guard = self.state.locked();
        let mut next = guard.clone();
        let result = update(&mut next)?;
        let mut kept = 0;
        next.runs.reverse();
        next.runs.retain(|run| {
            // A failure the user can still retry keeps its event (at most one per routine).
            if run.status.active() || run.report_pending || run.retryable {
                return true;
            }
            kept += 1;
            kept <= MAX_FINISHED_RUNS
        });
        next.runs.reverse();
        next.routines
            .retain(|r| !r.deleted || next.runs.iter().any(|run| run.routine_id == r.id && run.status.active()));
        store.kv_set(STATE_KEY, &serde_json::to_string(&next)?)?;
        let hooks_changed = hook_set(&guard) != hook_set(&next);
        *guard = next;
        drop(guard);
        if hooks_changed {
            self.hooks_rev.send_modify(|v| *v += 1);
        }
        Ok(result)
    }

    pub fn list(&self, bot: &str) -> Value {
        let state = self.state.locked();
        // The next one to happen first, as every list of them shows.
        let mut follow_ups: Vec<_> = state.follow_ups.iter().filter(|f| f.bot_id == bot).collect();
        follow_ups.sort_by_key(|f| f.at);
        json!({"routines": state.routines.iter().filter(|r| r.bot_id == bot && !r.deleted).map(public).collect::<Vec<_>>(),
            "runs": state.runs.iter().rev().filter(|r| r.bot_id == bot).take(200).collect::<Vec<_>>(),
            "followUps": follow_ups})
    }

    /// Run `id`, while the routines still keep it.
    pub fn run(&self, id: &str) -> Option<Run> {
        self.state.locked().runs.iter().find(|r| r.id == id).cloned()
    }

    pub fn owns(&self, bot: &str, id: &str) -> bool {
        self.state.locked().routines.iter().any(|r| r.is(bot, id))
    }

    pub fn save(&self, hub: &Hub, bot: &str, body: &Value) -> Result<Value> {
        let row = agent_bot(hub, bot)?;
        let Checked { name, instruction, triggers, timeout, folder } = Checked::parse(body)?;
        let now = now_ms();
        let id = body["id"].as_str().map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
        let updated = body["id"].is_string();
        let routine = self.change(&hub.store, |s| {
            let old = check::replaced(s, bot, body, &triggers, now)?;
            if !updated && s.routines.iter().filter(|r| !r.deleted).count() >= 1000 {
                bail!("routine limit reached");
            }
            let r = Routine {
                id: id.clone(),
                bot_id: row.config.id.clone(),
                name: name.clone(),
                instruction,
                enabled: body["enabled"].as_bool().unwrap_or_else(|| old.as_ref().is_none_or(|r| r.enabled)),
                created_at: old.as_ref().map_or(now, |r| r.created_at),
                updated_at: now,
                next_runs: if let Some(old) = &old
                    && old.triggers == triggers
                    && (body["enabled"] != true || old.enabled)
                {
                    old.next_runs.clone()
                } else {
                    triggers.iter().map(|t| t.next(now)).collect::<Result<_>>()?
                },
                triggers,
                webhook_key: old.as_ref().map_or_else(webhook_key, |r| r.webhook_key.clone()),
                deleted: false,
                timeout_seconds: timeout
                    .unwrap_or_else(|| old.as_ref().map_or_else(default_timeout, |r| r.timeout_seconds)),
                last_error: None,
                progress: old.as_ref().and_then(|r| r.progress.clone()),
                folder: folder.applied(old.as_ref().and_then(|r| r.folder.clone()))?,
                // An edit changes nothing for its agent (the host's own saves, the bot's `save_routine`).
                setup_wait: old.as_ref().and_then(|r| r.setup_wait.clone()),
            };
            if !(1..=86_400).contains(&r.timeout_seconds) {
                bail!("timeoutSeconds must be between 1 and 86400");
            }
            if !r.enabled {
                cancel_pending(s, &id);
            }
            s.routines.retain(|r| r.id != id);
            s.routines.push(r.clone());
            Ok(r)
        })?;
        hub.add_entry(&Lane::main(bot), EntryKind::Notice, 0, &json!({"text":format!("{} routine: {name}", if updated {"Updated"} else {"Created"}), "routineId": id, "style":"info"}));
        Ok(json!({"routine":public(&routine)}))
    }

    pub fn set_enabled(&self, store: &Store, bot: &str, id: &str, enabled: bool) -> Result<Value> {
        self.change(store, |s| {
            let r = own_mut(&mut s.routines, bot, id)?;
            if enabled && !r.enabled {
                r.next_runs = r.triggers.iter().map(|t| t.next(now_ms())).collect::<Result<_>>()?;
            }
            // Switched back on: a routine waiting for its agent looks again at its next fire.
            if enabled
                && !r.enabled
                && let Some(wait) = r.setup_wait.take()
            {
                self.resumed.locked().push(setup::Resumed { wait, via: setup::Via::User });
            }
            r.enabled = enabled;
            r.updated_at = now_ms();
            if !enabled {
                for run in &mut s.runs {
                    if run.routine_id == id && run.status == Status::Pending {
                        cancel_run(run);
                    }
                }
            }
            Ok(json!({"routine":public(r)}))
        })
    }

    pub fn remove(&self, hub: &Hub, bot: &str, id: &str) -> Result<Value> {
        let withdrawn = self.change(&hub.store, |s| {
            let r = own_mut(&mut s.routines, bot, id)?;
            r.deleted = true;
            r.enabled = false;
            r.webhook_key.clear();
            cancel_pending(s, id);
            Ok(retry::forget(s, |run| run.routine_id == id))
        })?;
        retry::withdraw(hub, &withdrawn);
        Ok(json!({"ok":true}))
    }

    pub fn enqueue(
        &self,
        store: &Store,
        bot: &str,
        id: &str,
        event: Value,
        delivery: Option<String>,
        test: bool,
    ) -> Result<Value> {
        let cap = queue_cap(store, bot);
        self.change(store, |s| {
            let r = own(&s.routines, bot, id)?;
            if !r.enabled && !test {
                bail!(Refused::Paused);
            }
            if let Some(key) = &delivery
                && let Some(run) =
                    s.runs.iter().find(|run| run.routine_id == id && run.delivery_id.as_ref() == Some(key))
            {
                return Ok(json!({"run":run}));
            }
            // Asked to run now while a retry waits: that retry runs now.
            if test
                && let Some(waiting) = s
                    .runs
                    .iter_mut()
                    .find(|run| run.routine_id == id && run.status == Status::Pending && run.not_before.is_some())
            {
                waiting.not_before = None;
                return Ok(json!({"run":waiting}));
            }
            if busy(s, id, cap) {
                bail!(Refused::Busy);
            }
            let r = own_mut(&mut s.routines, bot, id)?;
            // Run now by the user: a routine waiting for its agent looks again.
            if test && let Some(wait) = r.setup_wait.take() {
                self.resumed.locked().push(setup::Resumed { wait, via: setup::Via::User });
            }
            let run = new_run(r, event, delivery);
            let result = json!({"run":run});
            s.runs.push(run);
            Ok(result)
        })
    }

    /// The routine's webhook: the public URL through the Codync cloud (when it's on; a private
    /// relay doesn't deliver them), the local one, and the key. `rotate` replaces the key first,
    /// cutting off the old one.
    pub fn credentials(&self, hub: &Hub, bot: &str, id: &str, rotate: bool) -> Result<Value> {
        if rotate {
            self.change(&hub.store, |s| {
                let r = own_mut(&mut s.routines, bot, id)?;
                r.webhook_key = webhook_key();
                r.updated_at = now_ms();
                Ok(())
            })?;
        }
        let key = own(&self.state.locked().routines, bot, id)?.webhook_key.clone();
        let cloud = hub.cloud.status();
        // Public deliveries go through the relay, for a computer in an account
        // (docs/architecture/connections/sign-in-and-pairing.md).
        let url = crate::remote::cloud::codync_url(hub)
            .ok()
            .filter(|_| crate::remote::owner::owner(&hub.store).is_some())
            .map(|base| format!("{}/v1/hooks/{}/{id}", base.trim_end_matches('/'), hub.identity.computer_id()));
        Ok(json!({
            "url": url,
            "needsAccount": crate::remote::owner::can_join(hub),
            "localUrl": format!("http://127.0.0.1:{}/hooks/routines/{id}", hub.port),
            "key": key,
            "connected": url.is_some() && cloud.connected,
        }))
    }

    /// One delivery from the local endpoint or the cloud: checks the key or signature, then
    /// queues a run when the event matches. Retries of a delivery id return its first run.
    pub fn receive(&self, hub: &Hub, id: &str, headers: &hooks::Headers, body: &[u8]) -> Result<Value, Refused> {
        let r = self.state.locked().routines.iter().find(|r| r.id == id && !r.deleted).cloned();
        let Some(r) = r.filter(|r| hooks::authorized(&r.webhook_key, headers, body)) else {
            return Err(Refused::Unauthorized);
        };
        let delivery = hooks::delivery_id(headers)?;
        let Some(event) = hooks::event(headers, body)? else {
            return Ok(json!({"ping": true}));
        };
        if !r.enabled {
            return Err(Refused::Paused);
        }
        if !r.triggers.iter().any(|t| matches!(t, Trigger::Webhook) || t.matches(&event)) {
            return Ok(json!({"ignored": "event does not match this routine"}));
        }
        self.enqueue(&hub.store, &r.bot_id, id, event, delivery, false).map_err(|e| {
            let refused = e.downcast::<Refused>().unwrap_or_else(|e| Refused::Invalid(format!("{e:#}")));
            // Issue #702 marker: `busy` with fewer queued than the routine's cap means a run under way refused it again.
            let props = json!({"reason": refused.code(), "queued": pending(&self.state.locked(), id)});
            crate::analytics::capture(
                hub,
                crate::analytics::Event::RoutineWebhookRefused,
                props.as_object().cloned().unwrap_or_default(),
            );
            refused
        })
    }
}

impl Routine {
    /// Whether this is `bot`'s routine `id`.
    fn is(&self, bot: &str, id: &str) -> bool {
        self.id == id && self.bot_id == bot && !self.deleted
    }
}

/// `bot`'s own routine `id`. They take the routines alone, so a caller can change the runs while it holds one.
fn own<'a>(routines: &'a [Routine], bot: &str, id: &str) -> Result<&'a Routine> {
    routines.iter().find(|r| r.is(bot, id)).ok_or_else(|| kept::Refused::NotFound.into())
}

fn own_mut<'a>(routines: &'a mut [Routine], bot: &str, id: &str) -> Result<&'a mut Routine> {
    routines.iter_mut().find(|r| r.is(bot, id)).ok_or_else(|| kept::Refused::NotFound.into())
}

/// Routines and follow-ups belong to an agent bot: a group has no agent to take their turn.
fn agent_bot(hub: &Hub, bot: &str) -> Result<crate::store::BotRow> {
    hub.store
        .bot(bot)?
        .filter(|b| !b.deleted && !b.config.is_group())
        .context("routines and follow-ups need an existing agent bot")
}

fn required<'a>(body: &'a Value, key: &str) -> Result<&'a str> {
    body[key].as_str().with_context(|| format!("{key} is required"))
}
fn public(r: &Routine) -> Value {
    json!({"id":r.id,"botId":r.bot_id,"name":r.name,"instruction":r.instruction,"triggers":r.triggers,"enabled":r.enabled,"createdAt":r.created_at,"updatedAt":r.updated_at,
        "timeoutSeconds":r.timeout_seconds,"lastError":r.last_error,"folder":r.folder,"needsSetup":setup::public(r.setup_wait.as_ref()),
        "triggerDescriptions":r.triggers.iter().map(Trigger::description).collect::<Vec<_>>(),"nextRunAt": if r.enabled && r.setup_wait.is_none() {r.next_runs.iter().flatten().min().copied()} else {None}})
}
fn new_run(r: &Routine, event: Value, delivery_id: Option<String>) -> Run {
    Run {
        id: uuid::Uuid::new_v4().to_string(),
        routine_id: r.id.clone(),
        bot_id: r.bot_id.clone(),
        status: Status::Pending,
        created_at: now_ms(),
        finished_at: None,
        detail: None,
        event,
        delivery_id,
        started_at: None,
        report_pending: false,
        result: None,
        attempt: 0,
        not_before: None,
        retry_at: None,
        retryable: false,
        boxed: false,
        setup: None,
        left_waiting: false,
    }
}

/// A paused routine still takes test runs.
fn may_run(routine: &Routine, event: &Value) -> bool {
    routine.enabled || event["source"] == "test"
}

/// Most runs one routine holds queued and not yet started, whatever its bot's limits: anyone with the webhook's URL can
/// deliver, so with `limits.routineQueue` off this keeps a flood from filling the disk. Not a brake (the user's limit
/// is), and no app shows it.
pub const HARD_QUEUED: usize = 1000;

/// The most runs `bot`'s routines may each hold waiting to start: its `limits.routineQueue` when on, else
/// [`HARD_QUEUED`].
fn queue_cap(store: &Store, bot: &str) -> usize {
    let limit = store.bot(bot).ok().flatten().and_then(|r| r.config.limits.count(crate::store::LimitKey::RoutineQueue));
    limit.map_or(HARD_QUEUED, |n| n.min(HARD_QUEUED))
}

/// Whether `routine` takes no new run now: `cap` of its runs wait to start. A run under way doesn't
/// block: new ones queue behind it and run once each, in the order they came (issues #502, #702).
fn busy(s: &State, routine: &str, cap: usize) -> bool {
    pending(s, routine) >= cap
}

/// How many runs of `routine` wait to start.
fn pending(s: &State, routine: &str) -> usize {
    s.runs.iter().filter(|r| r.routine_id == routine && r.status == Status::Pending).count()
}

/// Whether a run of `routine` has started and not ended: its other runs wait for it (one at a time, in order).
fn started(s: &State, routine: &str) -> bool {
    s.runs.iter().any(|r| r.routine_id == routine && r.status.active() && r.status != Status::Pending)
}

fn cancel_run(run: &mut Run) {
    run.status = Status::Cancelled;
    run.finished_at = Some(now_ms());
    run.event = Value::Null;
}
fn cancel_pending(state: &mut State, id: &str) {
    for run in &mut state.runs {
        if run.routine_id == id && run.status == Status::Pending {
            cancel_run(run);
        }
    }
}

/// The notice a run posts in the chat when it begins; the run's turn is the notice's.
pub fn notice_id(run_id: &str) -> String {
    format!("routine-{run_id}")
}

/// The reply of a run that worked in the box, which the host posts for it (`chat::work`).
pub fn reply_id(run_id: &str) -> String {
    format!("routine-reply-{run_id}")
}

/// The chat notice that reports a run's outcome.
fn result_notice_id(run_id: &str) -> String {
    format!("routine-result-{run_id}")
}

#[cfg(test)]
mod tests;
