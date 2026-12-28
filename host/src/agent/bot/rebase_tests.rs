use super::typed_compact;
use crate::agent::bot::Adapter;

/// #1343: Codex compacts only on its bare `/compact`; words after it make a message there, not the user's rebase.
#[test]
fn only_a_compact_the_agent_runs_is_the_users_compaction() {
    assert!(typed_compact(Adapter::Codex, "/compact", "/compact"));
    assert!(typed_compact(Adapter::Codex, "/compact", "/compact \n"));
    assert!(!typed_compact(Adapter::Codex, "/compact", "/compact keep the plan"));
    // Claude's command takes what to keep.
    let claude = "/compact When your context is summarized";
    assert!(typed_compact(Adapter::Claude, claude, "/compact"));
    assert!(typed_compact(Adapter::Claude, claude, "/compact keep the plan"));
    assert!(typed_compact(Adapter::Other, "/compress", "/compress keep the plan"));
    assert!(!typed_compact(Adapter::Codex, "/compact", "compact"));
    assert!(!typed_compact(Adapter::Claude, claude, "/clear"));
}
