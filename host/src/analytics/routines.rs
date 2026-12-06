//! Routine chaining decisions: bounded categories and counts, never trigger data.

use super::{Event, capture};
use crate::hub::Hub;
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineChainUpstream {
    Succeeded,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineChainDecision {
    Queued,
    Busy,
    Depth,
}

/// 构造串联决策属性，仅允许固定分类与数量，不接受标识或用户内容。
fn properties(upstream: RoutineChainUpstream, decision: RoutineChainDecision, count: u64) -> Map<String, Value> {
    let mut properties = Map::from_iter([
        (
            "upstream".into(),
            match upstream {
                RoutineChainUpstream::Succeeded => "succeeded",
                RoutineChainUpstream::Failed => "failed",
            }
            .into(),
        ),
        ("outcome".into(), if decision == RoutineChainDecision::Queued { "queued" } else { "skipped" }.into()),
        ("count".into(), count.into()),
    ]);
    match decision {
        RoutineChainDecision::Queued => {}
        RoutineChainDecision::Busy => {
            properties.insert("reason".into(), "busy".into());
        }
        RoutineChainDecision::Depth => {
            properties.insert("reason".into(), "depth".into());
        }
    }
    properties
}

/// 在串联状态成功持久化后记录一种决策的数量；不携带routine、bot或运行标识。
///
/// Args:
///     hub: 已持有用户统计开关的host。
///     upstream: 上游最终结果的固定分类。
///     decision: 排队或跳过的固定分类。
///     count: 本次该分类的下游数量。
pub fn routine_chain_decided(hub: &Hub, upstream: RoutineChainUpstream, decision: RoutineChainDecision, count: u64) {
    capture(hub, Event::RoutineChainDecided, properties(upstream, decision, count));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chain_decisions_have_only_bounded_categories_and_counts() {
        for (upstream, expected) in
            [(RoutineChainUpstream::Succeeded, "succeeded"), (RoutineChainUpstream::Failed, "failed")]
        {
            for (decision, outcome, reason) in [
                (RoutineChainDecision::Queued, "queued", None),
                (RoutineChainDecision::Busy, "skipped", Some("busy")),
                (RoutineChainDecision::Depth, "skipped", Some("depth")),
            ] {
                let mut expected = json!({"upstream": expected, "outcome": outcome, "count": 7});
                if let Some(reason) = reason {
                    expected["reason"] = reason.into();
                }
                // 精确属性集合既验证分类，也防止追加任何名称、标识、文本或错误内容。
                assert_eq!(Value::Object(properties(upstream, decision, 7)), expected);
            }
        }
    }
}
