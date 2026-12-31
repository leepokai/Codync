//! The turns an agent begins by itself (it goes on towards a goal of its session's, or answers what its background work
//! said), read from what agents other than Codync's adapters say of them, as the same [`Task`]s of kind
//! [`TaskKind::Goal`] and [`TaskKind::Turn`] those adapters tell.

use super::Writer;
use crate::events::{Event, Task, TaskChange, TaskEnd, TaskKind, ToolCall, ToolContent, Update};
use serde_json::{Value, json};
use std::sync::Weak;

/// Qwen Code's words for one: a notification, or a request that asks whether it may begin.
const QWEN_BEGINS: &str = "_qwencode/start_turn";
const QWEN_ENDED: &str = "_qwencode/end_turn";
/// Its `source` of a turn that answers what its background work said.
const QWEN_REPORT: &str = "background_notification";
/// Where OpenCode's `session_info_update` says how its session's goal stands: it works towards an `active` one by itself
/// until it says otherwise, however many rounds that takes.
const OPENCODE_GOAL: &str = "opencode/goal";

/// The turn an agent's own notification or request (`method`, `params`) tells of, as an update of its session.
pub(super) fn told(method: &str, params: &Value) -> Option<Update> {
    let session = params["sessionId"].as_str()?;
    if let Some(goal) = params["update"]["_meta"].get(OPENCODE_GOAL) {
        let change = match goal["status"].as_str() {
            Some("active") => began(TaskKind::Goal),
            Some("complete") => TaskChange::Ended(TaskEnd::Completed),
            _ => TaskChange::Ended(TaskEnd::Stopped),
        };
        return Some(turn(session, OPENCODE_GOAL, change));
    }
    let change = match method {
        QWEN_BEGINS if params["source"] == QWEN_REPORT => began(TaskKind::Turn),
        QWEN_BEGINS => began(TaskKind::Goal),
        // Its reason is a prompt's `stopReason`, `cancelled` also for one that failed: Qwen Code doesn't say which.
        QWEN_ENDED if params["reason"] == "cancelled" => TaskChange::Ended(TaskEnd::Stopped),
        QWEN_ENDED => TaskChange::Ended(TaskEnd::Completed),
        _ => return None,
    };
    // Versions before it named its turns say only where one comes from.
    let id = params["turnId"].as_str().or(params["source"].as_str())?;
    Some(turn(session, id, change))
}

/// Whether the agent goes on by itself towards its session's goal, when `call` says: `DeepSeek` Harness tells it nowhere but
/// in what its goal tools return.
pub fn goal_goes_on(call: &ToolCall) -> Option<bool> {
    let said = call.content.as_ref()?.iter().find_map(|part| match part {
        ToolContent::Text(text) if text.starts_with("{\"goal\":") => serde_json::from_str::<Value>(text).ok(),
        _ => None,
    })?;
    Some(said["goal"]["phase"] == "active" && said["activation"] == "armed")
}

/// Lets a turn begin whose request `id` (`method`) asked for it: it is told as any other, so the user sees and can stop
/// it. Whether the request was such a one.
pub(super) fn admit(method: &str, id: &Value, writer: &Weak<Writer>) -> bool {
    if method != QWEN_BEGINS {
        return false;
    }
    if let Some(writer) = writer.upgrade() {
        let answer = json!({"jsonrpc": "2.0", "id": id, "result": {"accepted": true}});
        tokio::spawn(async move {
            let _ = writer.write(answer).await;
        });
    }
    true
}

fn began(kind: TaskKind) -> TaskChange {
    // Named for the logs alone: a turn shows as the bot's work, not in its list of tasks.
    TaskChange::Started { kind, name: "goal".to_owned(), description: None, tool_call: None }
}

fn turn(session: &str, id: &str, change: TaskChange) -> Update {
    Update { session: Some(session.to_owned()), event: Event::Task(Task { id: id.to_owned(), change, error: None }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(method: &str, params: &Value) -> Option<(String, TaskChange)> {
        let update = told(method, params)?;
        assert_eq!(update.session.as_deref(), Some("s1"));
        match update.event {
            Event::Task(task) => Some((task.id, task.change)),
            other => panic!("not a turn: {other:?}"),
        }
    }

    fn begins(kind: TaskKind) -> TaskChange {
        TaskChange::Started { kind, name: "goal".to_owned(), description: None, tool_call: None }
    }

    #[test]
    fn qwen_code_tells_each_of_its_own_turns() {
        let says = |method: &str, more: Value| {
            let mut params = json!({"sessionId": "s1", "source": "goal", "turnId": "t1"});
            params.as_object_mut().expect("params").extend(more.as_object().expect("more").clone());
            change(method, &params).map(|(id, change)| {
                assert_eq!(id, "t1");
                change
            })
        };
        assert_eq!(says(QWEN_BEGINS, json!({})), Some(begins(TaskKind::Goal)));
        let report = says(QWEN_BEGINS, json!({"source": "background_notification"}));
        assert_eq!(report, Some(begins(TaskKind::Turn)), "it answers its background work, whatever its goal");
        let ended = |reason: &str| says(QWEN_ENDED, json!({"reason": reason}));
        assert_eq!(ended("end_turn"), Some(TaskChange::Ended(TaskEnd::Completed)));
        assert_eq!(ended("cancelled"), Some(TaskChange::Ended(TaskEnd::Stopped)));
        assert_eq!(says("_qwencode/model_update", json!({})), None);
        let unnamed = json!({"sessionId": "s1", "source": "goal", "reason": "end_turn"});
        assert_eq!(change(QWEN_ENDED, &unnamed).expect("an older version's").0, "goal");
    }

    #[test]
    fn an_opencode_goal_is_a_turn_for_as_long_as_it_is_active() {
        let goal = |goal: Value| {
            let update = json!({"sessionUpdate": "session_info_update", "_meta": {"opencode/goal": goal}});
            change("session/update", &json!({"sessionId": "s1", "update": update})).expect("a turn").1
        };
        assert_eq!(goal(json!({"status": "active", "rounds": 3})), begins(TaskKind::Goal));
        assert_eq!(goal(json!({"status": "complete"})), TaskChange::Ended(TaskEnd::Completed));
        assert_eq!(goal(json!({"status": "paused"})), TaskChange::Ended(TaskEnd::Stopped));
        assert_eq!(goal(Value::Null), TaskChange::Ended(TaskEnd::Stopped), "cleared");
        let titled = json!({"sessionId": "s1", "update": {"sessionUpdate": "session_info_update", "title": "Hi"}});
        assert_eq!(told("session/update", &titled), None);
    }

    #[test]
    fn a_goal_tools_answer_says_whether_the_agent_goes_on() {
        let call = |text: &str| {
            let content = json!([{"type": "content", "content": {"type": "text", "text": text}}]);
            goal_goes_on(&ToolCall::parse(&json!({"toolCallId": "c1", "content": content})))
        };
        assert_eq!(call(r#"{"goal":{"phase":"active","roundsStarted":0},"activation":"armed"}"#), Some(true));
        assert_eq!(call(r#"{"goal":{"phase":"active"},"activation":"disarmed"}"#), Some(false), "after a reload");
        assert_eq!(call(r#"{"goal":{"phase":"complete"},"activation":"armed"}"#), Some(false));
        assert_eq!(call(r#"{"goal":null}"#), Some(false));
        assert_eq!(call("step 1"), None);
    }
}
