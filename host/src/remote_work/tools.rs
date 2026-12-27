//! The `remote` MCP server's tools: the same for every bot and every session, whatever is granted where (grants are
//! checked when a tool is called), so turning a computer on or off never changes what the agent was given
//! ([append-only](../../../docs/features/remote-computers.md#what-the-agent-is-told)). They stay deferrable: no
//! `anthropic/alwaysLoad`; the `<computers>` block names them for an agent that searches for its tools.

use serde_json::{Value, json};

pub const COMPUTERS: &str = "remote_computers";
pub const READ: &str = "remote_read";
pub const WRITE: &str = "remote_write";
pub const EDIT: &str = "remote_edit";
pub const GLOB: &str = "remote_glob";
pub const GREP: &str = "remote_grep";
pub const BASH: &str = "remote_bash";
pub const JOB: &str = "remote_job";
pub const COPY: &str = "remote_copy";
pub const SCREEN_TOOLS: &str = "remote_screen_tools";
pub const SCREEN: &str = "remote_screen";

/// Every tool's name, as the `<computers>` block lists them.
pub const NAMES: [&str; 11] = [COMPUTERS, READ, WRITE, EDIT, GLOB, GREP, BASH, JOB, COPY, SCREEN_TOOLS, SCREEN];

/// The tools that only read: a turn held to a ceiling, and a plan thread, get these alone.
pub const READS: [&str; 5] = [COMPUTERS, READ, GLOB, GREP, SCREEN_TOOLS];

pub const INSTRUCTIONS: &str = "Work on the user's other computers. Your own tools (Read, Edit, Bash…) stay on this \
computer; these work on the computer named by `computer`, inside the folders it granted you. A remote place is \
written `computer:/path`. remote_computers lists the computers you may use and what each allows.";

fn computer() -> Value {
    json!({"type": "string", "description": "The computer's name, as remote_computers lists it."})
}

fn path(what: &str) -> Value {
    json!({"type": "string", "description": format!("{what}: a full path on that computer, without the computer's name.")})
}

fn tool(name: &str, description: &str, properties: &Value, required: &[&str], read_only: bool) -> Value {
    let mut required: Vec<&str> = required.to_vec();
    // A copy names a computer on each side (`from`, `to`), not one for the whole call.
    if ![COMPUTERS, COPY].contains(&name) {
        required.insert(0, "computer");
    }
    json!({
        "name": name,
        "description": description,
        "inputSchema": {"type": "object", "properties": properties, "required": required},
        "annotations": {"readOnlyHint": read_only, "destructiveHint": !read_only, "openWorldHint": false},
    })
}

/// The server's tools.
pub fn tools() -> Value {
    let on = "On another computer named by `computer`:";
    json!([
        tool(
            COMPUTERS,
            "The user's other computers you may use: each one's name, whether it is online, what it \
            granted you (files, shell, screen), its granted folders, its OS and whether its screen can be used.",
            &json!({}),
            &[],
            true
        ),
        tool(
            READ,
            &format!(
                "{on} read a file's lines (2,000 from `offset` by default, numbered), an image, or a \
            folder's entries."
            ),
            &json!({"computer": computer(), "path": path("The file"),
                "offset": {"type": "integer", "description": "The first line, from 1."},
                "limit": {"type": "integer", "description": "How many lines."}}),
            &["path"],
            true
        ),
        tool(
            WRITE,
            &format!("{on} write a whole file (at most 1 MiB), replacing it."),
            &json!({"computer": computer(), "path": path("The file"), "content": {"type": "string"}}),
            &["path", "content"],
            false
        ),
        tool(
            EDIT,
            &format!(
                "{on} replace the one exact match of `old` in a file with `new` (or every match with \
            `replaceAll`)."
            ),
            &json!({"computer": computer(), "path": path("The file"), "old": {"type": "string"},
                "new": {"type": "string"}, "replaceAll": {"type": "boolean"}}),
            &["path", "old", "new"],
            false
        ),
        tool(
            GLOB,
            &format!(
                "{on} the files under `path` matching a glob (`**/*.ts`), newest first, .gitignore \
            respected."
            ),
            &json!({"computer": computer(), "path": path("The folder"), "pattern": {"type": "string"}}),
            &["path", "pattern"],
            true
        ),
        tool(
            GREP,
            &format!("{on} search files under `path` for a regex, ripgrep-style."),
            &json!({"computer": computer(), "path": path("The folder or file"), "pattern": {"type": "string"},
                "glob": {"type": "string", "description": "Only files matching this glob."},
                "mode": {"type": "string", "enum": ["files", "content", "count"]},
                "context": {"type": "integer", "description": "Lines around each match (content mode)."},
                "ignoreCase": {"type": "boolean"}}),
            &["path", "pattern"],
            true
        ),
        tool(
            BASH,
            &format!(
                "{on} run a shell command in `cwd`, a granted folder. It waits up to `timeout` seconds \
            (120 by default, 600 at most), then the command goes on as a background job; `background` returns its \
            job id at once."
            ),
            &json!({"computer": computer(), "command": {"type": "string"}, "cwd": path("The folder to run in"),
                "timeout": {"type": "integer"}, "background": {"type": "boolean"}}),
            &["command", "cwd"],
            false
        ),
        tool(
            JOB,
            &format!("{on} a background job's new output, or stop it."),
            &json!({"computer": computer(), "id": {"type": "string", "description": "The job id remote_bash gave."},
                "action": {"type": "string", "enum": ["output", "stop"]}}),
            &["id"],
            false
        ),
        tool(
            COPY,
            "Copy a file or folder between this computer (no `computer`) and another, or between two other \
            computers: up to 2 GiB. A folder's git-ignored files, links and .git are left out, and the answer names \
            them; copy any but .git by its own path.",
            &json!({"from": place(), "to": place()}),
            &["from", "to"],
            false
        ),
        tool(
            SCREEN_TOOLS,
            &format!("{on} the tools that see and control its screen (they differ by OS), to call with remote_screen."),
            &json!({"computer": computer()}),
            &[],
            true
        ),
        tool(
            SCREEN,
            &format!(
                "{on} calls one of its screen tools (remote_screen_tools lists them) with its arguments. One bot \
            uses a computer's screen at a time; the user there sees who."
            ),
            &json!({"computer": computer(), "tool": {"type": "string", "description": "A tool remote_screen_tools listed."},
                "args": {"type": "object", "description": "That tool's arguments."}}),
            &["tool"],
            false
        ),
    ])
}

fn place() -> Value {
    json!({"type": "object", "properties": {
        "computer": {"type": "string", "description": "The computer's name; leave it out for this computer."},
        "path": {"type": "string", "description": "A full path on that computer."}},
        "required": ["path"]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_name_no_computer_and_load_on_demand() {
        let tools = tools();
        let list = tools.as_array().expect("a list");
        assert_eq!(list.iter().map(|t| t["name"].as_str().expect("named")).collect::<Vec<_>>(), NAMES);
        for t in list {
            assert!(t.get("_meta").is_none(), "deferrable: no alwaysLoad");
            let name = t["name"].as_str().expect("named");
            if [COMPUTERS, COPY].contains(&name) {
                let required = t["inputSchema"]["required"].as_array().expect("a list");
                assert!(!required.contains(&json!("computer")), "{name} has no top-level computer");
            } else {
                assert!(t["description"].as_str().expect("described").starts_with("On another computer named by"));
                assert_eq!(t["inputSchema"]["required"][0], "computer");
            }
            assert_eq!(t["annotations"]["readOnlyHint"], READS.contains(&name), "{name}");
        }
    }
}
