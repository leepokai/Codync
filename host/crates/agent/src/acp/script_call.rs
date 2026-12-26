//! Which action a request is about when a script made the call. OpenCode's Code Mode runs a script in its `execute`
//! tool, and every call the script makes asks by itself, on the script's own tool call: each request says the script,
//! and up to 2.6.7 nothing of the call that asks. Two ways to say it are proposed upstream, neither released
//! (docs/upstream-agents/opencode.md, "Code Mode approvals"): [`from_details`] and [`from_parent`] read one each, and
//! whichever loses is deleted once OpenCode ships the other.

use serde_json::Value;

/// OpenCode's tool that runs a script.
const SCRIPT_TOOL: &str = "execute";
/// `_meta` of a request on the script's call that adds the action (anomalyco/opencode#67581).
const DETAILS: &str = "opencode/codemode-permission";
/// `_meta` of a request on a call of its own that names the script's (anomalyco/opencode#67595).
const PARENT: &str = "opencode/parent-tool-call";

/// The call inside a script that a request is about, as far as the agent says.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ScriptCall {
    /// What it does, by OpenCode's name for the permission: `shell`, `edit`, an MCP tool as `<server>_<tool>`.
    pub action: Option<String>,
    /// The MCP server and its tool, when the agent names them apart.
    pub mcp: Option<(String, String)>,
    /// What it does it with. `None` when the agent sent nothing: the action alone doesn't say which call it is.
    pub input: Option<Value>,
    /// The script's own tool call, when the request is on another.
    pub script: Option<String>,
}

impl ScriptCall {
    /// What a request's `toolCall` says of the call in a script it is about; `None` when no script made it.
    pub(super) fn parse(tool: &Value) -> Option<Self> {
        from_details(tool).or_else(|| from_parent(tool)).or_else(|| unsaid(tool))
    }

    /// Whether the agent says which call it is: what it does, and with what.
    pub const fn told(&self) -> bool {
        self.action.is_some() && self.input.is_some()
    }
}

/// `{requestID, action, input, mcp?: {server, tool}}` beside the script's own title and input.
fn from_details(tool: &Value) -> Option<ScriptCall> {
    let details = tool["_meta"][DETAILS].as_object()?;
    let text = |value: &Value| value.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let mcp = details.get("mcp").and_then(|mcp| Some((text(&mcp["server"])?, text(&mcp["tool"])?)));
    Some(ScriptCall {
        action: details.get("action").and_then(text),
        input: details.get("input").and_then(|input| said(input, mcp.is_some())),
        mcp,
        script: None,
    })
}

/// The nested call as the request's own tool call: `name` its action, `rawInput` what its permission says of it (an MCP
/// call's arguments under `input`).
fn from_parent(tool: &Value) -> Option<ScriptCall> {
    let script = tool["_meta"][PARENT].as_str()?;
    let (input, arguments) = match &tool["rawInput"] {
        input if input["input"].is_object() => (&input["input"], true),
        input => (input, false),
    };
    Some(ScriptCall {
        action: tool["name"].as_str().filter(|name| !name.is_empty()).map(str::to_owned),
        mcp: None,
        input: said(input, arguments),
        script: Some(script.to_owned()),
    })
}

/// Only the script: OpenCode names the tool on the request (`name`) and sends the script as its input.
fn unsaid(tool: &Value) -> Option<ScriptCall> {
    (tool["name"] == SCRIPT_TOOL && tool["rawInput"]["code"].is_string()).then(ScriptCall::default)
}

/// `input` where it says something: empty only when it is a tool's own `arguments`, one called with none.
fn said(input: &Value, arguments: bool) -> Option<Value> {
    input.as_object().filter(|map| arguments || !map.is_empty()).map(|_| input.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A request of OpenCode 2.6.7, `more` over it.
    fn request(more: &Value) -> Value {
        let mut tool = json!({"toolCallId": "call_1", "name": "execute", "title": "execute", "kind": "other",
            "rawInput": {"code": "await tools.demo.echo({text: 'a'})"}, "locations": []});
        for (key, value) in more.as_object().expect("an object") {
            tool[key] = value.clone();
        }
        tool
    }

    #[test]
    fn a_script_alone_says_nothing_of_its_call() {
        let call = ScriptCall::parse(&request(&json!({}))).expect("a script's");
        assert_eq!(call, ScriptCall::default());
        assert!(!call.told());
        let command = json!({"toolCallId": "c", "name": "shell", "kind": "execute", "rawInput": {"command": "ls"}});
        assert_eq!(ScriptCall::parse(&command), None);
        let named_alike = json!({"toolCallId": "c", "title": "execute", "rawInput": {"code": "1"}});
        assert_eq!(ScriptCall::parse(&named_alike), None, "another agent's tool of that title");
    }

    /// As anomalyco/opencode#67581 sends them (its tests, 2026-12-23).
    #[test]
    fn details_beside_the_script_say_the_call() {
        let details = |details: Value| {
            ScriptCall::parse(&request(&json!({"_meta": {"opencode/codemode-permission": details}}))).expect("a call")
        };
        let mcp = details(json!({"requestID": "per_1", "action": "probe_echo_with_dot", "input": {"value": "first"},
            "mcp": {"server": "probe", "tool": "echo.with.dot"}}));
        assert_eq!(mcp.mcp, Some(("probe".into(), "echo.with.dot".into())));
        assert_eq!((mcp.input.clone(), mcp.script.clone()), (Some(json!({"value": "first"})), None));
        assert!(mcp.told());
        let bare = details(json!({"action": "probe_now", "input": {}, "mcp": {"server": "probe", "tool": "now"}}));
        assert!(bare.told(), "a tool called with no arguments");
        // A shell command's permission has no metadata, so its details are empty.
        let shell = details(json!({"requestID": "per_2", "action": "shell", "input": {}}));
        assert_eq!(shell.action.as_deref(), Some("shell"));
        assert!(!shell.told(), "which command isn't said");
    }

    /// As anomalyco/opencode#67595 sends them (its tests, 2026-12-01).
    #[test]
    fn a_call_of_its_own_names_the_scripts() {
        let own = json!({"toolCallId": "per_1", "name": "probe_echo", "title": "probe_echo",
            "rawInput": {"input": {"value": "first"}}, "_meta": {"opencode/parent-tool-call": "call_1"}});
        let call = ScriptCall::parse(&own).expect("a call");
        assert_eq!(call.action.as_deref(), Some("probe_echo"));
        assert_eq!((call.input.clone(), call.script.as_deref()), (Some(json!({"value": "first"})), Some("call_1")));
        let shell = json!({"toolCallId": "per_2", "name": "shell", "rawInput": {},
            "_meta": {"opencode/parent-tool-call": "call_1"}});
        assert!(!ScriptCall::parse(&shell).expect("a call").told());
    }
}
