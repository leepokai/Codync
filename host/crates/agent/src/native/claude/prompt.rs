//! An ACP prompt as the content of Claude Code's user message, and a saved session's transcript as the updates that
//! replay it (`session/load`).

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// ACP content blocks as Anthropic content blocks.
pub fn content(prompt: &Value) -> Value {
    let blocks = prompt.as_array().into_iter().flatten().filter_map(block);
    Value::Array(blocks.collect())
}

fn block(b: &Value) -> Option<Value> {
    match b["type"].as_str()? {
        "text" => Some(json!({"type": "text", "text": b["text"]})),
        "image" => Some(json!({"type": "image",
            "source": {"type": "base64", "media_type": b["mimeType"], "data": b["data"]}})),
        "resource" => {
            let resource = &b["resource"];
            let uri = resource["uri"].as_str().unwrap_or_default();
            let text = resource["text"].as_str()?;
            Some(json!({"type": "text", "text": format!("<context ref=\"{uri}\">\n{text}\n</context>")}))
        }
        "resource_link" => {
            let uri = b["uri"].as_str()?;
            let name = b["name"].as_str().unwrap_or(uri);
            Some(json!({"type": "text", "text": format!("[@{name}]({uri})")}))
        }
        _ => None,
    }
}

/// Whether `prompt` runs Claude Code's `/compact`, alone or with what its summary should keep.
pub fn compacts(prompt: &Value) -> bool {
    prompt[0]["text"].as_str().is_some_and(|text| text.split_whitespace().next() == Some("/compact"))
}

/// Where Claude Code keeps its sessions: `$CLAUDE_CONFIG_DIR/projects`, else `~/.claude/projects`.
fn projects_dir() -> Option<PathBuf> {
    let base =
        std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| Some(dirs::home_dir()?.join(".claude")));
    base.map(|b| b.join("projects"))
}

/// The transcript of session `id`: in the folder of `cwd` first, else wherever Claude Code filed it.
fn find_transcript(id: &str, cwd: &Path) -> Option<PathBuf> {
    let projects = projects_dir()?;
    let file = format!("{id}.jsonl");
    let own = projects.join(folder_name(cwd)).join(&file);
    if own.is_file() {
        return Some(own);
    }
    std::fs::read_dir(&projects).ok()?.flatten().map(|d| d.path().join(&file)).find(|p| p.is_file())
}

/// Session `id`'s transcript ([`find_transcript`]), looked up off the async runtime: it may list every project folder.
pub async fn transcript(id: &str, cwd: &Path) -> Option<PathBuf> {
    let (id, cwd) = (id.to_owned(), cwd.to_owned());
    tokio::task::spawn_blocking(move || find_transcript(&id, &cwd)).await.ok().flatten()
}

/// How many compactions session `id`'s transcript holds (its `compact_boundary` lines); 0 for a new session.
pub async fn compactions(id: &str, cwd: &Path) -> u32 {
    let Some(path) = transcript(id, cwd).await else { return 0 };
    let Ok(text) = tokio::fs::read_to_string(&path).await else { return 0 };
    let count = text.lines().filter(|l| l.contains("\"compact_boundary\"")).count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// Claude Code's folder name for a working directory: every character but letters and digits becomes `-`.
fn folder_name(cwd: &Path) -> String {
    cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// The transcript's lines a replay reads: the conversation, without Claude Code's own notes to itself (`isMeta`).
pub fn replay_lines(text: &str) -> impl Iterator<Item = Value> + '_ {
    text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|l| {
        (matches!(l["type"].as_str(), Some("user" | "assistant")) && l["isMeta"] != true)
            || l["subtype"] == "compact_boundary"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acp_blocks_become_claude_blocks() {
        let prompt = json!([
            {"type": "text", "text": "Look"},
            {"type": "image", "mimeType": "image/png", "data": "AAA"},
            {"type": "resource", "resource": {"uri": "file:///a.md", "text": "# A"}},
            {"type": "resource_link", "uri": "file:///b.rs", "name": "b.rs"},
            {"type": "audio", "data": "x"},
        ]);
        let content = content(&prompt);
        assert_eq!(content[0], json!({"type": "text", "text": "Look"}));
        assert_eq!(content[1]["source"], json!({"type": "base64", "media_type": "image/png", "data": "AAA"}));
        assert_eq!(content[2]["text"], "<context ref=\"file:///a.md\">\n# A\n</context>");
        assert_eq!(content[3]["text"], "[@b.rs](file:///b.rs)");
        assert_eq!(content.as_array().map(Vec::len), Some(4));
    }

    #[test]
    fn only_the_command_itself_compacts() {
        let says = |text: &str| compacts(&json!([{"type": "text", "text": text}]));
        assert!(says("/compact") && says("/compact keep every path"));
        assert!(!says("/compacted") && !says("run /compact"));
        assert!(!compacts(&json!([])));
    }

    #[test]
    fn a_folder_is_named_as_claude_code_names_it() {
        assert_eq!(folder_name(Path::new("/home/me/my.app")), "-home-me-my-app");
    }

    #[test]
    fn a_replay_leaves_out_meta_lines_and_bookkeeping() {
        let text = [
            r#"{"type":"summary","summary":"x"}"#,
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"<reminder>"}}"#,
            r#"{"type":"user","message":{"role":"user","content":"hi"}}"#,
            r#"{"type":"assistant","message":{"id":"m","content":[{"type":"text","text":"hello"}]}}"#,
        ]
        .join("\n");
        let kinds: Vec<Value> = replay_lines(&text).map(|l| l["type"].clone()).collect();
        assert_eq!(kinds, [json!("user"), json!("assistant")]);
    }
}
