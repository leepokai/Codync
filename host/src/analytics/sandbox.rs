//! `sandbox_started`, `sandbox_start_failed`, `sandbox_lock_restored`, `app_thread_ask_without_sandbox`: agents in the
//! OS sandbox (`crate::sandbox`: plan threads, side questions, outside apps' threads), never a path or a policy.

use super::{Event, capture};
use crate::hub::Hub;
use crate::sandbox::Profile;
use codync_sandbox::Support;
use serde_json::json;

/// Agent `agent` started in the sandbox under `profile` (`kind`: `plan`, `side` or `app`).
pub fn sandbox_started(hub: &Hub, profile: Profile, agent: &str) {
    let support = match crate::sandbox::support() {
        Support::Full => "full",
        Support::Partial(_) => "partial",
        Support::Unsupported(_) => "unsupported",
    };
    // Whether the user's runtime folder (its session services) is out of the sandbox's reach: `none` where there is none.
    let runtime = if crate::sandbox::runtime_dirs().is_empty() { "none" } else { "hidden" };
    let p = json!({"kind": profile.kind(), "agent": agent, "backend": codync_sandbox::backend().as_str(), "support": support, "runtime": runtime});
    capture(hub, Event::SandboxStarted, p.as_object().cloned().unwrap_or_default());
}

/// A sandbox under `profile` couldn't be set up, so its agent didn't start.
pub fn sandbox_failed(hub: &Hub, profile: Profile, error: &anyhow::Error) {
    let p = json!({"kind": profile.kind(), "backend": codync_sandbox::backend().as_str(), "failure": failure(error)});
    capture(hub, Event::SandboxStartFailed, p.as_object().cloned().unwrap_or_default());
}

#[derive(Clone, Copy, Debug)]
pub enum LockRestoreReason {
    TurnEnded,
    AgentStopped,
    AgentExit,
    FailedReopen,
    FailedReopenWorkEnded,
    SideEnded,
}

/// Locked paths that differed: `count` put back, `failed` that couldn't be, and why recovery ran.
pub fn sandbox_lock_restored(hub: &Hub, count: usize, failed: usize, reason: LockRestoreReason) {
    let reason = match reason {
        LockRestoreReason::TurnEnded => "turn_ended",
        LockRestoreReason::AgentStopped => "agent_stopped",
        LockRestoreReason::AgentExit => "agent_exit",
        LockRestoreReason::FailedReopen => "failed_reopen",
        LockRestoreReason::FailedReopenWorkEnded => "failed_reopen_work_ended",
        LockRestoreReason::SideEnded => "side_ended",
    };
    let p = json!({"count": count, "failed": failed, "backend": codync_sandbox::backend().as_str(), "reason": reason});
    capture(hub, Event::SandboxLockRestored, p.as_object().cloned().unwrap_or_default());
}

/// The category of a setup failure, never its text (it names paths).
fn failure(error: &anyhow::Error) -> &'static str {
    if let Some(e) = error.downcast_ref::<codync_sandbox::Error>() {
        return e.category();
    }
    if crate::sandbox::usable() { "other" } else { "unsupported" }
}

/// An outside app's thread at Auto on agent `agent` took a turn at Ask: the sandbox can't hold its agent here.
pub fn app_thread_held_to_ask(hub: &Hub, agent: &str) {
    let reason = match crate::sandbox::support() {
        Support::Unsupported(_) => "unsupported",
        Support::Full | Support::Partial(_) => "folder_or_agent",
    };
    let p = json!({"agent": agent, "backend": codync_sandbox::backend().as_str(), "reason": reason});
    capture(hub, Event::AppThreadAskWithoutSandbox, p.as_object().cloned().unwrap_or_default());
}
