//! Bots operating the computer: the `computer` MCP tools and signing in; who is in control is the computer lock
//! (`lock.rs`).
//! Tools run on the computer-use driver (`cua.rs`); on Linux desktops it doesn't support, through the portal session
//! Codync Screen holds (`portal_tools.rs`). Only macOS needs Remote screen on.

use super::login::{self, TYPE_LOGIN};
#[cfg(target_os = "linux")]
use super::portal_tools;
use super::{Screen, cua};
use crate::LockExt;
use crate::hub::Hub;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::sync::Arc;
#[cfg(target_os = "linux")]
use {
    super::capability::Reason,
    codync_screen_protocol::{PortalGrant, Status},
    std::time::Duration,
};

/// What runs the tools on this computer.
#[derive(Clone, Copy)]
pub(super) enum Backend {
    Driver,
    #[cfg(target_os = "linux")]
    Portal,
}

impl Backend {
    /// As `computer_refused` reports it.
    fn name(self) -> &'static str {
        match self {
            Self::Driver => "driver",
            #[cfg(target_os = "linux")]
            Self::Portal => "portal",
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) fn backend() -> Backend {
    Backend::Driver
}

#[cfg(target_os = "linux")]
pub(super) fn backend() -> Backend {
    if codync_computer::session::driver_works() && codync_computer::cua::executable().is_some() {
        Backend::Driver
    } else {
        Backend::Portal
    }
}

/// macOS: bots act only while Remote screen is on. Everywhere else the two are apart.
const NEEDS_REMOTE_SCREEN: bool = cfg!(target_os = "macos");

/// Whether computer use here runs through Codync Screen: on macOS it starts the driver under its own grants, on Linux
/// desktops the driver doesn't support it holds the portal session. Windows, and Linux X11 and Sway, run the driver
/// from the host.
fn through_screen() -> bool {
    match backend() {
        Backend::Driver => cfg!(target_os = "macos"),
        #[cfg(target_os = "linux")]
        Backend::Portal => true,
    }
}

/// Whether bots act through the desktop's portal here, in the session Codync Screen holds.
#[cfg(target_os = "linux")]
pub(super) fn holds_portal() -> bool {
    matches!(backend(), Backend::Portal)
}

impl Screen {
    /// Whether bots can act on this computer now (`computerUse` in the screen state): where Codync
    /// Screen takes part, once it runs and has both grants, on macOS with Remote screen on.
    pub(super) fn computer_use(&self) -> bool {
        if !through_screen() {
            return true;
        }
        let granted = {
            let status = self.status.locked();
            status.capture && status.input
        };
        granted && (self.enabled() || !NEEDS_REMOTE_SCREEN) && self.link.locked().is_some()
    }
}

/// The `computer` MCP tools on this computer, for `bot`: a plan thread gets only those that look.
pub async fn computer_tools(hub: &Arc<Hub>, bot: &str) -> Value {
    let screen = &hub.screen;
    let mut tools = match backend() {
        Backend::Driver => cua::tools(screen).await,
        #[cfg(target_os = "linux")]
        Backend::Portal => portal_tools::tools(),
    };
    if looks_only(hub, bot) {
        let backend = backend();
        tools.retain(|tool| tool["name"].as_str().is_some_and(|name| reads(backend, name)));
    } else {
        tools.push(login::tool());
    }
    json!({"tools": tools})
}

/// Whether `bot` may only look at the computer: a plan thread, which reads and plans.
fn looks_only(hub: &Hub, bot: &str) -> bool {
    hub.store.bot(bot).ok().flatten().is_some_and(|row| row.config.plan)
}

/// Whether computer tool `name` only looks on `backend` (lists apps and windows, reads a window, zooms in), changing
/// nothing.
fn reads(backend: Backend, name: &str) -> bool {
    match backend {
        _ if name == TYPE_LOGIN => false,
        Backend::Driver => cua::offered(name) && cua::read_only(name),
        #[cfg(target_os = "linux")]
        Backend::Portal => portal_tools::read_only(name),
    }
}

/// `bot`'s config, when it may use the computer now.
fn allowed(hub: &Hub, bot: &str) -> Result<crate::store::BotConfig> {
    let row = hub.store.bot(bot)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
    // A thread uses the computer only while its bot does, as `manage::call` checks both.
    let bot_on = !row.config.is_thread()
        || hub.store.bot(row.config.owner())?.is_some_and(|owner| !owner.deleted && owner.config.computer);
    if !(row.config.computer && bot_on) {
        crate::analytics::computer_refused(hub, "bot_off", backend().name());
        bail!("Computer use is turned off for this bot.");
    }
    if NEEDS_REMOTE_SCREEN && !hub.screen.enabled() {
        crate::analytics::computer_refused(hub, "screen_off", backend().name());
        bail!("Remote screen is turned off on this computer. Turn it on in Codync's menu there.");
    }
    Ok(row.config)
}

/// `bot`'s switches again once `call` has the computer, as they may have been turned off while it waited: one turned
/// off gives the computer back.
fn recheck<'a>(hub: &Hub, bot: &str, call: super::lock::Call<'a>) -> Result<super::lock::Call<'a>> {
    if let Err(error) = allowed(hub, bot) {
        drop(call);
        hub.screen.release(bot);
        return Err(error);
    }
    Ok(call)
}

/// A bot of another computer using this one's screen under its grant (`remote_work`): `session` is
/// `<bot>/<chat>@<its computer's network key>` (`remote_work::screen::session`), `name` how this computer's users
/// see it ("lead on laptop").
pub struct Elsewhere<'a> {
    pub session: &'a str,
    pub name: &'a str,
    /// It may only look (a plan thread there).
    pub looks_only: bool,
    /// Whether the call may still act: false once its caller cancelled it or its grant lost `screen`, checked while
    /// it waits for the computer and again once it has it.
    pub still: &'a (dyn Fn() -> bool + Sync),
}

/// The computer tools another computer's bot gets here: never `type_login` (saved logins stay on their own computer).
pub async fn computer_tools_elsewhere(hub: &Arc<Hub>, looks_only: bool) -> Value {
    let backend = backend();
    let mut tools = match backend {
        Backend::Driver => cua::tools(&hub.screen).await,
        #[cfg(target_os = "linux")]
        Backend::Portal => portal_tools::tools(),
    };
    if looks_only {
        tools.retain(|tool| tool["name"].as_str().is_some_and(|name| reads(backend, name)));
    }
    json!({"tools": tools})
}

/// Runs one computer tool for another computer's bot, whose grant `remote_work` checked: the same tools, lock and
/// driver as a local bot's, with its own driver session.
pub async fn computer_elsewhere(hub: &Arc<Hub>, who: &Elsewhere<'_>, name: &str, args: Value) -> Result<Value> {
    let backend = backend();
    if name == TYPE_LOGIN {
        bail!("`{TYPE_LOGIN}` isn't offered on another computer: saved logins stay on the bot's own computer.");
    }
    if matches!(backend, Backend::Driver) && !cua::offered(name) {
        bail!("unknown computer tool `{name}`");
    }
    let read_only = reads(backend, name);
    if !read_only && who.looks_only {
        bail!("A plan thread may only look at the computer: `{name}` would change something.");
    }
    if !hub.screen.computer_use() {
        crate::analytics::computer_refused(hub, "screen_off", backend.name());
        bail!("Computer access isn't set up on this computer: someone at it turns it on in Codync there.");
    }
    let _call = super::lock::take_from_elsewhere(hub, who.session, who.name, read_only, who.still).await?;
    match backend {
        Backend::Driver => cua::call(&hub.screen, who.session, name, args).await,
        #[cfg(target_os = "linux")]
        Backend::Portal => portal_tools::run(&hub.screen, name, args).await,
    }
}

/// How long a call waits for Codync Screen to start, and to open what the desktop remembers, after a restart.
#[cfg(target_os = "linux")]
const REOPENING: Duration = Duration::from_secs(15);

/// Waits out a restart of Codync Screen, then refuses `bot` while the desktop hasn't granted the screen and control.
/// Someone at the computer has to approve that, so the bot's chat says so once for each time it is needed.
#[cfg(target_os = "linux")]
async fn granted(hub: &Hub, bot: &str) -> Result<()> {
    let screen = &hub.screen;
    let restarting = || {
        // Not connected: it may still start. A missing streaming package doesn't keep it from that.
        if screen.link.locked().is_none() {
            let broken = screen.health.locked().problem.as_ref().map(|problem| problem.reason);
            return super::helper::graphical_session()
                && !matches!(broken, Some(Reason::HelperMissing | Reason::SystemTooOld));
        }
        let status = screen.status.locked().clone();
        // Just connected, it still looks at the desktop before its first status.
        status == Status::default() || status.portal == Some(PortalGrant::Reopening)
    };
    let until = tokio::time::Instant::now() + REOPENING;
    while !screen.computer_use() && restarting() && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    if screen.computer_use() {
        return Ok(());
    }
    crate::analytics::computer_refused(hub, "not_granted", backend().name());
    let [capability, _] = screen.capabilities();
    if capability.reason != Some(Reason::NeedsSetup) {
        bail!(
            "This computer can't be used right now: the screen helper isn't ready. Computer access in Codync's settings on that computer says why."
        );
    }
    let text = format!(
        "{} needs screen approval. On that computer, open Codync → Settings → Computer access.",
        crate::remote::managed::computer_name(&hub.store)
    );
    if screen.asked.locked().insert(bot.to_owned()) {
        super::notice(hub, bot, &text);
    }
    bail!(text)
}

/// Runs one `computer` tool for `bot`: `{content, isError?}` for the agent.
pub async fn computer(hub: &Arc<Hub>, bot: &str, name: &str, args: Value) -> Result<Value> {
    let backend = backend();
    if matches!(backend, Backend::Driver) && name != TYPE_LOGIN && !cua::offered(name) {
        bail!("unknown computer tool `{name}`");
    }
    let read_only = reads(backend, name);
    if !read_only && looks_only(hub, bot) {
        bail!("A plan thread may only look at the computer: `{name}` would change something.");
    }
    let cfg = allowed(hub, bot)?;
    #[cfg(target_os = "linux")]
    if matches!(backend, Backend::Portal) {
        granted(hub, bot).await?;
    }
    let screen = &hub.screen;
    let _call = recheck(hub, bot, super::lock::take(hub, &cfg, read_only).await?)?;
    if name == TYPE_LOGIN {
        return login::type_login(hub, bot, backend, args).await;
    }
    match backend {
        Backend::Driver => cua::call(screen, bot, name, args).await,
        #[cfg(target_os = "linux")]
        Backend::Portal => portal_tools::run(screen, name, args).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::tests::assert_tool_arrays_declare_items;

    #[test]
    fn computer_tool_arrays_declare_items() {
        let tools = Value::from(codync_computer::cua::stored_tools());
        assert_tool_arrays_declare_items("computer/driver", &tools);
        assert_tool_arrays_declare_items("computer", &json!([login::tool()]));
        #[cfg(target_os = "linux")]
        assert_tool_arrays_declare_items("computer/portal", &json!(portal_tools::tools()));
    }

    #[tokio::test]
    async fn a_call_whose_computer_use_was_turned_off_while_it_waited_gives_the_computer_back() {
        let dir = std::env::temp_dir().join(format!("codync-computer-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "computer-test".into(), identity, "t".into(), 0);
        let mika: crate::store::BotConfig =
            serde_json::from_value(json!({"id": "mika", "name": "Mika", "backend": "claude", "cwd": "/tmp"})).unwrap();
        hub.store.save_bot(&mika).unwrap();
        let call = super::super::lock::take(&hub, &mika, false).await.unwrap();
        assert_eq!(hub.screen.state()["agentBot"], "mika");
        let refused = recheck(&hub, "mika", call).err().expect("refused").to_string();
        assert_eq!(refused, "Computer use is turned off for this bot.");
        assert!(hub.screen.state()["agentBot"].is_null(), "it gave the computer back");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A hub with bot `mika` saved with the computer on, as a plan thread when `plan`; its folder to remove.
    fn hub_with_mika(plan: bool) -> (Arc<Hub>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-computer-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "computer-test".into(), identity, "t".into(), 0);
        let mika: crate::store::BotConfig = serde_json::from_value(
            json!({"id": "mika", "name": "Mika", "backend": "claude", "cwd": "/tmp", "computer": true, "plan": plan}),
        )
        .unwrap();
        hub.store.save_bot(&mika).unwrap();
        (hub, dir)
    }

    #[tokio::test]
    async fn remote_screen_off_refuses_a_bot_only_on_macos() {
        let (hub, dir) = hub_with_mika(false);
        hub.screen.set_enabled(&hub.store, false).await.unwrap();
        assert_eq!(hub.screen.state()["computerUse"], !through_screen());
        // Elsewhere the call would go on to the driver or wait for the helper, so only the refusal is called.
        let allowed = allowed(&hub, "mika").map(|_| ()).map_err(|e| e.to_string());
        if NEEDS_REMOTE_SCREEN {
            let refused = computer(&hub, "mika", "list_windows", json!({})).await.expect_err("refused").to_string();
            assert!(refused.starts_with("Remote screen is turned off on this computer."), "{refused}");
            assert_eq!(allowed, Err(refused));
            assert!(hub.screen.state()["agentBot"].is_null(), "it never took the computer");
            hub.screen.set_enabled(&hub.store, true).await.unwrap();
            assert_eq!(hub.screen.state()["computerUse"], false, "on, but Codync Screen isn't running");
        } else {
            assert_eq!(allowed, Ok(()));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Mika's computer, with Remote screen off and a helper connected that has said nothing yet.
    #[cfg(target_os = "linux")]
    async fn hub_with_a_helper() -> (Arc<Hub>, std::path::PathBuf) {
        let (hub, dir) = hub_with_mika(false);
        hub.screen.set_enabled(&hub.store, false).await.unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let link = super::super::helper::Link { id: 1, tx, pending: std::sync::Mutex::default(), next_id: 1.into() };
        *hub.screen.link.locked() = Some(Arc::new(link));
        (hub, dir)
    }

    #[cfg(target_os = "linux")]
    fn reporting(portal: Option<PortalGrant>) -> Status {
        let on = matches!(portal, Some(PortalGrant::Remembered | PortalGrant::Forgotten));
        Status { protocol: codync_screen_protocol::PROTOCOL, capture: on, input: on, portal, ..Status::default() }
    }

    /// Mika's calls while the helper reports `portals` in turn, and the notices its chat got.
    #[cfg(target_os = "linux")]
    async fn granted_while(portals: &[Option<PortalGrant>]) -> (Vec<bool>, Vec<String>) {
        let (hub, dir) = hub_with_a_helper().await;
        let mut answers = vec![];
        for &portal in portals {
            hub.screen.take_status(reporting(portal));
            answers.push(granted(&hub, "mika").await.is_ok());
        }
        let lane = crate::store::Lane::main("mika");
        let notices = hub.store.last_of_kind(&lane, crate::store::EntryKind::Notice, 0);
        std::fs::remove_dir_all(&dir).unwrap();
        (answers, notices.into_iter().filter_map(|n| Some(n.data["text"].as_str()?.to_owned())).collect())
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn with_remote_screen_off_a_bot_works_while_the_desktop_grants_it() {
        assert_eq!(granted_while(&[Some(PortalGrant::Remembered)]).await, (vec![true], vec![]));
        assert_eq!(granted_while(&[Some(PortalGrant::Forgotten)]).await, (vec![true], vec![]));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_call_waits_for_a_connected_helpers_first_status() {
        let (hub, dir) = hub_with_a_helper().await;
        let reports = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            hub.screen.take_status(reporting(Some(PortalGrant::Remembered)));
        };
        let (answer, ()) = tokio::join!(granted(&hub, "mika"), reports);
        assert!(answer.is_ok(), "{answer:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(start_paused = true)]
    async fn without_a_grant_a_bots_chat_says_once_what_to_do() {
        if super::super::helper::graphical_session() {
            let (answers, notices) = granted_while(&[None, None]).await;
            assert_eq!((answers, notices.len()), (vec![false, false], 1));
            assert!(notices[0].contains("needs screen approval"), "{notices:?}");
        }
        let (answers, _) = granted_while(&[Some(PortalGrant::Reopening)]).await;
        assert_eq!(answers, [false], "it waits for what the desktop remembers, then gives up");
    }

    #[tokio::test]
    async fn a_plan_thread_may_only_look_at_the_computer() {
        let (hub, dir) = hub_with_mika(true);
        for name in ["click", TYPE_LOGIN] {
            let refused = computer(&hub, "mika", name, json!({})).await.expect_err("refused").to_string();
            assert!(refused.starts_with("A plan thread may only look at the computer"), "{name}: {refused}");
        }
        let tools = computer_tools(&hub, "mika").await;
        let names: Vec<&str> = tools["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert!(!names.is_empty() && names.iter().all(|name| reads(backend(), name)), "{names:?}");
        assert!(!names.contains(&TYPE_LOGIN));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_bot_gets_every_computer_tool() {
        let (hub, dir) = hub_with_mika(false);
        let tools = computer_tools(&hub, "mika").await;
        let names: Vec<&str> = tools["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert!(names.iter().any(|name| !reads(backend(), name)), "{names:?}");
        assert!(names.contains(&TYPE_LOGIN));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
