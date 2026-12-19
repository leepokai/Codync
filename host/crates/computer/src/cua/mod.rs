//! The computer-use driver: cua-driver (MIT, <https://github.com/trycua/cua>), pinned in
//! `packaging/cua-driver/driver.json`. It works on apps in the background, by accessibility element where it can.
//! On Windows and Linux this crate runs it ([`Daemon`]). On macOS Codync Screen does, since macOS counts the driver's
//! Accessibility and Screen Recording use as its parent's, and the caller implements [`Driver`] over its connection.

#[cfg(not(target_os = "macos"))]
mod daemon;

#[cfg(not(target_os = "macos"))]
pub use daemon::{Daemon, executable};

use anyhow::Result;
use serde_json::{Value, json};
use std::future::Future;
use std::sync::LazyLock;
use std::time::Duration;

/// The tools bots get (`packaging/cua-driver/tools.mjs`), listed as-is when the driver can't start.
static TOOLS: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).expect("tools.json is valid JSON"));
/// The longest one call may take: the host's MCP bridge gives up at 60 s.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(55);
/// Content text shorter than this is a summary; the data is then only in `structuredContent`.
const SUMMARY_LEN: usize = 400;

/// A way to the running driver.
pub trait Driver: Sync {
    /// Its tools, as MCP's `tools/list` has them.
    fn list(&self) -> impl Future<Output = Result<Vec<Value>>> + Send;
    /// One tool's MCP `CallToolResult`. `args` already name `session`.
    fn call(&self, session: &str, name: &str, args: Value) -> impl Future<Output = Result<Value>> + Send;
}

pub fn offered(name: &str) -> bool {
    TOOLS.iter().any(|t| t["name"] == name)
}

pub fn read_only(name: &str) -> bool {
    TOOLS.iter().any(|t| t["name"] == name && t["annotations"]["readOnlyHint"] == true)
}

/// The offered tools, stored with this crate.
pub fn stored_tools() -> Vec<Value> {
    TOOLS.clone()
}

/// The offered tools with the running driver's own descriptions for this platform, or the stored ones when it can't
/// be reached.
pub async fn tools(driver: &impl Driver) -> Vec<Value> {
    match driver.list().await {
        Ok(tools) => {
            let offered = |t: &&Value| t["name"].as_str().is_some_and(offered);
            let tools: Vec<Value> = tools.iter().filter(offered).map(listed_tool).collect();
            if tools.is_empty() { stored_tools() } else { tools }
        }
        Err(e) => {
            tracing::debug!(error = format!("{e:#}"), "listing the stored driver tools");
            stored_tools()
        }
    }
}

/// Runs one driver tool in `session`, which has its own window snapshots and zoom: `{content, isError?}` for the agent.
pub async fn call(driver: &impl Driver, session: &str, name: &str, args: Value) -> Result<Value> {
    let mut result = driver.call(session, name, in_session(session, args)).await?;
    let mut out = json!({"content": agent_content(&mut result)});
    if result["isError"] == true {
        out["isError"] = true.into();
    }
    Ok(out)
}

/// The call's arguments in `session`, whatever session the agent named: every driver tool takes `session`, and without
/// it calls share their connection's state (on macOS everyone's, as they all go through Codync Screen's one
/// connection).
fn in_session(session: &str, mut args: Value) -> Value {
    if !args.is_object() {
        args = json!({});
    }
    args["session"] = session.into();
    args
}

/// The tool result as the agent reads it. Most tools put their data in `structuredContent` and
/// only a summary in `content`, which some agents never look past, so a short summary gets the
/// data as text. Window snapshots spell out their element tokens (`<snapshot_id>:<index>`).
fn agent_content(result: &mut Value) -> Value {
    let mut content = match result["content"].take() {
        Value::Array(c) => c,
        _ => vec![],
    };
    let structured = &result["structuredContent"];
    let text_len: usize = content.iter().filter_map(|c| c["text"].as_str()).map(str::len).sum();
    if let Some(id) = structured["snapshot_id"].as_str() {
        let line = format!("element_token for element [N] in this snapshot: {id}:N");
        content.push(json!({"type": "text", "text": line}));
    } else if text_len < SUMMARY_LEN && structured.as_object().is_some_and(|s| !s.is_empty()) {
        content.push(json!({"type": "text", "text": structured.to_string()}));
    }
    Value::Array(content)
}

/// A tool without the fields only the driver uses (`_meta`).
fn listed_tool(t: &Value) -> Value {
    json!({"name": t["name"], "description": t["description"], "inputSchema": t["inputSchema"], "annotations": t["annotations"]})
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;

    /// A driver that answers `reply` to everything, or can't be reached.
    struct Fake(Option<Value>);

    #[expect(clippy::unused_async_trait_impl, reason = "the fake answers at once; `Driver` is async for real ones")]
    impl Driver for Fake {
        async fn list(&self) -> Result<Vec<Value>> {
            let Some(tools) = &self.0 else { bail!("Codync Screen isn't running") };
            Ok(tools.as_array().unwrap().clone())
        }
        async fn call(&self, session: &str, name: &str, args: Value) -> Result<Value> {
            if self.0.is_none() {
                bail!("Codync Screen isn't running");
            }
            assert_eq!(args["session"], session);
            Ok(json!({"content": [{"type": "text", "text": name}], "isError": name == "zoom"}))
        }
    }

    #[tokio::test]
    async fn only_offered_tools_are_listed_and_the_stored_ones_without_a_driver() {
        let click = json!({"name": "click", "description": "d", "inputSchema": {}, "annotations": {}, "_meta": {}});
        let listed = tools(&Fake(Some(json!([click, {"name": "kill_app"}])))).await;
        assert_eq!(listed, [json!({"name": "click", "description": "d", "inputSchema": {}, "annotations": {}})]);
        assert_eq!(tools(&Fake(None)).await, stored_tools());
        assert_eq!(tools(&Fake(Some(json!([])))).await, stored_tools());
    }

    #[tokio::test]
    async fn a_call_runs_in_its_callers_session_and_says_when_it_failed() {
        let driver = Fake(Some(json!([])));
        let args = json!({"session": "codync-other"});
        let done = call(&driver, "codync-mika", "click", args.clone()).await.unwrap();
        assert_eq!(done, json!({"content": [{"type": "text", "text": "click"}]}));
        assert_eq!(call(&driver, "codync-mika", "zoom", args).await.unwrap()["isError"], true);
        assert!(call(&Fake(None), "codync-mika", "click", json!({})).await.is_err(), "no driver, no answer");
    }

    #[test]
    fn calls_run_in_their_own_session() {
        let args = in_session("codync-mika", json!({"window_id": 4, "session": "codync-other"}));
        assert_eq!(args, json!({"window_id": 4, "session": "codync-mika"}));
        assert_eq!(in_session("codync-mika", Value::Null), json!({"session": "codync-mika"}));
    }

    #[test]
    fn stored_tools_say_which_only_look() {
        assert!(offered("click") && !read_only("click"));
        assert!(read_only("get_window_state") && read_only("list_windows"));
        assert!(!offered("bring_to_front") && !offered("kill_app") && !offered("clipboard_read"));
    }

    #[test]
    fn summaries_get_their_data_and_snapshots_their_tokens() {
        let mut r = json!({"content": [{"type": "text", "text": "Found 2 window(s)."}], "structuredContent": {"windows": [1, 2]}});
        assert_eq!(agent_content(&mut r)[1]["text"], r#"{"windows":[1,2]}"#);
        let mut r = json!({"content": [{"type": "image", "data": "x"}, {"type": "text", "text": "- [0] AXWindow"}], "structuredContent": {"snapshot_id": "s00000002", "elements": []}});
        let c = agent_content(&mut r);
        assert_eq!(c.as_array().unwrap().len(), 3);
        assert!(c[2]["text"].as_str().unwrap().ends_with("s00000002:N"));
        let long = "x".repeat(SUMMARY_LEN);
        let mut r = json!({"content": [{"type": "text", "text": long}], "structuredContent": {"apps": []}});
        assert_eq!(agent_content(&mut r).as_array().unwrap().len(), 1, "the text already has the data");
    }
}
