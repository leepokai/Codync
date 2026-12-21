//! `sandbox_started`, `sandbox_start_failed`, `sandbox_lock_restored`, `app_thread_ask_without_sandbox`,
//! `sandbox_setting_changed`, `sandbox_held_changed`, `sandbox_network_blocked`, `sandbox_network_answered`: agents in the OS sandbox (`crate::sandbox`: plan threads, side questions, outside apps' threads, bots), never a path, a domain or a policy.

use super::{Event, capture};
use crate::hub::Hub;
use crate::sandbox::{Answer, Blocked, Held, Profile, Sandbox};
use codync_sandbox::Support;
use serde_json::json;

/// Agent `agent` started in the sandbox under `profile` (`kind`: `plan`, `side`, `app` or `bot`).
pub fn sandbox_started(hub: &Hub, profile: Profile, agent: &str) {
    let support = match crate::sandbox::support() {
        Support::Full => "full",
        Support::Partial(_) => "partial",
        Support::Unsupported(_) => "unsupported",
    };
    // Whether the user's runtime folder (its session services) is out of the sandbox's reach: `none` where there is none.
    let runtime = if crate::sandbox::runtime_dirs().is_empty() { "none" } else { "hidden" };
    let p = json!({"kind": profile.kind(), "agent": agent, "backend": codync_sandbox::backend().as_str(), "support": support, "runtime": runtime, "bus": bus(agent)});
    capture(hub, Event::SandboxStarted, p.as_object().cloned().unwrap_or_default());
}

/// How the session bus stands against the tree: `abstract_open` where it listens on an abstract address the kernel
/// can't keep the tree from (Linux before 6.12, under bubblewrap or Landlock: the failure count), `abstract` where it
/// can (Landlock ABI 6, for an agent that doesn't keep the bus for its keyring), `path` otherwise (a bus behind the hidden runtime folder, or none).
fn bus(agent: &str) -> &'static str {
    // An agent that needs the keyring and gets no filtering proxy (Landlock, or no runtime folder) keeps the bus.
    #[cfg(target_os = "linux")]
    let scoped = codync_sandbox::landlock_abi() >= 6
        && !(codync_agent::footprint::footprint(agent, &[]).keyring
            && (codync_sandbox::backend() == codync_sandbox::Backend::Landlock
                || crate::sandbox::runtime_dirs().is_empty()));
    // Only Linux has abstract addresses.
    #[cfg(not(target_os = "linux"))]
    let scoped = {
        let _ = agent;
        false
    };
    bus_kind(codync_sandbox::session_bus_is_abstract(), scoped)
}

/// [`bus`] from whether the bus is at an abstract address and whether the kernel scopes abstract sockets.
fn bus_kind(is_abstract: bool, scoped: bool) -> &'static str {
    match (is_abstract, scoped) {
        (false, _) => "path",
        (true, true) => "abstract",
        (true, false) => "abstract_open",
    }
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

/// Locked paths that differed: `count` put back, `failed` that couldn't be, `git` paths named by Git configuration, and why recovery ran.
pub fn sandbox_lock_restored(hub: &Hub, count: usize, failed: usize, git: usize, reason: LockRestoreReason) {
    let reason = match reason {
        LockRestoreReason::TurnEnded => "turn_ended",
        LockRestoreReason::AgentStopped => "agent_stopped",
        LockRestoreReason::AgentExit => "agent_exit",
        LockRestoreReason::FailedReopen => "failed_reopen",
        LockRestoreReason::FailedReopenWorkEnded => "failed_reopen_work_ended",
        LockRestoreReason::SideEnded => "side_ended",
    };
    let p = json!({"count": count, "failed": failed, "git": git, "backend": codync_sandbox::backend().as_str(), "reason": reason});
    capture(hub, Event::SandboxLockRestored, p.as_object().cloned().unwrap_or_default());
}

/// The category of a setup failure, never its text (it names paths).
fn failure(error: &anyhow::Error) -> &'static str {
    if let Some(e) = error.downcast_ref::<codync_sandbox::Error>() {
        return e.category();
    }
    if error.downcast_ref::<crate::sandbox::GitConfigUnread>().is_some() {
        return "git_config";
    }
    if error.downcast_ref::<crate::sandbox::OutsideFolders>().is_some() {
        return "folder";
    }
    if error.downcast_ref::<crate::sandbox::CantHold>().is_some() {
        return "cant_hold";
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

/// The user changed a bot's Sandbox setting (`sandbox::set`), on agent `agent`: what it is now and which part changed;
/// folders, domains and ports as counts, never which.
pub fn sandbox_setting_changed(hub: &Hub, agent: &str, before: &Sandbox, now: &Sandbox) {
    let p = json!({
        "agent": agent, "hold": now.hold, "isolate_apps": now.isolate_apps, "folders": now.writable.len(),
        "network": now.network, "domains": now.domains.len(), "local_ports": now.local_ports.len(),
        "network_changed": before.network != now.network,
        "hold_changed": before.hold != now.hold, "apps_changed": before.isolate_apps != now.isolate_apps,
        "backend": codync_sandbox::backend().as_str(),
    });
    capture(hub, Event::SandboxSettingChanged, p.as_object().cloned().unwrap_or_default());
}

/// What holds a bot's or thread's agent `agent` changed since its last turn (`held`: `off`, `codync`, or `agent`, its
/// own sandbox in place of Codync's), and its chat was told.
pub fn sandbox_held_changed(hub: &Hub, agent: &str, held: Held) {
    let p = json!({"agent": agent, "held": held});
    capture(hub, Event::SandboxHeldChanged, p.as_object().cloned().unwrap_or_default());
}

/// A sandboxed agent's connection was refused: `reason` ([`Blocked`]).
pub fn sandbox_network_blocked(hub: &Hub, reason: Blocked) {
    let p = json!({"reason": reason, "backend": codync_sandbox::backend().as_str()});
    capture(hub, Event::SandboxNetworkBlocked, p.as_object().cloned().unwrap_or_default());
}

/// The user answered a network card, or it expired with its turn (none).
pub fn sandbox_network_answered(hub: &Hub, answer: Option<Answer>) {
    let answer = answer.map_or_else(|| json!("expired"), |answer| json!(answer));
    capture(hub, Event::SandboxNetworkAnswered, json!({"answer": answer}).as_object().cloned().unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::bus_kind;

    #[test]
    fn an_abstract_bus_counts_as_open_wherever_the_kernel_cant_scope_it() {
        assert_eq!(bus_kind(true, false), "abstract_open");
        assert_eq!(bus_kind(true, true), "abstract");
        assert_eq!(bus_kind(false, false), "path");
        assert_eq!(bus_kind(false, true), "path");
    }
}
