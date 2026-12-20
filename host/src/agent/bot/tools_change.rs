//! How a change to the bot's connectors reaches a session that is already live: at once (the agent restarts into the
//! same session before its next turn, with the servers as they are now), or as a warm patch while its cache is warm,
//! the tools arriving when the conversation is next folded in
//! ([decision 1](../../../../docs/plans/cold-rebase.md#decisions)).

/// What changed in the bot's connectors.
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
}

/// How a change reaches the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    Nothing,
    /// The agent restarts into its session before its next turn, with the servers as they are now
    /// (`restart_before_turn`). On an agent that defers its MCP tools the cached prefix stays, and the agent tells
    /// the model of the new tools itself, so Codync sends no patch.
    Restart,
    /// No restart while the cache is warm: a `connectors` warm patch says what changed (`market::told`).
    Patch,
}

/// How `change` reaches a session on an agent that defers its MCP tools behind tool search (`defers`), whose cache
/// is warm or not (`warm`: an unknown TTL counts as warm).
pub(super) fn reach(change: Change, defers: bool, warm: bool) -> Reach {
    match change {
        Change::None => Reach::Nothing,
        Change::Removed | Change::Asked | Change::App => Reach::Restart,
        Change::Added | Change::Back if defers || !warm => Reach::Restart,
        Change::Added | Change::Back => Reach::Patch,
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
        assert_eq!(reach(added, true, true), Reach::Restart, "Claude Code announces the tools itself");
        assert_eq!(reach(added, false, true), Reach::Patch, "an upfront agent keeps its tool list while warm");
        assert_eq!(reach(added, false, false), Reach::Restart, "nothing to keep once the cache is gone");
        assert_eq!(reach(Change::Back, false, true), Reach::Patch);
        assert_eq!(reach(Change::Back, true, true), Reach::Restart);
    }

    #[test]
    fn a_connector_turned_off_or_asked_for_applies_now_on_every_agent() {
        let removed = Change::of(&ids(&["gh", "linear"]), &ids(&["linear", "slack"]));
        assert_eq!(removed, Change::Removed, "a removal goes first, whatever came with it");
        for (defers, warm) in [(true, true), (false, true), (false, false)] {
            assert_eq!(reach(removed, defers, warm), Reach::Restart);
            assert_eq!(reach(Change::Asked, defers, warm), Reach::Restart);
        }
        assert_eq!(reach(Change::of(&ids(&["a", "b"]), &ids(&["b", "a"])), false, true), Reach::Nothing);
    }

    #[test]
    fn a_composio_app_turned_on_applies_now_on_every_agent() {
        let app = Change::of(&ids(&["gh"]), &ids(&["gh", "linear", "composio-slack"]));
        assert_eq!(app, Change::App, "no warm patch lists an app");
        for (defers, warm) in [(true, true), (false, true), (false, false)] {
            assert_eq!(reach(app, defers, warm), Reach::Restart);
        }
    }
}
