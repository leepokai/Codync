//! A bot's agent put back where it came from a moment after it changed (`bot_agent_reverted`): a client saving a
//! form it opened before the change writes the old agent over the new one. Every agent change is noted, but only a
//! client's form save (`Hub::save_bot_form`) that puts it back is reported: a chat's agent pick (`setChatModel`)
//! switched back and forth is the user's own choice. Changing a form's agent back on purpose takes longer than the
//! window, so a form's return inside it is this bug, which the iPhone's autosaves had (`BotDraft.edits`).

use crate::LockExt as _;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// How long after a change putting the agent back counts as a revert, in milliseconds.
const WINDOW_MS: i64 = 10_000;

/// Each bot's last agent change: the agent it left and when.
#[derive(Default)]
struct Changes(HashMap<String, (String, i64)>);

impl Changes {
    /// Notes bot `id` moving `from` one agent `to` another at `now`. Whether that put it back on the agent it left
    /// less than the window ago.
    fn note(&mut self, id: &str, from: &str, to: &str, now: i64) -> bool {
        let reverted = self.0.get(id).is_some_and(|(left, at)| left == to && now - at <= WINDOW_MS);
        self.0.insert(id.to_owned(), (from.to_owned(), now));
        reverted
    }
}

static CHANGES: LazyLock<Mutex<Changes>> = LazyLock::new(Mutex::default);

/// Notes that bot `id`'s agent changed `from` one `to` another; whether it went back to the one it had just left.
pub(super) fn reverted(id: &str, from: &str, to: &str) -> bool {
    CHANGES.locked().note(id, from, to, crate::store::now_ms())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_back_to_the_agent_just_left_is_a_revert() {
        let mut changes = Changes::default();
        assert!(!changes.note("b", "custom", "kimi", 1_000), "the first change is the user's");
        assert!(changes.note("b", "kimi", "custom", 1_800), "put back 0.8 s later");
    }

    #[test]
    fn a_later_switch_back_or_another_agent_is_not() {
        let mut changes = Changes::default();
        changes.note("b", "custom", "kimi", 0);
        assert!(!changes.note("b", "kimi", "custom", WINDOW_MS + 1), "the user went back on purpose");
        let mut changes = Changes::default();
        changes.note("b", "custom", "kimi", 0);
        assert!(!changes.note("b", "kimi", "claude", 500), "another agent");
        changes.note("c", "custom", "kimi", 0);
        assert!(!changes.note("b", "claude", "custom", 600), "another bot's change doesn't count");
    }
}
