//! Bots operating the computer: the `computer` MCP tools and signing in; who is in control is the computer lock
//! (`lock.rs`).
//! Tools run on the computer-use driver (`cua.rs`); on Linux desktops it doesn't support, on
//! Codync Screen's portal input (`helper_tools.rs`). Only those, and macOS, need Remote screen on.

#[cfg(target_os = "linux")]
use super::helper_tools;
use super::login::{self, TYPE_LOGIN};
use super::{Screen, cua};
use crate::LockExt;
use crate::hub::Hub;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::sync::Arc;

/// What runs the tools on this computer.
#[derive(Clone, Copy)]
pub(super) enum Backend {
    Driver,
    #[cfg(target_os = "linux")]
    Helper,
}

impl Backend {
    /// As `computer_refused` reports it.
    fn name(self) -> &'static str {
        match self {
            Self::Driver => "driver",
            #[cfg(target_os = "linux")]
            Self::Helper => "helper",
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
        Backend::Helper
    }
}

/// Whether computer use here runs through Codync Screen, which runs while Remote screen is on: on
/// macOS it starts the driver under its own grants, on Linux desktops the driver doesn't support its
/// portal input does the work. Windows, and Linux X11 and Sway, run the driver from the host.
fn through_screen() -> bool {
    match backend() {
        Backend::Driver => cfg!(target_os = "macos"),
        #[cfg(target_os = "linux")]
        Backend::Helper => true,
    }
}

impl Screen {
    /// Whether bots can act on this computer now (`computerUse` in the screen state): where Codync
    /// Screen takes part, once it runs with Remote screen on and has both grants.
    pub(super) fn computer_use(&self) -> bool {
        if !through_screen() {
            return true;
        }
        let granted = {
            let status = self.status.locked();
            status.capture && status.input
        };
        granted && self.enabled() && self.link.locked().is_some()
    }
}

/// The `computer` MCP tools on this computer, for `bot`: a plan thread gets only those that look.
pub async fn computer_tools(hub: &Arc<Hub>, bot: &str) -> Value {
    let screen = &hub.screen;
    let mut tools = match backend() {
        Backend::Driver => cua::tools(screen).await,
        #[cfg(target_os = "linux")]
        Backend::Helper => helper_tools::tools(),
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
        Backend::Helper => helper_tools::read_only(name),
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
    if through_screen() && !hub.screen.enabled() {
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
        Backend::Helper => helper_tools::tools(),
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
        Backend::Helper => helper_tools::run(&hub.screen, name, args).await,
    }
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
    let screen = &hub.screen;
    let _call = recheck(hub, bot, super::lock::take(hub, &cfg, read_only).await?)?;
    if name == TYPE_LOGIN {
        return login::type_login(hub, bot, backend, args).await;
    }
    match backend {
        Backend::Driver => cua::call(screen, bot, name, args).await,
        #[cfg(target_os = "linux")]
        Backend::Helper => helper_tools::run(screen, name, args).await,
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
        assert_tool_arrays_declare_items("computer/helper", &json!(helper_tools::tools()));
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
    async fn remote_screen_off_refuses_a_bot_only_where_codync_screen_does_the_work() {
        let (hub, dir) = hub_with_mika(false);
        hub.screen.set_enabled(&hub.store, false).await.unwrap();
        assert_eq!(hub.screen.state()["computerUse"], !through_screen());
        // Where the host runs the driver itself the call would go on to start it, so only the refusal is called.
        if through_screen() {
            let refused = computer(&hub, "mika", "list_windows", json!({})).await.expect_err("refused").to_string();
            assert!(refused.starts_with("Remote screen is turned off on this computer."), "{refused}");
            assert!(hub.screen.state()["agentBot"].is_null(), "it never took the computer");
            hub.screen.set_enabled(&hub.store, true).await.unwrap();
            assert_eq!(hub.screen.state()["computerUse"], false, "on, but Codync Screen isn't running");
        }
        std::fs::remove_dir_all(&dir).unwrap();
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
