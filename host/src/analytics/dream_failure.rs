//! Why a dreaming run failed, for `dream_failed` and `dream_ran`: categories only, never an error's text.

use serde_json::Value;

/// Why a dreaming run failed, into `p`: `failure`, as `turn_finished`'s category, and for an agent's error answer
/// (`agent_error`) `agent_reason`, as `turn_finished`'s.
pub fn why_failed(p: &mut Value, error: &anyhow::Error) {
    let (kind, rpc) = super::turns::failure_kind(error);
    p["failure"] = kind.into();
    if let Some(rpc) = rpc {
        p["agent_reason"] = super::turns::agent_reason(rpc).into();
    }
}

#[cfg(test)]
mod tests {
    use super::why_failed;
    use crate::chat::oneshot::JobEnded;
    use codync_agent::acp::RpcError;
    use serde_json::{Value, json};

    fn why(error: anyhow::Error) -> Value {
        let mut p = json!({});
        why_failed(&mut p, &error.context("dreaming"));
        p
    }

    #[test]
    fn a_failed_run_names_its_kind_and_the_agents_reason_never_its_text() {
        let limit = RpcError { code: -32603, message: "429 Too Many Requests".into(), kind: None };
        assert_eq!(why(limit.into()), json!({"failure": "agent_error", "agent_reason": "rate_limit"}));
        let coded =
            RpcError { code: -32603, message: "Internal error".into(), kind: Some("usage_limit_exceeded".into()) };
        assert_eq!(why(coded.into()), json!({"failure": "agent_error", "agent_reason": "usage_limit_exceeded"}));
        assert_eq!(why(JobEnded::Hung.into()), json!({"failure": "job_hung"}));
        assert_eq!(why(JobEnded::TimedOut.into()), json!({"failure": "job_timeout"}));
        assert_eq!(why(JobEnded::Exited.into()), json!({"failure": "job_exited"}));
        assert_eq!(why(crate::chat::memory::NoPlan.into()), json!({"failure": "no_plan"}));
        assert_eq!(why(anyhow::anyhow!("disk full")), json!({"failure": "other"}));
    }
}
