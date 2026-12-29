//! A bot's own browser (`docs/plans/bot-browser.md`): whose it is, what may use it, and when it opens and closes. The
//! browser itself is `codync-browser`; what an agent may do in it is [`tools`], and one call of it [`call`].

pub(crate) mod call;
mod files;
mod setup;
pub(crate) mod tools;
pub(crate) mod user;

use crate::LockExt;
use crate::analytics::Event;
use crate::environment::Environment;
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::{Context, Result, bail};
use codync_browser::chrome::Chrome;
use codync_browser::command::Session;
use codync_browser::install::{Failure, Installed};
use codync_browser::view::View;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

pub(crate) use setup::{Setup, install, resume};

/// A conversation that does nothing this long loses its tabs, and a browser without conversations closes.
const IDLE: Duration = Duration::from_mins(10);
const SWEEP: Duration = Duration::from_secs(30);

/// Everything of the browsers: the program, and a folder for each bot. Inside Codync's data, which sandboxes hide.
fn root() -> PathBuf {
    crate::service::data_dir().join("browser")
}

fn program_root() -> PathBuf {
    root().join("app")
}

/// What bot `id` keeps in its browser: its sign-ins (`profile`), and the files on their way in and out.
fn bot_root(id: &str) -> PathBuf {
    root().join("bots").join(id)
}

#[derive(Default)]
pub struct Browsers {
    setup: Mutex<Setup>,
    /// Each bot's browser, by the bot's id. The outer lock is held only to find it.
    bots: Mutex<HashMap<String, Arc<Slot>>>,
    /// What apps show of each open browser, by the bot's id: one for each conversation with tabs.
    open: Mutex<BTreeMap<String, Vec<Value>>>,
}

/// One bot's browser, open or not. Its lock is held while it opens or closes, so one profile never has two.
#[derive(Default)]
struct Slot(tokio::sync::Mutex<Option<Open>>);

struct Open {
    chrome: Chrome,
    /// By the id of the chat or thread whose tabs they are.
    conversations: HashMap<String, Arc<Conversation>>,
    since: Instant,
    counts: Arc<Counts>,
    control: Option<user::Control>,
}

impl Open {
    /// Closes the tabs of conversation `id`, when it has any.
    async fn leave(&mut self, id: &str) {
        if let Some(conversation) = self.conversations.remove(id) {
            conversation.session.close().await;
            self.chrome.board().retire(&conversation.address).await;
        }
    }
}

/// For `browser_closed`.
#[derive(Default)]
struct Counts {
    calls: AtomicU32,
    failed: AtomicU32,
}

/// One chat's or thread's tabs.
struct Conversation {
    /// Public lifetime of this tab set. The switchboard address must stay private.
    instance: uuid::Uuid,
    session: Session,
    /// Its address on the browser's switchboard.
    address: String,
    /// Held for each of its calls, so they run one after another: when the last one ended.
    turn: tokio::sync::Mutex<Instant>,
    downloads: Arc<codync_browser::downloads::Downloads>,
    counts: Arc<Counts>,
    view: Arc<View>,
    /// When the user last looked at it.
    looked: Mutex<Option<Instant>>,
    /// Held while what the user did is done, so it stays in order.
    typing: tokio::sync::Mutex<()>,
    /// What asks the user to do something here.
    card: Mutex<Option<user::Card>>,
}

/// Why a browser closed; the `reason` of `browser_closed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Closed {
    Idle,
    SwitchedOff,
    Deleted,
    Shutdown,
    /// The bot closed it.
    ByBot,
    /// The user closed it.
    ByUser,
    /// It ended by itself.
    Crashed,
}

impl Closed {
    fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::SwitchedOff => "off",
            Self::Deleted => "deleted",
            Self::Shutdown => "shutdown",
            Self::ByBot => "bot",
            Self::ByUser => "user",
            Self::Crashed => "crashed",
        }
    }
}

impl Browsers {
    fn slot(&self, bot: &str) -> Arc<Slot> {
        self.bots.locked().entry(bot.to_owned()).or_default().clone()
    }

    /// What apps show: whether this computer can have the browser, how its download goes, and which conversations have
    /// theirs open.
    pub fn state(&self) -> Value {
        self.state_in(Environment::current())
    }

    /// A released build leaves out which are open until the phones can show one too (part 6 of the plan): the apps and
    /// the terminal UI offer the live view only where a computer says it.
    fn state_in(&self, environment: Environment) -> Value {
        let open: Vec<Value> = self.open.locked().values().flatten().cloned().collect();
        let setup = *self.setup.locked();
        let mut state = json!({"supported": codync_browser::install::supported(), "setup": setup});
        if environment == Environment::Dev {
            state["open"] = open.into();
        }
        if let Setup::Failed { reason } = setup {
            state["setup"]["text"] = reason.sentence().into();
        }
        state
    }
}

fn site_of(url: &str) -> Option<String> {
    reqwest::Url::parse(url).ok()?.host_str().map(str::to_owned)
}

/// Tells apps what bot `bot`'s browser shows now; none when it is closed.
fn show(hub: &Hub, bot: &str, open: Option<&Open>) {
    let tabs_of = |open: &Open| -> Vec<Value> {
        let tab = |(id, on): (&String, &Arc<Conversation>)| {
            let (_, url) = open.chrome.board().front(&on.address)?;
            let site = site_of(&url);
            let asks = user::asks(hub, on);
            Some(json!({"botId": id, "site": site, "control": user::holder(open, id), "asks": asks}))
        };
        open.conversations.iter().filter_map(tab).collect()
    };
    let mut shown = open.map(tabs_of).unwrap_or_default();
    shown.sort_by(|a, b| a["botId"].as_str().cmp(&b["botId"].as_str()));
    let before = {
        let mut all = hub.browsers.open.locked();
        if shown.is_empty() { all.remove(bot) } else { all.insert(bot.to_owned(), shown.clone()) }
    };
    if before.unwrap_or_default() != shown {
        let _ = hub.events.send(json!({"type": "browser", "browser": hub.browsers.state()}));
    }
}

/// `caller`'s tabs, its bot's browser opened first when it is closed.
async fn conversation(hub: &Arc<Hub>, caller: &BotConfig, program: &Installed) -> Result<Arc<Conversation>> {
    let bot = caller.owner();
    let slot = hub.browsers.slot(bot);
    let mut open = slot.0.lock().await;
    if let Some(gone) = crashed(&mut open) {
        close(hub, bot, gone, Closed::Crashed).await;
    }
    // Turned off or deleted while this waited: what closed it won't look again.
    allowed(hub, &caller.id)?;
    if open.is_none() {
        let started = start(hub, bot, program).await?;
        let changes = started.chrome.board().changes();
        *open = Some(started);
        tokio::spawn(sweep(Arc::downgrade(hub), bot.to_owned(), changes));
    }
    let Some(open) = open.as_mut() else { bail!("the browser didn't open") };
    if let Some(conversation) = open.conversations.get(&caller.id) {
        return Ok(conversation.clone());
    }
    let address = open.chrome.board().address(files::uploads(bot))?;
    let session = Session::open(&program.agent_browser, &root().join("s"), &session_name(&caller.id), &address).await?;
    let conversation = Arc::new(Conversation {
        instance: uuid::Uuid::new_v4(),
        session,
        view: View::new(open.chrome.board().clone(), address.clone()),
        address,
        looked: Mutex::default(),
        typing: tokio::sync::Mutex::default(),
        card: Mutex::default(),
        turn: tokio::sync::Mutex::new(Instant::now()),
        downloads: open.chrome.downloads().clone(),
        counts: open.counts.clone(),
    });
    open.conversations.insert(caller.id.clone(), conversation.clone());
    Ok(conversation)
}

/// Short, as it is part of a socket's path.
fn session_name(caller: &str) -> String {
    use sha2::{Digest, Sha256};
    crate::chat::files::digest_hex(&Sha256::digest(caller)[..6])
}

async fn start(hub: &Hub, bot: &str, program: &Installed) -> Result<Open> {
    files::clear(bot).await?;
    let began = Instant::now();
    let started = Chrome::start(&program.chrome, &bot_root(bot).join("profile"), &files::downloads(bot)).await;
    let mut p = Map::new();
    p.insert("ok".into(), started.is_ok().into());
    p.insert("ms".into(), u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX).into());
    if let Err(error) = &started {
        p.insert("failure".into(), json!(Failure::of(error)));
    }
    crate::analytics::capture(hub, Event::BrowserStarted, p);
    let chrome = started?;
    setup::works(hub);
    Ok(Open { chrome, conversations: HashMap::new(), since: Instant::now(), counts: Arc::default(), control: None })
}

/// Closes `open`, bot `bot`'s, its sign-ins kept.
async fn close(hub: &Hub, bot: &str, open: Open, why: Closed) {
    show(hub, bot, None);
    for conversation in open.conversations.values() {
        conversation.session.close().await;
    }
    open.chrome.close().await;
    let mut p = Map::new();
    p.insert("reason".into(), why.as_str().into());
    p.insert("calls".into(), open.counts.calls.load(Ordering::Relaxed).into());
    p.insert("failed".into(), open.counts.failed.load(Ordering::Relaxed).into());
    p.insert("minutes".into(), (open.since.elapsed().as_secs() / 60).into());
    crate::analytics::capture(hub, Event::BrowserClosed, p);
}

/// The browser of a slot, taken out of it when it ended by itself.
fn crashed(open: &mut Option<Open>) -> Option<Open> {
    if open.as_mut().is_some_and(|open| !open.chrome.running()) { open.take() } else { None }
}

/// Closes bot `bot`'s browser, when it is open.
async fn close_of(hub: &Hub, bot: &str, why: Closed) {
    let slot = hub.browsers.slot(bot);
    let mut open = slot.0.lock().await;
    if let Some(open) = open.take() {
        close(hub, bot, open, why).await;
    }
}

/// Watches one open browser: tells apps where it is, takes it back from a user who went away, closes the tabs of
/// conversations that rest, then the browser itself.
async fn sweep(hub: Weak<Hub>, bot: String, mut changes: tokio::sync::watch::Receiver<u64>) {
    let mut due = tokio::time::Instant::now() + SWEEP;
    loop {
        if let Ok(Err(_)) = tokio::time::timeout_at(due, changes.changed()).await {
            // That browser is gone; another one has a watch of its own.
            return;
        }
        let Some(hub) = hub.upgrade() else { return };
        let slot = hub.browsers.slot(&bot);
        let mut open = slot.0.lock().await;
        if let Some(gone) = crashed(&mut open) {
            close(&hub, &bot, gone, Closed::Crashed).await;
        }
        let Some(now) = open.as_mut() else { return };
        show(&hub, &bot, Some(now));
        if tokio::time::Instant::now() < due {
            continue;
        }
        due = tokio::time::Instant::now() + SWEEP;
        let unseen = |c: &Conversation, long| c.looked.locked().is_none_or(|last| last.elapsed() > long);
        if let Some(control) = &now.control
            && now.conversations.get(&control.conversation).is_none_or(|c| unseen(c, user::AWAY))
        {
            // Tried again at the next look; the tabs close when they rest too long.
            let _ = user::hand_back(&hub, &bot, now, user::HandedBack::Away).await;
        }
        let resting = |c: &Conversation| c.turn.try_lock().is_ok_and(|last| last.elapsed() > IDLE) && unseen(c, IDLE);
        let rested: Vec<String> =
            now.conversations.iter().filter(|(_, c)| resting(c)).map(|(id, _)| id.clone()).collect();
        for id in rested {
            now.leave(&id).await;
        }
        if now.conversations.is_empty()
            && let Some(resting) = open.take()
        {
            close(&hub, &bot, resting, Closed::Idle).await;
            return;
        }
    }
}

/// `caller`'s config when it may use its bot's browser now.
fn allowed(hub: &Hub, caller: &str) -> Result<BotConfig> {
    access(hub, caller, |reason, message| {
        refused(hub, reason);
        bail!(message)
    })?
    .context("unknown bot")
}

/// Inspection can lose access without a tool call being refused.
fn access(
    hub: &Hub,
    caller: &str,
    denied: impl FnOnce(&'static str, &'static str) -> Result<Option<BotConfig>>,
) -> Result<Option<BotConfig>> {
    let live = |id: &str| anyhow::Ok(hub.store.bot(id)?.filter(|row| !row.deleted).map(|row| row.config));
    let Some(cfg) = live(caller)? else { return Ok(None) };
    let owner = live(cfg.owner())?;
    let Some(owner) = owner.filter(|owner| owner.browser && cfg.browser) else {
        return denied(
            "bot_off",
            "The browser is turned off for this bot. The user turns it on in the bot's settings.",
        );
    };
    // The browser isn't in the bot's sandbox, so it would be a way around what holds the bot's network.
    if crate::sandbox::setting::limited_servers(&hub.store, &owner).is_some() {
        return denied(
            "limited_network",
            "This bot's sandbox limits which places it may connect to, and the browser can't be held to that, so it has none. The user can change either in the bot's settings.",
        );
    }
    Ok(Some(cfg))
}

/// `browser_refused`: a call refused before it ran.
fn refused(hub: &Hub, reason: &'static str) {
    let p = Map::from_iter([("reason".to_owned(), reason.into())]);
    crate::analytics::capture(hub, Event::BrowserRefused, p);
}

/// Bot `cfg` was saved with its browser switched from what it was: on gets the program ready, off closes it. Its
/// sign-ins stay for when it is on again.
pub(crate) fn switched(hub: &Arc<Hub>, cfg: &BotConfig) {
    let p = Map::from_iter([("on".to_owned(), cfg.browser.into())]);
    crate::analytics::capture(hub, Event::BrowserSwitched, p);
    if cfg.browser {
        install(hub);
        return;
    }
    let (hub, bot) = (hub.clone(), cfg.id.clone());
    tokio::spawn(async move { close_of(&hub, &bot, Closed::SwitchedOff).await });
}

/// Chat or thread `id` is deleted: its tabs close, and a bot's browser with everything it kept.
pub(crate) fn forget(hub: Arc<Hub>, cfg: &BotConfig) {
    let (id, owner) = (cfg.id.clone(), cfg.owner().to_owned());
    tokio::spawn(async move {
        if id == owner {
            close_of(&hub, &id, Closed::Deleted).await;
            hub.browsers.bots.locked().remove(&id);
            if let Err(error) = files::remove(&bot_root(&id)).await {
                tracing::warn!(bot = %id, error = format!("{error:#}"), "couldn't delete a bot's browser data");
            }
            return;
        }
        let slot = hub.browsers.slot(&owner);
        let mut open = slot.0.lock().await;
        if let Some(open) = open.as_mut() {
            open.leave(&id).await;
        }
    });
}

/// The user deletes what bot `id` kept in its browser: every sign-in, cookie and download.
pub(crate) async fn delete_data(hub: &Hub, id: &str) -> Result<()> {
    let Some(row) = hub.store.bot(id)?.filter(|row| !row.deleted && row.config.owner() == id) else {
        bail!("unknown bot")
    };
    let slot = hub.browsers.slot(&row.config.id);
    let mut open = slot.0.lock().await;
    if let Some(open) = open.take() {
        close(hub, id, open, Closed::Deleted).await;
    }
    let deleted = files::remove(&bot_root(id)).await;
    let p = Map::from_iter([("ok".to_owned(), deleted.is_ok().into())]);
    crate::analytics::capture(hub, Event::BrowserDataDeleted, p);
    deleted
}

/// Closes every browser, as the host stops.
pub(crate) async fn shutdown(hub: &Hub) {
    let open: Vec<String> = hub.browsers.bots.locked().keys().cloned().collect();
    futures::future::join_all(open.iter().map(|bot| close_of(hub, bot, Closed::Shutdown))).await;
}

#[cfg(test)]
mod tests;
