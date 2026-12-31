use codync_agent::{events::Event, native::claude::Reader};
use serde_json::{Value, json};

fn invoke(reader: &mut Reader, id: &str, name: &str, input: &Value, result: &Value) -> Vec<Value> {
    let call =
        json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":name,"input":input}]}});
    let reply = json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":"ok"}]},"tool_use_result":result});
    [call, reply]
        .into_iter()
        .flat_map(|line| reader.read(line).events)
        .filter_map(|event| match event {
            Event::Plan { entries } => Some(entries),
            _ => None,
        })
        .collect()
}

#[test]
fn claude_task_list_shows_the_current_plan() {
    let plans = invoke(
        &mut Reader::new(),
        "call",
        "TaskList",
        &json!({}),
        &json!({"tasks":[{"id":"1","subject":"Verify","status":"in_progress","blockedBy":[]}]}),
    );
    assert_eq!(plans, [json!([{"content":"Verify","status":"in_progress","priority":"medium"}])]);
}

#[test]
fn changes_apply_only_to_confirmed_tasks_and_survive_a_bad_snapshot() {
    let mut r = Reader::new();
    let created =
        invoke(&mut r, "a", "TaskCreate", &json!({"subject":"Check"}), &json!({"task":{"id":"1","subject":"Check"}}));
    assert_eq!(created[0][0]["status"], "pending");
    assert_eq!(
        invoke(
            &mut r,
            "b",
            "TaskUpdate",
            &json!({"taskId":"1","status":"deleted"}),
            &json!({"success":false,"taskId":"1"})
        ),
        Vec::<Value>::new()
    );
    assert_eq!(invoke(&mut r, "c", "TaskList", &json!({}), &json!({"tasks":[{}]})), Vec::<Value>::new());
    let changed = invoke(
        &mut r,
        "d",
        "TaskUpdate",
        &json!({"taskId":"1","status":"completed"}),
        &json!({"success":true,"taskId":"1","updatedFields":["status"]}),
    );
    assert_eq!(changed[0][0]["content"], "Check");
    assert_eq!(changed[0][0]["status"], "completed");
    let deleted = invoke(
        &mut r,
        "e",
        "TaskUpdate",
        &json!({"taskId":"1","status":"deleted"}),
        &json!({"success":true,"taskId":"1","updatedFields":["status"]}),
    );
    assert_eq!(deleted, [json!([])]);
}

#[test]
fn nested_and_failed_task_lists_leave_the_parent_plan_alone() {
    for (parent, failed) in [(Some("agent"), false), (None, true)] {
        let mut reader = Reader::new();
        let call = json!({"type":"assistant","parent_tool_use_id":parent,"message":{"content":[{"type":"tool_use","id":"k","name":"TaskList","input":{}}]}});
        let reply = json!({"type":"user","parent_tool_use_id":parent,"message":{"content":[{"type":"tool_result","tool_use_id":"k","is_error":failed}]},"tool_use_result":{"tasks":[]}});
        for line in [call, reply] {
            assert!(!reader.read(line).events.iter().any(|event| matches!(event, Event::Plan { .. })));
        }
    }
}

#[test]
fn a_change_to_an_unseen_task_waits_for_a_complete_list() {
    let mut reader = Reader::new();
    assert_eq!(
        invoke(
            &mut reader,
            "a",
            "TaskUpdate",
            &json!({"taskId":"2","status":"completed"}),
            &json!({"success":true,"taskId":"2"})
        ),
        Vec::<Value>::new()
    );
    assert_eq!(
        invoke(&mut reader, "b", "TaskCreate", &json!({}), &json!({"task":{"id":"3","subject":"Check"}})),
        Vec::<Value>::new()
    );
    let plans = invoke(
        &mut reader,
        "c",
        "TaskList",
        &json!({}),
        &json!({"tasks":[
            {"id":"2","subject":"Build","status":"completed"},
            {"id":"3","subject":"Check","status":"pending"}
        ]}),
    );
    assert_eq!(plans[0][1]["content"], "Check");
}
