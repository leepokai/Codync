//! Subscription usage: which agents' plan limits this computer reads, when, and what the apps get.
//!
//! Each agent's reader is in the agent crate (`codync_agent::usage`): its CLI's own report, its server's account API,
//! or its files here (Cursor's saved login reads Cursor's own service, the only provider request). The host adds
//! Claude's status line and the ACP rate-limit event ([`claude`]), chooses which agents are read and shown
//! ([`services`]), lands each reading on its login, and reports failures ([`reading`]).

mod claude;
mod reading;
mod ring;
mod services;

pub use claude::{ingest_claude_rate_limit, ingest_statusline};
pub use codync_agent::usage::Window;
pub use ring::{Level, Ring};
pub use services::{bots_changed, login_profiles_changed, set_order, set_shown};

use crate::LockExt;
use crate::hub::Hub;
use codync_agent::usage::{self, Outcome};
use futures::future::BoxFuture;
use futures::stream::{FuturesUnordered, StreamExt};
use serde::Serialize;
use services::ProfileRead;
use services::{Reader, Service};
use std::sync::Arc;
use std::time::Duration;

const POLL_EVERY: Duration = Duration::from_mins(5);
/// How long a forced refresh holds up whoever asked. A slower reader lands through `usage` events.
const REFRESH_WAIT: Duration = Duration::from_mins(1);
/// While the agent's checks fail (offline, the API unreachable), a reading older than this says nothing about now.
/// Checks that succeed keep their reading however old: a reader that reads seldom (Copilot's, every 30 minutes)
/// or only on a turn (Claude's status line) still knows, and a window that reset since no longer counts.
const STALE_AFTER_MS: i64 = 30 * 60 * 1000;

/// Whether `cfg`'s background work (dreaming, the lead's check-ins, the watchdog waking it for its threads) waits:
/// only when the bot has that brake on (`limits.backgroundNearLimit`, off by default) and its plan is past the
/// brake's percent ([`above`]).
pub fn background_waits(hub: &Hub, cfg: &crate::store::BotConfig) -> bool {
    cfg.limits.cap(crate::store::LimitKey::BackgroundNearLimit).is_some_and(|at| above(hub, cfg, f64::from(at)))
}

/// Usage of the plan `cfg`'s agent runs on (its login profile's, or the default login's) above `percent` in any
/// window. A note (today's tokens, a dollar balance) is not a plan window. Not knowing is not near: no reading, one
/// older than [`STALE_AFTER_MS`] while checks fail, or a window that has reset since.
pub fn above(hub: &Hub, cfg: &crate::store::BotConfig, percent: f64) -> bool {
    let profile = crate::agent::login_profiles::of_bot(&hub.store, &cfg.backend, cfg);
    let model = cfg.model.as_deref().unwrap_or_default();
    let usage = hub.usage.locked();
    let plan = usage.plan_for(&cfg.backend, profile, model);
    plan.is_some_and(|(windows, checked)| over(&windows, checked, percent, crate::store::now_ms()))
}

/// The windows of `backend`'s plan that hold back `model`: a model's own weekly window (Claude's `seven_day_opus`,
/// `seven_day_sonnet`, `seven_day_fable`) only for that model, so a full Opus week doesn't slow a bot on Sonnet; on
/// Antigravity only the limits of the model's own family ([`antigravity_holds`]). A bot on its agent's default model
/// can't tell which one it runs on: not knowing is not near.
fn for_model(backend: &str, windows: &[Window], model: &str) -> Vec<Window> {
    let model = model.to_ascii_lowercase();
    let antigravity = codync_agent::backends::agent_id(backend) == "antigravity";
    let applies = |w: &&Window| {
        if antigravity {
            antigravity_holds(&w.id, &model)
        } else {
            w.id.strip_prefix("seven_day_").is_none_or(|family| model.contains(family))
        }
    };
    windows.iter().filter(applies).cloned().collect()
}

/// Whether Antigravity's limit `id` holds back `model` (lowercase): its Gemini limits (`five_hour`, `seven_day`) a
/// Gemini model, the one Claude and GPT models share (`claude_five_hour`, `claude_seven_day`) those, and a quota of its
/// own (`argon`, a model's label as its reader slugs it, `gemini_4__argon_`) the model it names, matched on letters and
/// digits alone since the model's id spells it otherwise (`gemini-4-argon`). Its default model (empty) is none of them.
fn antigravity_holds(id: &str, model: &str) -> bool {
    let bare = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    match id {
        "five_hour" | "seven_day" => model.contains("gemini"),
        "claude_five_hour" | "claude_seven_day" => model.contains("claude") || model.contains("gpt"),
        _ => {
            let (id, model) = (bare(id), bare(model));
            !id.is_empty() && model.contains(&id)
        }
    }
}

/// Whether `w` is a limit still running at `now`: not a note (today's tokens, a dollar balance), nor a window that has
/// reset since it was read. The usage guard and the header ring count only these.
fn running(w: &Window, now: i64) -> bool {
    w.text.is_none() && w.resets_at.is_none_or(|at| at > now)
}

fn over(windows: &[Window], checked: Checked, percent: f64, now: i64) -> bool {
    let stale = checked.updated_at == 0 || (checked.failed_at.is_some() && now - checked.updated_at >= STALE_AFTER_MS);
    !stale && windows.iter().filter(|w| running(w, now)).any(|w| w.percent > percent)
}

/// Everything the apps show about limits (wire shape of the `usage` event).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub providers: Vec<Provider>,
    /// The agents the user can choose among in the Usage screen.
    pub services: Vec<Service>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: &'static str,
    pub name: &'static str,
    /// The agent's ACP registry id, which its logo goes by. Without one, its `id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registry: Option<&'static str>,
    /// The default login's windows.
    pub windows: Vec<Window>,
    /// Where the numbers came from: `claude` (CLI), `statusline`, `agent`, `sessions`,
    /// or a short phrase for the other agents.
    pub source: &'static str,
    /// When the default login was last checked.
    #[serde(flatten)]
    pub checked: Checked,
    /// What the default login is called, while the agent has login profiles to tell it from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_login_profile: Option<String>,
    /// The agent's signed-in account login profiles, each with its own windows: none yet reads **No reading yet**.
    /// Which ones are listed is [`services::sync`]'s; a reading only fills a row that is there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub login_profiles: Vec<LoginReading>,
}

/// One login profile's plan windows.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LoginReading {
    pub id: String,
    pub name: String,
    pub windows: Vec<Window>,
    #[serde(flatten)]
    pub checked: Checked,
}

/// When a login was last checked: read at `updated_at`, or failing since `failed_at`, which leaves the windows from
/// the reading at `updated_at`.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    /// Zero until its first reading comes back.
    pub updated_at: i64,
    /// Cleared by the next reading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_at: Option<i64>,
    /// The reading at `updated_at` was a full one (a probe's), not only some windows (a status line's): a partial
    /// reading merged onto older windows says the windows it didn't bring are current when they may be stale.
    /// Never sent: the apps show when it was read, not how.
    #[serde(skip)]
    pub complete: bool,
}

impl Checked {
    fn now() -> Self {
        Self { updated_at: crate::store::now_ms(), failed_at: None, complete: true }
    }

    /// A check lands: a reading, or a failure ([`Reading::Unknown`]) marked at the first one since the last
    /// reading, so a check that keeps failing changes nothing and sends no event. A reading of only some windows
    /// (Claude's status line) on a login marked failed stands for the whole login: the windows it doesn't bring are
    /// from before the failure, out of date with nothing left to mark them, so they go.
    fn land(&mut self, reading: Reading) -> Reading {
        match reading {
            Reading::Unknown => {
                self.failed_at.get_or_insert_with(crate::store::now_ms);
                Reading::Unknown
            }
            // Some windows at a time: they land the same way (after a failure they stand for the whole login,
            // above), but the reading isn't a full one, however it lands.
            Reading::Some(new) if self.failed_at.is_some() => {
                *self = Self { updated_at: crate::store::now_ms(), failed_at: None, complete: false };
                Reading::All(new)
            }
            Reading::Some(new) => {
                self.updated_at = crate::store::now_ms();
                self.failed_at = None;
                self.complete = false;
                Reading::Some(new)
            }
            Reading::All(new) => {
                *self = Self::now();
                Reading::All(new)
            }
        }
    }

    /// Checked at least once, whether it read or failed.
    fn asked(self) -> bool {
        self.updated_at != 0 || self.failed_at.is_some()
    }
}

impl Usage {
    /// What the apps get: without the readings of the agents the user doesn't show.
    pub fn visible(&self) -> Self {
        let rank = |id: &str| self.services.iter().position(|service| service.id == id).unwrap_or(usize::MAX);
        let mut providers: Vec<Provider> =
            self.providers.iter().filter(|provider| !self.hidden(provider.id)).cloned().collect();
        providers.sort_by_key(|provider| rank(provider.id));
        Self { providers, services: self.services.clone() }
    }

    /// The windows of `backend`'s login: `profile`'s, or the default one's.
    pub fn windows(&self, backend: &str, profile: Option<&str>) -> Option<&[Window]> {
        self.reading(backend, profile).map(|(windows, _)| windows)
    }

    /// [`Self::windows`], with when they were read: since when its checks fail, if they do.
    pub fn reading(&self, backend: &str, profile: Option<&str>) -> Option<(&[Window], Checked)> {
        self.plan(backend, profile)
    }

    /// Whether the user turned agent `id`'s usage off: the apps get none of its readings.
    fn hidden(&self, id: &str) -> bool {
        self.services.iter().any(|service| service.id == id && !service.shown)
    }

    /// The windows of `backend`'s login `profile` that hold back `model` ([`for_model`]), with when they were read.
    fn plan_for(&self, backend: &str, profile: Option<&str>, model: &str) -> Option<(Vec<Window>, Checked)> {
        self.plan(backend, profile).map(|(windows, checked)| (for_model(backend, windows, model), checked))
    }

    /// [`Self::windows`], with when they were read.
    fn plan(&self, backend: &str, profile: Option<&str>) -> Option<(&[Window], Checked)> {
        let id = codync_agent::backends::agent_id(backend);
        let provider = self.providers.iter().find(|p| p.id == id)?;
        match profile {
            None => Some((&provider.windows, provider.checked)),
            Some(profile) => {
                provider.login_profiles.iter().find(|l| l.id == profile).map(|l| (l.windows.as_slice(), l.checked))
            }
        }
    }

    /// The login profiles `reader`'s agent lists (`rows`: id and name) and what its default login is called beside
    /// them. A row that stays keeps its reading; an agent with rows is listed before its first reading.
    fn list_login_profiles(&mut self, reader: &Reader, default: Option<String>, rows: Vec<(String, String)>) {
        if rows.is_empty() && !self.providers.iter().any(|p| p.id == reader.id) {
            return;
        }
        let provider = self.provider(reader, reader.source);
        let old = std::mem::take(&mut provider.login_profiles);
        let row = |(id, name): (String, String)| {
            let kept = old.iter().find(|row| row.id == id);
            let windows = kept.map(|row| row.windows.clone()).unwrap_or_default();
            LoginReading { id, name, windows, checked: kept.map(|row| row.checked).unwrap_or_default() }
        };
        provider.login_profiles = rows.into_iter().map(row).collect();
        provider.default_login_profile = default.filter(|_| !provider.login_profiles.is_empty());
        self.tidy();
    }

    /// `reader`'s agent, listed with nothing read yet when it wasn't there.
    fn provider(&mut self, reader: &Reader, source: &'static str) -> &mut Provider {
        let at = self.providers.iter().position(|p| p.id == reader.id).unwrap_or_else(|| {
            let unread =
                Provider { checked: Checked::default(), ..Provider::new(reader.id, reader.name(), source, Vec::new()) };
            self.providers.push(unread);
            self.providers.len() - 1
        });
        &mut self.providers[at]
    }

    /// An agent with no windows and no login profiles has nothing to show.
    fn tidy(&mut self) {
        self.providers.retain(|p| !p.windows.is_empty() || !p.login_profiles.is_empty());
        self.providers.sort_by_key(|p| p.id);
    }

    /// A reading of `reader`'s agent lands: on login profile `profile`'s row (dropped when the row is gone), or on
    /// the default login. A failed one ([`Reading::Unknown`]) keeps the windows and their time, and marks when it
    /// failed. An agent left with no windows and no rows is removed.
    fn land(&mut self, reader: &Reader, source: &'static str, profile: Option<&str>, reading: Reading) {
        let provider = self.provider(reader, source);
        match profile {
            // A probe doesn't mark windows another source wrote, which it can't read: Claude's rate-limit event or
            // status line, on a login whose `/usage` reports no plan limits.
            None if matches!(reading, Reading::Unknown) && provider.source != source => {}
            None => {
                provider.checked.land(reading).onto(&mut provider.windows);
                provider.source = source;
            }
            Some(profile) => {
                if let Some(row) = provider.login_profiles.iter_mut().find(|l| l.id == profile) {
                    row.checked.land(reading).onto(&mut row.windows);
                }
            }
        }
        self.tidy();
    }
}

#[cfg(test)]
impl Usage {
    /// `id`'s default login read `windows`, all it shows.
    pub fn land_for_test(&mut self, id: &str, windows: Vec<Window>) {
        tests::land(self, id, "claude", None, Reading::All(windows));
    }

    /// `id`'s default login read `windows` at `at`, all it shows: the reading's time is the test's, not the clock's.
    pub fn land_at_for_test(&mut self, id: &str, at: i64, windows: Vec<Window>) {
        tests::land(self, id, "claude", None, Reading::All(windows));
        if let Some(provider) = self.providers.iter_mut().find(|p| p.id == id) {
            provider.checked.updated_at = at;
        }
    }

    /// Login profile `profile` of `id` read `windows` at `at`, all it shows (the row is listed if it wasn't).
    pub fn land_profile_at_for_test(&mut self, id: &str, profile: &str, at: i64, windows: Vec<Window>) {
        let reader = services::reader(id).expect("a reader");
        self.list_login_profiles(reader, None, vec![(profile.to_owned(), "Profile".to_owned())]);
        tests::land(self, id, "claude", Some(profile), Reading::All(windows));
        if let Some(row) = self
            .providers
            .iter_mut()
            .find(|p| p.id == id)
            .and_then(|p| p.login_profiles.iter_mut().find(|l| l.id == profile))
        {
            row.checked.updated_at = at;
        }
    }
}

#[cfg(test)]
impl Hub {
    /// Claude Code's default login read `percent` of its 5-hour window used.
    pub fn claude_usage_for_test(&self, percent: f64) {
        let window = Window::new("five_hour", "5-hour", percent, None);
        self.update_usage(|u| u.land_for_test("claude", vec![window]));
    }
}

/// How a reading changes the windows a login already shows.
enum Reading {
    /// Some windows at a time, for Claude's status line and rate-limit events. The others stay.
    Some(Vec<Window>),
    /// A probe's full reading: windows it no longer reports are dropped.
    All(Vec<Window>),
    /// The probe couldn't tell: what's shown stays.
    Unknown,
}

impl Reading {
    fn onto(self, windows: &mut Vec<Window>) {
        match self {
            Self::Some(new) => {
                windows.retain(|w| !new.iter().any(|n| n.id == w.id));
                windows.extend(new);
            }
            Self::All(new) => *windows = new,
            Self::Unknown => {}
        }
        windows.sort_by(|a, b| a.id.cmp(&b.id));
    }
}

impl Provider {
    fn new(id: &'static str, name: &'static str, source: &'static str, windows: Vec<Window>) -> Self {
        Self {
            id,
            name,
            registry: services::registry(id),
            windows,
            source,
            checked: Checked::now(),
            default_login_profile: None,
            login_profiles: Vec::new(),
        }
    }
}

pub async fn poll(hub: Arc<Hub>) {
    loop {
        read_all(&hub, Asked::ByTimer).await;
        crate::chat::work::plan_ring::resend_moved(&hub, hub.usage.locked());
        // A usage limit's rest ends when the reading says it resets (one begun without a reset time guessed an hour),
        // or early, when the reading shows the limit was reset ahead of that time.
        let (retimed, ended_early) =
            crate::agent::fallback::rest::retime(&hub.store, &hub.usage.locked(), crate::store::now_ms());
        for login in &retimed {
            crate::agent::fallback::tell_bots(&hub, login);
        }
        for login in &ended_early {
            crate::analytics::rest_ended_early(
                &hub,
                crate::agent::fallback::login::backend_of(login),
                crate::agent::fallback::Reason::UsageLimit,
            );
        }
        let next = tokio::time::Instant::now() + POLL_EVERY;
        // An agent that just became wanted (a new bot's, one the user turned on) reads right away.
        while tokio::time::timeout_at(next, hub.usage_wake.notified()).await.is_ok() {
            read(&hub, readers(&hub, services::unread_readers).await, Asked::ByTimer).await;
        }
    }
}

/// A forced read for a caller that's waiting, which gets what has landed by [`REFRESH_WAIT`].
pub async fn refresh(hub: &Arc<Hub>) {
    let reading = tokio::spawn({
        let hub = hub.clone();
        async move { read_all(&hub, Asked::ByPerson).await }
    });
    // Past the wait the reading carries on by itself.
    if let Ok(Err(error)) = tokio::time::timeout(REFRESH_WAIT, reading).await {
        tracing::warn!(error = format!("{error:#}"), "a usage refresh failed");
    }
}

async fn read_all(hub: &Arc<Hub>, asked: Asked) {
    let wanted = |hub: &Hub| {
        services::sync(hub);
        services::wanted_readers(&hub.store)
    };
    read(hub, readers(hub, wanted).await, asked).await;
}

/// The readers `pick` names, away from the async workers: it goes to the database and the disk.
async fn readers(hub: &Arc<Hub>, pick: fn(&Hub) -> Vec<&'static Reader>) -> Vec<&'static Reader> {
    let hub = hub.clone();
    tokio::task::spawn_blocking(move || pick(&hub)).await.unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't list the agents to read");
        Vec::new()
    })
}

/// Each reading lands as it comes in: a slow agent doesn't hold back the others. A reader that can read a login
/// profile reads each one listed under its agent, beside the default login.
async fn read(hub: &Arc<Hub>, readers: Vec<&'static Reader>, asked: Asked) {
    if codync_agent::backends::agent_checks_off() {
        return;
    }
    let mut readings: FuturesUnordered<BoxFuture<'_, ()>> = FuturesUnordered::new();
    let default_logins = default_logins_read();
    for reader in readers {
        if default_logins {
            readings.push(Box::pin(async move {
                asked.open_vault(hub, reader.id, None).await;
                let outcome = (reader.read)(hub).await;
                let name = outcome.name();
                let reading = match outcome {
                    Outcome::Read(windows) => Reading::All(windows),
                    // Skipped while the agent is being read already, whose reading lands instead, or on purpose.
                    Outcome::Skipped => return,
                    Outcome::Failed if usage::busy(reader.id) => return,
                    Outcome::Failed => Reading::Unknown,
                };
                tracing::debug!(agent = reader.id, outcome = name, "usage reading ended");
                hub.update_usage(|usage| usage.land(reader, reader.source, None, reading));
            }));
        }
        for profile in listed_profiles(hub, reader) {
            readings.push(Box::pin(async move {
                let guard_key = usage::profile_key(reader.id, &profile);
                asked.open_vault(hub, reader.id, Some(&profile)).await;
                let Some(reading) = profile_reading(hub, reader, &profile, &guard_key).await else {
                    return;
                };
                hub.update_usage(|usage| usage.land(reader, reader.source, Some(&profile), reading));
            }));
        }
    }
    while readings.next().await.is_some() {}
}

/// Who a reading is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// The poll: it reads an agent with saved keys only once something else opened the vault, as opening it may ask to
    /// unlock the keychain.
    ByTimer,
    /// A person who opened or refreshed the Usage screen.
    ByPerson,
}

impl Asked {
    /// Opens the vault for an agent whose reading starts it on saved keys. One that stays shut is the reading's to fail
    /// on, and report.
    async fn open_vault(self, hub: &Arc<Hub>, agent: &str, profile: Option<&str>) {
        if self == Self::ByPerson
            && let Err(error) = crate::agent::auth::open_vault(hub, agent, profile).await
        {
            tracing::debug!(agent, error = format!("{error:#}"), "reading usage with the vault closed");
        }
    }
}

/// `CODYNC_DEFAULT_LOGIN_USAGE=off`, the e2e sandbox (`npm run dev -- --cdp`): the host never reads the plan of the
/// computer's own default logins, so a test's made-up reading (Claude's status line) is the only one and the result
/// doesn't depend on the machine's account. Login profiles are the host's own folders and are still read.
fn default_logins_read() -> bool {
    std::env::var("CODYNC_DEFAULT_LOGIN_USAGE").map_or(true, |value| value != "off")
}

/// One profile's reading, or `None` to land nothing: a check that found nothing while the same profile's reading
/// is still under way is that reading's to tell.
async fn profile_reading(hub: &Hub, reader: &Reader, profile: &str, guard_key: &str) -> Option<Reading> {
    profile_reading_with(hub, reader, profile, usage::busy, guard_key).await
}

async fn profile_reading_with<F: Fn(&str) -> bool>(
    hub: &Hub,
    reader: &Reader,
    profile: &str,
    busy: F,
    guard_key: &str,
) -> Option<Reading> {
    match read_profile(hub, reader, profile).await {
        Some(windows) => Some(Reading::All(windows)),
        None if busy(guard_key) => None,
        None => Some(Reading::Unknown),
    }
}

/// The login profiles listed under `reader`'s agent, when it can read one.
fn listed_profiles(hub: &Hub, reader: &Reader) -> Vec<String> {
    if reader.read_profile.is_none() {
        return Vec::new();
    }
    let usage = hub.usage.locked();
    let rows = usage.providers.iter().find(|p| p.id == reader.id).map(|p| p.login_profiles.as_slice());
    rows.unwrap_or_default().iter().map(|row| row.id.clone()).collect()
}

/// `profile`'s windows, read by its agent's own CLI pointed at the profile's folder, or by the agent started on
/// that profile. `None`: it couldn't tell.
async fn read_profile(hub: &Hub, reader: &Reader, profile: &str) -> Option<Vec<Window>> {
    use crate::agent::login_profiles;
    use anyhow::Context;
    let read = reader.read_profile?;
    let ready = || {
        // Held while the CLI runs, so the profile isn't removed under it.
        let running = login_profiles::hold(&hub.store, reader.id, Some(profile))?.context("another agent's profile")?;
        anyhow::Ok((running, login_profiles::env(&hub.store, reader.id, Some(profile))?.0))
    };
    match ready() {
        Ok((_running, env)) => match read {
            ProfileRead::Cli(read) => read(env).await,
            ProfileRead::App(read) => read(hub, profile, env).await,
        },
        Err(error) => {
            tracing::debug!(agent = reader.id, error = format!("{error:#}"), "couldn't read a login profile's usage");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::login_profiles;
    use serde_json::Value;

    fn reader(id: &str) -> &'static Reader {
        services::reader(id).expect("a reader")
    }

    /// Login profile ids are UUIDs: the profile's folder is named after its id.
    const BUSY: &str = "00000000-0000-0000-0000-0000000000b1";
    const FREE: &str = "00000000-0000-0000-0000-0000000000b2";
    const GOOD: &str = "00000000-0000-0000-0000-0000000000b3";
    const BAD: &str = "00000000-0000-0000-0000-0000000000b4";

    #[tokio::test]
    async fn a_busy_profile_reading_is_left_to_the_reader_in_flight() {
        use services::ProfileRead;
        static SAME_NAME: Reader = Reader {
            id: "antigravity",
            source: "antigravity",
            found_without_cli: None,
            read: |_| Box::pin(async { Outcome::Failed }),
            read_profile: Some(ProfileRead::App(|_hub, profile, _env| {
                let profile = profile.to_owned();
                Box::pin(async move { (profile == FREE).then(|| vec![Window::new("seven_day", "Weekly", 10.0, None)]) })
            })),
        };
        let hub = services::tests::hub();
        login_profiles::tests::insert(&hub.store, &[(BUSY, "antigravity"), (FREE, "antigravity")]);
        login_profiles::note_signed_in(&hub.store, BUSY, true);
        login_profiles::note_signed_in(&hub.store, FREE, true);
        set_shown(&hub, "antigravity", true).expect("the agent is wanted");
        services::sync(&hub);
        let busy_key = usage::profile_key("antigravity", BUSY);
        let free_key = usage::profile_key("antigravity", FREE);
        let busy = |key: &str| key == busy_key || usage::busy(key);
        assert!(profile_reading_with(&hub, &SAME_NAME, BUSY, &busy, &busy_key).await.is_none());
        assert!(matches!(
            profile_reading_with(&hub, &SAME_NAME, FREE, &busy, &free_key).await,
            Some(Reading::All(windows)) if windows == vec![Window::new("seven_day", "Weekly", 10.0, None)]
        ));
        let no_busy = |_: &str| false;
        assert!(matches!(
            profile_reading_with(&hub, &SAME_NAME, BUSY, no_busy, &busy_key).await,
            Some(Reading::Unknown)
        ));
    }

    #[tokio::test]
    async fn a_failed_profile_reading_does_not_hold_up_the_other_logins() {
        use services::ProfileRead;
        static MULTI: Reader = Reader {
            id: "antigravity",
            source: "antigravity",
            found_without_cli: None,
            read: |_| Box::pin(async { Outcome::Failed }),
            read_profile: Some(ProfileRead::App(|_hub, profile, _env| {
                let profile = profile.to_owned();
                Box::pin(async move { (profile != BAD).then(|| vec![Window::new("seven_day", "Weekly", 10.0, None)]) })
            })),
        };
        let hub = services::tests::hub();
        login_profiles::tests::insert(&hub.store, &[(GOOD, "antigravity"), (BAD, "antigravity")]);
        login_profiles::note_signed_in(&hub.store, GOOD, true);
        login_profiles::note_signed_in(&hub.store, BAD, true);
        set_shown(&hub, "antigravity", true).expect("the agent is wanted");
        services::sync(&hub);
        let rows = listed_profiles(&hub, &MULTI);
        assert_eq!(rows, [GOOD, BAD]);

        read(&hub, vec![&MULTI], Asked::ByTimer).await;
        let usage = hub.usage.locked();
        let profiles = &usage.providers.iter().find(|p| p.id == "antigravity").unwrap().login_profiles;
        let one = profiles.iter().find(|row| row.id == GOOD).unwrap();
        let bad = profiles.iter().find(|row| row.id == BAD).unwrap();
        assert_eq!(one.windows.len(), 1, "a good login still lands");
        assert!(one.checked.updated_at > 0);
        assert_eq!(bad.windows, Vec::new(), "a failed login has no numbers");
        assert!(bad.checked.failed_at.is_some(), "the failed one is marked, not silently empty");
    }

    pub(super) fn land(usage: &mut Usage, id: &str, source: &'static str, profile: Option<&str>, reading: Reading) {
        usage.land(reader(id), source, profile, reading);
    }

    #[test]
    fn merge_replaces_only_matching_windows() {
        let mut u = Usage::default();
        let both = vec![Window::new("five_hour", "5-hour", 10.0, None), Window::new("seven_day", "Weekly", 50.0, None)];
        land(&mut u, "claude", "claude", None, Reading::Some(both));
        land(&mut u, "claude", "statusline", None, Reading::Some(vec![Window::new("five_hour", "5-hour", 12.0, None)]));
        let c = &u.providers[0];
        assert_eq!((c.windows.len(), c.source), (2, "statusline"));
        assert!((c.windows[0].percent - 12.0).abs() < f64::EPSILON, "five_hour updated");
        let wire = serde_json::to_value(&u).unwrap();
        assert_eq!(wire["providers"][0]["windows"][1]["resetsAt"], Value::Null);
        assert!(wire["providers"][0].get("loginProfiles").is_none(), "an agent on one login says nothing of profiles");
    }

    #[test]
    fn a_full_reading_drops_windows_the_probe_no_longer_reports() {
        let mut u = Usage::default();
        let first = vec![Window::new("monthly", "Monthly", 40.0, None), Window::note("on_demand", "On-Demand", "$1")];
        land(&mut u, "cursor", "Cursor", None, Reading::All(first));
        land(&mut u, "cursor", "Cursor", None, Reading::All(vec![Window::note("unlimited", "Monthly", "Unlimited")]));
        assert_eq!(u.providers[0].windows.len(), 1);
        assert_eq!(u.providers[0].windows[0].id, "unlimited");
        land(&mut u, "cursor", "Cursor", None, Reading::All(Vec::new()));
        assert_eq!(u.providers, []);
    }

    #[test]
    fn each_login_profile_keeps_its_own_windows_beside_the_default_login() {
        let mut u = Usage::default();
        let weekly = |percent| vec![Window::new("seven_day", "Weekly", percent, None)];
        // A reading for a profile nobody listed is dropped.
        land(&mut u, "claude", "claude", Some("work"), Reading::All(weekly(90.0)));
        assert_eq!(u.providers, []);

        let rows = vec![("work".to_owned(), "Work".to_owned()), ("side".to_owned(), "Side".to_owned())];
        u.list_login_profiles(reader("claude"), Some("me@example.com".into()), rows);
        let wire = serde_json::to_value(&u).unwrap();
        assert_eq!(wire["providers"][0]["windows"], serde_json::json!([]), "listed before anything is read");
        assert_eq!(wire["providers"][0]["defaultLoginProfile"], "me@example.com");
        assert_eq!(wire["providers"][0]["loginProfiles"][1]["updatedAt"], 0);

        land(&mut u, "claude", "claude", None, Reading::All(weekly(10.0)));
        land(&mut u, "claude", "claude", Some("work"), Reading::All(weekly(90.0)));
        land(
            &mut u,
            "claude",
            "agent",
            Some("work"),
            Reading::Some(vec![Window::new("five_hour", "5-hour", 5.0, None)]),
        );
        land(&mut u, "claude", "claude", Some("side"), Reading::Unknown);
        let percents = |windows: &[Window]| windows.iter().map(|w| w.percent).collect::<Vec<_>>();
        assert_eq!(percents(u.windows("claude-acp", None).unwrap()), [10.0], "by its registry id too");
        assert_eq!(percents(u.windows("claude", Some("work")).unwrap()), [5.0, 90.0]);
        assert_eq!(u.windows("claude", Some("side")).unwrap(), []);
        let side = &u.providers[0].login_profiles[1];
        assert_eq!(side.checked.updated_at, 0, "nothing read yet");
        assert!(side.checked.asked(), "asked, so it isn't read again right away");
        assert_eq!(u.windows("claude", Some("gone")), None);

        // One renamed and one removed: the one that stays keeps its reading.
        u.list_login_profiles(reader("claude"), None, vec![("work".to_owned(), "Day job".to_owned())]);
        let work = &u.providers[0].login_profiles[0];
        assert_eq!((work.name.as_str(), work.windows.len(), u.providers[0].login_profiles.len()), ("Day job", 2, 1));
        // With the last one gone, the default login is the agent's only one again.
        u.list_login_profiles(reader("claude"), Some("me@example.com".into()), Vec::new());
        assert_eq!((u.providers[0].default_login_profile.as_deref(), u.providers[0].windows.len()), (None, 1));
    }

    #[test]
    fn a_partial_reading_is_not_a_complete_one() {
        let weekly = vec![Window::new("seven_day", "Weekly", 100.0, None)];
        let five = vec![Window::new("five_hour", "5-hour", 10.0, None)];
        let mut u = Usage::default();
        land(&mut u, "claude", "claude", None, Reading::All(weekly.clone()));
        assert!(u.providers[0].checked.complete, "a probe's full reading");
        land(&mut u, "claude", "statusline", None, Reading::Some(five.clone()));
        assert!(!u.providers[0].checked.complete, "some windows at a time");
        assert_eq!(u.providers[0].windows.len(), 2, "the others stay, from the full reading");
        land(&mut u, "claude", "claude", None, Reading::All(weekly.clone()));
        land(&mut u, "claude", "claude", None, Reading::Unknown);
        assert!(u.providers[0].checked.failed_at.is_some(), "the check failed");
        land(&mut u, "claude", "statusline", None, Reading::Some(five));
        assert!(!u.providers[0].checked.complete, "standing for the whole login after a failure is still partial");
        assert_eq!(u.providers[0].windows.len(), 1, "the windows it didn't bring go");
        land(&mut u, "claude", "claude", None, Reading::All(weekly));
        assert!(u.providers[0].checked.complete, "the next full reading");
    }

    /// #516: a check that fails keeps the last windows, and the apps must be able to tell them from a fresh
    /// reading of the same numbers, on the default login and on a login profile alike.
    #[test]
    fn a_failed_reading_is_marked_rather_than_shown_as_current() {
        let weekly = || vec![Window::new("seven_day", "Weekly", 40.0, None)];
        let after = |second: fn() -> Reading| {
            let mut u = Usage::default();
            u.list_login_profiles(
                reader("claude"),
                Some("me@example.com".into()),
                vec![("work".into(), "Work".into())],
            );
            for profile in [None, Some("work")] {
                land(&mut u, "claude", "claude", profile, Reading::All(weekly()));
                land(&mut u, "claude", "claude", profile, second());
            }
            let mut wire = serde_json::to_value(&u).unwrap();
            // When it was read isn't the point: two readings in one millisecond share it.
            wire["providers"][0].as_object_mut().unwrap().remove("updatedAt");
            wire["providers"][0]["loginProfiles"][0].as_object_mut().unwrap().remove("updatedAt");
            wire
        };
        let fresh = after(|| Reading::All(vec![Window::new("seven_day", "Weekly", 40.0, None)]));
        let failed = after(|| Reading::Unknown);
        assert_ne!(failed["providers"][0], fresh["providers"][0], "a failed reading looks just like a fresh one");
        assert_ne!(
            failed["providers"][0]["loginProfiles"][0], fresh["providers"][0]["loginProfiles"][0],
            "a login profile's failed reading looks just like a fresh one"
        );

        let mut u = Usage::default();
        land(&mut u, "claude", "claude", None, Reading::All(weekly()));
        land(&mut u, "claude", "claude", None, Reading::Unknown);
        let since = u.clone();
        land(&mut u, "claude", "claude", None, Reading::Unknown);
        assert_eq!(u, since, "a check that keeps failing changes nothing, so no event goes out");
        land(&mut u, "claude", "claude", None, Reading::All(weekly()));
        assert_eq!(u.providers[0].checked.failed_at, None, "the next reading clears it");

        // Windows from Claude's rate-limit event aren't marked by a `/usage` that reports no plan limits.
        let mut u = Usage::default();
        land(&mut u, "claude", "agent", None, Reading::Some(weekly()));
        land(&mut u, "claude", "claude", None, Reading::Unknown);
        assert_eq!(u.providers[0].checked.failed_at, None, "the probe can't read the event's windows");

        // A status-line reading on a login whose `/usage` just failed drops the window it doesn't bring, which would
        // otherwise show as current with its mark gone.
        let mut u = Usage::default();
        let model = Window::new("seven_day_opus", "Weekly Opus", 10.0, None);
        land(&mut u, "claude", "claude", None, Reading::All(vec![weekly()[0].clone(), model]));
        land(&mut u, "claude", "claude", None, Reading::Unknown);
        land(&mut u, "claude", "agent", None, Reading::Some(weekly()));
        let ids: Vec<&str> = u.providers[0].windows.iter().map(|w| w.id.as_str()).collect();
        assert_eq!((ids, u.providers[0].checked.failed_at), (vec!["seven_day"], None));
        // Without a failure it only adds to what's there.
        land(&mut u, "claude", "agent", None, Reading::Some(vec![Window::new("five_hour", "5h", 1.0, None)]));
        assert_eq!(u.providers[0].windows.len(), 2);
    }

    #[test]
    fn the_apps_get_only_what_the_user_shows() {
        let window = Window::new("weekly", "Weekly", 10.0, None);
        let provider = |id| Provider { windows: vec![window.clone()], ..Provider::new(id, id, "test", Vec::new()) };
        let usage = Usage {
            providers: vec![provider("claude"), provider("cursor"), provider("codex")],
            services: vec![
                Service { id: "claude", name: "Claude Code", registry: None, shown: true },
                Service { id: "cursor", name: "Cursor", registry: None, shown: false },
            ],
        };
        let visible = usage.visible();
        let ids: Vec<_> = visible.providers.iter().map(|p| p.id).collect();
        // A reading with no row yet (a status line before the first sync) isn't lost.
        assert_eq!(ids, ["claude", "codex"]);
        assert_eq!(visible.services.len(), 2, "the chooser still lists the hidden one");
    }

    #[test]
    fn a_reading_names_the_registry_id_its_logo_goes_by() {
        let mut u = Usage::default();
        land(&mut u, "copilot", "test", None, Reading::All(vec![Window::note("plan", "Plan", "Unlimited")]));
        land(&mut u, "hermes", "test", None, Reading::All(vec![Window::note("plan", "Plan", "Unlimited")]));
        let value = serde_json::to_value(&u).unwrap();
        assert_eq!(value["providers"][0]["registry"], "github-copilot-cli");
        assert!(value["providers"][1].get("registry").is_none(), "no registry entry: clients use the id");
    }

    #[test]
    fn a_note_does_not_count_as_the_plan_running_out() {
        let now = crate::store::now_ms();
        let checked = Checked { updated_at: now, failed_at: None, complete: true };
        let note = Window { percent: 99.0, ..Window::note("cost", "Cost today", "$9") };
        assert!(!over(&[note], checked, 75.0, now));
        assert!(over(&[Window::new("five_hour", "5-hour", 80.0, None)], checked, 75.0, now));
    }

    #[test]
    fn not_knowing_the_usage_is_not_near_the_limit() {
        let now = crate::store::now_ms();
        let high = [Window::new("five_hour", "5-hour", 90.0, Some(now + 3_600_000))];
        let read = |ago: i64, failed: bool| Checked {
            updated_at: now - ago,
            failed_at: failed.then_some(now),
            complete: true,
        };
        assert!(over(&high, read(60_000, false), 75.0, now), "a fresh reading counts");
        assert!(over(&high, read(60_000, true), 75.0, now), "one failed check keeps a fresh reading");
        // Checks failing for an hour (the API unreachable): what was read then says nothing about now.
        assert!(!over(&high, read(STALE_AFTER_MS + 1, true), 75.0, now));
        // A reader that reads seldom (Copilot's, every 30 minutes) or on a turn only: its last reading still holds.
        assert!(over(&high, read(31 * 60 * 1000, false), 75.0, now), "an old reading no check contradicts");
        assert!(!over(&high, Checked::default(), 75.0, now), "never read");
        let reset = [Window::new("five_hour", "5-hour", 90.0, Some(now - 1))];
        assert!(!over(&reset, read(60_000, false), 75.0, now), "a window that has reset since is empty again");
    }

    #[test]
    fn a_models_own_weekly_window_holds_back_only_that_model() {
        let windows =
            [Window::new("seven_day", "Weekly", 20.0, None), Window::new("seven_day_opus", "Opus", 95.0, None)];
        let ids = |model| for_model("claude", &windows, model).into_iter().map(|w| w.id).collect::<Vec<_>>();
        assert_eq!(ids("claude-opus-5-5"), ["seven_day", "seven_day_opus"]);
        assert_eq!(ids("sonnet"), ["seven_day"]);
        assert_eq!(ids(""), ["seven_day"], "the default model: not known to be Opus");
    }

    #[test]
    fn antigravity_counts_only_the_limits_of_the_models_own_family() {
        // `gemini_4__argon_`: the reader's slug of the label "Gemini 4 (Argon)".
        let windows = ["five_hour", "seven_day", "claude_five_hour", "claude_seven_day", "argon", "gemini_4__argon_"]
            .map(|id| Window::new(id, id, 10.0, None));
        let ids = |model| for_model("antigravity", &windows, model).into_iter().map(|w| w.id).collect::<Vec<_>>();
        assert_eq!(ids("Claude-Sonnet-4.5"), ["claude_five_hour", "claude_seven_day"]);
        assert_eq!(ids("gpt-oss-120b"), ["claude_five_hour", "claude_seven_day"], "GPT shares Claude's limits");
        assert_eq!(ids("gemini-3-pro"), ["five_hour", "seven_day"]);
        assert_eq!(
            ids("gemini-4-argon"),
            ["five_hour", "seven_day", "argon", "gemini_4__argon_"],
            "its quotas, however spelled"
        );
        assert!(ids("").is_empty(), "its default model: not known to be any of them");
    }
}
