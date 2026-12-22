//! The calls of a subagent that the agent shows in the turn without ever saying they ended (Devin,
//! `docs/upstream-agents/devin.md`). It does say when the subagent itself ends, so they end with it instead of spinning
//! until the turn does.

use super::Actor;
use super::turn::tool_open;
use crate::analytics::{self, StepsClosed};
use codync_agent::events::{Subagent, SubagentEnd};
use serde_json::Value;

/// Where a tool entry keeps the id of the subagent that made its call.
const MADE_BY: &str = "subagentId";

/// A subagent, as the turn last heard of it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Heard {
    /// It works on after the turn, so the turn's end says nothing of it.
    background: bool,
    ended: Option<SubagentEnd>,
}

impl Actor {
    /// Takes in what the agent says of a subagent itself: its end is the end of every call it left open.
    pub(super) fn hear_of_subagent(&mut self, said: &Subagent) {
        let Some(id) = &said.id else { return };
        let heard = self.subagents.entry(id.clone()).or_default();
        heard.background = said.background.unwrap_or(heard.background);
        // One that starts again under its id makes calls again.
        heard.ended = said.ended;
        let Some(end) = said.ended else { return };
        let mut closed = 0;
        for entry_id in self.tools.values() {
            if let Some(mut e) = self.hub.store.entry(entry_id)
                && e.data[MADE_BY] == id.as_str()
                && tool_open(&e.data)
            {
                e.data["status"] = end.as_str().into();
                self.hub.set_entry(entry_id, &e.data);
                closed += 1;
            }
        }
        self.report_steps_closed(StepsClosed::WithSubagent, closed);
    }

    /// Keeps on a call's entry which subagent made it. A call that comes after its subagent ended is over too.
    pub(super) fn mark_made_by(&self, data: &mut Value, made_by: Option<String>) {
        if let Some(id) = made_by {
            data[MADE_BY] = id.into();
        }
        let ended = data[MADE_BY].as_str().and_then(|id| self.subagents.get(id)?.ended);
        if let Some(end) = ended
            && tool_open(data)
        {
            data["status"] = end.as_str().into();
            self.report_steps_closed(StepsClosed::Late, 1);
        }
    }

    /// Whether the turn's end finds this call open though its subagent can't have outlived the turn: the agent never
    /// said that it ended.
    pub(super) fn end_unheard(&self, data: &Value) -> bool {
        data[MADE_BY].as_str().is_some_and(|id| !self.subagents.get(id).is_some_and(|heard| heard.background))
    }

    pub(super) fn report_steps_closed(&self, when: StepsClosed, steps: usize) {
        if steps > 0 {
            analytics::subagent_steps_closed(&self.hub, &self.cfg.backend, when, steps);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
    use codync_agent::events::Event;
    use codync_network::Access;
    use serde_json::{Value, json};

    /// A call subagent `a1` made, as Devin's adapter sends one.
    fn call(id: &str) -> Event {
        Event::parse(&json!({"sessionUpdate": "tool_call", "toolCallId": id, "title": "Read notes.txt", "kind": "read",
            "_meta": {"cognition.ai/subagent_context": {"parentAgentId": "a1"}}}))
    }

    /// What Devin's adapter says of `a1` itself: `what` is `started` or `completed`.
    fn said(what: &str, mut facts: Value) -> Event {
        facts["agentId"] = "a1".into();
        let mut update = json!({"sessionUpdate": "tool_call_update", "toolCallId": "a1", "_meta": {}});
        update["_meta"][format!("cognition.ai/subagent_{what}")] = facts;
        Event::parse(&update)
    }

    /// When the host ended how many steps, in a turn that hears `events` and then ends, cut off or not.
    async fn closed(events: Vec<Event>, cut_off: bool) -> Vec<(Value, Value)> {
        let dir = std::env::temp_dir().join(format!("codync-subagents-{}", uuid::Uuid::new_v4()));
        let hub = crate::chat::calls::context::tests::hub();
        let cfg = turbo_cfg("subagents", &dir, None, false);
        let mut fixture = turbo_test_actor(hub.clone(), cfg, &dir, Access::Allow, None).await;
        fixture.actor.turn = Some(1);
        for event in events {
            fixture.actor.on_update(event);
        }
        fixture.actor.close_attempt(cut_off);
        let sent = hub.analytics.take_events().into_iter().filter(|e| e["event"] == "subagent_steps_closed");
        sent.map(|e| (e["properties"]["when"].clone(), e["properties"]["steps"].clone())).collect()
    }

    /// `with_turn` is what a later version of Devin that no longer says its subagents ended would show.
    #[tokio::test]
    async fn only_steps_whose_subagents_end_was_never_heard_count_as_left_spinning() {
        let foreground = || said("started", json!({"isBackground": false}));
        let ended = || said("completed", json!({"success": true}));
        let heard = closed(vec![foreground(), call("r1"), call("r2"), ended(), call("r3")], false).await;
        assert_eq!(heard, [(json!("with_subagent"), json!(2)), (json!("late"), json!(1))]);

        let unheard = closed(vec![foreground(), call("r1"), call("r2")], false).await;
        assert_eq!(unheard, [(json!("with_turn"), json!(2))]);
        // A stop cuts the subagent off, and one in the background works on after the turn.
        assert_eq!(closed(vec![foreground(), call("r1")], true).await, []);
        let background = said("started", json!({"isBackground": true}));
        assert_eq!(closed(vec![background, call("r1")], false).await, []);
    }
}
