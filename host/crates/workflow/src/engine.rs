use crate::model::{Branch, Graph, Node, NodeKind, RunStatus, StepStatus, field_str};
use crate::walk::{Action, Recorded, next_actions};
use anyhow::{Result, bail};
use std::collections::HashSet;

/// Steps reachable from a selected start, including required inputs of a trigger.
pub fn scope_of(graph: &Graph, from: Option<&str>) -> Result<HashSet<String>> {
    let steps: HashSet<String> = graph.nodes.iter().filter(|n| n.kind.is_step()).map(|n| n.id.clone()).collect();
    let Some(from) = from else { return Ok(steps) };
    if !steps.contains(from) {
        bail!("That step is not in this workflow");
    }
    let mut scope = walk_forward(graph, from);
    let kind = graph.nodes.iter().find(|n| n.id == from).map(|n| n.kind);
    if kind == Some(NodeKind::Trigger) {
        scope.extend(walk_back(graph, &scope));
    }
    scope.retain(|id| steps.contains(id));
    Ok(scope)
}

fn walk_forward(graph: &Graph, start: &str) -> HashSet<String> {
    let mut seen = HashSet::from([start.to_owned()]);
    let mut queue = vec![start];
    while let Some(id) = queue.pop() {
        for edge in &graph.edges {
            if edge.from == id && seen.insert(edge.to.clone()) {
                queue.push(&edge.to);
            }
        }
    }
    seen
}

fn walk_back(graph: &Graph, seeds: &HashSet<String>) -> HashSet<String> {
    let mut seen = HashSet::new();
    let mut queue: Vec<_> = seeds.iter().map(String::as_str).collect();
    while let Some(id) = queue.pop() {
        for edge in &graph.edges {
            if edge.to != id {
                continue;
            }
            let other = graph.nodes.iter().find(|n| n.id == edge.from);
            if other.is_some_and(|n| n.kind == NodeKind::Trigger) {
                continue;
            }
            if seen.insert(edge.from.clone()) {
                queue.push(&edge.from);
            }
        }
    }
    seen
}

/// Evaluate a condition with the same operators used by the graph validator.
pub fn condition_branch(node: &Node, input: &str) -> Branch {
    let op = field_str(&node.fields, "op").unwrap_or("");
    let value = field_str(&node.fields, "value").unwrap_or("");
    let yes = match op {
        "contains" => input.contains(value),
        "equals" => input == value,
        "regex" => regex::Regex::new(value).is_ok_and(|re| re.is_match(input)),
        "empty" => input.trim().is_empty(),
        _ => false,
    };
    if yes { Branch::Yes } else { Branch::No }
}

/// Advance one batch. Persist results in attempt order before requesting another batch.
/// An empty batch can mean a wait. Inspect open attempts before settling the run.
pub fn next_steps(
    graph: &Graph,
    attempts: &[Recorded],
    scope: &HashSet<String, impl std::hash::BuildHasher>,
) -> Vec<Action> {
    next_actions(graph, attempts, scope, &crate::graph::loop_edges(graph))
}

/// Settle a run after all work has quiesced. Only the latest attempt per node counts.
/// Return the first remaining failure's index so the caller can recover its original error.
pub fn outcome<'a>(
    stopping: bool,
    attempts: impl DoubleEndedIterator<Item = (&'a str, StepStatus)> + ExactSizeIterator,
) -> (RunStatus, Option<usize>) {
    let mut seen = HashSet::new();
    let mut failed = None;
    let mut stopped = false;
    for (index, (id, status)) in attempts.enumerate().rev() {
        if seen.insert(id) {
            match status {
                StepStatus::Failed => failed = Some(index),
                StepStatus::Stopped => stopped = true,
                _ => {}
            }
        }
    }
    let status = if stopping || (stopped && failed.is_none()) {
        RunStatus::Stopped
    } else if failed.is_some() {
        RunStatus::Failed
    } else {
        RunStatus::Done
    };
    (status, failed)
}

/// A running step takes precedence over a simultaneous approval request.
pub fn pending(statuses: impl IntoIterator<Item = StepStatus>) -> Option<RunStatus> {
    let mut pending = None;
    for status in statuses {
        match status {
            StepStatus::Running => return Some(RunStatus::Running),
            StepStatus::Approval => pending = Some(RunStatus::Approval),
            _ => {}
        }
    }
    pending
}
