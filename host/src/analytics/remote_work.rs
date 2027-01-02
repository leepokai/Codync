//! `remote_call`, `remote_call_served`, `remote_grant_changed`: bots working on the user's other computers
//! (`network::calls`, `remote_work`). Feature use only: never a path, a command, a computer's or bot's name.

use super::{Event, capture};
use crate::hub::Hub;
use crate::network::calls::{CallOutcome, Op};
use crate::remote_work::Served;
use crate::remote_work::copy::Does;
use crate::remote_work::grants::{ANY_BOT, Changed, Grant, Sandbox};
use crate::remote_work::home::Mixed;
use crate::store::EntryKind;
use serde_json::json;
use std::time::Duration;

/// A call this computer made: its op, how it went, how long it took and how much came back, in buckets.
pub fn remote_call(hub: &Hub, op: Op, outcome: Result<(), CallOutcome>, took: Duration, size: usize) {
    let outcome = outcome.map_or_else(CallOutcome::as_str, |()| "ok");
    let p =
        json!({"op": op.as_str(), "outcome": outcome, "duration": duration_bucket(took), "size": size_bucket(size)});
    capture(hub, Event::RemoteCall, p.as_object().cloned().unwrap_or_default());
}

/// Another computer's call answered here; `failure` says why one was refused (`no_grant`, `outside_folder`,
/// `private`, `not_full`), or that its answer was too large to send (`answer_too_large`).
pub fn remote_call_served(hub: &Hub, op: Op, served: Served, failure: Option<&str>, sandboxed: bool) {
    let p = json!({"op": op.as_str(), "outcome": served.as_str(), "failure": failure, "sandboxed": sandboxed});
    capture(hub, Event::RemoteCallServed, p.as_object().cloned().unwrap_or_default());
}

/// A grant here set, changed or revoked: what it gives now and gave before, how many folders, and whether its computer is
/// a cloud computer.
pub fn remote_grant_changed(hub: &Hub, changed: &Changed) {
    if changed.before == changed.after {
        return;
    }
    let gives = |g: Option<&Grant>| {
        let g = g.cloned().unwrap_or_default();
        json!({"files": g.files, "shell": g.shell, "screen": g.screen, "sandbox": g.sandbox.as_str()})
    };
    let after = changed.after.as_ref();
    let p = json!({
        "now": gives(after),
        "before": gives(changed.before.as_ref()),
        "allBots": after.or(changed.before.as_ref()).is_some_and(|g| g.bot == ANY_BOT),
        "folders": after.map_or(0, |g| g.folders.len()),
        "cloud": after.is_some_and(|g| crate::network::cloud::of(hub, &g.network, &g.computer_id).is_some()),
    });
    capture(hub, Event::RemoteGrantChanged, p.as_object().cloned().unwrap_or_default());
}

/// Why an allowed grant request gave nothing.
#[derive(Clone, Copy)]
pub enum GrantRefused {
    /// A folder on its card leads elsewhere by then.
    FolderMoved,
    /// Its card is from before an update, and doesn't say where the folders really are.
    OldCard,
}

/// The user allowed a grant request and nothing was given.
pub fn remote_grant_refused(hub: &Hub, why: GrantRefused) {
    let reason = match why {
        GrantRefused::FolderMoved => "folder_moved",
        GrantRefused::OldCard => "old_card",
    };
    let p = json!({"reason": reason});
    capture(hub, Event::RemoteGrantRefused, p.as_object().cloned().unwrap_or_default());
}

/// A group another of the user's computers owns asked for a turn of a bot here, or one it has came without all its files.
pub fn group_remote_turn_served(hub: &Hub, outcome: crate::chat::group::across::Served) {
    let p = json!({"outcome": outcome.as_str()});
    capture(hub, Event::GroupRemoteTurnServed, p.as_object().cloned().unwrap_or_default());
}

/// What became of a bot of another computer that the user put in a group here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupMember {
    Added,
    Allowed,
    Declined,
    /// Its computer couldn't take the question: an older Codync, another account, no such bot.
    Failed,
    Removed,
    /// Unknown here, also once the other computers were asked, so the group it was put in isn't saved.
    Unknown,
}

pub fn group_remote_member(hub: &Hub, what: GroupMember) {
    let what = match what {
        GroupMember::Added => "added",
        GroupMember::Allowed => "allowed",
        GroupMember::Declined => "declined",
        GroupMember::Failed => "failed",
        GroupMember::Removed => "removed",
        GroupMember::Unknown => "unknown",
    };
    let p = json!({"what": what});
    capture(hub, Event::GroupRemoteMember, p.as_object().cloned().unwrap_or_default());
}

/// How the turn of a bot of another computer in a group here ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupTurned {
    Answered,
    Passed,
    Failed,
    /// Its computer didn't answer, so it got no turn.
    Away,
    Limited,
    Refused,
    Stopped,
    /// What came of it once this computer no longer waited.
    Late,
}

pub fn group_remote_turn(hub: &Hub, outcome: GroupTurned) {
    let outcome = match outcome {
        GroupTurned::Answered => "answered",
        GroupTurned::Passed => "passed",
        GroupTurned::Failed => "failed",
        GroupTurned::Away => "away",
        GroupTurned::Limited => "limited",
        GroupTurned::Refused => "refused",
        GroupTurned::Stopped => "stopped",
        GroupTurned::Late => "late",
    };
    let p = json!({"outcome": outcome});
    capture(hub, Event::GroupRemoteTurn, p.as_object().cloned().unwrap_or_default());
}

/// The user turned the sandbox of a bot's commands here off or back on (`allBots`: a computer's `*` grant).
pub fn remote_sandbox_changed(hub: &Hub, now: Sandbox, all_bots: bool) {
    let p = json!({"sandbox": now.as_str(), "allBots": all_bots});
    capture(hub, Event::RemoteSandboxChanged, p.as_object().cloned().unwrap_or_default());
}

/// A `remote` tool call that mixed up the two computers.
pub fn remote_path_mixed(hub: &Hub, kind: Mixed) {
    let p = json!({"kind": kind.as_str()});
    capture(hub, Event::RemotePathMixed, p.as_object().cloned().unwrap_or_default());
}

/// A bot's sandbox kept a copy's side on this computer from being read or changed.
pub fn remote_copy_held(hub: &Hub, does: Does) {
    let p = json!({"does": does.as_str()});
    capture(hub, Event::RemoteCopyHeld, p.as_object().cloned().unwrap_or_default());
}

/// Another computer's answer named `count` folders that aren't plain paths.
pub fn remote_folders_dropped(hub: &Hub, count: usize) {
    let p = json!({"count": count});
    capture(hub, Event::RemoteFoldersDropped, p.as_object().cloned().unwrap_or_default());
}

/// A thread started on a folder on another computer (`remote_work::folder::enter`).
pub fn remote_folder_used(hub: &Hub, worktree: bool, made: bool) {
    let p = json!({"worktree": worktree, "made": made});
    capture(hub, Event::RemoteFolderUsed, p.as_object().cloned().unwrap_or_default());
}

fn duration_bucket(took: Duration) -> &'static str {
    match took.as_millis() {
        0..100 => "<100ms",
        100..1000 => "<1s",
        1000..10_000 => "<10s",
        10_000..120_000 => "<2m",
        _ => ">=2m",
    }
}

fn size_bucket(size: usize) -> &'static str {
    match size {
        0 => "0",
        1..65_536 => "<64KB",
        65_536..1_048_576 => "<1MB",
        1_048_576..33_554_432 => "<32MB",
        _ => ">=32MB",
    }
}

/// How reading a group another of the user's computers has went, each time that changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupRead {
    Ok,
    OwnerAway,
    /// Its computer answers no, or nothing this one can read.
    Failed,
}

pub fn group_remote_read(hub: &Hub, outcome: GroupRead) {
    let outcome = match outcome {
        GroupRead::Ok => "ok",
        GroupRead::OwnerAway => "owner_away",
        GroupRead::Failed => "failed",
    };
    let p = json!({"outcome": outcome});
    capture(hub, Event::GroupRemoteRead, p.as_object().cloned().unwrap_or_default());
}

/// What became of a message written here for a group another of the user's computers has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupPost {
    Delivered,
    /// Its computer is away: it waits.
    Queued,
    /// The user took it back before it went.
    Deleted,
    Refused,
}

pub fn group_remote_post(hub: &Hub, by: EntryKind, outcome: GroupPost) {
    let outcome = match outcome {
        GroupPost::Delivered => "delivered",
        GroupPost::Queued => "queued",
        GroupPost::Deleted => "deleted",
        GroupPost::Refused => "refused",
    };
    let p = json!({"from": if by == EntryKind::User { "user" } else { "bot" }, "outcome": outcome});
    capture(hub, Event::GroupRemotePost, p.as_object().cloned().unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::tests::queued;

    #[test]
    fn a_grant_change_reports_what_it_gives_without_names_or_paths() {
        let grant = Grant {
            network: "n".into(),
            computer_id: "k".into(),
            computer: "laptop".into(),
            bot: "lead".into(),
            files: true,
            shell: true,
            folders: vec!["/srv/app".into()],
            ..Grant::default()
        };
        let sent = queued(|hub| remote_grant_changed(hub, &Changed { before: None, after: Some(grant.clone()) }));
        let p = &sent[0]["properties"];
        assert_eq!(sent[0]["event"], "remote_grant_changed");
        assert_eq!(
            (p["now"]["shell"].clone(), p["before"]["files"].clone(), p["folders"].clone()),
            (json!(true), json!(false), json!(1))
        );
        let text = sent[0].to_string();
        assert!(!text.contains("/srv/app") && !text.contains("laptop") && !text.contains("lead"), "{text}");
        assert_eq!(
            queued(|hub| remote_grant_changed(hub, &Changed { before: None, after: None })),
            Vec::<serde_json::Value>::new()
        );
    }

    #[test]
    fn a_call_reports_its_outcome_in_buckets() {
        let sent =
            queued(|hub| remote_call(hub, Op::Grants, Err(CallOutcome::Away), Duration::from_millis(250), 70_000));
        let p = &sent[0]["properties"];
        assert_eq!((p["op"].clone(), p["outcome"].clone()), (json!("grants"), json!("away")));
        assert_eq!((p["duration"].clone(), p["size"].clone()), (json!("<1s"), json!("<1MB")));
    }
}
