//! What an approval card shows of the request it asks about: all of it, each thing once. The user answers on what the
//! card says, so nothing is left out unless it is past [`tool_input::MAX_CARD`], and then the card says how much.

use super::request_summary;
use super::tool_entry::{calls, merge_tool_content};
use super::tool_input;
use super::updates::permission_card;
use codync_agent::acp::Permission;
use codync_agent::events::{ToolCall, ToolContent};
use codync_network::Access;
use serde_json::{Value, json};

/// The approval card of a request that is on no entry of the bot's own (a side agent's, `chat::side`): its data, and
/// whether some of the request didn't fit.
pub(crate) fn card(permission: &Permission, title: &str, cwd: &str, held: Access) -> (Value, bool) {
    let mut card = permission_card(permission, title, cwd, held);
    let cut = complete(&mut card, &permission.tool, None);
    request_summary::write(&mut card);
    (card, cut)
}

/// Completes `card` with the request of `tool`: its own text (`detail`), each file's change (`diffs`) and its whole
/// `arguments` without what another part already says (its `input` stays a step's, which older apps read). What the
/// agent left out of the request comes from the entry of the `running` call. Whether some of it didn't fit.
pub(super) fn complete(card: &mut Value, tool: &ToolCall, running: Option<&Value>) -> bool {
    if calls(card, "chat", Some("report_conclusion")) {
        return false;
    }
    let mut shown = json!({"output": "", "diffs": []});
    let mut cut = merge_tool_content(&mut shown, tool.content.as_deref(), tool_input::MAX_CARD);
    let from_entry = |key: &str| running.map(|entry| &entry[key]);
    if shown["diffs"].as_array().is_none_or(Vec::is_empty)
        && let Some(diffs) = from_entry("diffs").filter(|diffs| diffs.is_array())
    {
        shown["diffs"] = diffs.clone();
    }
    let (input, input_cut) = match &tool.input {
        Some(input) => tool_input::whole(input),
        None => (from_entry("input").filter(|input| !input.is_null()).cloned(), false),
    };
    cut |= input_cut;
    let input = input.map(|input| without_shown(input, card["command"].as_str(), tool, &shown["diffs"]));
    let detail = shown["output"].as_str().unwrap_or_default();
    card["detail"] = if input.as_ref().is_some_and(|input| repeats(detail, input)) { "" } else { detail }.into();
    card["diffs"] = shown["diffs"].take();
    // Set also with nothing more to say, so the apps don't fall back to `input`.
    card["arguments"] = match input {
        Some(input) if input.is_object() => input,
        Some(input) => json!({"input": input}),
        None => json!({}),
    };
    cut
}

/// The arguments that say more than the command and the changes on the card.
fn without_shown(input: Value, command: Option<&str>, tool: &ToolCall, diffs: &Value) -> Value {
    let Value::Object(mut map) = input else { return input };
    let shown = |value: &str| {
        command == Some(value)
            || diffs.as_array().into_iter().flatten().any(|d| d["path"] == value)
            || tool.content.iter().flatten().any(|item| {
                matches!(item, ToolContent::Diff { old_text, new_text, .. } if value == old_text || value == new_text)
            })
    };
    map.retain(|_, value| match value {
        Value::String(text) => !shown(text),
        // A command as its words (`Permission::parse` joins them).
        Value::Array(words) => {
            !words.iter().map(Value::as_str).collect::<Option<Vec<_>>>().is_some_and(|words| shown(&words.join(" ")))
        }
        _ => true,
    });
    Value::Object(map)
}

/// Whether the request's own text only says its arguments again: as their JSON, fenced or not, or one of them.
fn repeats(detail: &str, input: &Value) -> bool {
    let text = detail.trim();
    let bare = text
        .strip_prefix("```")
        .and_then(|rest| rest.strip_suffix("```"))
        .and_then(|rest| rest.split_once('\n'))
        .map_or(text, |(_, body)| body.trim());
    serde_json::from_str::<Value>(bare).is_ok_and(|value| value.is_object())
        || input.as_object().is_some_and(|input| input.values().any(|value| value == bare))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card of a request for `call`, and whether some of it didn't fit.
    fn asked(call: &Value, running: Option<&Value>) -> (Value, bool) {
        let permission = Permission::parse(&json!({"sessionId": "s", "toolCall": call, "options": []}));
        let mut card = permission_card(&permission, "Do it", "/srv/app", Access::Allow);
        let cut = complete(&mut card, &permission.tool, running);
        (card, cut)
    }

    #[test]
    fn a_long_command_and_a_long_change_are_whole_on_the_card() {
        let command = format!("cat <<'E' > notes.txt\n{}E", "a line of the file\n".repeat(400));
        let after = "a changed line\n".repeat(1000);
        let (card, cut) = asked(
            &json!({"toolCallId": "t", "kind": "execute", "rawInput": {"command": command, "timeout": 5},
                "content": [{"type": "diff", "path": "/srv/app/notes.txt", "oldText": "", "newText": after}]}),
            None,
        );
        assert_eq!(card["command"], command);
        assert_eq!(card["diffs"][0]["patch"].as_str().expect("a patch").lines().count(), 1000);
        assert_eq!(card["arguments"], json!({"timeout": 5}), "the command is on the card already");
        assert!(!cut);
    }

    #[test]
    fn a_change_too_big_for_the_card_says_how_much_it_leaves_out() {
        let after = "0123456789\n".repeat(10_000);
        let (card, cut) = asked(
            &json!({"toolCallId": "t", "kind": "edit",
                "content": [{"type": "diff", "path": "/a", "oldText": "", "newText": after}]}),
            None,
        );
        let patch = card["diffs"][0]["patch"].as_str().expect("a patch");
        let shown = patch.lines().count() - 1;
        assert!(patch.ends_with(&format!("… {} more lines", 10_000 - shown)), "{:?}", patch.lines().last());
        assert!(cut);
    }

    #[test]
    fn arguments_the_change_or_the_text_already_say_show_once() {
        let input = json!({"file_path": "/a", "old_string": "x\n", "new_string": "y\n", "replace_all": true});
        let (card, _) = asked(
            &json!({"toolCallId": "t", "kind": "edit", "rawInput": input,
                "content": [{"type": "diff", "path": "/a", "oldText": "x\n", "newText": "y\n"}]}),
            None,
        );
        assert_eq!(card["arguments"], json!({"replace_all": true}));
        let (card, _) = asked(&json!({"toolCallId": "t", "rawInput": "a sentence"}), None);
        assert_eq!(card["arguments"], json!({"input": "a sentence"}), "arguments of no name still show");
        let (card, _) = asked(&json!({"toolCallId": "t", "kind": "execute", "rawInput": {"command": "ls"}}), None);
        assert_eq!(card["arguments"], json!({}), "set with nothing more to say: the apps don't fall back to `input`");
        let text = |text: &str| json!([{"type": "content", "content": {"type": "text", "text": text}}]);
        let (card, _) = asked(
            &json!({"toolCallId": "t", "kind": "execute", "content": text("Run the tests"),
                "rawInput": {"command": "npm test", "description": "Run the tests"}}),
            None,
        );
        assert_eq!((&card["detail"], &card["arguments"]), (&json!(""), &json!({"description": "Run the tests"})));
        let (card, _) = asked(
            &json!({"toolCallId": "t", "rawInput": {"title": "Fix"}, "content": text("```json\n{\"title\": \"Fix\"}\n```")}),
            None,
        );
        assert_eq!((&card["detail"], &card["arguments"]), (&json!(""), &json!({"title": "Fix"})));
        let (card, _) = asked(
            &json!({"toolCallId": "t", "rawInput": {"title": "Fix"}, "content": text("Needs the network")}),
            None,
        );
        assert_eq!(card["detail"], "Needs the network");
    }

    #[test]
    fn a_request_that_only_names_its_call_shows_the_calls_change() {
        let running = json!({"diffs": [{"path": "a.txt", "added": 1, "removed": 1, "patch": "-x\n+y\n"}],
            "input": {"path": "a.txt", "mode": "fast"}});
        let (card, _) = asked(&json!({"toolCallId": "t", "kind": "edit"}), Some(&running));
        assert_eq!(card["diffs"], running["diffs"]);
        assert_eq!(card["arguments"], json!({"mode": "fast"}));
    }
}
