//! Dreaming in the host: when a bot's run starts, what it reads, and running its model on the bot's own harness.
//! What a run may change is the crate's decision (`codync_mem::dream`).

use crate::agent::fallback::jobs::{Gateways, Jobs, Waits};
use crate::chat::naming;
use crate::chat::oneshot::{self, JobModel};
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, EntryKind, Store};
use anyhow::Result;
use codync_mem::dream::{self, Edits, Message};
use codync_mem::files::{self as mf, Author, Cause, Fact, MAIN};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;

/// Quiet time after the last turn before a run, unless the bot sets its own (`dreamIdleMinutes`).
pub const IDLE_MINUTES: u32 = 20;
/// The most user messages one run reads, unless the bot sets its own (`dreamBatch`).
pub const BATCH: u32 = 15;
const MESSAGE_CHARS: usize = 4_000;
/// How often an idle bot checks whether its daily time review is due.
const REVIEW_CHECK: Duration = Duration::from_hours(1);
/// The quiet time where the host's clock starts no run: longer than any host stays up.
const NEVER: Duration = Duration::from_hours(24 * 365);

/// How often a bot dreams: its own settings, else the defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pace {
    idle: Duration,
    /// The most user messages one run reads.
    batch: usize,
}

impl Pace {
    fn of(cfg: Option<&BotConfig>) -> Self {
        let idle = cfg.and_then(|c| c.dream_idle_minutes).unwrap_or(IDLE_MINUTES).clamp(1, 24 * 60);
        let batch = cfg.and_then(|c| c.dream_batch).unwrap_or(BATCH).clamp(1, 100);
        Self { idle: Duration::from_mins(idle.into()), batch: batch as usize }
    }

    fn read(store: &Store, bot: &str) -> Self {
        Self::of(store.bot(bot).ok().flatten().map(|b| b.config).as_ref())
    }

    /// Entries (the user's messages and final replies) one run looks at.
    fn read_limit(self) -> i64 {
        i64::try_from(self.batch * 3).unwrap_or(i64::MAX)
    }
}

pub enum DreamEvent {
    /// A turn the user started has finished.
    Turn(naming::Turn),
    /// Run soon: a new session started or the context was compacted.
    Flush,
    /// The user said something outside the bot's own turns (in a group, answered or not): count it again, and run
    /// once the bot is quiet.
    Recount,
}

/// The agent answered a run, but not with a plan that reads (`no_plan` in analytics).
#[derive(Debug)]
pub struct NoPlan;

impl std::fmt::Display for NoPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("dreaming answered without a plan")
    }
}

impl std::error::Error for NoPlan {}

enum Ran {
    /// Read up to here; more may wait.
    Done { more: bool },
    /// Try again later without counting a failure: usage is high, the agent rests, or memory changed during the run.
    Later,
}

fn bookmark_key(bot: &str) -> String {
    format!("memory.dream.{bot}")
}

/// Where [`Failure`] is kept.
fn failure_key(bot: &str) -> String {
    format!("memory.dream.failure.{bot}")
}

/// The most of a failure's error the apps are shown.
const FAILURE_CHARS: usize = 500;

/// Dreaming's last failure, kept until a run goes through (#772): the apps show it on the memory screen, and the
/// dreamer carries on its backoff from `failures` after a restart.
#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub(super) struct Failure {
    /// When it failed, in milliseconds.
    pub at: i64,
    /// What went wrong, in the agent's or the host's own words.
    pub error: String,
    /// Runs in a row that failed.
    pub failures: u32,
}

/// The bot's dreaming failure, if its last run failed.
pub(super) fn failure(store: &Store, bot: &str) -> Option<Failure> {
    store.kv_get_json(&failure_key(bot))
}

/// Records the bot's `failures`th failure in a row, `error`, for the apps.
fn record_failure(store: &Store, bot: &str, error: &anyhow::Error, failures: u32) -> Result<()> {
    let error = format!("{error:#}").chars().take(FAILURE_CHARS).collect();
    let at = crate::store::now_ms();
    store.kv_set_json(&failure_key(bot), &Failure { at, error, failures })
}

fn reviewed_key(bot: &str) -> String {
    format!("memory.dream.reviewed.{bot}")
}

/// A layer's MEMORY.md (`None`: the shared one) as a run left it, by its hash: it is put in order again once it
/// changed.
fn tidied_key(layer: Option<&str>) -> String {
    format!("memory.dream.tidied.{}", layer.unwrap_or("shared"))
}

/// Whether a layer's MEMORY.md (`content`) changed since a run last left it, and has something to put in order: two
/// lines or more, or no room.
fn untidied(store: &Store, layer: Option<&str>, content: &str) -> bool {
    (mf::facts(content).len() > 1 || dream::full(content, layer))
        && store.kv_get(&tidied_key(layer)) != Some(mf::hash(content))
}

/// A run read a layer's MEMORY.md (`seen`) and left it as `left`: it isn't tidied again until it changes. One the run
/// changed that still needs more ([`dream::unsettled`]: nearly full, or lines under no heading) counts as changed, so
/// the next run goes on; a run that changes nothing ends it.
fn mark_tidied(store: &Store, layer: Option<&str>, seen: &str, left: &str) -> Result<()> {
    let done = if left != seen && dream::unsettled(left, layer) { seen } else { left };
    store.kv_set(&tidied_key(layer), &mf::hash(done))
}

/// Runs of bots that see the shared layer take turns, from what they read to what they write, so two never tidy or
/// change the shared MEMORY.md from the same copy.
// ponytail: one lock for every such run; a lock per layer if runs ever queue for long.
static SHARED: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Dreaming starts reading after `seq`.
pub(super) fn set_bookmark(store: &Store, bot: &str, seq: i64) -> Result<()> {
    store.kv_set(&bookmark_key(bot), &seq.to_string())
}

fn bookmark(store: &Store, bot: &str) -> i64 {
    store.kv_get(&bookmark_key(bot)).and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// Starts the bot's dreamer. A turn resets the quiet time even when a full batch is waiting. Once quiet, the
/// dreamer reads the backlog in batches, puts changed memory in order and does its daily time review. A failed
/// sign-in or a missing agent waits for a successful turn. On a test host without [`Hub::built_in_schedules`],
/// only [`DreamEvent::Flush`] starts a run. Dropping the sender leaves unread messages for the next actor.
pub fn spawn_dreamer(hub: Arc<Hub>, bot_id: String) -> mpsc::UnboundedSender<DreamEvent> {
    let (tx, mut rx) = mpsc::unbounded_channel::<DreamEvent>();
    tokio::spawn(async move {
        let mut pace = Pace::read(&hub.store, &bot_id);
        let mut waiting = waiting(&hub.store, &bot_id, pace);
        let by_clock = hub.built_in_schedules();
        let quiet_until = |pace: Pace, retry_at: Option<Instant>| {
            let after = Instant::now() + if by_clock { pace.idle } else { NEVER };
            retry_at.map_or(after, |at| at.max(after))
        };
        let idle = tokio::time::sleep_until(quiet_until(pace, None));
        tokio::pin!(idle);
        let mut failures = failure(&hub.store, &bot_id).map_or(0, |f| f.failures);
        let mut retry_at: Option<Instant> = None;
        // Failed for want of a sign-in or an installed agent: no run until a turn shows the agent works.
        let mut parked = false;
        loop {
            let due = !parked
                && dreams(&hub.store, &bot_id)
                && (waiting > 0 || review_due(&hub.store, &bot_id) || tidy_due(&hub.store, &bot_id));
            tokio::select! {
                // A turn queued at the deadline (or between two batches) wins over the clock.
                biased;
                event = rx.recv() => match event {
                    None => break,
                    Some(DreamEvent::Turn(turn)) => {
                        if let Err(e) = naming::observe(&hub, &bot_id, turn).await {
                            tracing::warn!(bot = %bot_id, error = format!("{e:#}"), "naming the bot failed");
                        }
                        parked = false;
                        pace = Pace::read(&hub.store, &bot_id);
                        waiting += 1;
                        idle.as_mut().reset(quiet_until(pace, retry_at));
                        continue;
                    }
                    Some(DreamEvent::Recount) => {
                        waiting = self::waiting(&hub.store, &bot_id, pace);
                        idle.as_mut().reset(quiet_until(pace, retry_at));
                        continue;
                    }
                    Some(DreamEvent::Flush) => {
                        // Recount: what waits may not have come as a turn (a call's spoken lines, a stopped turn).
                        waiting = self::waiting(&hub.store, &bot_id, pace);
                        idle.as_mut().reset(retry_at.unwrap_or_else(Instant::now));
                        continue;
                    }
                },
                () = &mut idle, if due => {},
                () = tokio::time::sleep(REVIEW_CHECK), if by_clock && !due => continue,
            }
            // Turn events arrive at the end of a reply. A long reply can outlive the previous deadline.
            if hub.runtime(&bot_id).turn_runs() {
                idle.as_mut().reset(quiet_until(pace, retry_at));
                continue;
            }
            let started = Instant::now();
            let mut report = serde_json::json!({});
            let result = self::run(&hub, &bot_id, pace, &rx, &mut report).await;
            reported(&hub, &bot_id, report, started, result.as_ref().err());
            let next = match result {
                Ok(Ran::Done { more }) => {
                    if failures > 0 {
                        recovered(&hub, &bot_id);
                    }
                    failures = 0;
                    retry_at = None;
                    waiting = if more { waiting.max(1) } else { self::waiting(&hub.store, &bot_id, pace) };
                    if more { Instant::now() } else { quiet_until(pace, None) }
                }
                Ok(Ran::Later) => quiet_until(pace, retry_at),
                Err(e) => {
                    failures += 1;
                    parked = crate::agent::fallback::reason::needs_setup(&e);
                    retry_at = (!parked).then(|| Instant::now() + pace.idle * 2u32.pow(failures.min(5)));
                    tracing::warn!(bot = %bot_id, failures, parked, error = format!("{e:#}"), "dreaming failed");
                    failed(&hub, &bot_id, &e, failures);
                    quiet_until(pace, retry_at)
                }
            };
            idle.as_mut().reset(next);
        }
    });
    tx
}

/// Whether the bot dreams: it uses Codync's memory (`super::on`).
fn dreams(store: &Store, bot: &str) -> bool {
    dreaming_config(store, bot).ok().flatten().is_some()
}

/// The bot's saved settings when it dreams: not deleted, and on Codync's memory (`super::on`).
fn dreaming_config(store: &Store, bot: &str) -> Result<Option<BotConfig>> {
    Ok(store.bot(bot)?.filter(|b| !b.deleted && super::on(&b.config)).map(|b| b.config))
}

/// Analytics hears how a run ended (`dream_ran`): `report` as the run filled it, with its agent (the one it ran on), time and failure.
fn reported(hub: &Hub, bot: &str, mut report: serde_json::Value, started: Instant, error: Option<&anyhow::Error>) {
    // The agent the run picked (`run`), else, for a run that stopped before, the one it would have.
    if report.get("agent").is_none() {
        report["agent"] = dreams_on(hub, bot).into();
    }
    report["ms"] = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX).into();
    if let Some(error) = error {
        report["outcome"] = "failed".into();
        crate::analytics::dream_why_failed(&mut report, error);
    }
    crate::analytics::dream_ran(hub, &report);
}

/// A run failed: the apps show it until one goes through, and analytics counts it (#772).
fn failed(hub: &Hub, bot: &str, error: &anyhow::Error, failures: u32) {
    if let Err(e) = record_failure(&hub.store, bot, error, failures) {
        tracing::warn!(bot, error = format!("{e:#}"), "couldn't record a dreaming failure");
    }
    super::screen_changed(hub, bot);
    crate::analytics::dream_failed(hub, &dreams_on(hub, bot), error, failures);
}

/// The agent `bot` dreams on first (`Jobs::dreaming`), for analytics.
fn dreams_on(hub: &Hub, bot: &str) -> String {
    let first = |cfg: &BotConfig| Jobs::dreaming(cfg, &Gateways::default()).chain().backend.clone();
    let backend = hub.store.bot(bot).ok().flatten().map(|b| first(&b.config));
    codync_agent::backends::agent_id(&backend.unwrap_or_default()).into()
}

/// A run went through after failing: the apps stop showing the failure.
fn recovered(hub: &Hub, bot: &str) {
    if let Err(e) = hub.store.kv_delete(&failure_key(bot)) {
        tracing::warn!(bot, error = format!("{e:#}"), "couldn't clear a dreaming failure");
    }
    super::screen_changed(hub, bot);
}

/// The user's messages since the bookmark, a call's spoken lines each counting as one.
fn waiting(store: &Store, bot: &str, pace: Pace) -> usize {
    let entries = groups(store, bot)
        .and_then(|groups| store.conversation_since(bot, &groups, bookmark(store, bot), pace.read_limit()));
    entries.map_or(0, |entries| {
        entries.iter().map(|e| if e.kind == EntryKind::User.as_str() { 1 } else { spoken(e).count() }).sum()
    })
}

/// The groups `bot` is in: what the user says there is the user's words to it too (add-only, as from any turn
/// outside its own chat), and its replies there are its own.
fn groups(store: &Store, bot: &str) -> Result<Vec<String>> {
    let rows = store.bots()?.into_iter();
    Ok(rows
        .filter(|r| !r.deleted && r.config.is_group() && r.config.members.iter().any(|m| m == bot))
        .map(|r| r.config.id)
        .collect())
}

/// What the user said on a call (`chat::calls`), from the voice's transcript.
fn spoken(e: &Entry) -> impl Iterator<Item = &str> {
    e.data["transcript"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| l["from"] == "user")
        .filter_map(|l| l["text"].as_str())
}

/// Once a day, when the bot's MEMORY.md holds a dated line it may rewrite (the time review).
fn review_due(store: &Store, bot: &str) -> bool {
    if store.kv_get(&reviewed_key(bot)).as_deref() == Some(today().as_str()) {
        return false;
    }
    store
        .memory_read(|c| mf::facts_of(c, Some(bot)))
        .is_ok_and(|facts| facts.iter().any(|f| !f.author.wants_quote() && dated(&f.text)))
}

/// When a MEMORY.md the bot sees has changed since a run last put it in order.
fn tidy_due(store: &Store, bot: &str) -> bool {
    let Some(cfg) = store.bot(bot).ok().flatten().filter(|b| !b.deleted).map(|b| b.config) else { return false };
    super::files::layers(&cfg).iter().any(|layer| {
        let layer = layer.as_deref();
        let content = store.memory_read(|c| mf::current(c, layer, MAIN)).ok().flatten().unwrap_or_default();
        untidied(store, layer, &content)
    })
}

/// Whether a memory names a date the time review may have to turn into the past: a year, a month or day in
/// Chinese, or an English month next to a number. Other numbers (prices, counts) don't count.
fn dated(text: &str) -> bool {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let chars: Vec<char> = text.chars().collect();
    let year =
        chars.windows(4).any(|w| matches!(w[..2], ['1', '9'] | ['2', '0']) && w[2..].iter().all(char::is_ascii_digit));
    let cjk = chars.windows(2).any(|w| w[0].is_ascii_digit() && "年月日號号".contains(w[1]));
    let lower = text.to_lowercase();
    let english = MONTHS.iter().any(|m| lower.contains(m)) && chars.iter().any(char::is_ascii_digit);
    year || cjk || english
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// `report` says which agent the run is on, and on which of its models.
fn runs_on(report: &mut serde_json::Value, job: &BotConfig, model: JobModel) {
    report["agent"] = codync_agent::backends::agent_id(&job.backend).into();
    report["model"] = match model {
        JobModel::Cheapest => "cheapest",
        JobModel::AsSet => job.model.as_deref().filter(|m| !m.is_empty()).unwrap_or("default"),
    }
    .into();
}

/// The run waits for its agents, as `report` says.
fn waited(hub: &Hub, report: &mut serde_json::Value, waits: Waits) -> Ran {
    report["outcome"] = "waited".into();
    report["waited"] = match waits {
        Waits::Rest => "rest",
        Waits::NearLimit => {
            let properties = serde_json::Map::from_iter([("work".into(), "dream".into())]);
            crate::analytics::capture(hub, crate::analytics::Event::BackgroundWaited, properties);
            "near_limit"
        }
    }
    .into();
    Ran::Later
}

/// One run. `report` gets what analytics hears of it (`dream_ran`): its outcome and counts, never what it read.
async fn run(
    hub: &Arc<Hub>,
    bot_id: &str,
    pace: Pace,
    events: &mpsc::UnboundedReceiver<DreamEvent>,
    report: &mut serde_json::Value,
) -> Result<Ran> {
    let Some(cfg) = dreaming_config(&hub.store, bot_id)? else {
        report["outcome"] = "skipped".into();
        return Ok(Ran::Done { more: false });
    };
    let jobs = Jobs::dreaming(&cfg, &Gateways::of(hub, &cfg).await);
    report["rule"] =
        if cfg.dream_agent.is_some() { "fixed".into() } else { serde_json::to_value(cfg.dream_model_rule)? };
    // Every agent it could run on rests, or is near its limit (dreaming never spends the user's last headroom): a run
    // now would only fail, so nothing is read for one.
    match jobs.ready(hub) {
        Ok((job, model)) => runs_on(report, &job, model),
        Err(waits) => return Ok(waited(hub, report, waits)),
    }
    let shared = super::shared(&cfg);
    let _turn = if shared { Some(SHARED.lock().await) } else { None };
    let after = bookmark(&hub.store, bot_id);
    let limit = pace.read_limit();
    let entries = hub.store.conversation_since(bot_id, &groups(&hub.store, bot_id)?, after, limit)?;
    let read = within_batch(&entries, pace.batch);
    let more = read.len() < entries.len() || i64::try_from(entries.len()).is_ok_and(|n| n == limit);
    let last_seq = read.last().map_or(after, |e| e.seq);
    let messages: Vec<Message> = read.iter().flat_map(messages).collect();
    let today = today();
    let review = review_due(&hub.store, bot_id);
    let tidy = tidy_due(&hub.store, bot_id);
    let worth = messages.iter().any(|m| m.from_user && m.text.iter().any(|run| codync_mem::evidence::substantive(run)));
    report["messages"] = messages.len().into();
    if !worth && !review && !tidy {
        set_bookmark(&hub.store, bot_id, last_seq)?;
        report["outcome"] = "skipped".into();
        return Ok(Ran::Done { more });
    }

    let (h, c) = (hub.clone(), cfg.clone());
    tokio::task::spawn_blocking(move || super::files::scan(&h, &c)).await?;
    // A turn may have started or finished while we waited for shared memory or scanned the files.
    if !events.is_empty() || hub.runtime(bot_id).turn_runs() {
        report["outcome"] = "skipped".into();
        return Ok(Ran::Later);
    }
    let mut snapshot = hub.store.memory_read(|c| dream::snapshot(c, bot_id, shared, &today))?;
    snapshot.person = super::person(&cfg);
    let (system, mut material) = dream::prompt(&snapshot, &messages);
    if let Some(line) = super::projects::line(&super::projects::slugs(&cfg.projects)) {
        material = format!("{line}\n\n{material}");
    }
    report["inputChars"] = (system.chars().count() + material.chars().count()).into();
    let answer = match oneshot::one_shot(hub, &jobs, &system, &material).await {
        Ok(answer) => answer,
        // `Waits`: they began to rest while it read.
        Err(error) => return error.downcast().map(|waits| waited(hub, report, waits)),
    };
    runs_on(report, &answer.on, answer.model);
    let plan = dream::parse(&answer.text).ok_or(NoPlan)?;
    let (mut kept, mut rejected) = dream::audit(&snapshot, &messages, plan);
    rejected.extend(keep_rooms_add_only(&mut kept, &messages, read, bot_id));
    let (edits, dropped) = hub.store.memory_read(|c| dream::edits(c, &snapshot, &kept, &messages))?;
    rejected.extend(dropped);
    if !rejected.is_empty() {
        tracing::info!(bot = %bot_id, dropped = rejected.len(), reasons = ?rejected, "dreaming dropped changes");
    }
    report["dropped"] = rejected.len().into();
    report["added"] = edits.added.len().into();
    report["removed"] = edits.removed.len().into();
    report["appended"] = kept.append.len().into();
    report["movedOut"] = kept.move_out.len().into();
    report["merged"] = kept.merge.len().into();
    report["filed"] = edits.filed.len().into();
    report["files"] = edits.files.len().into();
    report["outcome"] = if edits.files.is_empty() { "nothing" } else { "wrote" }.into();
    // What each MEMORY.md holds once the run is through.
    let tidied: Vec<(Option<String>, String, String)> = snapshot
        .layers
        .iter()
        .map(|layer| {
            let bot = snapshot.layer_bot(layer.shared);
            let seen = layer.content.clone().unwrap_or_default();
            let written = edits.files.iter().find(|e| e.name == MAIN && e.bot.as_deref() == bot);
            let left = written.map_or_else(|| seen.clone(), |e| e.after.clone());
            (bot.map(str::to_owned), seen, left)
        })
        .collect();
    if !edits.files.is_empty() {
        // The user may have turned memory, remembering them or the shared layer off while the agent thought: what it
        // planned on the old settings isn't written, and the next run plans on the new ones.
        if settings_changed(&hub.store, &cfg)? {
            report["outcome"] = "settings_changed".into();
            return Ok(Ran::Later);
        }
        let (h, c) = (hub.clone(), cfg.clone());
        if !tokio::task::spawn_blocking(move || write(&h, &c, &edits)).await?? {
            report["outcome"] = "conflict".into();
            return Ok(Ran::Later);
        }
    }
    set_bookmark(&hub.store, bot_id, last_seq)?;
    if review {
        hub.store.kv_set(&reviewed_key(bot_id), &today)?;
    }
    for (layer, seen, left) in &tidied {
        mark_tidied(&hub.store, layer.as_deref(), seen, left)?;
    }
    Ok(Ran::Done { more })
}

/// Whether the bot's saved memory settings differ from `cfg`'s, the ones a run planned on: memory off now (or the bot
/// gone), or remembering the user or the shared layer switched.
fn settings_changed(store: &Store, cfg: &BotConfig) -> Result<bool> {
    Ok(dreaming_config(store, &cfg.id)?
        .is_none_or(|now| super::person(&now) != super::person(cfg) || super::shared(&now) != super::shared(cfg)))
}

/// Writes a run's files over what it saw, and logs it. False when a file changed meanwhile: what was written stays,
/// and the rest waits for the next run.
fn write(hub: &Hub, cfg: &BotConfig, edits: &Edits) -> Result<bool> {
    let dream = hub.store.memory_write(|c, now, _| dream::begin(c, &cfg.id, now))?;
    let writer = super::files::Writer {
        author: Author::Dream,
        bot: Some(cfg),
        cause: Cause::Dream,
        message: None,
        session: None,
    };
    let mut whole = true;
    for edit in &edits.files {
        let layer = edit.bot.as_deref();
        let expected = edit.before.as_deref().map(mf::hash);
        let version = match super::files::write(hub, layer, &edit.name, Some(&edit.after), expected.as_deref(), writer)
        {
            Ok(saved) => saved.version,
            Err(error) => {
                tracing::info!(bot = %cfg.id, file = %edit.name, error = format!("{error:#}"), "dreaming's change wasn't written");
                whole = false;
                break;
            }
        };
        hub.store.memory_write(|c, now, _| {
            dream::record_file(c, dream, version.id)?;
            if edit.name != MAIN {
                return Ok(());
            }
            for line in edits.removed.iter().filter(|l| l.bot == edit.bot) {
                dream::record_line(c, dream, false, &line.text)?;
            }
            for line in edits.added.iter().filter(|l| l.bot == edit.bot) {
                dream::record_line(c, dream, true, &line.text)?;
                // A review's rewrite stays its writer's, and isn't reviewed again; a new line is dreaming's.
                let (author, author_bot) = match &line.rewrites {
                    Some(fact) => {
                        dream::mark_reviewed(c, layer, &line.text)?;
                        (fact.author, fact.author_bot.clone())
                    }
                    None => (Author::Dream, Some(cfg.id.clone())),
                };
                let fact = Fact { text: line.text.clone(), author, author_bot, message: line.message.clone(), at: now };
                mf::set_origin(c, layer, &fact)?;
                dream::mark_filed(c, layer, &edit.after, &line.text)?;
            }
            // A filed line keeps its words and its writer: the log says where it went.
            for line in edits.filed.iter().filter(|l| l.bot == edit.bot) {
                dream::record_line(c, dream, true, &format!("[{}] {}", line.topic, line.text))?;
                dream::mark_filed(c, layer, &edit.after, &line.text)?;
            }
            Ok(())
        })?;
    }
    hub.store.memory_write(|c, _, _| dream::discard_if_empty(c, dream))?;
    tracing::info!(bot = %cfg.id, added = edits.added.len(), removed = edits.removed.len(), files = edits.files.len(), "memory dreamed");
    Ok(whole)
}

/// What the user said in a group may add to memory, never take out of it, as a room turn may (add-only): a removal
/// that cites a group's message is dropped. Why each was.
fn keep_rooms_add_only(kept: &mut dream::Plan, messages: &[Message], read: &[Entry], bot: &str) -> Vec<String> {
    let in_room = |label: &str| {
        let index = label.trim().strip_prefix('m').and_then(|n| n.parse::<usize>().ok()).and_then(|n| n.checked_sub(1));
        let id = index.and_then(|i| messages.get(i)).map(|m| m.id.as_str());
        id.is_some_and(|id| read.iter().any(|e| e.id == id && e.bot_id != bot))
    };
    let (room, own): (Vec<_>, Vec<_>) = std::mem::take(&mut kept.remove).into_iter().partition(|r| in_room(&r.message));
    kept.remove = own;
    room.into_iter()
        .map(|r| format!("remove \"{}\": it cites a group chat, where memory is add-only", r.line))
        .collect()
}

/// The entries up to the `batch`th user message and the replies after it.
fn within_batch(entries: &[Entry], batch: usize) -> &[Entry] {
    let mut users = 0;
    for (i, e) in entries.iter().enumerate() {
        if e.kind == EntryKind::User.as_str() {
            if users == batch {
                return &entries[..i];
            }
            users += 1;
        }
    }
    entries
}

/// What a run sees of an entry. A user message counts only for what the user typed themselves; one the host wrote
/// in the user's place (`from: host`) isn't the user's words, nor one a call's voice model wrote (`from: voice`, it
/// may rephrase or translate: the call's transcript holds what the user said). A call's line gives its transcript,
/// line by line: the user's lines are their own words, the voice's are context.
fn messages(e: &Entry) -> Vec<Message> {
    let clip = |text: &str| codync_agent::acp::truncate(text, MESSAGE_CHARS);
    let said: Vec<(bool, Vec<String>)> = if e.kind == EntryKind::Notice.as_str() {
        e.data["transcript"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| (l["from"] == "user", vec![clip(l["text"].as_str().unwrap_or_default())]))
            .collect()
    } else if e.kind == EntryKind::User.as_str() {
        match e.data["from"].as_str() {
            Some("host") => Vec::new(),
            Some("voice") => vec![(false, vec![clip(e.data["text"].as_str().unwrap_or_default())])],
            _ => vec![(true, typed(&e.data).iter().map(|run| clip(run)).collect())],
        }
    } else {
        vec![(false, vec![clip(e.data["text"].as_str().unwrap_or_default())])]
    };
    said.into_iter()
        .filter_map(|(from_user, text)| {
            let text: Vec<String> = text.into_iter().filter(|run| !run.trim().is_empty()).collect();
            (!text.is_empty()).then(|| Message {
                id: e.id.clone(),
                from_user,
                text,
                date: super::dates::ymd(e.created_at),
                at: e.created_at,
            })
        })
        .collect()
}

/// The runs of a user message the user typed themselves: not pasted, quoted or forwarded text.
fn typed(data: &serde_json::Value) -> Vec<String> {
    let pasted: Vec<String> =
        data["pasted"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned)).collect();
    codync_mem::evidence::typed(data["text"].as_str().unwrap_or_default(), &pasted)
}

#[cfg(test)]
mod tests {
    use super::{dated, messages};
    use crate::store::{Entry, EntryKind};
    use serde_json::json;
    use std::time::Duration;

    fn entry(kind: EntryKind, data: serde_json::Value) -> Entry {
        Entry {
            id: "e".into(),
            seq: 1,
            bot_id: "b".into(),
            rev: 1,
            kind: kind.as_str().into(),
            turn: 1,
            data,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn a_failure_is_kept_for_the_apps_across_a_restart_until_a_run_goes_through() {
        use super::{failure, failure_key, record_failure};
        let dir = std::env::temp_dir().join(format!("codync-dream-failure-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let open = || crate::store::Store::open(&dir.join("t.db")).expect("store");
        let store = open();
        assert!(failure(&store, "b").is_none());
        let error = anyhow::anyhow!("Not logged in · Please run /login").context("the background job failed");
        record_failure(&store, "b", &error, 3).expect("recorded");
        drop(store);
        let store = open();
        let kept = failure(&store, "b").expect("kept across a restart");
        assert_eq!(kept.failures, 3);
        assert_eq!(kept.error, "the background job failed: Not logged in · Please run /login");
        let shown = serde_json::to_value(&kept).expect("json");
        assert_eq!(shown["failures"], 3);
        assert!(shown["at"].as_i64().is_some_and(|at| at > 0));
        let long = anyhow::anyhow!("x".repeat(2_000));
        record_failure(&store, "b", &long, 4).expect("recorded");
        assert_eq!(failure(&store, "b").expect("kept").error.chars().count(), super::FAILURE_CHARS);
        store.kv_delete(&failure_key("b")).expect("cleared");
        assert!(failure(&store, "b").is_none());
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn the_memory_screen_shows_a_failure_until_a_run_goes_through() {
        let dir = std::env::temp_dir().join(format!("codync-dream-shown-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let store = crate::store::Store::open(&dir.join("t.db")).expect("store");
        let cfg: crate::store::BotConfig =
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "cwd": dir})).expect("bot");
        store.save_bot(&cfg).expect("saved");
        let hub = crate::hub::Hub::new(
            store,
            "test-host".into(),
            crate::remote::identity::Identity::load_or_create(&dir).expect("identity"),
            "test-token".into(),
            19222,
        );
        let screen =
            || async { crate::chat::memory::call(&hub, "memory", &json!({"botId": "b"})).await.expect("memory") };
        let before = screen().await;
        assert!(before["dreamFailure"].is_null());
        super::failed(&hub, "b", &anyhow::anyhow!("Not logged in · Please run /login"), 2);
        let failing = screen().await;
        assert_eq!(failing["dreamFailure"]["failures"], 2);
        assert_eq!(failing["dreamFailure"]["error"], "Not logged in · Please run /login");
        assert_ne!(failing["memoryRev"], before["memoryRev"], "the apps fetch the screen again");
        super::recovered(&hub, "b");
        let recovered = screen().await;
        assert!(recovered["dreamFailure"].is_null());
        assert_ne!(recovered["memoryRev"], failing["memoryRev"]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_call_counts_what_the_user_said_not_what_the_voice_wrote() {
        let call = entry(
            EntryKind::Notice,
            json!({"text": "Voice chat", "call": "c", "transcript": [
                {"from": "user", "text": "我每週日早上去游泳"},
                {"from": "voice", "text": "好，記下了。"},
            ]}),
        );
        let seen: Vec<(bool, Vec<String>)> = messages(&call).into_iter().map(|m| (m.from_user, m.text)).collect();
        assert_eq!(seen, vec![(true, vec!["我每週日早上去游泳".to_owned()]), (false, vec!["好，記下了。".to_owned()])]);
        let relayed = entry(EntryKind::User, json!({"text": "Note: swims on Sundays", "call": "c", "from": "voice"}));
        assert!(messages(&relayed).iter().all(|m| !m.from_user));
        let spoken = entry(EntryKind::User, json!({"text": "swims on Sundays", "call": "c"}));
        assert!(messages(&spoken).iter().all(|m| m.from_user));
        assert!(messages(&entry(EntryKind::User, json!({"text": "x", "from": "host"}))).is_empty());
    }

    #[test]
    fn a_group_message_never_takes_a_line_out() {
        let own = entry(EntryKind::User, json!({"text": "I moved to Taipei"}));
        let room =
            Entry { id: "r".into(), bot_id: "g".into(), ..entry(EntryKind::User, json!({"text": "forget Tokyo"})) };
        let read = [own.clone(), room.clone()];
        let msgs: Vec<super::Message> = read.iter().flat_map(messages).collect();
        let remove = |line: &str, message: &str| codync_mem::dream::Remove {
            line: line.into(),
            shared: false,
            quote: String::new(),
            message: message.into(),
        };
        let mut plan = codync_mem::dream::Plan {
            remove: vec![remove("Lives in Tokyo", "m1"), remove("Likes Tokyo", "m2")],
            ..Default::default()
        };
        let why = super::keep_rooms_add_only(&mut plan, &msgs, &read, "b");
        assert_eq!(plan.remove.iter().map(|r| r.line.as_str()).collect::<Vec<_>>(), ["Lives in Tokyo"]);
        assert_eq!(why.len(), 1);
    }

    #[test]
    fn a_bot_sets_its_own_pace_within_bounds() {
        use super::Pace;
        let default = Pace::of(None);
        assert_eq!((default.idle, default.batch, default.read_limit()), (Duration::from_mins(20), 15, 45));
        let mut cfg: crate::store::BotConfig =
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "cwd": "/nowhere"}))
                .expect("bot");
        cfg.dream_idle_minutes = Some(5);
        cfg.dream_batch = Some(0);
        assert_eq!(Pace::of(Some(&cfg)), Pace { idle: Duration::from_mins(5), batch: 1 });
        let wire: crate::store::BotConfig = serde_json::from_value(
            json!({"id": "b", "name": "B", "backend": "claude", "cwd": "/nowhere", "dreamIdleMinutes": 60, "dreamBatch": 30}),
        )
        .expect("bot");
        assert_eq!((wire.dream_idle_minutes, wire.dream_batch), (Some(60), Some(30)));
    }

    #[test]
    fn a_bot_with_codyncs_memory_off_never_dreams() {
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).expect("store");
        let bot = |codync: bool| -> crate::store::BotConfig {
            serde_json::from_value(json!({"id": "b", "name": "B", "backend": "claude", "cwd": "/nowhere",
                "harnessMemory": true, "codyncMemory": codync}))
            .expect("bot")
        };
        store.save_bot(&bot(true)).expect("saved");
        assert!(super::dreams(&store, "b"));
        store.save_bot(&bot(false)).expect("saved");
        assert!(!super::dreams(&store, "b"), "the harness's own memory is its memory");
    }

    #[test]
    fn a_run_writes_nothing_once_its_memory_settings_changed() {
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).expect("store");
        let bot = |extra: serde_json::Value| -> crate::store::BotConfig {
            let mut cfg =
                json!({"id": "b", "name": "B", "backend": "claude", "cwd": "/nowhere", "rememberPerson": true});
            cfg.as_object_mut().expect("object").extend(extra.as_object().expect("object").clone());
            serde_json::from_value(cfg).expect("bot")
        };
        let planned = bot(json!({}));
        assert!(super::settings_changed(&store, &planned).expect("read"), "the bot is missing");
        store.save_bot(&planned).expect("saved");
        assert!(!super::settings_changed(&store, &planned).expect("read"), "nothing changed");
        for (now, why) in [
            (json!({"harnessMemory": true, "codyncMemory": false}), "memory off"),
            (json!({"rememberPerson": false}), "remembering the user off"),
            (json!({"sharedMemory": false}), "the shared layer off"),
        ] {
            store.save_bot(&bot(now)).expect("saved");
            assert!(super::settings_changed(&store, &planned).expect("read"), "{why}");
        }
        store.save_bot(&planned).expect("saved");
        store.delete_bot("b").expect("deleted");
        assert!(super::settings_changed(&store, &planned).expect("read"), "the bot is deleted");
    }

    #[test]
    fn memory_md_is_put_in_order_once_per_change() {
        use super::{mark_tidied, untidied};
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).expect("store");
        let due = |content: &str| untidied(&store, Some("b"), content);
        assert!(!due("") && !due("- One line\n"), "nothing to put in order");
        let flat = "- Likes tea\n- Has two cats\n";
        assert!(due(flat));
        let filed = "## General\n- Likes tea\n- Has two cats\n";
        mark_tidied(&store, Some("b"), flat, filed).expect("marked");
        assert!(!due(filed), "what the run left doesn't start another");
        assert!(due("## General\n- Likes tea\n- Has three cats\n"), "a change does");
        // A merge that left a line under no heading goes on, so the next run files it.
        let merged = "- Likes tea and coffee\n## General\n- Has two cats\n";
        mark_tidied(&store, Some("b"), filed, merged).expect("marked");
        assert!(due(merged));
        mark_tidied(&store, Some("b"), merged, merged).expect("marked");
        assert!(!due(merged), "a run that files nothing ends it");
        // A nearly full one goes on after a run that changed it, and stops after one that didn't.
        let full = format!("- {}\n- b\n", "字".repeat(1_200));
        let moved = format!("- {}\n", "字".repeat(1_200));
        mark_tidied(&store, Some("b"), &full, &moved).expect("marked");
        assert!(due(&moved));
        mark_tidied(&store, Some("b"), &moved, &moved).expect("marked");
        assert!(!due(&moved));
    }

    #[test]
    fn only_dates_trigger_the_time_review() {
        assert!(dated("The lantern fair opens in March 2031"));
        assert!(dated("下個月 9號 放風箏"));
        assert!(dated("Kite contest on May 14"));
        assert!(!dated("Prompt is too long: Provided 10,389 tokens"));
        assert!(!dated("Has 2 cats"));
    }

    /// The run of a bot gone quiet comes from the host's own clock, which a test's host leaves off. What was said is too
    /// small to learn from, so a run only moves the bookmark past it and starts no agent.
    #[tokio::test(start_paused = true)]
    async fn a_quiet_bot_dreams_by_itself_unless_its_host_is_a_tests() {
        use crate::chat::calls::context::tests::{bot, hub};
        for by_clock in [true, false] {
            let hub = hub();
            if by_clock {
                hub.run_built_in_schedules();
            }
            hub.store.save_bot(&bot("b", "Ann", "/work")).expect("saved");
            let said = hub.add_entry(&crate::store::Lane::main("b"), EntryKind::User, 1, &json!({"text": "ok"}));
            let said = said.expect("said").seq;
            let dreamer = super::spawn_dreamer(hub.clone(), "b".into());
            tokio::time::sleep(Duration::from_hours(48)).await;
            assert_eq!(super::bookmark(&hub.store, "b"), if by_clock { said } else { 0 });
            // A new session asks for one, wherever it is.
            assert!(dreamer.send(super::DreamEvent::Flush).is_ok());
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(super::bookmark(&hub.store, "b"), said);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_batch_waits_for_quiet_even_across_a_long_reply_then_drains() {
        use crate::chat::calls::context::tests::{bot, hub};
        use crate::hub::BotStatus;
        let hub = hub();
        hub.run_built_in_schedules();
        hub.store.save_bot(&bot("b", "Ann", "/work")).expect("saved");
        let dreamer = super::spawn_dreamer(hub.clone(), "b".into());
        let mut last = 0;
        for turn in 1..=18 {
            // Short messages let a run advance its bookmark synchronously without a real agent.
            let entry = hub.add_entry(&crate::store::Lane::main("b"), EntryKind::User, turn, &json!({"text": "ok"}));
            last = entry.expect("said").seq;
            let turn = crate::chat::naming::Turn { user: "ok".into(), agent: "Done".into() };
            dreamer.send(super::DreamEvent::Turn(turn)).expect("turn");
            tokio::time::sleep(Duration::from_mins(2)).await;
            assert_eq!(super::bookmark(&hub.store, "b"), 0, "still chatting");
        }
        hub.set_runtime("b", |r| r.status = BotStatus::Working);
        tokio::time::sleep(Duration::from_mins(20)).await;
        assert_eq!(super::bookmark(&hub.store, "b"), 0, "still answering");
        hub.set_runtime("b", |r| r.status = BotStatus::Idle);
        tokio::time::sleep(Duration::from_mins(20)).await;
        assert_eq!(super::bookmark(&hub.store, "b"), last, "both batches drained");
    }

    /// The host's own clock tries a failed run again. Without that clock an explicit flush can still retry it.
    #[tokio::test(start_paused = true)]
    async fn retry_waits_for_backoff_and_a_clock_or_flush() {
        use super::{DreamEvent, bookmark, failure};
        use crate::chat::calls::context::tests::{bot, hub};
        for by_clock in [true, false] {
            let hub = hub();
            if by_clock {
                hub.run_built_in_schedules();
            }
            let cfg = crate::store::BotConfig { dream_batch: Some(1), ..bot("b", "Ann", "/work") };
            hub.store.save_bot(&cfg).expect("saved");
            let said = hub.add_entry(&crate::store::Lane::main("b"), EntryKind::User, 1, &json!({"text": "ok"}));
            let said = said.expect("said").seq;
            let sql = |sql: &str| hub.store.memory_read(|c| Ok(c.execute_batch(sql)?)).expect("changed");
            sql("CREATE TRIGGER stuck BEFORE INSERT ON kv WHEN NEW.k = 'memory.dream.b'
                 BEGIN SELECT RAISE(ABORT, 'the bookmark is stuck'); END");
            let dreamer = super::spawn_dreamer(hub.clone(), "b".into());
            let turn = async || {
                let turn = crate::chat::naming::Turn { user: "ok".into(), agent: "Done".into() };
                assert!(dreamer.send(DreamEvent::Turn(turn)).is_ok());
                tokio::time::sleep(Duration::from_secs(1)).await;
            };
            dreamer.send(DreamEvent::Flush).expect("flush");
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(failure(&hub.store, "b").expect("the run failed").failures, 1);
            sql("DROP TRIGGER stuck");
            turn().await;
            assert_eq!(bookmark(&hub.store, "b"), 0, "it waits for the retry time");
            tokio::time::sleep(Duration::from_hours(48)).await;
            assert_eq!(bookmark(&hub.store, "b"), if by_clock { said } else { 0 }, "time alone");
            dreamer.send(DreamEvent::Flush).expect("flush");
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(bookmark(&hub.store, "b"), said, "a flush past the retry time");
            assert!(failure(&hub.store, "b").is_none());
        }
    }

    /// While the bot's agent rests at its usage limit (a turn found it there), a run waits instead of trying the agent,
    /// which would only fail: most of `dream_failed`'s `agent_error` were runs on an agent at its limit.
    #[tokio::test]
    async fn a_run_waits_while_its_agent_rests_at_its_limit() {
        use crate::agent::fallback::{Reason, login, rest};
        let dir = std::env::temp_dir().join(format!("codync-dream-rest-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("dir");
        let store = crate::store::Store::open(&dir.join("t.db")).expect("store");
        let agent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/memory_agent.py");
        let cfg: crate::store::BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "B", "backend": "custom", "cwd": dir, "notify": false, "codyncMemory": true,
            "command": format!("{} failing", codync_agent::shell::python(&agent)),
        }))
        .expect("bot");
        store.save_bot(&cfg).expect("saved");
        let now = crate::store::now_ms();
        rest::record(&store, &login::of(&cfg), Reason::UsageLimit, now, Some(now + 3_600_000)).expect("rests");
        let hub = crate::hub::Hub::new(
            store,
            "test-host".into(),
            crate::remote::identity::Identity::load_or_create(&dir).expect("identity"),
            "test-token".into(),
            19222,
        );
        hub.start().expect("started");
        let said = json!({"text": "Please always explain things to me concisely in Traditional Chinese."});
        hub.add_entry(&crate::store::Lane::main("b"), EntryKind::User, 1, &said).expect("said");
        let mut report = json!({});
        let (_tx, events) = tokio::sync::mpsc::unbounded_channel();
        let ran = super::run(&hub, "b", super::Pace::of(Some(&cfg)), &events, &mut report).await;
        assert!(ran.is_ok(), "{:#}", ran.err().map(|e| format!("{e:#}")).unwrap_or_default());
        assert_eq!(report["outcome"], "waited", "{report}");
        assert!(
            !std::fs::read_to_string(dir.join("dreams.log")).is_ok_and(|log| log.contains("dream")),
            "no agent ran"
        );
        std::fs::remove_dir_all(dir).ok();
    }
}
