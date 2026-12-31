use super::calls_tool;
use crate::api::devices::LOCAL_ONLY;

/// The agent of a turn that was stopped would go on through a server that isn't one of these.
#[test]
fn every_server_a_bots_agent_calls_is_known_as_one() {
    // `agentCall` is of a coding agent outside Codync, which is in no bot's turn.
    let servers = LOCAL_ONLY.iter().filter(|method| method.ends_with("Call") && **method != "agentCall");
    let unknown: Vec<_> = servers.filter(|method| !calls_tool(method)).collect();
    assert!(unknown.is_empty(), "not in BOT_TOOL_CALLS or AGENT_TOOL_CALLS: {unknown:?}");
}
