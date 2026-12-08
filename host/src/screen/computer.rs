//! Bots operating the computer: the `computer` MCP tools and signing in; who is in control is the computer lock
//! (`lock.rs`).
//! Tools run on the computer-use driver (`cua.rs`); on Linux desktops it doesn't support, on
//! Codync Screen's portal input (`helper_tools.rs`).

#[cfg(target_os = "linux")]
use super::helper_tools;
use super::{Screen, cua};
use crate::hub::Hub;
use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};
use std::sync::Arc;

const TYPE_LOGIN: &str = "type_login";

/// What runs the tools on this computer.
#[derive(Clone, Copy)]
enum Backend {
    Driver,
    #[cfg(target_os = "linux")]
    Helper,
}

#[cfg(not(target_os = "linux"))]
fn backend() -> Backend {
    Backend::Driver
}

#[cfg(target_os = "linux")]
fn backend() -> Backend {
    if cua::linux_session() && cua::executable().is_some() { Backend::Driver } else { Backend::Helper }
}

impl Screen {
    /// Whether bots may use the computer here: Windows needs nothing else; macOS and Linux run
    /// their part through Codync Screen, which runs while Remote screen is on.
    pub(super) fn computer_use(&self) -> bool {
        cfg!(windows) || self.enabled()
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
    } else if cfg!(not(windows)) {
        tools.push(type_login_tool());
    }
    json!({"tools": tools})
}

/// Whether `bot` may only look at the computer: a plan thread, which reads and plans.
fn looks_only(hub: &Hub, bot: &str) -> bool {
    hub.store.bot(bot).ok().flatten().is_some_and(|row| row.config.plan)
}

/// Whether computer tool `name` only looks (lists apps and windows, reads a window, zooms in), changing nothing.
pub fn read_only(name: &str) -> bool {
    reads(backend(), name)
}

/// [`read_only`] on `backend`.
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
        bail!("Computer use is turned off for this bot.");
    }
    if !hub.screen.computer_use() {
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
        return type_login(hub, bot, backend, args).await;
    }
    match backend {
        Backend::Driver => cua::call(screen, bot, name, args).await,
        #[cfg(target_os = "linux")]
        Backend::Helper => helper_tools::run(screen, name, args).await,
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum LoginField {
    Username,
    Password,
}

#[derive(serde::Deserialize)]
struct LoginArgs {
    login: String,
    field: LoginField,
    pid: Option<i64>,
}

fn type_login_tool() -> Value {
    json!({
        "name": TYPE_LOGIN,
        "description": "Type a saved login (see list_logins / request_login) into an app's focused sign-in field: click the field first, then pass that app's `pid`. Works only when the field belongs to the login's website or app; `password` only into a password field. You never see the value.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "login": {"type": "string", "description": "The login's id."},
                "field": {"type": "string", "enum": ["username", "password"]},
                "pid": {"type": "integer", "description": "The app with the sign-in field (from list_windows); the frontmost app when left out."},
            },
            "required": ["login", "field"],
        },
    })
}

/// Types a saved login only into its own site or app, and a password only into a password
/// field, so a misled bot can't paste it into a page or chat that would show it. Codync Screen
/// checks the focused field (accessibility): which app, which web page, whether it's secure.
/// Windows has no Codync Screen to check it yet.
async fn type_login(hub: &Arc<Hub>, bot: &str, backend: Backend, args: Value) -> Result<Value> {
    if cfg!(windows) {
        bail!("type_login isn't available on Windows yet. Ask the user to sign in themselves.");
    }
    let a: LoginArgs = serde_json::from_value(args).map_err(|e| anyhow!("invalid type_login call: {e}"))?;
    let login = crate::market::logins::get(&hub.store, &a.login)?;
    let screen = &hub.screen;
    let focus = screen.link()?.request("focusedField", json!({"pid": a.pid})).await?;
    let app = focus["app"].as_str().unwrap_or_default();
    let url = focus["url"].as_str();
    if !crate::market::logins::matches(&login.site, url, app) {
        bail!(
            "The focused field is in {}, not {}. Open {} and click its sign-in field first.",
            url.unwrap_or(app),
            login.site,
            login.site
        );
    }
    let text = match a.field {
        LoginField::Username => login.username,
        LoginField::Password => {
            if focus["secure"] != true {
                bail!("Click into the password field first; type_login types a password only into a password field.");
            }
            crate::market::passwords::resolve(&hub.store, &login.password).await?
        }
    };
    match backend {
        Backend::Driver => {
            // macOS: into the checked app, in the background; Linux: the active window it checked.
            let args = if cfg!(target_os = "macos") {
                json!({"pid": focus["pid"], "text": text})
            } else {
                json!({"scope": "desktop", "text": text})
            };
            // The driver's answer may quote what it typed: the agent gets only the outcome.
            let res = cua::call(screen, bot, "type_text", args).await?;
            if res["isError"] == true {
                bail!("Couldn't type into {app}'s field. Click it again and retry.");
            }
            Ok(
                json!({"content": [{"type": "text", "text": format!("Typed the saved value into {app}. Take a fresh look to check it landed.")}]}),
            )
        }
        #[cfg(target_os = "linux")]
        Backend::Helper => helper_tools::type_text(screen, text).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::tests::assert_tool_arrays_declare_items;

    #[test]
    fn computer_tool_arrays_declare_items() {
        let tools = serde_json::from_str::<Value>(include_str!("cua_tools.json")).expect("valid driver tool JSON");
        assert_tool_arrays_declare_items("computer/driver", &tools);
        assert_tool_arrays_declare_items("computer", &json!([type_login_tool()]));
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
    async fn a_plan_thread_may_only_look_at_the_computer() {
        let (hub, dir) = hub_with_mika(true);
        for name in ["click", TYPE_LOGIN] {
            let refused = computer(&hub, "mika", name, json!({})).await.expect_err("refused").to_string();
            assert!(refused.starts_with("A plan thread may only look at the computer"), "{name}: {refused}");
        }
        let tools = computer_tools(&hub, "mika").await;
        let names: Vec<&str> = tools["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert!(!names.is_empty() && names.iter().all(|name| read_only(name)), "{names:?}");
        assert!(!names.contains(&TYPE_LOGIN));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_bot_gets_every_computer_tool() {
        let (hub, dir) = hub_with_mika(false);
        let tools = computer_tools(&hub, "mika").await;
        let names: Vec<&str> = tools["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert!(names.iter().any(|name| !read_only(name)), "{names:?}");
        assert_eq!(names.contains(&TYPE_LOGIN), cfg!(not(windows)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn type_login_names_its_target() {
        let t = type_login_tool();
        assert_eq!(t["inputSchema"]["required"], json!(["login", "field"]));
        assert!(t["inputSchema"]["properties"]["pid"].is_object());
    }
}
