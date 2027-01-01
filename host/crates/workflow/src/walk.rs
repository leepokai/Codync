//! Which steps can start, given the ones already recorded for this run.

use super::limits::{MAX_INPUT, MAX_PASSES};
use super::model::{Branch, Graph, Node, NodeKind, StepStatus};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Recorded {
    pub node_id: String,
    pub status: StepStatus,
    pub output: String,
    pub branch: Option<Branch>,
    pub ended_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Start { node_id: String, input: String, truncated: bool, passes: i64 },
    Skip { node_id: String },
    Fail { node_id: String, error: &'static str },
}

/// The steps that can move now. Loop edges don't count as inputs or as something to wait for.
pub(crate) fn next_actions(
    graph: &Graph,
    steps: &[Recorded],
    scope: &HashSet<String, impl std::hash::BuildHasher>,
    loops: &HashSet<String>,
) -> Vec<Action> {
    let nodes: Vec<&Node> = graph.nodes.iter().filter(|n| n.kind.is_step() && scope.contains(&n.id)).collect();
    let mut latest: HashMap<&str, &Recorded> = HashMap::new();
    let mut attempts: HashMap<&str, i64> = HashMap::new();
    for step in steps {
        *attempts.entry(step.node_id.as_str()).or_insert(0) += 1;
        // Rows are in attempt order. An open attempt ends at 0 and still replaces the older one.
        latest.insert(step.node_id.as_str(), step);
    }
    let incoming = |id: &str, looped: bool| {
        graph.edges.iter().filter(move |e| e.to == id && loops.contains(&e.id) == looped).collect::<Vec<_>>()
    };
    let waiting = |id: &str| latest.get(id).is_some_and(|s| s.status.is_open());
    let due = |id: &str| -> bool {
        if waiting(id) {
            return false;
        }
        let Some(had) = latest.get(id) else { return true };
        if had.status.is_open() {
            return false;
        }
        incoming(id, false).into_iter().any(|edge| newer(latest.get(edge.from.as_str()).copied(), had))
            || incoming(id, true).into_iter().any(|edge| {
                // A loop line on a branch restarts its target only when that branch was taken.
                let source = latest.get(edge.from.as_str()).copied();
                newer(source, had) && (edge.branch.is_none() || source.is_some_and(|s| s.branch == edge.branch))
            })
    };
    let trigger = |id: &str| graph.nodes.iter().any(|n| n.id == id && n.kind == NodeKind::Trigger);
    // A trigger the run did not start from never moves, so it is nothing to wait for.
    let unselected_trigger = |id: &str| !scope.contains(id) && trigger(id);
    let order = topo(graph, &nodes, loops);
    let mut actions = Vec::new();
    for id in &order {
        if !due(id) {
            continue;
        }
        let blocked = incoming(id, false)
            .iter()
            .any(|edge| !unselected_trigger(&edge.from) && (due(&edge.from) || waiting(&edge.from)));
        if blocked {
            continue;
        }
        let ins = incoming(id, false);
        let gated: HashSet<&str> =
            ins.iter().filter(|edge| edge.branch.is_some()).map(|edge| edge.from.as_str()).collect();
        let order_unmet = ins.iter().any(|edge| {
            // A condition is only done for the side it took.
            edge.is_order()
                && !unselected_trigger(&edge.from)
                && latest
                    .get(edge.from.as_str())
                    .is_none_or(|source| source.status != StepStatus::Done || source.branch != edge.branch)
        });
        if order_unmet {
            actions.push(Action::Skip { node_id: (*id).to_owned() });
            continue;
        }
        // The run's own trigger starts it without a text: what only another trigger brings isn't missing.
        let started = ins.iter().any(|edge| edge.is_order() && scope.contains(&edge.from) && trigger(&edge.from));
        let mut parts = Vec::new();
        let mut text_edges = 0;
        for edge in &ins {
            if edge.is_order() || (started && unselected_trigger(&edge.from)) {
                continue;
            }
            text_edges += 1;
            let Some(source) = latest.get(edge.from.as_str()) else { continue };
            if source.status != StepStatus::Done {
                continue;
            }
            // A conditional line is the gate. A plain line from that same step cannot start the other branch.
            if gated.contains(edge.from.as_str()) {
                if edge.branch != source.branch {
                    continue;
                }
            } else if edge.branch.is_some() && edge.branch != source.branch {
                continue;
            }
            parts.push((edge_pos(graph, &edge.id), source.output.clone()));
        }
        parts.sort_by(|a, b| a.0.cmp(&b.0));
        if text_edges > 0 && parts.is_empty() {
            actions.push(Action::Skip { node_id: (*id).to_owned() });
            continue;
        }
        let passes = attempts.get(*id).copied().unwrap_or(0) + 1;
        if passes > MAX_PASSES {
            actions.push(Action::Fail { node_id: (*id).to_owned(), error: "This step repeated too many times" });
            continue;
        }
        let (input, truncated) = join(parts.into_iter().map(|(_, text)| text).collect());
        actions.push(Action::Start { node_id: (*id).to_owned(), input, truncated, passes });
    }
    actions
}

fn newer(source: Option<&Recorded>, had: &Recorded) -> bool {
    source.is_some_and(|source| source.status == StepStatus::Done && source.ended_at > had.ended_at)
}

fn join(parts: Vec<String>) -> (String, bool) {
    let text = if parts.len() <= 1 {
        parts.into_iter().next().unwrap_or_default()
    } else {
        parts.iter().enumerate().map(|(i, part)| format!("Input {}:\n{part}", i + 1)).collect::<Vec<_>>().join("\n\n")
    };
    if text.chars().count() > MAX_INPUT { (text.chars().take(MAX_INPUT).collect(), true) } else { (text, false) }
}

fn node_pos(graph: &Graph, id: &str) -> (i64, String) {
    let index = graph.nodes.iter().position(|n| n.id == id).unwrap_or(0);
    (i64::try_from(index).unwrap_or(i64::MAX), id.to_owned())
}

fn edge_pos(graph: &Graph, id: &str) -> (i64, String) {
    let index = graph.edges.iter().position(|e| e.id == id).unwrap_or(0);
    (i64::try_from(index).unwrap_or(i64::MAX), id.to_owned())
}

fn topo<'a>(graph: &'a Graph, nodes: &[&'a Node], loops: &HashSet<String>) -> Vec<&'a str> {
    let ids: HashSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    let mut indegree: HashMap<&str, usize> = ids.iter().map(|id| (*id, 0)).collect();
    let mut outs: HashMap<&str, Vec<&str>> = HashMap::new();
    for edge in &graph.edges {
        if loops.contains(&edge.id) || !ids.contains(edge.from.as_str()) || !ids.contains(edge.to.as_str()) {
            continue;
        }
        *indegree.entry(edge.to.as_str()).or_insert(0) += 1;
        outs.entry(edge.from.as_str()).or_default().push(edge.to.as_str());
    }
    let mut ready: Vec<&str> = indegree.iter().filter(|(_, n)| **n == 0).map(|(id, _)| *id).collect();
    ready.sort_by_key(|id| node_pos(graph, id));
    let mut order = Vec::new();
    while let Some(id) = ready.first().copied() {
        ready.remove(0);
        order.push(id);
        for next in outs.get(id).into_iter().flatten() {
            if let Some(left) = indegree.get_mut(next) {
                *left = left.saturating_sub(1);
                if *left == 0 {
                    ready.push(next);
                    ready.sort_by_key(|id| node_pos(graph, id));
                }
            }
        }
    }
    for node in nodes {
        if !order.contains(&node.id.as_str()) {
            order.push(node.id.as_str());
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Point;
    use fixtures::{calls, edge, lines};
    use serde_json::{Map, json};

    fn node(id: &str, kind: NodeKind) -> Node {
        let mut fields = Map::new();
        fields.insert("trigger".into(), json!("manual"));
        fields.insert("op".into(), json!("contains"));
        fields.insert("value".into(), json!("go"));
        fields.insert("target".into(), json!("notify"));
        if kind == NodeKind::Agent {
            fields.insert("botId".into(), json!(id));
        }
        Node { id: id.into(), kind, at: Point { x: 0.0, y: 0.0 }, size: None, locked: false, fields, schedule: None }
    }

    #[test]
    fn two_inputs_are_numbered_and_a_no_branch_skips() {
        let graph = Graph {
            nodes: vec![
                node("t", NodeKind::Trigger),
                node("c", NodeKind::Condition),
                node("y", NodeKind::Output),
                node("n", NodeKind::Output),
            ],
            edges: vec![
                edge("t>c:text", "t", "c", None),
                edge("c.yes>y:text", "c", "y", Some(Branch::Yes)),
                edge("c.no>n:text", "c", "n", Some(Branch::No)),
            ],
            strokes: vec![],
        };
        let scope: HashSet<String> = graph.nodes.iter().map(|n| n.id.clone()).collect();
        let start = next_actions(&graph, &[], &scope, &HashSet::new());
        assert_eq!(
            start,
            vec![Action::Start { node_id: "t".into(), input: String::new(), truncated: false, passes: 1 }]
        );
        let trigger =
            Recorded { node_id: "t".into(), status: StepStatus::Done, output: "go".into(), branch: None, ended_at: 1 };
        let cond = Recorded {
            node_id: "c".into(),
            status: StepStatus::Done,
            output: "go".into(),
            branch: Some(Branch::No),
            ended_at: 2,
        };
        let next = next_actions(&graph, &[trigger, cond], &scope, &HashSet::new());
        assert!(next.iter().any(|a| matches!(a, Action::Skip { node_id } if node_id == "y")));
        assert!(next.iter().any(|a| matches!(a, Action::Start { node_id, .. } if node_id == "n")));
    }

    #[test]
    fn the_twenty_first_pass_fails() {
        let graph = Graph {
            nodes: vec![node("a", NodeKind::Agent), node("b", NodeKind::Agent)],
            edges: vec![edge("b>a:text", "b", "a", None)],
            strokes: vec![],
        };
        let scope = HashSet::from(["a".into(), "b".into()]);
        let mut steps: Vec<_> = (0..20)
            .map(|i| Recorded {
                node_id: "a".into(),
                status: StepStatus::Done,
                output: String::new(),
                branch: None,
                ended_at: i,
            })
            .collect();
        steps.push(Recorded {
            node_id: "b".into(),
            status: StepStatus::Done,
            output: "again".into(),
            branch: None,
            ended_at: 100,
        });
        let loops = HashSet::from(["b>a:text".into()]);
        let next = next_actions(&graph, &steps, &scope, &loops);
        assert!(matches!(next.first(), Some(Action::Fail { error: "This step repeated too many times", .. })));
    }

    #[test]
    fn an_open_attempt_replaces_an_older_done_one() {
        let graph = Graph { nodes: vec![node("a", NodeKind::Agent)], edges: vec![], strokes: vec![] };
        let scope = HashSet::from(["a".into()]);
        let steps = vec![
            Recorded {
                node_id: "a".into(),
                status: StepStatus::Done,
                output: "first".into(),
                branch: None,
                ended_at: 50,
            },
            Recorded {
                node_id: "a".into(),
                status: StepStatus::Running,
                output: String::new(),
                branch: None,
                ended_at: 0,
            },
        ];
        let next = next_actions(&graph, &steps, &scope, &HashSet::new());
        assert!(next.is_empty(), "the open attempt is still the latest one");
    }

    fn done(node: &str, branch: Option<Branch>, ended_at: i64) -> Recorded {
        Recorded { node_id: node.into(), status: StepStatus::Done, output: "x".into(), branch, ended_at }
    }

    #[test]
    fn a_loop_on_the_no_branch_restarts_only_when_no_was_taken() {
        let graph = Graph {
            nodes: vec![
                node("t", NodeKind::Trigger),
                node("a", NodeKind::Agent),
                node("c", NodeKind::Condition),
                node("o", NodeKind::Output),
            ],
            edges: vec![
                edge("t>a:text", "t", "a", None),
                edge("a>c:text", "a", "c", None),
                edge("c.no>a:text", "c", "a", Some(Branch::No)),
                edge("c.yes>o:text", "c", "o", Some(Branch::Yes)),
            ],
            strokes: vec![],
        };
        let scope: HashSet<String> = graph.nodes.iter().map(|n| n.id.clone()).collect();
        let loops = crate::graph::loop_edges(&graph);
        assert_eq!(loops, HashSet::from(["c.no>a:text".to_owned()]));
        let starts = |branch| {
            let steps = [done("t", None, 1), done("a", None, 2), done("c", Some(branch), 3)];
            next_actions(&graph, &steps, &scope, &loops)
                .into_iter()
                .filter_map(|a| match a {
                    Action::Start { node_id, .. } => Some(node_id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(starts(Branch::Yes), vec!["o".to_owned()]);
        assert_eq!(starts(Branch::No), vec!["a".to_owned()]);
    }

    #[test]
    fn an_unselected_trigger_does_not_hold_up_a_shared_step() {
        for written in ["t1>a t2>a", "t1>a:order t2>a:order", "t1>a:order t2>a"] {
            let nodes = vec![node("t1", NodeKind::Trigger), node("t2", NodeKind::Trigger), node("a", NodeKind::Agent)];
            let graph = Graph { nodes, edges: lines(written), strokes: vec![] };
            let scope = HashSet::from(["t1".into(), "a".into()]);
            let next = next_actions(&graph, &[done("t1", None, 1)], &scope, &HashSet::new());
            assert!(next.iter().any(|a| matches!(a, Action::Start { node_id, .. } if node_id == "a")), "{written}");
        }
    }

    #[test]
    fn an_unapproved_step_outside_the_scope_still_holds_up_its_target() {
        let graph = Graph {
            nodes: vec![node("a", NodeKind::Agent), node("p", NodeKind::Approval), node("o", NodeKind::Output)],
            edges: vec![edge("a>o:text", "a", "o", None), edge("p>o:order", "p", "o", None)],
            strokes: vec![],
        };
        let scope = HashSet::from(["o".into()]);
        let next = next_actions(&graph, &[done("a", None, 1)], &scope, &HashSet::new());
        assert!(!next.iter().any(|a| matches!(a, Action::Start { node_id, .. } if node_id == "o")));
    }

    #[test]
    fn a_plain_line_does_not_bypass_a_rejected_branch() {
        let graph = Graph {
            nodes: vec![node("c", NodeKind::Condition), node("o", NodeKind::Output)],
            edges: vec![edge("c>o:text", "c", "o", None), edge("c.yes>o:text", "c", "o", Some(Branch::Yes))],
            strokes: vec![],
        };
        let scope = HashSet::from(["c".into(), "o".into()]);
        let steps = vec![Recorded {
            node_id: "c".into(),
            status: StepStatus::Done,
            output: "no".into(),
            branch: Some(Branch::No),
            ended_at: 1,
        }];
        let next = next_actions(&graph, &steps, &scope, &HashSet::new());
        assert!(next.iter().any(|action| matches!(action, Action::Skip { node_id } if node_id == "o")));
        assert!(!next.iter().any(|action| matches!(action, Action::Start { node_id, .. } if node_id == "o")));
    }

    /// What the output `o` is given on a canvas with these lines when `a` replies `said`. `c` looks for `go`.
    fn shown(written: &str, said: &str) -> Option<String> {
        let agents = ["a", "s", "b"].map(|id| node(id, NodeKind::Agent));
        let nodes = agents.into_iter().chain([node("c", NodeKind::Condition), node("o", NodeKind::Output)]).collect();
        let graph = Graph { nodes, edges: lines(written), strokes: vec![] };
        calls(&graph, said).iter().find_map(|call| call.strip_prefix("notify: ").map(str::to_owned))
    }

    #[test]
    fn a_text_line_from_before_a_condition_starts_its_step_on_either_side() {
        let from_a = "a>c c.yes>b a>o b>o";
        assert_eq!(shown(from_a, "go").as_deref(), Some("Input 1:\ngo\n\nInput 2:\nfrom b"));
        assert_eq!(shown(from_a, "stop").as_deref(), Some("stop"));
        let from_s = "a>c c.yes>b s>o b>o";
        assert_eq!(shown(from_s, "go").as_deref(), Some("Input 1:\nfrom s\n\nInput 2:\nfrom b"));
        assert_eq!(shown(from_s, "stop").as_deref(), Some("from s"));
    }

    #[test]
    fn a_line_that_only_waits_for_a_condition_waits_for_its_side() {
        let on_yes = "a>c a>o c.yes>o:order";
        assert_eq!(shown(on_yes, "go").as_deref(), Some("go"));
        assert_eq!(shown(on_yes, "stop"), None);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    use super::{Action, Recorded, next_actions};
    use crate::model::{Branch, Edge, Graph, Node, NodeKind, PortType, StepStatus, field_str};
    use std::collections::HashSet;

    /// The calls a run of `graph` makes, in order, each as whom it is for and what they are given. Its first trigger
    /// starts it with `go`, the bot `a` replies `said`, and every other bot replies `from <bot>`.
    pub fn calls(graph: &Graph, said: &str) -> Vec<String> {
        let other_triggers = graph.nodes.iter().filter(|n| n.kind == NodeKind::Trigger).skip(1);
        let other_triggers: HashSet<&str> = other_triggers.map(|n| n.id.as_str()).collect();
        let scope: HashSet<String> =
            graph.nodes.iter().map(|n| n.id.clone()).filter(|id| !other_triggers.contains(id.as_str())).collect();
        let loops = crate::graph::loop_edges(graph);
        let mut steps: Vec<Recorded> = Vec::new();
        let mut calls = Vec::new();
        for ended_at in 1..100 {
            let actions = next_actions(graph, &steps, &scope, &loops);
            if actions.is_empty() {
                return calls;
            }
            for action in actions {
                let (node_id, input) = match action {
                    Action::Start { node_id, input, .. } => (node_id, Some(input)),
                    Action::Skip { node_id } => (node_id, None),
                    Action::Fail { error, .. } => panic!("{error}"),
                };
                let node = graph.nodes.iter().find(|n| n.id == node_id).expect("action for fixture node");
                let status = if input.is_some() { StepStatus::Done } else { StepStatus::Skipped };
                let (output, branch) =
                    input.map_or_else(Default::default, |input| answer(node, input, said, &mut calls));
                steps.push(Recorded { node_id, status, output, branch, ended_at });
            }
        }
        panic!("the run doesn't end");
    }

    /// What a started step hands on, after noting the call it makes.
    fn answer(node: &Node, input: String, said: &str, calls: &mut Vec<String>) -> (String, Option<Branch>) {
        let field = |key: &str| field_str(&node.fields, key).unwrap_or("").to_owned();
        match node.kind {
            NodeKind::Trigger => ("go".into(), None),
            NodeKind::Condition => {
                let value = field("value");
                let yes = match field("op").as_str() {
                    "equals" => input == value,
                    "empty" => input.trim().is_empty(),
                    "regex" => regex::Regex::new(&value).expect("valid fixture pattern").is_match(&input),
                    _ => input.contains(&value),
                };
                (input, Some(if yes { Branch::Yes } else { Branch::No }))
            }
            NodeKind::Approval => {
                calls.push(format!("approval: {}", field("question")));
                (input, None)
            }
            NodeKind::Agent => {
                let bot = field("botId");
                let given: Vec<String> = [field("task"), input].into_iter().filter(|text| !text.is_empty()).collect();
                calls.push(format!("{bot}: {}", given.join("\n\n")));
                (if bot == "a" { said.to_owned() } else { format!("from {bot}") }, None)
            }
            NodeKind::Output => {
                calls.push(format!("{}: {input}", field("target")));
                (String::new(), None)
            }
            _ => (field("text"), None),
        }
    }

    /// Lines as `from>to` or `condition.side>to`, with `:order` after one that only waits.
    pub fn lines(written: &str) -> Vec<Edge> {
        let line = |line: &str| {
            let (from, to) = line.split_once('>').expect("fixture edge includes >");
            let (from, side) = from.split_once('.').unwrap_or((from, ""));
            let branch = [Branch::Yes, Branch::No].into_iter().find(|branch| branch.as_str() == side);
            let (to, carries) = to.split_once(':').unwrap_or((to, "text"));
            edge(&format!("{}:{carries}", line.trim_end_matches(":order")), from, to, branch)
        };
        written.split(' ').map(line).collect()
    }

    pub(super) fn edge(id: &str, from: &str, to: &str, branch: Option<Branch>) -> Edge {
        Edge { id: id.into(), from: from.into(), to: to.into(), port: PortType::Text, branch }
    }
}
