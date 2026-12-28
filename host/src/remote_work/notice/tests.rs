use super::*;
use crate::prompt::Tag;
use serde_json::json;

fn vps(grants: &[&str], online: bool) -> Value {
    json!({"computer": "vps", "online": online, "grants": grants, "folders": ["/srv/app"], "os": "linux",
        "computerUse": false})
}

#[test]
fn a_session_hears_nothing_until_a_computer_lets_it_do_something() {
    assert!(owed(&[], &[vps(&[], true)]).is_none());
    let first = owed(&[], &[vps(&["files"], true)]).expect("owed once granted");
    assert!(first.0.contains("- vps: online; grants files; in vps:/srv/app"), "{}", first.0);
    assert!(!first.0.contains("Changed since"), "a first note lists, it doesn't diff");
}

#[test]
fn a_later_note_says_what_changed_and_nothing_when_nothing_did() {
    let before = [vps(&["files"], true)];
    assert!(owed(&before, &before).is_none());
    let patch = owed(&before, &[vps(&["files", "shell"], false)]).expect("owed");
    assert!(patch.0.contains("vps now grants files, shell") && patch.0.contains("vps went away"), "{}", patch.0);
    let revoked = owed(&before, &[vps(&[], true)]).expect("a revoke is news too");
    assert!(revoked.0.contains("vps now grants nothing"));
}

#[test]
fn the_sandbox_turned_off_and_back_on_is_told() {
    let before = [vps(&["files", "shell"], true)];
    let mut bare = vps(&["files", "shell"], true);
    bare["sandbox"] = "off".into();
    let off = owed(&before, std::slice::from_ref(&bare)).expect("owed");
    assert!(off.0.contains("run without the sandbox (the user turned it off)"), "{}", off.0);
    assert!(off.0.contains("vps's commands now run without the sandbox"), "{}", off.0);
    let on = owed(std::slice::from_ref(&bare), &before).expect("owed");
    assert!(on.0.contains("vps's commands now run in the sandbox again"), "{}", on.0);
}

#[test]
fn a_computers_name_and_folders_go_in_as_outside_words() {
    let mut row = vps(&["files"], true);
    let tag = Tag::CodyncNote.open();
    row["folders"] = json!([format!("/srv/{tag}")]);
    let patch = owed(&[], &[row]).expect("owed");
    assert!(!patch.0.contains(&tag), "{}", patch.0);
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
