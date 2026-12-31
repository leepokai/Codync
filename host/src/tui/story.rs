//! Every page and sheet of this terminal, on the made-up story the other apps are pictured with
//! (docs/reference/fixtures/ui-story.json), its names also as long as one could be, in narrow windows and in languages
//! with long and with wide words: no text may lie over another, run into it or be a sentence cut short (`view/fit.rs`),
//! and what is picked or typed in shows, however low the window.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Position;
use ratatui::style::Modifier;
use ratatui::{Terminal, backend::TestBackend};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use super::app::{App, Focus, KofiSheet, Msg, Overlay, WhatsNew};
use super::manage::CutIn;
use super::md::width;
use super::net::Client;
use super::view::{fit, theme};
use crate::LockExt;

fn fixture(name: &str) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/reference/fixtures").join(name);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).expect("a fixture is JSON")
}

/// What is added to a text a person or an agent wrote, by the field that holds it.
struct LongWords(Value);

impl LongWords {
    fn more(&self, key: &str) -> Option<&str> {
        ["words", "paths"]
            .into_iter()
            .map(|kind| &self.0[kind])
            .find(|k| k["fields"].as_array().is_some_and(|f| f.iter().any(|f| f == key)))
            .and_then(|k| k["more"].as_str())
    }

    fn lengthen(&self, value: &mut Value, key: &str) {
        match value {
            Value::String(s) => {
                if let Some(more) = self.more(key).filter(|more| !s.is_empty() && !s.contains(*more)) {
                    // A file keeps its ending, which says how it opens.
                    let ends = |at: &usize| {
                        let ending = &s[at + 1..];
                        (2..=4).contains(&ending.len())
                            && ending.starts_with(|c: char| c.is_ascii_alphabetic())
                            && ending.chars().all(|c| c.is_ascii_alphanumeric())
                    };
                    s.insert_str(s.rfind('.').filter(ends).unwrap_or(s.len()), more);
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|v| self.lengthen(v, key)),
            Value::Object(fields) => {
                for (name, v) in fields {
                    self.lengthen(v, name);
                }
            }
            _ => {}
        }
    }

    /// `value` as it was: the host is asked about things by the names it gave.
    fn shorten(&self, value: &Value) -> Value {
        let added = |kind: &str| self.0[kind]["more"].as_str().unwrap_or_default().to_owned();
        let text = value.to_string().replace(&added("words"), "").replace(&added("paths"), "");
        serde_json::from_str(&text).expect("a body stays JSON without the added words")
    }
}

/// A page or sheet of this terminal.
struct Screen {
    name: &'static str,
    /// The sheet on top; none on the page itself.
    sheet: Option<&'static str>,
    /// Whose chat is open under it.
    bot: &'static str,
    /// What that bot has beside the story's.
    with: Value,
    /// What the computer answers beside the story, by method.
    answers: Value,
    /// What opens it where no key of the chat does; `keys` come after it.
    open: fn(&mut App),
    /// The keys typed: a character each, `^x` with control held, and ↵ ⇥ ⎋ ↑ ↓ ← →.
    keys: &'static str,
}

fn page(name: &'static str, bot: &'static str, keys: &'static str) -> Screen {
    Screen { name, sheet: None, bot, with: json!({}), answers: json!({}), open: |_| (), keys }
}

fn on(sheet: &'static str, name: &'static str, bot: &'static str, keys: &'static str) -> Screen {
    Screen { sheet: Some(sheet), ..page(name, bot, keys) }
}

/// Every sheet of this terminal: a new one doesn't compile until it is named here, and then needs a screen below.
macro_rules! sheets {
    ($($name:ident)*) => {
        const SHEETS: &[&str] = &[$(stringify!($name)),*];

        fn sheet(overlay: &Overlay) -> &'static str {
            match overlay {
                $(Overlay::$name { .. } => stringify!($name),)*
            }
        }
    };
}

sheets! {
    Goto Help LeadAgent Confirm NewBot Folder Form ProjectFiles Group Usage UsageChooser Pair Memory Thread Plan TaskWords CutIn
    AllWork DevServers Details Routine Computer Library Gear Market Agent Fields KeyImport Skill Connector Analytics
    Network Mcp WhatsNew Browsers Workflows Kofi
}

/// Dev servers in every state: the story's bots keep none running.
fn dev_servers() -> Value {
    json!({"devServers": [
        {"id": "web", "name": "Pace website", "command": "npm run dev -- --host 0.0.0.0 --port 5173", "status": "running",
            "managed": true, "ports": [{"port": 5173, "local": "http://localhost:5173",
            "remote": ["http://100.101.102.103:5173", "http://build-box.tail1234.ts.net:5173"]}]},
        {"id": "api", "name": "Pace API", "command": "cargo run --bin pace-api", "status": "failed", "managed": true,
            "exitCode": 101, "ports": []},
        {"id": "shell", "name": "python3 -m http.server 8000", "command": "python3 -m http.server 8000",
            "status": "running", "managed": false, "ports": [{"port": 8000, "local": "http://localhost:8000", "remote": []}]},
        {"id": "docs", "name": "Docs preview", "command": "npx vitepress dev docs", "status": "stopped", "managed": true,
            "ports": []}]})
}

/// A computer in no network, with cloud assistants of the account: the story's has none.
fn cloud_assistants() -> Value {
    json!({"networkView": {"joined": false, "networks": [], "assistants": true, "assistantsAvailable": true,
        "cloudAssistants": [
            {"clientId": "a", "address": "chatgpt", "label": "ChatGPT", "domain": "chatgpt.com", "unread": 3},
            {"clientId": "b", "address": "claude", "label": "Claude", "domain": "claude.ai"}]}})
}

/// A network this computer owns: the story's belongs to another.
fn own_network() -> Value {
    let computer = |name: &str, role: &str, me: bool| {
        json!({"name": name, "role": role, "me": me, "online": true,
        "canRemove": !me, "canPromote": !me, "agents": [{"id": "scout", "name": "Scout"}]})
    };
    let networks = json!([{"id": "home", "name": "home", "computer": "mac-mini", "role": "owner", "canInvite": true,
        "canRecover": true, "connector": "public", "defaultAccess": "auto", "rules": [],
        "computers": [computer("build-box", "member", false), computer("mac-mini", "owner", true)]}]);
    json!({"networkView": {"joined": true, "networks": networks},
        "networkCreate": {"name": "home", "computer": "mac-mini", "recoveryCode": "7KQM 42XD 9PLR 3HNW 8VTC 5BJF 2SGY 6ZAE"},
        "networkInvite": {"invite": "codync-join-q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJAq83vEjRWeJCrze8SNFZ4kKvN7xI0",
            "expiresAt": 1_781_690_000_000_i64}})
}

/// Apps and assistants with rules of their own, and a new app's token: the story's only app has none.
fn outside_access() -> Value {
    let level = |from: &str, label: &str, to: &str| json!({"from": from, "label": label, "to": to, "access": "ask"});
    let default = |from: &str| json!({"from": from, "to": "*", "access": "auto", "defaultLevel": "allow"});
    let rules = json!([
        {"kind": "cloud", "rows": [level("cloud:a", "chatgpt@cloud", "scout"), default("cloud:*")]},
        {"kind": "session", "rows": [default("session:*")]},
        {"kind": "app", "rows": [default("app:*")]},
        {"kind": "local", "access": "auto", "defaultLevel": "auto", "detail": "Your own threads and bots."}]);
    let command = "claude mcp add --transport http codync http://127.0.0.1:9417/mcp --header 'Authorization: Bearer \
        codync_q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJA'";
    json!({"networkView": {"joined": false, "networks": [], "accessRules": rules},
        "mcpClientCreate": {"command": command}})
}

/// A bot whose notes have versions, Claude Code's own memory beside them, and what it has to import.
fn memories() -> Value {
    let note = |file: &str, kind: &str, about: &str, imported: bool| {
        json!({"file": file, "type": kind, "tokens": 120,
        "description": about, "as": format!("pace/{file}"), "imported": imported})
    };
    let version = |id: &str, author: &str, cause: &str, content: Value| {
        json!({"id": id, "at": 1_781_600_000_000_i64,
        "author": author, "authorBot": "quill", "cause": cause, "content": content})
    };
    json!({
        "memoryImportSources": {"sources": [{"folder": "/Users/demo/code/pace", "notes": [
            note("charts.md", "project", "How the weekly chart rounds its totals", false),
            note("reviews.md", "feedback", "Reviews name the file and the line", true),
            note("runs.md", "user", "Runs on Tuesdays and Saturdays", false)]}]},
        "memoryFile": {"file": "pace/decisions.md", "shared": false, "content": "- Totals round down.", "hash": "demo",
            "path": "/Users/demo/.codync/memory/quill/pace/decisions.md", "versions": [
            version("c", "dream", "Tidied after 12 messages", json!("- Totals round down.")),
            version("b", "bot", "From the chat", json!("- Totals round up.")),
            version("a", "user", "Edited in the app", Value::Null)]},
        "memory": {"shared": true, "memoryRev": 1, "yours": {"used": 0, "cap": 400}, "bot": {"used": 96, "cap": 1200},
            "projectMemory": {"path": "/Users/demo/.claude/projects/-Users-demo-code-pace/memory/MEMORY.md",
                "text": "- The weekly chart rounds its totals down.\n- Reviews name the file and the line."},
            "files": {"yours": {"files": [], "folder": ""}, "bot": {"folder": "", "files": [{"bot": "quill",
                "name": "pace/decisions.md", "description": "What was decided on the chart", "hash": "demo",
                "tokens": 30, "deleted": false, "updatedAt": 1_781_600_000_000_i64}]}}}})
}

/// A code to pair a phone with: this terminal is the only client that shows one.
fn pairing() -> Value {
    json!({"pairing": {"shortCode": "7KQM-42XD", "pairingUrl": "codync://pair?v=2&host=build-box&\
        key=q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJA&urls=http%3A%2F%2F192.168.1.20%3A9417"}})
}

/// Every screen but the bots' chats, which come from the story (`Story::chats`).
fn screens() -> Vec<Screen> {
    let failing = |method: &str| json!({method: {"error": "The computer closed the connection before it answered."}});
    vec![
        Screen {
            open: |app| {
                app.chat_page = false;
                app.focus = Focus::Roster;
            },
            with: json!({"section": "Side projects", "pinned": true}),
            ..page("the bots", "scout", "")
        },
        page("the bots, in a compact list", "scout", "b"),
        page("a chat's steps", "scout", ">"),
        page("typing", "pilot", "ihello"),
        page("typing a command", "pilot", "i/"),
        page("a picked message", "scout", "r"),
        page("a reply", "scout", "r↵"),
        page("a search", "scout", "/ch"),
        Screen { with: dev_servers(), ..page("a chat with dev servers", "scout", "") },
        Screen {
            with: json!({"agentStep": {"step": 1, "backend": "codex", "headRest": {"until": 1_781_700_000_000_i64,
                "reason": "limit"}}, "resting": [{"backend": "claude", "until": 1_781_700_000_000_i64, "reason": "limit"}]}),
            ..page("a bot on its fallback", "quill", "")
        },
        Screen {
            with: json!({"status": "working", "mode": "auto", "runningMode": "bypassPermissions",
                "modeWaits": {"name": "Bypass Permissions", "next": "auto"}}),
            ..page("a mode that waits for the next turn", "quill", "")
        },
        Screen { open: |app| app.on_msg(Msg::Online(false)), ..page("the computer away", "scout", "") },
        Screen { open: |app| app.bots.clear(), ..page("no bots yet", "scout", "") },
        Screen {
            open: |app| {
                app.bots.clear();
                app.error = Some(super::net::token_refused());
            },
            ..page("another user's computer", "scout", "")
        },
        Screen {
            open: |app| {
                let minimum = "2.70.0".to_owned();
                app.mismatch = Some(crate::compat::Mismatch::UpdateApp { minimum });
            },
            ..page("this terminal too old", "scout", "")
        },
        Screen {
            open: |app| {
                let (version, minimum) = ("2.40.0".to_owned(), "2.60.0".to_owned());
                app.mismatch = Some(crate::compat::Mismatch::UpdateHost { version, minimum });
            },
            ..page("the computer too old", "scout", "")
        },
        Screen {
            open: |app| app.flash("Draft kept; Enter retries, Ctrl+C clears text."),
            ..page("a message", "scout", "")
        },
        Screen {
            open: |app| {
                app.on_msg(Msg::Event(json!({"type": "alert", "alert": {"botId": "pilot", "kind": "needsYou",
                    "title": "Pilot needs you: Deploy the staging build", "body": "Needs approval: npm run deploy",
                    "rings": ["all", "important", "needed"]}})));
            },
            ..page("an alert", "scout", "")
        },
        on("Goto", "go to", "scout", "^k"),
        on("Goto", "go to, what it finds", "scout", "^kpa"),
        on("Help", "the keys", "scout", "?"),
        on("Help", "the keys, some of them", "scout", "?bot"),
        Screen { with: json!({"lead": true}), ..on("LeadAgent", "what a lead bot does", "scout", "I") },
        on("Confirm", "a bot to delete", "scout", "x"),
        on("Confirm", "a group to delete", "ship", "x"),
        on("Confirm", "a new session", "scout", "^knew session↵"),
        on("Confirm", "the saved credentials", "scout", "^kreset saved↵"),
        on("NewBot", "a new bot", "scout", "n"),
        on("Group", "a new group", "scout", "m"),
        on("Group", "a group's settings", "ship", "e"),
        on("Form", "a bot's settings", "scout", "e"),
        on("Form", "a bot's settings, summarized while idle", "pacer", "e"),
        on("Form", "a bot's settings, its fallbacks", "quill", "e"),
        Screen { open: |app| app.open_folder(""), ..on("Folder", "a folder", "scout", "") },
        Screen { open: |app| app.open_folder(""), ..on("Folder", "a folder, among all", "scout", "^b") },
        Screen { open: |app| app.open_folder(""), ..on("Folder", "a folder's path", "scout", "^l/Users/demo/code") },
        Screen {
            open: |app| app.open_project_files("reviewer"),
            ..on("ProjectFiles", "a project's agent settings", "reviewer", "")
        },
        on("Fields", "a bot's section", "scout", "w"),
        on("Fields", "the computer's name", "scout", "^kcomputer name↵"),
        Screen { open: |app| app.open_login_keys("claude", "key"), ..on("Fields", "a login's keys", "scout", "") },
        Screen {
            open: |app| app.open_login_keys("claude", "key"),
            answers: json!({"loginShellVariables": {"names": ["ANTHROPIC_API_KEY", "ANTHROPIC_BASE_URL",
                "COMPANY_INTERNAL_MODEL_GATEWAY_ACCESS_TOKEN", "PATH"]}}),
            ..on("KeyImport", "keys from the shell", "scout", "^l")
        },
        on("Usage", "the usage", "scout", "U"),
        on("UsageChooser", "whose usage shows", "scout", "Us"),
        Screen { answers: pairing(), ..on("Pair", "pairing a phone", "scout", "P") },
        Screen { answers: failing("pairing"), ..on("Pair", "no code to pair a phone", "scout", "P") },
        Screen {
            open: |app| {
                app.on_msg(Msg::Event(
                    json!({"type": "pairingRequests", "requests": [{"requestId": "a", "canJoin": true,
                    "name": "Sam's iPhone 17 Pro Max", "code": "482 915"}]}),
                ));
            },
            ..on("Pair", "a phone that wants in", "scout", "")
        },
        on("Memory", "the memory of the user", "quill", "M←"),
        on("Memory", "a bot's memory", "quill", "M"),
        on("Memory", "a bot's notes", "quill", "M⇥"),
        Screen { answers: memories(), ..on("Memory", "a note", "quill", "M⇥↵") },
        Screen { answers: memories(), ..on("Memory", "a note's versions", "quill", "M⇥h") },
        on("Memory", "a bot's dreams", "quill", "M⇥⇥"),
        Screen { answers: memories(), ..on("Memory", "Claude Code's own memory", "quill", "M⇥⇥⇥") },
        Screen { answers: memories(), ..on("Memory", "notes to import", "quill", "MI") },
        on("Memory", "nothing to import", "quill", "MI"),
        on("Fields", "a memory to edit", "quill", "Me"),
        on("Fields", "a new note", "quill", "M⇥n"),
        Screen { answers: memories(), ..on("Fields", "a note's new name", "quill", "M⇥R") },
        on("Details", "a bot's details", "scout", "R"),
        on("Details", "details of a bot at work", "pilot", "R"),
        on("Routine", "a new routine", "scout", "Rn"),
        on("Thread", "a thread at work", "pilot", "R↵"),
        on("Thread", "a thread that asks", "pilot", "R↓↵"),
        on("Thread", "a plan's thread", "scout", "R↵"),
        Screen {
            open: |app| {
                let task = app.bots["relay"].work.iter().find(|t| t.id == "task-thread-notes").cloned();
                app.open_task_words("relay", &task.expect("the story has it"));
            },
            ..on("TaskWords", "what a task was given", "relay", "")
        },
        Screen { open: |app| app.open_plan("scout", "task-thread-plan-sync"), ..on("Plan", "a plan", "scout", "") },
        Screen {
            open: |app| {
                let (bot, task) = ("pilot".to_owned(), "task-thread-watch".to_owned());
                app.overlays.push(Overlay::CutIn(CutIn { bot, task, cursor: 0 }));
            },
            ..on("CutIn", "a task that cuts in", "pilot", "")
        },
        on("AllWork", "every bot's work", "scout", "E"),
        Screen { with: dev_servers(), open: App::open_dev_servers, ..on("DevServers", "dev servers", "scout", "") },
        Screen {
            with: dev_servers(),
            open: App::open_dev_servers,
            answers: json!({"devServerLogs": {"text": "VITE ready in 412 ms\n  Local: http://localhost:5173/\n\
                error while loading /Users/demo/code/pace/src/components/WeeklyTotalsChart.tsx: unexpected token"}}),
            ..on("DevServers", "a dev server's logs", "scout", "l")
        },
        on("Computer", "a bot's computer", "scout", "O"),
        on("Library", "a bot's library", "scout", "L"),
        on("Market", "the agents", "scout", "A"),
        on("Market", "the connectors", "scout", "A⇥"),
        on("Market", "the skills", "scout", "A⇥⇥"),
        on("Agent", "an agent", "scout", "A↓↵"),
        Screen { open: |app| app.open_agent("gemini", false), ..on("Agent", "an agent to install", "scout", "") },
        Screen {
            open: |app| app.open_agent("claude", true),
            answers: json!({"agentAuth": {"signedIn": false, "login": true, "methods": [
                {"id": "sso", "name": "Company single sign-on", "description": "Opens your company's sign-in page"},
                {"id": "key", "name": "ANTHROPIC_API_KEY", "description": "Use an API key from the console"}]}}),
            ..on("Agent", "an agent to sign in", "scout", "")
        },
        Screen { open: |app| app.open_agent_gear("claude"), ..on("Gear", "what an agent carries", "scout", "") },
        on("Connector", "a connector", "scout", "A⇥↵"),
        on("Fields", "a connector to paste in", "scout", "A⇥↓↓↵"),
        on("Fields", "a connector to add", "scout", "A⇥↓↓↓↓↓↓↵"),
        on("Skill", "a skill", "scout", "A⇥⇥↵"),
        on("Analytics", "the usage analytics", "scout", "^kabout usage↵"),
        on("Network", "the network", "scout", "N"),
        on("Network", "the network, its rules", "scout", "Nw"),
        on("Network", "the network, a new rule", "scout", "Nwn"),
        on("Network", "the network, a computer to remove", "scout", "N↓↓x"),
        on("Network", "a network to leave", "scout", "NL"),
        on("Network", "a network to create on a relay", "scout", "Nc⇥⇥→→"),
        on("Network", "a network to join", "scout", "NJ"),
        Screen { answers: own_network(), ..on("Network", "a recovery code", "scout", "Nc↵") },
        Screen { answers: own_network(), ..on("Network", "a network to recover", "scout", "No") },
        Screen { answers: own_network(), ..on("Network", "an invite", "scout", "Ni") },
        Screen { answers: cloud_assistants(), ..on("Network", "the network, its assistants", "scout", "Ng") },
        Screen { answers: cloud_assistants(), ..on("Network", "an assistant to rename", "scout", "Ngn") },
        Screen { answers: cloud_assistants(), ..on("Network", "an assistant to forget", "scout", "Ngx") },
        Screen { open: App::open_mcp_access, ..on("Mcp", "the apps that drive this computer", "scout", "") },
        Screen { open: App::open_mcp_access, ..on("Mcp", "an app to shut out", "scout", "x") },
        Screen {
            open: App::open_mcp_access,
            answers: outside_access(),
            ..on("Mcp", "the rules of apps and assistants", "scout", "")
        },
        Screen {
            open: App::open_mcp_access,
            answers: outside_access(),
            ..on("Mcp", "a rule for an app or assistant", "scout", "a")
        },
        Screen { open: App::open_mcp_access, ..on("Mcp", "an app to let in", "scout", "n") },
        Screen {
            open: App::open_mcp_access,
            answers: outside_access(),
            ..on("Mcp", "a new app's token", "scout", "nLaptop agent↵")
        },
        Screen {
            open: App::open_mcp_access,
            answers: failing("mcpClients"),
            ..on("Mcp", "those apps, out of reach", "scout", "")
        },
        Screen {
            open: |app| app.overlays.push(Overlay::WhatsNew(WhatsNew::every())),
            ..on("WhatsNew", "what's new", "scout", "")
        },
        Screen {
            open: |app| app.overlays.push(Overlay::Kofi(KofiSheet::third())),
            ..on("Kofi", "the invitation", "scout", "")
        },
        on("Browsers", "browser sessions", "scout", "Z"),
        on("Workflows", "the workflows", "scout", "f"),
        on("Workflows", "a workflow", "scout", "f↵"),
        on("Workflows", "a workflow as lines", "scout", "f↵m"),
        Screen {
            answers: json!({"workflowVersions": {"versions": [{"kind": "edit"}, {"kind": "run"}, {"kind": "restore"}]}}),
            ..on("Workflows", "a workflow's versions", "scout", "f↵v")
        },
        on("Workflows", "a workflow's step", "scout", "f↵↵"),
        on("Workflows", "a workflow to edit", "scout", "fe"),
        on("Workflows", "a step to add to a workflow", "scout", "fea"),
    ]
}

/// The story's first computer, and what this terminal asked it that it has no answer to.
struct Story {
    hello: Value,
    events: Vec<Value>,
    /// Method, body, result.
    answers: Vec<Value>,
    unanswered: Arc<Mutex<BTreeSet<String>>>,
}

/// Methods that only tell the host something.
const TOLD: [&str; 6] = ["track", "markRead", "setPresence", "updateBot", "refreshThreadPr", "reportError"];

impl Story {
    fn new() -> Self {
        let mut story = fixture("ui-story.json");
        let mut computer = story["computers"][0].take();
        let mut list = |key: &str| match computer[key].take() {
            Value::Array(items) => items,
            other => panic!("{key} is a list, not {other}"),
        };
        let (events, answers) = (list("events"), list("answers"));
        Self { hello: computer["hello"].take(), events, answers, unanswered: Arc::default() }
    }

    /// Every bot's and group's chat, and every conversation between bots.
    fn chats(&self) -> Vec<Screen> {
        let ids = self.events.iter().filter_map(|e| e["bot"]["id"].as_str());
        ids.map(|id| page("the chat", String::leak(id.to_owned()), "")).collect()
    }

    /// This terminal on `screen`, connected to the computer and with everything it says heard.
    async fn open(&self, screen: &Screen, long: bool, size: (u16, u16)) -> Visit {
        let words = LongWords(fixture("long-words.json"));
        let said = |v: &Value| {
            let mut v = v.clone();
            if v["bot"]["id"] == screen.bot {
                let own = v["bot"].as_object_mut().expect("a bot is an object");
                own.extend(screen.with.as_object().cloned().unwrap_or_default());
            }
            if long {
                words.lengthen(&mut v, "");
            }
            v
        };
        let hello = said(&self.hello);
        let events: Vec<Value> = self.events.iter().map(said).collect();
        let own = screen.answers.as_object().into_iter().flatten().map(|(method, a)| (json!([method, {}]), said(a)));
        let story = self.answers.iter().map(|a| (json!([a["method"], a["body"]]), said(&a["result"])));
        let answers: Vec<(Value, Value)> = own.chain(story).collect();
        let (known, unanswered) = (hello.clone(), self.unanswered.clone());
        let words = LongWords(fixture("long-words.json"));
        let client = Client::played(move |method, body| {
            let body = words.shorten(body);
            if method == "hello" {
                return Ok(known.clone());
            }
            if method == "refreshBackends" {
                return Ok(json!({"backends": known["backends"]}));
            }
            // An answer fits every question that says at least what its own does.
            let fits =
                |of: &Value| of[0] == method && of[1].as_object().is_some_and(|b| b.iter().all(|(k, v)| body[k] == *v));
            if let Some((_, result)) = answers.iter().find(|(of, _)| fits(of)) {
                return result["error"].as_str().map_or_else(|| Ok(result.clone()), |e| Err(e.to_owned()));
            }
            if TOLD.contains(&method) {
                return Ok(json!({}));
            }
            unanswered.locked().insert(format!("{method} {body}"));
            Err(format!("The story has no answer to {method}."))
        });
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut visit = Visit { app: App::new(client, tx, String::new()), rx, size };
        visit.app.on_msg(Msg::Online(true));
        visit.app.on_msg(Msg::Connected { since: 0 });
        for event in events {
            visit.app.on_msg(Msg::Event(event));
        }
        visit.settle().await;
        visit.app.select(screen.bot);
        visit.app.chat_page = true;
        visit.settle().await;
        // What a key does can depend on the last draw; what doesn't fit counts once the screen is open.
        fit::problems(|| drop(visit.draw()));
        (screen.open)(&mut visit.app);
        visit.settle().await;
        visit.keys(screen.keys).await;
        visit
    }
}

struct Visit {
    app: App,
    rx: UnboundedReceiver<Msg>,
    size: (u16, u16),
}

impl Visit {
    /// Hears every answer still on its way: the played host answers as soon as its task runs.
    async fn settle(&mut self) {
        let mut quiet = 0;
        while quiet < 3 {
            tokio::task::yield_now().await;
            match self.rx.try_recv() {
                Ok(m) => {
                    self.app.on_msg(m);
                    quiet = 0;
                }
                Err(_) => quiet += 1,
            }
        }
    }

    fn draw(&mut self) -> Drawn {
        self.draw_at(self.size.1)
    }

    /// Draws the window `height` rows high.
    fn draw_at(&mut self, height: u16) -> Drawn {
        let width = self.size.0;
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
        terminal.draw(|f| super::view::draw(f, &mut self.app)).expect("draw");
        let (backend, buf) = (terminal.backend(), terminal.backend().buffer());
        Drawn {
            lines: (0..height).map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect()).collect(),
            picked: picked(buf),
            typing: backend.cursor_visible().then(|| backend.cursor_position()),
        }
    }

    async fn press(&mut self, key: KeyEvent) {
        self.app.on_key(key);
        self.settle().await;
    }

    async fn keys(&mut self, keys: &str) {
        let mut chars = keys.chars();
        while let Some(c) = chars.next() {
            let key = match c {
                '^' => KeyEvent::new(KeyCode::Char(chars.next().expect("^ and a key")), KeyModifiers::CONTROL),
                '↵' => KeyCode::Enter.into(),
                '⇥' => KeyCode::Tab.into(),
                '⎋' => KeyCode::Esc.into(),
                '↑' => KeyCode::Up.into(),
                '↓' => KeyCode::Down.into(),
                '←' => KeyCode::Left.into(),
                '→' => KeyCode::Right.into(),
                c => KeyCode::Char(c).into(),
            };
            self.press(key).await;
            fit::problems(|| drop(self.draw()));
        }
    }

    fn sheet(&self) -> Option<&'static str> {
        self.app.overlays.last().map(sheet)
    }
}

/// What a draw left on the screen.
#[derive(Default)]
struct Drawn {
    lines: Vec<String>,
    picked: Vec<Vec<String>>,
    /// Where typing goes.
    typing: Option<Position>,
}

/// Everything picked on a screen, line by line: the words on the selection's color, those right under them with them.
fn picked(buf: &Buffer) -> Vec<Vec<String>> {
    let on = |cell: &Cell| theme().sel.bg.map_or(cell.modifier.contains(Modifier::REVERSED), |bg| cell.bg == bg);
    let mut found: Vec<(Position, Vec<String>)> = vec![];
    for y in buf.area.top()..buf.area.bottom() {
        let mut x = buf.area.left();
        while x < buf.area.right() {
            let (from, mut words) = (x, String::new());
            while x < buf.area.right() && on(&buf[(x, y)]) {
                let letter = buf[(x, y)].symbol();
                words.push_str(letter);
                // The second cell of a wide letter has no color of its own.
                x += u16::try_from(width(letter).max(1)).expect("a letter's cells");
            }
            if x == from {
                x += 1;
                continue;
            }
            let line = words.trim().to_owned();
            match found.iter_mut().find(|(last, _)| last.x == from && last.y + 1 == y) {
                Some((last, lines)) => {
                    last.y = y;
                    lines.push(line);
                }
                None => found.push((Position::new(from, y), vec![line])),
            }
        }
    }
    found.into_iter().map(|(_, lines)| lines.into_iter().filter(|line| !line.is_empty()).collect()).collect()
}

/// What `whole` has picked or being typed in, and `shown` of the same screen in a lower window shows no line of.
fn out_of_sight(whole: &Drawn, shown: &Drawn) -> Vec<String> {
    let seen: BTreeSet<&String> = shown.picked.iter().flatten().collect();
    let lost = whole.picked.iter().filter(|lines| !lines.is_empty() && !lines.iter().any(|line| seen.contains(line)));
    let mut lost: Vec<String> = lost.map(|lines| format!("\"{}\" is picked and out of sight", lines[0])).collect();
    if whole.typing.is_some() && shown.typing.is_none() {
        lost.push("what is typed goes out of sight".into());
    }
    lost
}

/// What doesn't fit on the screens at `size`, with the first one it was found on.
#[derive(Default)]
struct Found {
    problems: BTreeSet<String>,
    first: Option<String>,
}

/// Every screen at `size`, to the end of what it scrolls through.
async fn walk(size: (u16, u16)) {
    const LANGUAGES: [&str; 4] = ["en", "de", "ru", "ja"];
    /// More steps than any list of the story has rows.
    const STEPS: usize = 90;
    /// The rows of a list every language draws picked; of those after them each language draws one in four, each another.
    const FIRST: usize = 8;
    /// Rows enough for the whole of the tallest sheet.
    const WHOLE: u16 = 60;
    /// From this width on the list of bots stands beside what is open, with a picked row of its own.
    const TWO_PAGES: u16 = 80;
    let story = Story::new();
    let mut found = Found::default();
    for screen in story.chats().into_iter().chain(screens()) {
        for long in [false, true] {
            for (turn, language) in LANGUAGES.into_iter().enumerate() {
                super::l10n::set_language(language);
                let mut visit = story.open(&screen, long, size).await;
                let place = |of: &str| format!("{} ({}), {language}, {of}", screen.name, screen.bot);
                if visit.sheet() != screen.sheet {
                    found.problems.insert(format!("{}: {:?} opens", place("its keys"), visit.sheet()));
                    continue;
                }
                // A sheet and the list of bots go on downwards, a chat upwards.
                let on = if screen.sheet.is_some() || !visit.app.chat_page { KeyCode::Down } else { KeyCode::PageUp };
                let mut seen = BTreeSet::new();
                let mut was = None;
                for step in 0..STEPS {
                    if on == KeyCode::Down && step >= FIRST && step % LANGUAGES.len() != turn {
                        visit.press(on.into()).await;
                        continue;
                    }
                    // Long names make the rows tall, so what shows with them shows with others too.
                    let mut whole = Drawn::default();
                    if long && size.0 < TWO_PAGES {
                        fit::problems(|| whole = visit.draw_at(WHOLE));
                    }
                    // Last, for what the next key does depends on it.
                    let mut shown = Drawn::default();
                    let mut problems = fit::problems(|| shown = visit.draw());
                    // A pick shows once it is made: reading on may leave it behind.
                    let now = Some((whole.picked.clone(), whole.typing));
                    if now != was {
                        problems.extend(out_of_sight(&whole, &shown));
                    }
                    was = now;
                    for problem in problems {
                        let of = if long { "long names" } else { "the story" };
                        found.first.get_or_insert_with(|| shown.lines.join("\n"));
                        found.problems.insert(format!("{}: {problem}", place(of)));
                    }
                    if !seen.insert(shown.lines) {
                        break;
                    }
                    visit.press(on.into()).await;
                }
            }
        }
    }
    let Found { mut problems, first } = found;
    problems.extend(story.unanswered.locked().iter().map(|call| format!("the story has no answer to {call}")));
    let list = problems.iter().map(String::as_str).collect::<Vec<_>>().join("\n");
    assert!(
        problems.is_empty(),
        "{} texts don't fit at {size:?}:\n{list}\n\nThe first:\n{}",
        problems.len(),
        first.unwrap_or_default()
    );
}

#[tokio::test]
async fn every_text_fits_in_the_smallest_window() {
    walk((40, 12)).await;
}

#[tokio::test]
async fn every_text_fits_in_a_narrow_tall_window() {
    walk((40, 40)).await;
}

#[tokio::test]
async fn every_text_fits_in_a_window_of_one_page() {
    walk((60, 24)).await;
}

#[tokio::test]
async fn every_text_fits_beside_the_compact_list() {
    walk((80, 24)).await;
}

#[tokio::test]
async fn every_text_fits_beside_the_list() {
    walk((100, 30)).await;
}

#[tokio::test]
async fn every_text_fits_in_a_wide_window() {
    walk((130, 44)).await;
}

#[test]
fn every_sheet_is_among_the_screens() {
    let shown: BTreeSet<&str> = screens().iter().filter_map(|s| s.sheet).collect();
    let missing: Vec<&&str> = SHEETS.iter().filter(|s| !shown.contains(*s)).collect();
    assert!(missing.is_empty(), "no screen of `screens()` opens {missing:?}");
}
