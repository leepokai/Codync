//! The run claim serializes slices. Never hold the pool lock during child I/O.
//! A missing child reconstructs its promises by consuming settlements in commit order.
use super::script_child::{Process, WorkerReply, WorkerRequest};
use super::script_journal::{Recorded, digest};
use crate::{LockExt, hub::Hub};
use anyhow::{Result, ensure};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(600);
pub(super) const DRIFT: &str = "This script didn't repeat itself";

#[derive(Default)]
pub(super) struct Pool(Mutex<HashMap<String, Live>>);

impl Pool {
    pub(super) fn forget(&self, id: &str) {
        let old = self.0.locked().remove(id);
        drop(old);
    }

    pub(super) fn expire(&self) {
        let expired: Vec<_> = self.0.locked().extract_if(|_, live| live.used.elapsed() >= IDLE).collect();
        drop(expired);
    }
}

struct Live {
    process: Process,
    seen: HashMap<i64, Vec<u8>>,
    settled: HashSet<i64>,
    used: Instant,
}

pub(super) fn advance(
    hub: &Hub,
    id: &str,
    script: String,
    payload: String,
    history: Vec<Recorded>,
) -> Result<WorkerReply> {
    let initial = WorkerRequest { script, payload, total: super::budget::total(&hub.store, id)?, calls: vec![] };
    let live = hub.workflows.children.0.locked().remove(id);
    let cold = live.is_none();
    if cfg!(test) {
        let mut engine = None;
        return drain(&mut HashMap::new(), &mut HashSet::new(), true, initial, history, |req| {
            super::script_run::answer(&mut engine, req)
        });
    }
    let mut live = match live {
        Some(live) => live,
        None => {
            Live { process: Process::start()?, seen: HashMap::new(), settled: HashSet::new(), used: Instant::now() }
        }
    };
    let replay = cold && !history.is_empty();
    let result = drain(&mut live.seen, &mut live.settled, cold, initial, history, |req| live.process.slice(&req));
    if replay {
        let outcome = match &result {
            Ok(_) => "recovered",
            Err(error) if error.to_string() == DRIFT => "mismatch",
            Err(_) => "failed",
        };
        let props = serde_json::Map::from_iter([("outcome".to_owned(), outcome.into())]);
        crate::analytics::capture(hub, crate::analytics::Event::WorkflowReplayed, props);
    }
    let result = result?;
    live.used = Instant::now();
    hub.workflows.children.0.locked().insert(id.to_owned(), live);
    Ok(result)
}

fn drain(
    seen: &mut HashMap<i64, Vec<u8>>,
    settled: &mut HashSet<i64>,
    cold: bool,
    initial: WorkerRequest,
    history: Vec<Recorded>,
    mut slice: impl FnMut(WorkerRequest) -> Result<WorkerReply>,
) -> Result<WorkerReply> {
    let mut retries = HashMap::new();
    for entry in history.iter().filter(|e| e.superseded) {
        *retries.entry(entry.call.index).or_insert(0) += entry.call.tokens;
    }
    let mut history: Vec<_> = history.into_iter().filter(|e| !e.superseded).collect();
    for entry in &mut history {
        entry.call.tokens += retries.get(&entry.call.index).copied().unwrap_or_default();
        if !matches!(entry.call.status.as_str(), "running" | "approval") {
            retries.remove(&entry.call.index);
        }
    }
    let failed_output = history
        .iter()
        .find(|e| e.output && e.call.status == "failed")
        .map(|e| e.call.error.clone().unwrap_or_else(|| "Choose a bot for this step".into()));
    let prior: HashMap<_, _> = history.iter().map(|entry| (entry.call.index, entry.digest.clone())).collect();
    let mut issued = Vec::new();
    let mut accept = |mut reply: WorkerReply, seen: &mut HashMap<i64, Vec<u8>>| -> Result<WorkerReply> {
        if let Some(error) = reply.error.take() {
            anyhow::bail!(error)
        }
        for call in reply.fresh.drain(..) {
            let hash = digest(&call)?;
            ensure!(seen.insert(call.index, hash.clone()).is_none(), DRIFT);
            if let Some(expected) = prior.get(&call.index) {
                ensure!(expected.as_ref().is_none_or(|old| *old == hash), DRIFT);
            } else {
                issued.push(call);
            }
            if i64::try_from(seen.len())? > super::limits::MAX_SCRIPT_CALLS {
                anyhow::bail!("This run called for too many steps")
            }
        }
        Ok(reply)
    };
    let mut last = None;
    if cold {
        last = Some(accept(slice(initial)?, seen)?);
    }
    // The replacement may have settled after its descendants. Deliver the earliest
    // reachable settlement, then reconsider calls that depend on that answer.
    let mut ready: VecDeque<_> = history
        .into_iter()
        .filter(|e| {
            !e.output && !matches!(e.call.status.as_str(), "running" | "approval") && !settled.contains(&e.call.index)
        })
        .collect();
    while let Some(position) = ready.iter().position(|e| seen.contains_key(&e.call.index)) {
        let Some(entry) = ready.remove(position) else { break };
        let call = entry.call;
        settled.insert(call.index);
        last = Some(accept(
            slice(WorkerRequest { total: None, script: String::new(), payload: String::new(), calls: vec![call] })?,
            seen,
        )?);
    }
    let waiting_retry = retries.into_keys().filter(|i| seen.contains_key(i)).min();
    for (index, hash) in &prior {
        if let Some(actual) = seen.get(index) {
            ensure!(hash.as_ref().is_none_or(|expected| expected == actual), DRIFT);
        } else {
            ensure!(waiting_retry.is_some_and(|retry| retry < *index), DRIFT);
        }
    }
    let mut reply = match last {
        Some(reply) => reply,
        None => accept(
            slice(WorkerRequest { total: None, script: String::new(), payload: String::new(), calls: vec![] })?,
            seen,
        )?,
    };
    reply.fatal = reply.fatal.or(failed_output);
    reply.fresh = issued;
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::super::script_child::WorkerCall;
    use super::*;

    #[test]
    fn a_different_call_at_the_same_position_stops_recovery() {
        let mut engine = None;
        let history = vec![Recorded {
            superseded: false,
            call: WorkerCall {
                index: 1,
                tokens: 0,
                status: "done".into(),
                output: Some("answer".into()),
                error: None,
                schema: None,
            },
            output: false,
            digest: Some(vec![0; 32]),
        }];
        let result = drain(
            &mut HashMap::new(),
            &mut HashSet::new(),
            true,
            WorkerRequest { total: None, script: "approval('changed')".into(), payload: String::new(), calls: vec![] },
            history,
            |request| super::super::script_run::answer(&mut engine, request),
        );
        assert_eq!(result.err().unwrap().to_string(), DRIFT);
    }
}
