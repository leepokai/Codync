//! One queue for the computer, rebuilt from running step rows on restart.
//! Each run gets one turn before another step of that run. A bot has one actor,
//! so a second message in its inbox would occupy a place without doing work.
use crate::LockExt;
use crate::hub::{BotStatus, Hub};
use crate::store::Store;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};

const RANGE: std::ops::RangeInclusive<usize> = 1..=16;
const KEY: &str = "workflows.stepsAtOnce";

fn limit(store: &Store) -> Result<usize> {
    let value = store.kv_read(KEY)?.map_or(Ok(6), |s| s.parse::<usize>())?;
    checked(value)
}

fn checked(n: usize) -> Result<usize> {
    ensure!(RANGE.contains(&n), "workflow steps at once must be between 1 and 16");
    Ok(n)
}

pub(crate) fn settings(hub: &Hub, update: Option<&Value>) -> Result<Value> {
    let _gate = hub.workflows.enter();
    if let Some(value) = update {
        let parsed = value.as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        let saved = checked(parsed).and_then(|n| hub.store.kv_set_stamped(KEY, |_| Ok(n.to_string())));
        let outcome = match &saved {
            Ok(()) => "saved",
            Err(_) if !RANGE.contains(&parsed) => "invalid",
            Err(_) => "failed",
        };
        crate::analytics::capture(
            hub,
            crate::analytics::Event::WorkflowLimitChanged,
            serde_json::Map::from_iter([("outcome".into(), outcome.into())]),
        );
        saved?;
        hub.emit_workflow(json!({"type":"workflow","change":"settings"}));
    }
    Ok(json!({"stepsAtOnce":limit(&hub.store)?}))
}

#[derive(Default)]
pub(super) struct Queue {
    waiting: VecDeque<Batch>,
    queued: HashSet<String>,
    active: HashMap<String, String>,
    last: Option<String>,
}

struct Batch {
    run: String,
    steps: VecDeque<(String, String)>,
}

impl Queue {
    fn add(&mut self, run: &str, bot: &str, step: &str) {
        if self.active.contains_key(step) || !self.queued.insert(step.to_owned()) {
            return;
        }
        let item = (bot.into(), step.into());
        if let Some(batch) = self.waiting.iter_mut().find(|b| b.run == run) {
            batch.steps.push_back(item);
        } else {
            self.waiting.push_back(Batch { run: run.into(), steps: VecDeque::from([item]) });
        }
    }

    fn take(&mut self, max: usize, paused: impl Fn(&str) -> bool) -> Vec<(String, String)> {
        let mut selected = vec![];
        let mut occupied = self.active.values().filter(|bot| !paused(bot)).count();
        let mut busy: HashSet<_> = self.active.values().cloned().collect();
        while occupied < max {
            if self.waiting.len() > 1 && self.waiting.front().is_some_and(|b| Some(&b.run) == self.last.as_ref()) {
                self.waiting.rotate_left(1);
            }
            let Some((i, j)) = self
                .waiting
                .iter()
                .enumerate()
                .find_map(|(i, batch)| batch.steps.iter().position(|(bot, _)| !busy.contains(bot)).map(|j| (i, j)))
            else {
                break;
            };
            let Some(mut batch) = self.waiting.remove(i) else { break };
            let Some((bot, step)) = batch.steps.remove(j) else { break };
            self.queued.remove(&step);
            busy.insert(bot.clone());
            self.active.insert(step.clone(), bot.clone());
            selected.push((bot, step));
            occupied += 1;
            self.last = Some(batch.run.clone());
            if !batch.steps.is_empty() {
                self.waiting.push_back(batch);
            }
        }
        selected
    }

    fn remove(&mut self, step: &str) {
        if self.active.remove(step).is_some() || !self.queued.remove(step) {
            return;
        }
        for batch in &mut self.waiting {
            batch.steps.retain(|(_, id)| id != step);
        }
        self.waiting.retain(|b| !b.steps.is_empty());
    }
}

pub(super) fn release(hub: &Hub, step: &str) {
    hub.workflows.slots.locked().remove(step);
}

/// Call under the workflow gate. Recovery supplies the same rows as a new dispatch.
pub(super) fn enqueue(hub: &Hub, steps: &[(String, String)]) -> Result<()> {
    if steps.is_empty() {
        return Ok(());
    }
    let runs = hub.store.with_immediate(|tx| {
        let mut query = tx.prepare("SELECT COALESCE(run_id,id) FROM workflow_steps WHERE id=?1")?;
        Ok(steps
            .iter()
            .map(|(_, id)| query.query_row([id], |r| r.get::<_, String>(0)))
            .collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    {
        let mut slots = hub.workflows.slots.locked();
        for ((bot, step), run) in steps.iter().zip(runs) {
            slots.add(&run, bot, step);
        }
    }
    dispatch(hub)
}

pub(super) fn dispatch(hub: &Hub) -> Result<()> {
    // Deleting an actor while it is working can leave no turn to send the final reply.
    let active = hub.workflows.slots.locked().active.clone();
    for (step, bot) in active {
        if !hub.has_actor(&bot) {
            super::run::fail_step(hub, &step, "Choose a bot for this step")?;
        }
    }
    if hub.workflows.slots.locked().waiting.is_empty() {
        return Ok(());
    }
    let max = limit(&hub.store)?;
    let steps = hub.workflows.slots.locked().take(max, |bot| hub.runtime(bot).status == BotStatus::NeedsYou);
    for (bot, step) in steps {
        if let Err(error) = super::worker::prepare(hub, &bot, &step)
            .and_then(|()| hub.send_cmd(&bot, crate::agent::bot::Cmd::WorkflowStep { step_id: step.clone() }))
        {
            tracing::warn!(bot, step, error = format!("{error:#}"), "couldn't start a workflow step");
            let reason =
                if super::worker::private(&bot) { error.to_string() } else { "Choose a bot for this step".into() };
            super::run::fail_step(hub, &step, &reason)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_limits_leave_the_saved_value_alone() {
        crate::analytics::tests::queued(|hub| {
            settings(hub, Some(&json!(16))).unwrap();
            for invalid in [json!(-1), json!(0), json!(17), json!(1.5), json!("4"), Value::Null] {
                assert!(settings(hub, Some(&invalid)).is_err());
                assert_eq!(limit(&hub.store).unwrap(), 16);
            }
        });
    }

    #[test]
    fn competing_runs_alternate_and_a_waiting_card_frees_a_place() {
        let mut q = Queue::default();
        q.add("a", "a1", "1");
        q.add("a", "a2", "2");
        q.add("a", "a3", "3");
        assert_eq!(q.take(1, |_| false)[0].1, "1");
        q.add("b", "b1", "4");
        q.add("b", "b2", "5");
        assert_eq!(q.take(1, |_| false), []);
        assert_eq!(q.take(1, |bot| bot == "a1")[0].1, "4");
        q.remove("1");
        q.remove("4");
        assert_eq!(q.take(1, |_| false)[0].1, "2");
        q.remove("2");
        assert_eq!(q.take(1, |_| false)[0].1, "5");
    }

    #[test]
    fn busy_bots_do_not_consume_another_place_or_block_a_ready_bot() {
        let mut q = Queue::default();
        q.add("a", "bot", "first");
        q.add("a", "bot", "second");
        q.add("a", "other", "third");
        assert_eq!(q.take(3, |_| false), [("bot".into(), "first".into()), ("other".into(), "third".into())]);
        q.remove("second");
        q.remove("first");
        assert_eq!(q.take(3, |_| false), []);
    }
}
