//! A consumer that only knows about the public crate, with no storage or agent runtime.
use codync_workflow::graph::{BotState, validate};
use codync_workflow::model::{Graph, NodeKind, RunStatus, StepStatus};
use codync_workflow::walk::{Action, Recorded};
use codync_workflow::{condition_branch, next_steps, outcome, pending, scope_of};
use serde_json::json;

fn graph() -> Graph {
    let node = |id, kind, fields| json!({"id":id,"kind":kind,"at":{"x":0,"y":0},"fields":fields});
    serde_json::from_value(json!({
        "nodes":[
            node("start","trigger",json!({"trigger":"manual"})),
            node("choose","condition",json!({"op":"equals","value":"yes"})),
            node("wait","approval",json!({"question":"Proceed?"})),
            node("send","agent",json!({"botId":"fake"})),
            node("other","output",json!({"target":"notify"}))
        ],
        "edges":[
            {"id":"a","from":"start","to":"choose","type":"text"},
            {"id":"b","from":"choose","to":"wait","type":"text","branch":"yes"},
            {"id":"c","from":"wait","to":"send","type":"text"},
            {"id":"d","from":"choose","to":"other","type":"text","branch":"no"}
        ],"strokes":[]
    }))
    .expect("valid graph on the wire")
}

#[derive(Default)]
struct Fake {
    attempts: Vec<Recorded>,
    calls: Vec<String>,
}

impl Fake {
    fn advance(&mut self, graph: &Graph, answer: &str) -> RunStatus {
        let scope = scope_of(graph, Some("start")).expect("known trigger");
        for _ in 0..=graph.nodes.len() {
            let batch = next_steps(graph, &self.attempts, &scope);
            if batch.is_empty() {
                return pending(self.attempts.iter().map(|s| s.status))
                    .unwrap_or_else(|| outcome(false, self.attempts.iter().map(|s| (s.node_id.as_str(), s.status))).0);
            }
            for action in batch {
                let (node_id, output, branch, status) = match action {
                    Action::Skip { node_id } => (node_id, String::new(), None, StepStatus::Skipped),
                    Action::Fail { error, .. } => panic!("{error}"),
                    Action::Start { node_id, input, .. } => {
                        let node = graph.nodes.iter().find(|n| n.id == node_id).expect("known action");
                        self.calls.push(node_id.clone());
                        let mut branch = None;
                        let mut output = input;
                        let mut status = StepStatus::Done;
                        match node.kind {
                            NodeKind::Trigger => answer.clone_into(&mut output),
                            NodeKind::Condition => branch = Some(condition_branch(node, &output)),
                            NodeKind::Approval => status = StepStatus::Approval,
                            NodeKind::Agent => status = StepStatus::Failed,
                            NodeKind::Output => {}
                            _ => unreachable!("unexpected fixture step"),
                        }
                        (node_id, output, branch, status)
                    }
                };
                let ended_at = i64::try_from(self.attempts.len()).expect("small fixture") + 1;
                self.attempts.push(Recorded { node_id, output, branch, status, ended_at });
            }
        }
        panic!("acyclic fixture never settled")
    }
}

#[test]
fn approval_waits_until_resumed_and_agent_failure_survives_settlement() {
    let graph = graph();
    validate(&graph, &|_| BotState::Ok).expect("valid graph");
    let mut fake = Fake::default();
    assert_eq!(fake.advance(&graph, "yes"), RunStatus::Approval);
    assert_eq!(fake.advance(&graph, "yes"), RunStatus::Approval);
    assert_eq!(fake.calls, ["start", "choose", "wait"]);
    fake.attempts.iter_mut().find(|s| s.node_id == "wait").expect("waiting").status = StepStatus::Done;
    assert_eq!(fake.advance(&graph, "yes"), RunStatus::Failed);
    assert_eq!(fake.calls, ["start", "choose", "wait", "send"]);
}

#[test]
fn other_branch_skips_approval_and_agent() {
    let mut fake = Fake::default();
    assert_eq!(fake.advance(&graph(), "no"), RunStatus::Done);
    assert_eq!(fake.calls, ["start", "choose", "other"]);
}

#[test]
fn only_the_last_attempt_contributes_to_final_failure_and_running_precedes_approval() {
    assert_eq!(pending([StepStatus::Approval, StepStatus::Running]), Some(RunStatus::Running));
    let attempts = [("a", StepStatus::Failed), ("b", StepStatus::Failed), ("a", StepStatus::Done)];
    assert_eq!(outcome(false, attempts.into_iter()), (RunStatus::Failed, Some(1)));
    assert_eq!(outcome(true, attempts.into_iter()), (RunStatus::Stopped, Some(1)));
}

#[test]
fn schedule_uses_the_original_wire_shape_and_rejects_invalid_zones() {
    let mut graph = graph();
    let trigger = &mut graph.nodes[0];
    trigger.fields = serde_json::from_value(json!({"trigger":"schedule","timezone":"Asia/Taipei"})).expect("fields");
    let value = json!({"type":"cron","timeZone":"Asia/Taipei","expression":"0 9 * * *"});
    trigger.schedule = Some(serde_json::from_value(value.clone()).expect("saved cron"));
    validate(&graph, &|_| BotState::Ok).expect("valid schedule");
    assert_eq!(serde_json::to_value(&graph).expect("wire")["nodes"][0]["schedule"], value);
    let mut invalid = value;
    invalid["timeZone"] = json!("Not/AZone");
    graph.nodes[0].fields.insert("timezone".into(), json!("Not/AZone"));
    graph.nodes[0].schedule = Some(serde_json::from_value(invalid).expect("wire"));
    assert!(validate(&graph, &|_| BotState::Ok).is_err());
}
