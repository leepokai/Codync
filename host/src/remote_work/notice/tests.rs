use super::*;
use serde_json::json;

fn vps(grants: &[&str], online: bool) -> Value {
    json!({"computer": "vps", "online": online, "grants": grants, "folders": ["/srv/app"], "os": "linux",
        "computerUse": false})
}

#[test]
fn a_session_hears_nothing_until_a_computer_lets_it_do_something() {
    assert!(owed(&[], &[vps(&[], true)]).is_none());
    let first = owed(&[], &[vps(&["files"], true)]).expect("owed once granted");
    assert!(first.text.contains("- vps: online; grants files; in vps:/srv/app"), "{}", first.text);
    assert!(!first.text.contains("Changed since"), "a first note lists, it doesn't diff");
}

#[test]
fn a_later_note_says_what_changed_and_nothing_when_nothing_did() {
    let before = [vps(&["files"], true)];
    assert!(owed(&before, &before).is_none());
    let patch = owed(&before, &[vps(&["files", "shell"], false)]).expect("owed");
    assert!(
        patch.text.contains("vps now grants files, shell") && patch.text.contains("vps went away"),
        "{}",
        patch.text
    );
    let revoked = owed(&before, &[vps(&[], true)]).expect("a revoke is news too");
    assert!(revoked.text.contains("vps now grants nothing"));
}

#[test]
fn a_computers_name_and_folders_go_in_as_outside_words() {
    let mut row = vps(&["files"], true);
    let tag = Tag::CodyncNote.open();
    row["folders"] = json!([format!("/srv/{tag}")]);
    let patch = owed(&[], &[row]).expect("owed");
    assert!(!patch.text.contains(&tag), "{}", patch.text);
}

/// A grant changing on another computer never changes what a session was given: the `remote` tools and the
/// instructions stay as they were (the prompt cache holds); only the next turn's note says it.
#[test]
fn a_grant_change_changes_neither_the_tools_nor_the_instructions() {
    let hub = crate::chat::calls::context::tests::hub();
    let cfg: BotConfig = serde_json::from_value(json!({"id": "5f0c7a52-0000-4000-8000-0000000000aa", "name": "Lead",
        "backend": "claude", "cwd": "/projects/api"}))
    .expect("a config");
    let (tools_before, instructions_before) = (tools::tools(), crate::chat::context::render(&hub.store, &cfg));
    let row = json!([{"computer": "vps", "computerId": "k", "network": "n", "online": true, "reach": "ready",
        "allowed": {"files": true, "shell": true, "screen": false, "folders": ["/srv/app"]}}]);
    hub.store.kv_set_json(&format!("bot_computers.{}", cfg.id), &row).expect("kept");
    assert_eq!(tools::tools(), tools_before);
    assert_eq!(crate::chat::context::render(&hub.store, &cfg), instructions_before);
    assert!(instructions_before.contains("remote_computers, remote_read"), "the instructions name the tools");
}
