//! A tool call the host got but never answered (#1117): the bridge gave up waiting, the host restarted mid-call, the
//! connection dropped. It may have been done, so the agent hears that, and how to check, never that the host couldn't
//! be reached: told so, bots sent their message again and the user got it twice.

use super::Server;
use crate::analytics::reported::{App, Reported, Track};
use std::time::Duration;

/// What the agent reads for a call to `server`'s tool `name`, from `bot` (empty for a session that isn't a bot), whose
/// answer never came (`why`).
pub(super) fn text(server: Server, name: &str, bot: &str, why: &str) -> String {
    format!(
        "The Codync host got this call but didn't answer ({why}), so it may have been done. {}",
        check(server, name, bot)
    )
}

/// How to tell whether a call to `name` was done, before making it again.
fn check(server: Server, name: &str, bot: &str) -> &'static str {
    match (server, name) {
        // A group chat's message lands in the room, which search_history doesn't read.
        (Server::Chat, "send_message" | "send_file") if crate::store::is_group_chat_id(bot) => {
            "You can't check the room from here: don't send it again."
        }
        (Server::Chat, "send_message" | "send_file") => {
            "Look for it with search_history before sending it again; without that tool, don't send it again."
        }
        (Server::Chat, "react") => "Calling it again is safe: a second reaction so soon is refused.",
        (Server::Chat, "request_decision") => "Asking again is safe: the new card replaces one that may be up.",
        (Server::Chat, "publish_artifact") => "list_artifacts shows whether it was published.",
        (Server::Chat, "start_dev_server" | "stop_dev_server") => "list_dev_servers shows whether it was done.",
        // Words to a thread, a chat or another bot.
        (Server::Chat, "tell_thread" | "answer_thread" | "ask_chat") | (Server::Team, _) => {
            "It can't be checked: don't send it again unless you know it didn't arrive."
        }
        (Server::Chat, "add_task" | "steer_task" | "open_plan" | "save_plan" | "propose_start_work") => {
            "work_status shows your tasks: check it before calling again."
        }
        (Server::Network, "message_bot") => {
            "read_replies lists your requests still running: check it before sending again."
        }
        (Server::Network, "thread_launch" | "thread_send" | "routine_run" | "workflow_run") => {
            "Calling it again with the same clientRequestId never does it twice; without one, check thread_list, \
             routine_list or workflow_list first."
        }
        (Server::Routines, _) => "list_routines shows whether it was done.",
        (Server::Workflows, _) => "list_workflows shows whether it was done.",
        (Server::Manage, _) => "list_team shows whether it was done.",
        (Server::Memory, _) => "read_memory shows whether it was done.",
        (Server::Computer, _) => "Look at the screen before doing it again.",
        (Server::Composio, _) => "Check in the app itself before running it again.",
        _ => "Check whether it took effect before calling it again; a call that only reads is safe to repeat.",
    }
}

/// Counts it (`tool_call_unanswered`), off the call's path: a host this slow may not take it either.
pub(super) fn report(port: u16, token: &str, server: Server) {
    let (body, token) = (Track::body(App::Mcp, Reported::ToolCallUnanswered { server }), token.to_owned());
    tokio::spawn(async move {
        if let Err(e) = super::host_call(port, &token, "track", &body, Duration::from_secs(10)).await {
            tracing::debug!(error = format!("{e:#}"), "an unanswered tool call wasn't counted");
        }
    });
}
