//! `sandbox_started`, `sandbox_start_failed`, `sandbox_lock_restored`: plan threads' agents in the OS sandbox
//! (`crate::sandbox`), never a path or a policy.

use super::{Event, capture};
use crate::hub::Hub;
use codync_sandbox::Support;
use serde_json::json;

/// A plan thread's agent `agent` started in the sandbox.
pub fn sandbox_started(hub: &Hub, agent: &str) {
    let support = match crate::sandbox::support() {
        Support::Full => "full",
        Support::Partial(_) => "partial",
        Support::Unsupported(_) => "unsupported",
    };
    let p = json!({"kind": "plan", "agent": agent, "backend": codync_sandbox::backend().as_str(), "support": support});
    capture(hub, Event::SandboxStarted, p.as_object().cloned().unwrap_or_default());
}

/// A plan thread's sandbox couldn't be set up, so its agent didn't start.
pub fn sandbox_failed(hub: &Hub, error: &anyhow::Error) {
    let p = json!({"kind": "plan", "backend": codync_sandbox::backend().as_str(), "failure": failure(error)});
    capture(hub, Event::SandboxStartFailed, p.as_object().cloned().unwrap_or_default());
}

#[derive(Clone, Copy, Debug)]
pub enum LockRestoreReason {
    TurnEnded,
    AgentStopped,
    AgentExit,
    FailedReopen,
}

/// `count` locked paths were put back; reports why, never which files.
pub fn sandbox_lock_restored(hub: &Hub, count: usize, reason: LockRestoreReason) {
    let reason = match reason {
        LockRestoreReason::TurnEnded => "turn_ended",
        LockRestoreReason::AgentStopped => "agent_stopped",
        LockRestoreReason::AgentExit => "agent_exit",
        LockRestoreReason::FailedReopen => "failed_reopen",
    };
    let p = json!({"count": count, "backend": codync_sandbox::backend().as_str(), "reason": reason});
    capture(hub, Event::SandboxLockRestored, p.as_object().cloned().unwrap_or_default());
}

/// The category of a setup failure, never its text (it names paths).
fn failure(error: &anyhow::Error) -> &'static str {
    if let Some(e) = error.downcast_ref::<codync_sandbox::Error>() {
        return e.category();
    }
    if crate::sandbox::usable() { "other" } else { "unsupported" }
}
