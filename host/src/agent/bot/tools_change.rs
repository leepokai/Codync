//! How a change to the bot reaches a session that is already live ([every
//! change](../../../../docs/features/context-and-memory/changes-in-a-session.md)): now (the agent restarts into the
//! same session before its next turn, with its launch settings and servers as they are now: a tool taken away,
//! permissions, credentials, a repair, tools on an agent that defers them, a connection the conversation waits on), or
//! later, the session going on as it opened until its cache has gone (a tool given to an agent that loads its tools
//! upfront while its cache is warm, a setting the agent reads only as it starts) ([a tool
//! given](../../../../docs/features/context-and-memory/changes-in-a-session.md#a-tool-given)). A change waits only
//! where that comes soon enough (`Actor::changes_wait`); anywhere else it applies now.

/// What changed in the bot's connectors, or in one of Codync's own servers it switches (computer use, team
/// management, Codync's memory, the project's linked servers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// Nothing that reaches a session.
    None,
    /// One or more turned off: their tools go at once on every agent, a safety boundary.
    Removed,
    /// One or more turned on by the user.
    Added,
    /// A Composio app turned on: its tools come through the one `composio` server, which no warm patch lists
    /// (`market::told` lists connectors only), so it reaches the session at once.
    App,
    /// A connection the bot itself asked for (`request_connection`) was set up: the conversation waits on it.
    Asked,
    /// A paused connector works again (`market::unavailable`).
    Back,
}

impl Change {
    /// What the user's change of the bot's connectors from `before` to `after` is.
    pub(super) fn of(before: &[String], after: &[String]) -> Self {
        if before.iter().any(|id| !after.contains(id)) {
            Self::Removed
        } else if after.iter().any(|id| !before.contains(id) && id.starts_with(crate::market::composio::PREFIX)) {
            Self::App
        } else if after.iter().any(|id| !before.contains(id)) {
            Self::Added
        } else {
            Self::None
        }
    }

    /// A server the bot has `before` and `after` (a switch): taken away, given, or neither.
    pub(super) fn switched(before: bool, after: bool) -> Self {
        match (before, after) {
            (true, false) => Self::Removed,
            (false, true) => Self::Added,
            _ => Self::None,
        }
    }
}

/// When a change reaches the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Apply {
    Nothing,
    /// The agent restarts into its session before its next turn, with its launch settings and servers as they are
    /// now (`restart_before_turn`). On an agent that defers its MCP tools the cached prefix stays, and the agent tells
    /// the model of the new tools itself, so Codync sends no patch.
    Now,
    /// The session goes on as it opened until its cache has gone: the first turn after that reopens it with the change
    /// (`Actor::takes_changes`), as a rebase does that comes before. Until then a new tool's server set differs from the
    /// one it opened with (and a connector's `connectors` warm patch says so, `market::told`), and a setting the agent
    /// reads as it starts waits as a `settings` one.
    Later,
}

/// How a change of tools reaches a session on an agent that defers its MCP tools behind tool search (`defers`), which
/// may wait for its cache to go or not (`waits`: it may still be there, an unknown TTL counting as warm, and the chat's
/// tools wait for that, `Actor::tools_wait`).
pub(super) fn reach(change: Change, defers: bool, waits: bool) -> Apply {
    match change {
        Change::None => Apply::Nothing,
        Change::Removed | Change::Asked | Change::App => Apply::Now,
        Change::Added | Change::Back if defers || !waits => Apply::Now,
        Change::Added | Change::Back => Apply::Later,
    }
}

/// A setting the agent reads only as it starts, with no part in its prompt or tools (its own memory where it resumes,
/// Claude Code's session messaging, the size it compacts at): it waits for the chat to be left alone where changes do
/// (`waits`, `Actor::changes_wait`), else the agent restarts for it.
pub(super) fn setting(changed: bool, waits: bool) -> Apply {
    match (changed, waits) {
        (false, _) => Apply::Nothing,
        (true, true) => Apply::Later,
        (true, false) => Apply::Now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|&id| id.to_owned()).collect()
    }

    #[test]
    fn a_connector_turned_on_while_warm_restarts_only_an_agent_that_defers_its_tools() {
        let added = Change::of(&ids(&["gh"]), &ids(&["gh", "linear"]));
        assert_eq!(added, Change::Added);
        assert_eq!(reach(added, true, true), Apply::Now, "Claude Code announces the tools itself");
        assert_eq!(reach(added, false, true), Apply::Later, "an upfront agent keeps its tool list while warm");
        assert_eq!(reach(added, false, false), Apply::Now, "nothing to keep once the cache is gone");
        assert_eq!(reach(Change::Back, false, true), Apply::Later);
        assert_eq!(reach(Change::Back, true, true), Apply::Now);
    }

    #[test]
    fn a_connector_turned_off_or_asked_for_applies_now_on_every_agent() {
        let removed = Change::of(&ids(&["gh", "linear"]), &ids(&["linear", "slack"]));
        assert_eq!(removed, Change::Removed, "a removal goes first, whatever came with it");
        for (defers, warm) in [(true, true), (false, true), (false, false)] {
            assert_eq!(reach(removed, defers, warm), Apply::Now);
            assert_eq!(reach(Change::Asked, defers, warm), Apply::Now);
        }
        assert_eq!(reach(Change::of(&ids(&["a", "b"]), &ids(&["b", "a"])), false, true), Apply::Nothing);
    }

    #[test]
    fn a_switched_server_is_a_tool_given_or_taken_and_a_start_setting_waits() {
        assert_eq!(Change::switched(true, false), Change::Removed);
        assert_eq!(Change::switched(false, true), Change::Added);
        assert_eq!(Change::switched(true, true), Change::None);
        assert_eq!(reach(Change::switched(true, false), false, true), Apply::Now, "computer use off goes now");
        assert_eq!(reach(Change::switched(false, true), false, true), Apply::Later, "on, upfront and warm");
        assert_eq!(reach(Change::switched(false, true), true, true), Apply::Now, "on, deferring");
        assert_eq!((setting(true, true), setting(false, true)), (Apply::Later, Apply::Nothing));
        assert_eq!(setting(true, false), Apply::Now, "nothing waits here: the agent restarts for it");
        assert_eq!(reach(Change::Added, false, false), Apply::Now, "no end of the cache to wait for");
    }

    #[test]
    fn a_composio_app_turned_on_applies_now_on_every_agent() {
        let app = Change::of(&ids(&["gh"]), &ids(&["gh", "linear", "composio-slack"]));
        assert_eq!(app, Change::App, "no warm patch lists an app");
        for (defers, warm) in [(true, true), (false, true), (false, false)] {
            assert_eq!(reach(app, defers, warm), Apply::Now);
        }
    }
}
