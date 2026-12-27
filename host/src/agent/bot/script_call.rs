//! The approval card of a call a script made (OpenCode's Code Mode, `codync_agent::acp::ScriptCall`): the call itself
//! where the agent says it, else the whole script and that the agent doesn't say which of its actions asks. Codync
//! never guesses the call from the script: what a card says is what the user approves.

use super::own_tool::own_server;
use super::tool_input;
use codync_agent::acp::{Permission, ScriptCall};
use codync_agent::events::{ToolCall, ToolContent};
use codync_agent::mcp_names::Renamed;
use serde_json::{Value, json};
use std::collections::HashMap;

/// What an untold card says under its request, in English: the apps show it in their language, line by line (`note`).
pub(super) const UNTOLD: &str = "The agent doesn't say which action in this script it is asking about. Allow it only if you're fine with everything the script does.";
/// The line after it on a card that offers to always allow it.
pub(super) const ALWAYS: &str = "Always allow would also cover later calls of that action.";

/// The line before that on a card that has only the start of its script, or none of it.
pub(super) const PARTLY: &str = "This card doesn't show the whole script.";

/// The scripts the running calls started with, by tool call: a request on a call of its own names its script's call
/// without the script, and that call's entry keeps only the start of a long one.
#[derive(Default)]
pub(crate) struct Scripts(HashMap<String, Script>);

/// A script's arguments as a card shows them, and whether some of them didn't fit.
struct Script {
    arguments: Value,
    cut: bool,
}

impl Scripts {
    /// Keeps the script `call` runs, until the call ends.
    pub(crate) fn hear(&mut self, call: &ToolCall) {
        if matches!(call.status.as_deref(), Some("completed" | "failed")) {
            self.0.remove(&call.id);
        } else if let Some(input) = call.input.as_ref().filter(|input| input["code"].is_string())
            && let (Some(arguments), cut) = tool_input::whole(input)
        {
            self.0.insert(call.id.clone(), Script { arguments, cut });
        }
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

/// How much a card in a script says of its call, for analytics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// What it does and with what, from the agent or the script's only call.
    Call,
    /// The change it makes to a file.
    Change,
    /// Only what kind of action it is.
    Action,
    /// Nothing but the script.
    Script,
}

impl Told {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Call => "call",
            Self::Change => "change",
            Self::Action => "action",
            Self::Script => "script",
        }
    }
}

/// `permission` with the call it is about in the place of the script, where the agent says which.
pub(super) fn asked(mut permission: Permission, renamed: &Renamed) -> Permission {
    let Some(call) = &permission.script else { return permission };
    let Some(action) = call.action.as_deref() else { return permission };
    let tool = &mut permission.tool;
    tool.title = Some(title(call, action, renamed));
    tool.kind = Some(kind(action).to_owned());
    let nothing = json!({});
    let said = call.input.as_ref().unwrap_or(&nothing);
    let mut changes = false;
    // The same words again, for a client that reads no `_meta`.
    if let Some(content) = &mut tool.content {
        content.retain(|item| !matches!(item, ToolContent::Text(text) if repeats(text, action, said)));
        changes = content.iter().any(|item| matches!(item, ToolContent::Diff { .. }));
    }
    let Some(mut input) = call.input.clone() else { return permission };
    // The changes, which the request shows as such.
    if let Some(input) = input.as_object_mut().filter(|_| changes) {
        input.remove("files");
    }
    permission.command = input["command"].as_str().filter(|_| action == "shell").map(str::to_owned);
    tool.input = Some(input);
    permission
}

/// The title the call would have by itself: an MCP tool's as `tool_label::parse` reads it, else its action.
fn title(call: &ScriptCall, action: &str, renamed: &Renamed) -> String {
    let word = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let named = call.mcp.as_ref().map(|(server, tool)| (server.as_str(), tool.as_str()));
    match named.or_else(|| own_server(action, renamed)) {
        Some((server, tool)) if word(server) && word(tool) => format!("mcp__{server}__{tool}"),
        _ => action.to_owned(),
    }
}

/// ACP's kind of OpenCode's permission `action`.
fn kind(action: &str) -> &'static str {
    match action {
        "shell" => "execute",
        "edit" => "edit",
        "read" => "read",
        "glob" | "grep" => "search",
        "webfetch" | "websearch" => "fetch",
        _ => "other",
    }
}

fn repeats(text: &str, action: &str, input: &Value) -> bool {
    let said = text.strip_prefix(action).and_then(|rest| rest.strip_prefix('\n'));
    said.and_then(|json| serde_json::from_str::<Value>(json).ok()).is_some_and(|said| said == *input)
}

/// Completes `card`, a request of a call in a script, with what its other parts don't say: the script where the request
/// itself has none (from `scripts`, else the start of it that its running call's entry keeps: `input`), the files it
/// names, and that the agent doesn't say which call it is. How much the agent said, and whether some of the script
/// isn't on the card; `None` for a request no script made.
pub(super) fn complete(
    card: &mut Value,
    permission: &Permission,
    scripts: &Scripts,
    input: Option<&Value>,
) -> Option<(Told, bool)> {
    let call = permission.script.as_ref()?;
    // A script that is one call of Codync's own is labeled as that call (`own_tool::Spelling::read`).
    if call.told() || (call.action.is_none() && card["tool"].is_object()) {
        return Some((Told::Call, false));
    }
    if card["diffs"].as_array().is_some_and(|diffs| !diffs.is_empty()) {
        return Some((Told::Change, false));
    }
    let (mut cut, mut partly) = (false, false);
    if card["arguments"]["code"].is_null() {
        if let Some(script) = scripts.0.get(call.script.as_ref().unwrap_or(&permission.tool.id)) {
            card["arguments"] = script.arguments.clone();
            cut = script.cut;
        } else {
            // A host that took the agent over never heard the script: a step's cut value ends in `…`.
            partly = input.and_then(|input| input["code"].as_str()).is_none_or(|code| code.ends_with('…'));
            if let Some(input) = input.filter(|input| input.is_object()) {
                card["arguments"] = input.clone();
            }
        }
    }
    let files = permission.tool.locations.as_ref().and_then(Value::as_array).into_iter().flatten();
    let said = card["detail"].as_str().filter(|detail| !detail.is_empty());
    let lines: Vec<&str> = said.into_iter().chain(files.filter_map(|file| file["path"].as_str())).collect();
    card["detail"] = lines.join("\n").into();
    let always = permission.options.iter().any(|o| o.kind.as_deref() == Some("allow_always"));
    let note = [(true, UNTOLD), (partly, PARTLY), (always, ALWAYS)];
    card["note"] = note.iter().filter(|(said, _)| *said).map(|(_, line)| *line).collect::<Vec<_>>().join("\n").into();
    Some((if call.action.is_some() { Told::Action } else { Told::Script }, cut || partly))
}

#[cfg(test)]
mod tests {
    use super::super::approval_request::card;
    use super::*;
    use codync_network::Access;

    const CODE: &str = "await Promise.all([tools.demo.echo({text: 'a'}), tools.shell({command: 'ls'})])";

    /// The card of OpenCode's request for a call in a script, `more` over what 2.6.7 sends, that may always allow it.
    fn asks(more: &Value) -> Value {
        let mut call = json!({"toolCallId": "call_1", "name": "execute", "title": "execute", "kind": "other",
            "rawInput": {"code": CODE}, "locations": []});
        for (key, value) in more.as_object().expect("an object") {
            call[key] = value.clone();
        }
        let options = json!([{"optionId": "once", "name": "Allow once", "kind": "allow_once"},
            {"optionId": "always", "name": "Always allow", "kind": "allow_always"}]);
        let params = json!({"sessionId": "s", "toolCall": call, "options": options});
        card(&Permission::parse(&params), "execute", "/srv/app", Access::Allow, &Scripts::default()).0
    }

    #[test]
    fn a_script_whose_asking_call_isnt_said_shows_whole_and_says_so() {
        let card = asks(&json!({}));
        assert_eq!(card["arguments"], json!({"code": CODE}));
        assert_eq!((&card["title"], &card["command"]), (&json!("execute"), &Value::Null), "no call is guessed");
        assert_eq!(card["note"], format!("{UNTOLD}\n{ALWAYS}"));
        assert_eq!(card["summary"], Value::Null, "nor on the line it folds to once answered");
        assert_eq!(card["options"].as_array().map(Vec::len), Some(2), "the agent's own answers stay");
        let reads = asks(&json!({"locations": [{"path": "/srv/other/.env"}]}));
        assert_eq!(reads["detail"], "/srv/other/.env", "the file the request names");
    }

    #[test]
    fn a_long_script_a_request_only_names_is_whole_or_said_not_to_be() {
        let code = format!("{}await tools.shell({{command: 'ls'}})", "// a line of the script\n".repeat(100));
        let request = Permission::parse(&json!({"options": [], "toolCall": {"toolCallId": "per_1", "name": "shell",
            "title": "shell", "rawInput": {}, "_meta": {"opencode/parent-tool-call": "call_1"}}}));
        let says = |scripts: &Scripts, input: Option<&Value>| {
            let mut card = json!({"arguments": {}});
            let (told, cut) = complete(&mut card, &request, scripts, input).expect("a script's");
            assert_eq!(told, Told::Action);
            (card["arguments"]["code"].take(), card["note"].take(), cut)
        };
        let step = |more: Value| {
            let mut call = json!({"toolCallId": "call_1", "status": "in_progress"});
            call.as_object_mut().expect("an object").extend(more.as_object().expect("an object").clone());
            ToolCall::parse(&call)
        };
        let mut scripts = Scripts::default();
        scripts.hear(&step(json!({"rawInput": {"code": code}})));
        scripts.hear(&step(json!({})));
        let start = tool_input::kept(&json!({"code": code}));
        assert_eq!(says(&scripts, start.as_ref()), (json!(code), json!(UNTOLD), false));
        scripts.hear(&step(json!({"status": "completed"})));
        let partly = json!(format!("{UNTOLD}\n{PARTLY}"));
        let (shown, note, cut) = says(&scripts, start.as_ref());
        assert!(shown.as_str().is_some_and(|shown| shown.ends_with('…')));
        assert_eq!((note, cut), (partly.clone(), true), "a host that took the agent over has only its start");
        assert_eq!(says(&scripts, None), (Value::Null, partly, true));
        assert_eq!(says(&scripts, Some(&json!({"code": CODE}))), (json!(CODE), json!(UNTOLD), false));
        scripts.hear(&step(json!({"rawInput": {"code": "x".repeat(tool_input::MAX_CARD)}})));
        assert!(says(&scripts, None).2, "past what a card holds");
    }

    #[test]
    fn a_change_a_script_asks_for_shows_itself() {
        let diff = json!([{"type": "diff", "path": "/srv/app/a.txt", "oldText": "a\n", "newText": "b\n"}]);
        let card = asks(&json!({"content": diff.clone()}));
        assert_eq!(card["diffs"][0]["path"], "/srv/app/a.txt");
        assert_eq!(card["note"], Value::Null);
        let details = json!({"action": "edit", "input": {"files": [{"file": "a.txt", "patch": "…"}]}});
        let card = asks(&json!({"content": diff, "_meta": {"opencode/codemode-permission": details}}));
        assert_eq!((&card["toolKind"], &card["arguments"]), (&json!("edit"), &json!({})), "the change is said once");
    }

    #[test]
    fn a_call_the_agent_says_takes_the_scripts_place() {
        let input = json!({"text": "a"});
        let text = format!("demo_echo\n{input:#}");
        let details = json!({"requestID": "per_1", "action": "demo_echo", "input": input});
        let card = asks(&json!({"content": [{"type": "content", "content": {"type": "text", "text": text}}],
            "_meta": {"opencode/codemode-permission": details}}));
        assert_eq!((&card["title"], &card["arguments"]), (&json!("demo_echo"), &input));
        assert_eq!((&card["detail"], &card["note"]), (&json!(""), &Value::Null), "said once");
        let own = asks(&json!({"toolCallId": "per_1", "name": "shell", "title": "shell",
            "rawInput": {"command": "ls"}, "_meta": {"opencode/parent-tool-call": "call_1"}}));
        assert_eq!((&own["command"], &own["toolKind"]), (&json!("ls"), &json!("execute")));
        assert_eq!(own["summary"]["text"], "ls", "the line it folds to once answered is the call's too");
    }

    #[test]
    fn an_action_without_what_it_does_it_with_is_untold() {
        let details = json!({"requestID": "per_1", "action": "shell", "input": {}});
        let card = asks(&json!({"content": [{"type": "content", "content": {"type": "text", "text": "shell\n{}"}}],
            "_meta": {"opencode/codemode-permission": details}}));
        assert_eq!(card["detail"], "");
        assert_eq!((&card["title"], &card["arguments"]), (&json!("shell"), &json!({"code": CODE})));
        assert!(card["note"].is_string());
    }

    #[test]
    fn an_mcp_call_is_titled_as_one_by_itself() {
        let call = |more: Value| {
            let params = json!({"toolCall": {"toolCallId": "c", "name": "execute", "rawInput": {"code": CODE},
                "_meta": {"opencode/codemode-permission": more}}});
            asked(Permission::parse(&params), &Renamed::new()).tool.title.expect("a title")
        };
        let mcp = json!({"action": "a_b_c", "input": {}, "mcp": {"server": "a_b", "tool": "c"}});
        assert_eq!(call(mcp), "mcp__a_b__c");
        assert_eq!(call(json!({"action": "memory_read_memory", "input": {}})), "mcp__memory__read_memory");
        assert_eq!(call(json!({"action": "demo_echo", "input": {}})), "demo_echo", "no server is guessed");
    }
}
