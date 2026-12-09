//! Repeated identical tool inputs: the watchdog's privacy-safe matcher for passive polling loops.

use crate::store::Entry;
use std::collections::HashSet;

/// Completed calls of one tool with one input this many times in a row are a polling loop.
pub(super) const REPEATED_INPUT: usize = 8;

/// The first of the last [`REPEATED_INPUT`] tool entries when they are one meaningful tool called with one input,
/// however much their output changed. Entries without input hashes, without a meaningful identity, or not completed
/// are no evidence of a finished poll.
pub(super) fn repeated<'a>(calls: &[&'a Entry]) -> Option<&'a Entry> {
    let run = calls.get(calls.len().saturating_sub(REPEATED_INPUT)..).filter(|run| run.len() == REPEATED_INPUT)?;
    let first = run[0];
    let hash = input_hash(first)?;
    let tool_identity = identity(first)?;
    let ids: HashSet<_> =
        run.iter().filter_map(|e| e.data["toolCallId"].as_str().filter(|id| !id.is_empty())).collect();
    if ids.len() != REPEATED_INPUT {
        return None;
    }
    run.iter()
        .all(|e| {
            e.data["status"] == "completed"
                && input_hash(e) == Some(hash)
                && identity(e).as_deref() == Some(tool_identity.as_str())
        })
        .then_some(first)
}

fn input_hash(e: &Entry) -> Option<&str> {
    e.data["inputHash"].as_str().filter(|hash| !hash.is_empty())
}

/// What makes this the same tool without looking at its arguments: an MCP server/name pair when there is one, else
/// a real title. A generic `Tool` title is no identity: different parameterless tools must not group together.
fn identity(e: &Entry) -> Option<String> {
    let server = e.data["tool"]["server"].as_str().filter(|s| !s.is_empty());
    let name = e.data["tool"]["name"].as_str().filter(|n| !n.is_empty());
    if let (Some(server), Some(name)) = (server, name) {
        return Some(format!("mcp:{server}:{name}"));
    }
    let title = e.data["title"].as_str().filter(|title| !title.is_empty() && *title != "Tool")?;
    Some(format!("title:{title}"))
}
