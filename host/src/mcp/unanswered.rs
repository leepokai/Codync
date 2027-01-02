//! A tool call the host got but never answered (#1117): the bridge gave up waiting, the host restarted mid-call, the
//! connection dropped. It may have been done, so the agent hears that, and how to check, never that the host couldn't
//! be reached: told so, bots sent their message again and the user got it twice.

use super::Server;
use crate::analytics::reported::{App, Reported, Track};
use crate::local_api::Key;
use std::time::Duration;

/// What the agent reads for a call to `server`'s tool `name`, from `bot` (empty for a session that isn't a bot), whose
/// answer never came (`why`).
pub(super) fn text(server: Server, name: &str, bot: &str, why: &str) -> String {
    if reads(name) {
        return format!("The Codync host didn't answer ({why}). This call only reads: call it again.");
    }
    format!(
        "The Codync host got this call but didn't answer ({why}), so it may have been done. {}",
        check(server, name, bot)
    )
}

/// Whether tool `name` only reads, so a call left unanswered changed nothing.
pub(super) fn reads(name: &str) -> bool {
    ["list_", "read_memory", "search_", "get_", "thread_list", "thread_read", "thread_wait"]
        .iter()
        .any(|start| name.starts_with(start))
        || matches!(
            name,
            "work_status"
                | "recall_task"
                | "worker_capabilities"
                | "routine_list"
                | "workflow_list"
                | "dev_server_logs"
                | "whoami"
                | "read_progress"
                | "screenshot"
        )
}

/// How to tell whether a call to `name` was done, before making it again.
fn check(server: Server, name: &str, bot: &str) -> &'static str {
    match (server, name) {
        // A group chat's message lands in the room, which search_history doesn't read.
        (Server::Chat, "send_message" | "send_file") if crate::store::is_group_chat_id(bot) => {
            "You can't check the room from here: don't send it again."
        }
        (Server::Chat, "send_message") => {
            "Check the destination first (search_history for your chat). Don't send it again unless it failed."
        }
        (Server::Chat, "send_file") => {
            "Look for it with search_history before sending it again; without that tool, don't send it again."
        }
        (Server::Chat, "react") => "If it went through, the user sees it already: don't react again.",
        // The user may have answered it already, which clears the card a second ask would be refused by.
        (Server::Chat, "request_decision") => {
            "Don't ask again: if its card went up, the user's answer comes back as their next message."
        }
        (Server::Chat, "publish_artifact") => "list_artifacts shows whether it was published.",
        (Server::Chat, "start_dev_server" | "stop_dev_server") => "list_dev_servers shows whether it was done.",
        // Words to a thread, a chat or another bot.
        (Server::Team, _) => "It can't be checked: don't send it again unless you know it didn't arrive.",
        (
            Server::Chat,
            "add_task" | "update_task" | "steer_task" | "open_plan" | "save_plan" | "propose_start_work",
        ) => "work_status shows your tasks: check it before calling again.",
        // A clientRequestId makes a thread's message safe to repeat; thread_list shows a status, not the words sent.
        (Server::Network, "send_message") => {
            "read_replies lists your requests still running: check it before sending again. To a thread, calling it \
             again with the same clientRequestId never sends it twice."
        }
        (Server::Network, "thread_launch" | "routine_run" | "workflow_run") => {
            "Calling it again with the same clientRequestId never does it twice; without one, check thread_list, \
             routine_list or workflow_list first."
        }
        (Server::Routines, _) => "list_routines shows whether it was done.",
        (Server::Workflows, "run_workflow") => {
            "Don't start another run. Wait for the result in this chat or check the run in Workflows. Shared listings omit run history."
        }
        (Server::Workflows, _) => "list_workflows shows whether it was done.",
        (Server::Manage, _) => "list_team shows whether it was done.",
        (Server::Memory, _) => "read_memory shows whether it was done.",
        (Server::Computer, _) => "Look at the screen before doing it again.",
        (Server::Browser, _) => "Look at the page (snapshot) before doing it again.",
        (Server::Composio, _) => "Check in the app itself before running it again.",
        (Server::RemoteWork, _) => "Look on that computer (remote_read, remote_job) before doing it again.",
        _ => "Check whether it took effect before calling it again; a call that only reads is safe to repeat.",
    }
}

/// Counts it (`tool_call_unanswered`), off the call's path: a host this slow may not take it either.
pub(super) fn report(port: u16, key: &Key, server: Server) {
    let (body, key) = (Track::body(App::Mcp, Reported::ToolCallUnanswered { server }), key.clone());
    tokio::spawn(async move {
        if let Err(e) = super::host_call(port, &key, "track", &body, Duration::from_secs(10)).await {
            tracing::debug!(error = format!("{e:#}"), "an unanswered tool call wasn't counted");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_that_only_reads_is_simply_made_again() {
        let answer = text(Server::Team, "list_bots", "b1", "timed out");
        assert!(answer.contains("call it again") && !answer.contains("may have been done"), "{answer}");
        assert!(text(Server::Network, "send_message", "s1", "timed out").contains("may have been done"));
    }

    #[test]
    fn a_message_in_a_group_chat_is_never_sent_again() {
        let group = format!("{}x", crate::store::GROUP_CHAT_PREFIX);
        assert!(text(Server::Chat, "send_message", &group, "timed out").contains("don't send it again"));
    }

    #[test]
    fn a_choice_or_a_thread_message_is_never_called_safe_to_repeat() {
        let decision = text(Server::Chat, "request_decision", "b1", "timed out");
        assert!(decision.contains("Don't ask again") && !decision.contains("safe"), "{decision}");
        let sent = text(Server::Network, "send_message", "s1", "timed out");
        assert!(sent.contains("read_replies") && sent.contains("clientRequestId"), "{sent}");
    }

    #[test]
    fn an_unanswered_workflow_launch_is_not_repeated_or_inferred_from_a_shared_listing() {
        let hint = text(Server::Workflows, "run_workflow", "b1", "timed out");
        assert!(hint.contains("Don't start another run") && !hint.contains("list_workflows"));
    }

    #[test]
    fn the_host_counts_it_from_the_track_body() {
        let body = Track::body(App::Mcp, Reported::ToolCallUnanswered { server: Server::Chat });
        assert_eq!(body, serde_json::json!({"app": "mcp", "event": "tool_call_unanswered", "server": "chat"}));
    }
}
