//! A tool call in words: which MCP server and tool an agent's title names, whichever way it wrote it, the sentence
//! the apps show for it (in English; the apps translate it through their `{token}` phrases) and the kind of symbol
//! they draw beside it. One label serves the working line, the steps, the approval card and the push:
//! docs/features/chat-messages.md, "Tool calls".

use super::own_tool::OwnCall;
use codync_agent::mcp_names::Renamed;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a call's symbol stands for. Codync's own tools use the symbol of the app feature they act on; an outside
/// server's tool is `Mcp`, drawn as its service's logo when `site` is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolIcon {
    Task,
    Thread,
    Bot,
    Network,
    Memory,
    Routine,
    Workflow,
    Connector,
    Login,
    Extensions,
    Computer,
    Plan,
    Skill,
    Artifact,
    File,
    DevServer,
    Fallbacks,
    Decision,
    Question,
    Rename,
    React,
    Message,
    Mcp,
}

/// A call's label, written on its entry as `tool`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolLabel {
    /// The server as Codync names it (`chat`, not the `codync-chat` an agent may know it by), or the outside one's.
    pub server: String,
    pub name: String,
    pub title: String,
    pub icon: ToolIcon,
    /// An outside service's domain, for its logo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
}

impl ToolLabel {
    /// What a request is called when its agent gives it no title.
    pub const UNNAMED: &str = "Use a tool";

    /// [`Self::UNNAMED`] as a label, for every app to say it in its language.
    pub fn unnamed() -> Self {
        Self {
            server: String::new(),
            name: String::new(),
            title: Self::UNNAMED.into(),
            icon: ToolIcon::Mcp,
            site: None,
        }
    }
}

/// Why a call is shown by its tool's own name rather than a sentence of Codync's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// One of Codync's servers, a tool with no sentence yet (a new tool, or one renamed).
    UnknownBuiltIn,
    /// A call that names one of Codync's servers in a way [`own_tool`](super::own_tool) can't read: it has no label at all.
    Unread,
}

impl Fallback {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownBuiltIn => "unknown_builtin",
            Self::Unread => "unread",
        }
    }
}

/// What a label needs from outside the call: a task's title, a bot's name, an installed connector.
pub trait Names {
    fn task_title(&self, task: &str) -> Option<String>;
    fn bot_name(&self, bot: &str) -> Option<String>;
    /// An installed connector the agent knows as `server`: its name and its service's domain.
    fn connector(&self, server: &str) -> Option<(String, Option<String>)>;
}

/// The server and tool a title names: `mcp__chat__add_task` (Claude, pi; `mcp__codync_chat__…` when renamed),
/// `chat-add_task: add_task` (a permission request from Claude's adapter), and with `dotted` (Codex, whose MCP calls
/// come with no kind) `chat.add_task`.
pub fn parse(title: &str, dotted: bool) -> Option<(&str, &str)> {
    let t = title.trim();
    if let Some(rest) = t.strip_prefix("mcp__") {
        return named(rest.split_once("__")?);
    }
    if let Some((head, tool)) = t.split_once(": ")
        && let Some(server) = head.strip_suffix(tool).and_then(|s| s.strip_suffix('-'))
    {
        return named((server, tool));
    }
    if dotted { named(t.split_once('.')?) } else { None }
}

fn named<'a>((server, tool): (&'a str, &'a str)) -> Option<(&'a str, &'a str)> {
    (word(server) && word(tool)).then_some((server, tool))
}

/// Whether `name` can be a server's or a tool's, which a file's or a sentence isn't.
pub fn word(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// The server as Codync requested it, for one the agent knows by another name (`codync-chat`, `codync_chat`), and
/// whether it is one of Codync's: a server under a name Codync's was renamed away from is the user's own.
fn requested<'a>(server: &'a str, renamed: &'a Renamed) -> (&'a str, bool) {
    renamed
        .iter()
        .find(|(_, known)| server == known.as_str() || server == known.replace('-', "_"))
        .map_or((server, !renamed.contains_key(server)), |(asked, _)| (asked.as_str(), true))
}

/// The call's label, and why it fell back to the tool's own name when it did. `None` for a call that isn't an MCP
/// tool (a command, a file read), which keeps the agent's own title. `dotted` reads `server.tool` too ([`parse`]).
pub fn label(
    title: &str,
    dotted: bool,
    input: &Value,
    renamed: &Renamed,
    names: &dyn Names,
) -> Option<(ToolLabel, Option<Fallback>)> {
    let (server, tool) = parse(title, dotted)?;
    let (server, ours) = requested(server, renamed);
    Some(labeled(server, tool, input, ours, names))
}

/// The label of a call an agent named its own way ([`own_tool`](super::own_tool)).
pub fn own_label(call: &OwnCall, names: &dyn Names) -> (ToolLabel, Option<Fallback>) {
    labeled(call.server, &call.tool, &call.input, true, names)
}

/// Whether Codync's `server` has `tool`, as far as a sentence for it says.
pub fn has(server: &str, tool: &str, names: &dyn Names) -> bool {
    built_in(server, tool, &Value::Null, names).is_some()
}

/// The label of `tool` on `server`, `ours` one of Codync's.
fn labeled(server: &str, tool: &str, input: &Value, ours: bool, names: &dyn Names) -> (ToolLabel, Option<Fallback>) {
    let made =
        |icon, title: String, site| ToolLabel { server: server.to_owned(), name: tool.to_owned(), title, icon, site };
    if ours && let Some((icon, title)) = built_in(server, tool, input, names) {
        return (made(icon, title, None), None);
    }
    if ours && let Some(icon) = server_icon(server) {
        return (made(icon, words(tool), None), Some(Fallback::UnknownBuiltIn));
    }
    let (shown, site) = names.connector(server).unwrap_or_else(|| (brand(server), known_site(server)));
    (made(ToolIcon::Mcp, format!("{shown} · {}", words(tool)), site), None)
}

/// The symbol of each of Codync's servers.
fn server_icon(server: &str) -> Option<ToolIcon> {
    Some(match server {
        "chat" => ToolIcon::Message,
        "team" | "manage" => ToolIcon::Bot,
        "codync" => ToolIcon::Network,
        "memory" => ToolIcon::Memory,
        "routines" => ToolIcon::Routine,
        "workflows" => ToolIcon::Workflow,
        "connectors" => ToolIcon::Connector,
        "computer" | "browser" => ToolIcon::Computer,
        "composio" => ToolIcon::Extensions,
        _ => return None,
    })
}

/// The sentence for one of Codync's own tools, with what its arguments say (a task's title, a bot's name).
fn built_in(server: &str, tool: &str, input: &Value, names: &dyn Names) -> Option<(ToolIcon, String)> {
    use ToolIcon as I;
    let arg = |key: &str| input[key].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    let with = |icon, plain: &str, template: &str, token: &str, value: Option<String>| {
        Some((icon, value.map_or_else(|| plain.to_owned(), |v| template.replace(token, &v))))
    };
    let task = |key: &str| arg(key).map(|id| names.task_title(&id).unwrap_or(id));
    let file = |key: &str| arg(key).map(|p| p.rsplit(['/', '\\']).next().unwrap_or(&p).to_owned());
    match (server, tool) {
        ("chat", "add_task") => with(I::Task, "Add task", "Add task: {title}", "{title}", arg("title")),
        ("chat", "update_task") => with(I::Task, "Update task", "Update task: {title}", "{title}", task("task")),
        ("chat", "steer_task") => with(I::Task, "Steer task", "Steer task: {title}", "{title}", task("task")),
        ("chat", "recall_task") => with(I::Task, "Recall task", "Recall task: {title}", "{title}", task("task")),
        ("chat", "work_status") => Some((I::Task, "Check tasks".into())),
        ("chat", "report_conclusion") => Some((I::Task, "Report conclusion".into())),
        ("chat" | "codync", "send_message") => match input["to"].as_str() {
            Some(to) if to.starts_with("thread:") => {
                let id = &to["thread:".len()..];
                with(
                    I::Thread,
                    "Message thread",
                    "Message thread: {title}",
                    "{title}",
                    Some(names.task_title(id).unwrap_or_else(|| id.to_string())),
                )
            }
            Some(to) if to.starts_with("bot:") => Some(asking(server, Some(to["bot:".len()..].to_string()), names)),
            _ => Some((I::Message, "Send message".into())),
        },
        ("chat", "request_decision") => Some((I::Decision, "Ask you to choose".into())),
        ("chat", "send_file") => with(I::File, "Send file", "Send file: {name}", "{name}", file("path")),
        ("chat", "publish_artifact") => {
            with(I::Artifact, "Publish page", "Publish page: {title}", "{title}", arg("title").or_else(|| file("path")))
        }
        ("chat", "list_artifacts") => Some((I::Artifact, "List pages".into())),
        ("chat", "start_dev_server") => {
            with(I::DevServer, "Start dev server", "Start dev server: {name}", "{name}", arg("name"))
        }
        ("chat", "list_dev_servers" | "stop_dev_server" | "dev_server_logs") => Some((I::DevServer, words(tool))),
        ("chat", "save_plan") => Some((I::Plan, "Save plan".into())),
        ("chat", "save_skill") => with(I::Skill, "Save skill", "Save skill: {name}", "{name}", arg("name")),
        ("chat" | "codync", "set_name") => with(I::Rename, "Rename", "Rename to {name}", "{name}", arg("name")),
        ("chat", "set_fallbacks") => Some((I::Fallbacks, "Set fallback agents".into())),
        ("chat", "react") => Some((I::React, "React".into())),
        ("team" | "manage" | "codync", "list_bots" | "list_team") => Some((I::Bot, "List bots".into())),
        ("manage", "create_bot") => with(I::Bot, "Create bot", "Create bot: {name}", "{name}", arg("name")),
        ("manage", "update_bot") => {
            let bot = arg("botId").map(|id| names.bot_name(&id).unwrap_or(id));
            with(I::Bot, "Change a bot's setup", "Change {bot}'s setup", "{bot}", bot)
        }
        ("codync", "whoami") => Some((I::Network, "Who am I".into())),
        ("codync", "check_inbox") => Some((I::Network, "Check inbox".into())),
        ("codync", "read_replies") => Some((I::Network, "Read replies".into())),
        ("memory", "read_memory") => Some((I::Memory, "Read memory".into())),
        ("memory", "search_memory") => Some((I::Memory, "Search memory".into())),
        ("memory", "search_history") => Some((I::Memory, "Search history".into())),
        ("memory", "edit_memory") => Some((I::Memory, "Update memory".into())),
        ("routines", "list_routines") => Some((I::Routine, "List routines".into())),
        ("routines", "save_routine") => {
            with(I::Routine, "Schedule a routine", "Schedule: {name}", "{name}", arg("name"))
        }
        ("routines", "follow_up") => Some((I::Routine, "Follow up later".into())),
        ("routines", "cancel_follow_up") => Some((I::Routine, "Cancel follow-up".into())),
        ("routines", "save_progress") => Some((I::Routine, "Save progress".into())),
        ("routines", "read_progress") => Some((I::Routine, "Read progress".into())),
        ("workflows", "list_workflows") => Some((I::Workflow, "List workflows".into())),
        ("workflows", "read_workflow") => Some((I::Workflow, "Read workflow".into())),
        ("workflows", "save_workflow") => Some((I::Workflow, "Save workflow".into())),
        ("workflows", "run_workflow") => Some((I::Workflow, "Run workflow".into())),
        ("connectors", "search_connectors" | "list_connectors") => Some((I::Connector, "Find connectors".into())),
        ("connectors", "request_connection") => Some((I::Connector, "Ask you to connect a service".into())),
        ("connectors", "request_login") => {
            with(I::Login, "Ask you to sign in", "Ask you to sign in to {site}", "{site}", arg("site"))
        }
        ("connectors", "list_logins") => Some((I::Login, "List sign-ins".into())),
        ("connectors", "request_secret") => Some((I::Login, "Ask you for a key".into())),
        ("connectors", "cancel_request") => Some((I::Connector, "Take back a request".into())),
        ("connectors", "request_app") => {
            with(I::Extensions, "Ask you to add an app", "Ask you to add {app}", "{app}", arg("toolkit"))
        }
        ("computer", "launch_app") => {
            with(I::Computer, "Open an app", "Open app: {name}", "{name}", arg("name").or_else(|| arg("bundle_id")))
        }
        ("computer", "list_apps" | "list_windows" | "get_window_state" | "get_desktop_state" | "zoom") => {
            Some((I::Computer, "Look at the screen".into()))
        }
        ("computer" | "browser", "click" | "double_click" | "right_click") => Some((I::Computer, "Click".into())),
        ("computer" | "browser", "type_text" | "set_value" | "type_login" | "fill") => {
            Some((I::Computer, "Type".into()))
        }
        ("computer" | "browser", "press_key" | "hotkey") => Some((I::Computer, "Press keys".into())),
        ("computer" | "browser", "scroll") => Some((I::Computer, "Scroll".into())),
        ("computer" | "browser", "drag") => Some((I::Computer, "Drag".into())),
        ("computer", "browser_navigate") | ("browser", "navigate") => {
            with(I::Computer, "Open a page", "Go to {url}", "{url}", arg("url"))
        }
        ("browser", "snapshot" | "read" | "screenshot" | "wait" | "downloads") => {
            Some((I::Computer, "Look at the page".into()))
        }
        ("composio", "execute") => arg("slug").map(|slug| (I::Extensions, composio_action(&slug))),
        ("composio", "search_tools" | "get_tool" | "list_apps") => Some((I::Extensions, "Find tools".into())),
        _ => None,
    }
}

/// `send_message` to `bot:<id>`: a bot on another computer (`name@computer`) through the network, one here by its name.
fn asking(server: &str, bot: Option<String>, names: &dyn Names) -> (ToolIcon, String) {
    let Some(bot) = bot else { return (ToolIcon::Bot, "Ask a bot for help".into()) };
    if let Some((name, computer)) = bot.split_once('@') {
        return (ToolIcon::Network, format!("Ask {name} on {computer} for help"));
    }
    let icon = if server == "codync" { ToolIcon::Network } else { ToolIcon::Bot };
    (icon, format!("Ask {} for help", names.bot_name(&bot).unwrap_or(bot)))
}

/// A Composio action's slug (`GMAIL_SEND_EMAIL`) as its app and what it does: "Gmail · Send email".
fn composio_action(slug: &str) -> String {
    let lower = slug.to_lowercase();
    let (app, action) = lower.split_once('_').unwrap_or((&lower, ""));
    if action.is_empty() { brand(app) } else { format!("{} · {}", brand(app), words(action)) }
}

/// A tool's name in words: `create_pull_request` → "Create pull request".
pub fn words(name: &str) -> String {
    let spaced = name.replace(['_', '-'], " ");
    let mut chars = spaced.trim().chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// An outside server's name as its service writes it.
fn brand(server: &str) -> String {
    let known = [
        ("github", "GitHub"),
        ("gitlab", "GitLab"),
        ("posthog", "PostHog"),
        ("openai", "OpenAI"),
        ("hubspot", "HubSpot"),
    ];
    known.iter().find(|(id, _)| *id == server).map_or_else(|| words(server), |(_, name)| (*name).to_owned())
}

/// The domain of a well-known service, for an outside server that isn't one of Codync's connectors (the agent's own config).
fn known_site(server: &str) -> Option<String> {
    let known = [
        ("github", "github.com"),
        ("gitlab", "gitlab.com"),
        ("notion", "notion.so"),
        ("linear", "linear.app"),
        ("posthog", "posthog.com"),
        ("figma", "figma.com"),
        ("playwright", "playwright.dev"),
        ("slack", "slack.com"),
        ("sentry", "sentry.io"),
        ("vercel", "vercel.com"),
        ("supabase", "supabase.com"),
        ("cloudflare", "cloudflare.com"),
        ("stripe", "stripe.com"),
        ("gmail", "gmail.com"),
    ];
    known.iter().find(|(id, _)| *id == server).map(|(_, site)| (*site).to_owned())
}

/// A connector's service domain: its registry name's owner (`com.notion/mcp` → notion.so's `notion.com`), else its
/// remote URL's host without an `mcp.` or `api.` in front.
pub fn connector_site(registry_name: Option<&str>, url: Option<&str>) -> Option<String> {
    if let Some(owner) = registry_name.and_then(|r| r.split('/').next()) {
        let labels: Vec<&str> = owner.split('.').filter(|l| !l.is_empty()).collect();
        if labels.len() >= 2 && !(labels[0] == "io" && labels[1] == "github") {
            return Some(format!("{}.{}", labels[1], labels[0]));
        }
    }
    let host = url?.split("://").nth(1)?.split(['/', ':', '?']).next()?;
    let host = host.strip_prefix("mcp.").or_else(|| host.strip_prefix("api.")).unwrap_or(host);
    host.contains('.').then(|| host.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::borrow::Cow;

    struct Known;
    impl Names for Known {
        fn task_title(&self, task: &str) -> Option<String> {
            (task == "i1").then(|| "Fix login".into())
        }
        fn bot_name(&self, bot: &str) -> Option<String> {
            (bot == "b2").then(|| "Scout".into())
        }
        fn connector(&self, server: &str) -> Option<(String, Option<String>)> {
            (server == "notion-x").then(|| ("Notion".into(), Some("notion.com".into())))
        }
    }

    fn of(title: &str, input: &Value) -> (ToolLabel, Option<Fallback>) {
        label(title, true, input, &Renamed::new(), &Known).expect("a label")
    }

    #[test]
    fn every_way_an_agent_names_a_tool() {
        assert_eq!(parse("mcp__chat__add_task", false), Some(("chat", "add_task")));
        assert_eq!(parse("mcp__codync_chat__add_task", false), Some(("codync_chat", "add_task")));
        assert_eq!(parse("chat-add_task: add_task", false), Some(("chat", "add_task")));
        assert_eq!(parse("chat.add_task", true), Some(("chat", "add_task")));
        assert_eq!(parse("chat.add_task", false), None, "a dotted title is a file unless the call has no kind");
        assert_eq!(parse("Read src/main.rs", true), None);
        assert_eq!(parse("ls -la", true), None);
    }

    #[test]
    fn a_tool_an_agent_names_its_own_way_reads_the_same() {
        let input = Cow::Owned(json!({"title": "Fix login"}));
        let (l, why) = own_label(&OwnCall { server: "chat", tool: "add_task".into(), input }, &Known);
        assert_eq!((l.server.as_str(), l.title.as_str(), why), ("chat", "Add task: Fix login", None));
    }

    #[test]
    fn a_renamed_server_reads_as_codyncs() {
        let renamed = Renamed::from([("chat".to_owned(), "codync-chat".to_owned())]);
        for title in ["mcp__codync_chat__work_status", "codync-chat.work_status"] {
            let (l, _) = label(title, true, &json!({}), &renamed, &Known).expect("label");
            assert_eq!((l.server.as_str(), l.title.as_str()), ("chat", "Check tasks"), "{title}");
        }
    }

    #[test]
    fn the_users_own_server_under_a_name_codyncs_left_is_theirs() {
        let renamed = Renamed::from([("memory".to_owned(), "codync-memory".to_owned())]);
        let (l, why) = label("memory.read_memory", true, &json!({}), &renamed, &Known).expect("label");
        assert_eq!((l.title.as_str(), l.icon, why), ("Memory · Read memory", ToolIcon::Mcp, None));
    }

    #[test]
    fn codyncs_tools_read_as_sentences_with_their_arguments() {
        assert_eq!(of("mcp__chat__add_task", &json!({"title": "Fix login"})).0.title, "Add task: Fix login");
        assert_eq!(of("mcp__chat__add_task", &json!({})).0.title, "Add task");
        assert_eq!(of("mcp__chat__send_message", &json!({"to": "thread:i1"})).0.title, "Message thread: Fix login");
        assert_eq!(of("mcp__chat__send_message", &json!({"to": "thread:i9"})).0.title, "Message thread: i9");
        let asked = of("mcp__chat__send_message", &json!({"to": "bot:b2"})).0;
        assert_eq!((asked.title.as_str(), asked.icon), ("Ask Scout for help", ToolIcon::Bot));
        let far = of("mcp__chat__send_message", &json!({"to": "bot:Scout@mini"})).0;
        assert_eq!((far.title.as_str(), far.icon), ("Ask Scout on mini for help", ToolIcon::Network));
        assert_eq!(of("mcp__workflows__run_workflow", &json!({})).0.icon, ToolIcon::Workflow);
        assert_eq!(
            of("mcp__chat__send_file", &json!({"path": "/tmp/out/report.pdf"})).0.title,
            "Send file: report.pdf"
        );
        assert_eq!(of("mcp__composio__execute", &json!({"slug": "GMAIL_SEND_EMAIL"})).0.title, "Gmail · Send email");
    }

    #[test]
    fn a_new_codync_tool_falls_back_to_its_name() {
        let (l, why) = of("mcp__routines__brand_new_tool", &json!({}));
        assert_eq!(
            (l.title.as_str(), l.icon, why),
            ("Brand new tool", ToolIcon::Routine, Some(Fallback::UnknownBuiltIn))
        );
    }

    #[test]
    fn outside_servers_read_as_service_and_tool() {
        let (l, why) = of("mcp__github__create_pull_request", &json!({}));
        assert_eq!(
            (l.title.as_str(), l.icon, l.site.as_deref(), why),
            ("GitHub · Create pull request", ToolIcon::Mcp, Some("github.com"), None)
        );
        let notion = of("mcp__notion-x__notion-create-pages", &json!({})).0;
        assert_eq!(
            (notion.title.as_str(), notion.site.as_deref()),
            ("Notion · Notion create pages", Some("notion.com"))
        );
        assert_eq!(of("mcp__weather__get_forecast", &json!({})).0.site, None);
    }

    #[test]
    fn plain_calls_keep_their_titles() {
        assert!(label("Read src/main.rs", false, &json!({}), &Renamed::new(), &Known).is_none());
        assert!(label("Terminal", false, &json!({}), &Renamed::new(), &Known).is_none());
    }

    #[test]
    fn a_connectors_site() {
        assert_eq!(connector_site(Some("com.notion/mcp"), None).as_deref(), Some("notion.com"));
        assert_eq!(
            connector_site(Some("io.github.someone/x"), Some("https://mcp.linear.app/sse")).as_deref(),
            Some("linear.app")
        );
        assert_eq!(connector_site(None, Some("http://localhost:3000/mcp")), None);
    }
}
