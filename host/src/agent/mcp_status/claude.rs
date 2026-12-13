//! Claude Code's MCP servers on one login, from `claude mcp list` run on it: the account's `claude.ai *` connectors
//! come with the login, so another login lists others.

use super::{Failure, Group, Server, State, public_detail, public_reason};
use anyhow::anyhow;
use std::time::Duration;

/// Each server is tried, so the command takes about 9 s for 30 of them.
const TIMEOUT: Duration = Duration::from_secs(60);
const ACCOUNT_PREFIX: &str = "claude.ai ";
/// What follows a server's address on its line, by state.
const STATES: [(&str, State); 4] =
    [(" - ✔ ", State::Connected), (" - ! ", State::NeedsAuth), (" - ✘ ", State::Failed), (" - - ", State::Unchecked)];

pub(super) async fn read(env: Vec<(String, String)>) -> Result<Vec<Server>, (Failure, anyhow::Error)> {
    let harness = codync_agent::backends::harness("claude").expect("Claude Code is a known agent");
    let Some(out) = codync_agent::backends::run_cli_within(harness, "mcp list", &env, TIMEOUT).await else {
        return Err((Failure::Unavailable, anyhow!("`claude mcp list` didn't run")));
    };
    if !out.status.success() {
        return Err((Failure::Failed, anyhow!("`claude mcp list` exited with {}", out.status)));
    }
    Ok(parse(&String::from_utf8_lossy(&out.stdout)))
}

/// `name: address - ✔ Connected`, `… - ! Needs authentication`, `… - ✘ Failed to connect — reason`,
/// `… - - Not checked (…)`. Other lines (the header, blanks) are skipped.
fn parse(text: &str) -> Vec<Server> {
    text.lines().filter_map(line).collect()
}

fn line(line: &str) -> Option<Server> {
    let (at, state, marker) =
        STATES.iter().filter_map(|(m, s)| line.find(m).map(|at| (at, *s, *m))).min_by_key(|x| x.0)?;
    let (name, address) = line[..at].split_once(": ")?;
    let status = line[at + marker.len()..].trim();
    let reason = match state {
        State::Failed => status.split_once('—').map(|(_, why)| public_reason(why)).filter(|w| !w.is_empty()),
        State::Unchecked => Some(public_reason(status)).filter(|w| !w.is_empty()),
        _ => None,
    };
    let group = if name.starts_with(ACCOUNT_PREFIX) { Group::Account } else { Group::Shared };
    // A trailing "(HTTP)" / "(SSE)" names the transport, not the address.
    let address = address.trim_end_matches(" (HTTP)").trim_end_matches(" (SSE)");
    Some(Server { name: name.trim().to_owned(), group, state, detail: public_detail(address), reason })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_reads_into_servers_by_group_and_state() {
        let servers = parse(
            "Checking MCP server health…\n\n\
             claude.ai Gmail: https://gmailmcp.googleapis.com/mcp/v1 - ✔ Connected\n\
             claude.ai Slack: https://mcp.slack.com/mcp - ! Needs authentication\n\
             plugin:figma:figma: https://mcp.figma.com/mcp?token=abc (HTTP) - ! Needs authentication\n\
             plugin:github:github: https://api.githubcopilot.com/mcp/ (HTTP) - ✘ Failed to connect — HTTP 400: bad request - x\n\
             cua: /Applications/Cua.app/cua mcp - - Not checked (folder not trusted; run `claude` here)\n",
        );
        assert_eq!(servers.len(), 5);
        assert_eq!((servers[0].group, servers[0].state), (Group::Account, State::Connected));
        assert_eq!(servers[0].detail, "https://gmailmcp.googleapis.com");
        assert_eq!((servers[1].group, servers[1].state), (Group::Account, State::NeedsAuth));
        assert_eq!((servers[2].name.as_str(), servers[2].group), ("plugin:figma:figma", Group::Shared));
        assert_eq!(servers[2].detail, "https://mcp.figma.com", "the path and query stay out");
        assert_eq!(servers[3].state, State::Failed);
        assert_eq!(servers[3].reason.as_deref(), Some("HTTP 400: bad request - x"));
        assert_eq!(servers[4].state, State::Unchecked);
        assert!(servers[4].reason.as_deref().is_some_and(|r| r.starts_with("Not checked")));
    }
}
