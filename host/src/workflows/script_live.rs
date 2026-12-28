//! The run claim serializes slices. Never hold the pool lock during child I/O.
//! A missing child reconstructs its promises by consuming settlements in commit order.
use super::script_child::{Process, WorkerReply, WorkerRequest};
use super::script_journal::{Recorded, digest};
use crate::{LockExt, hub::Hub};
use anyhow::{Result, ensure};
use std::collections::{HashMap, HashSet};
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
    let live = hub.workflows.children.0.locked().remove(id);
    let cold = live.is_none();
    if cfg!(test) {
        let mut engine = None;
        return drain(&mut HashMap::new(), &mut HashSet::new(), true, script, payload, history, |req| {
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
    let result =
        drain(&mut live.seen, &mut live.settled, cold, script, payload, history, |req| live.process.slice(&req));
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
    script: String,
    payload: String,
    history: Vec<Recorded>,
    mut slice: impl FnMut(WorkerRequest) -> Result<WorkerReply>,
) -> Result<WorkerReply> {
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
        last = Some(accept(slice(WorkerRequest { script, payload, calls: vec![] })?, seen)?);
    }
    for entry in history {
        let call = entry.call;
        if matches!(call.status.as_str(), "running" | "approval") || !settled.insert(call.index) {
            continue;
        }
        ensure!(seen.contains_key(&call.index), DRIFT);
        // Outputs settle in the same turn they are emitted.
        if entry.output {
            continue;
        }
        last = Some(accept(
            slice(WorkerRequest { script: String::new(), payload: String::new(), calls: vec![call] })?,
            seen,
        )?);
    }
    ensure!(
        prior
            .iter()
            .all(|(i, hash)| seen.get(i).is_some_and(|actual| hash.as_ref().is_none_or(|expected| expected == actual))),
        DRIFT
    );
    let mut reply = match last {
        Some(reply) => reply,
        None => accept(slice(WorkerRequest { script: String::new(), payload: String::new(), calls: vec![] })?, seen)?,
    };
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
            call: WorkerCall {
                index: 1,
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
            "approval('changed')".into(),
            String::new(),
            history,
            |request| super::super::script_run::answer(&mut engine, request),
        );
        assert_eq!(result.err().unwrap().to_string(), DRIFT);
    }
}
