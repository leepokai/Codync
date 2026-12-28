//! Links where Windows refuses symlinks (no Developer Mode): the junction and copy fallback of `links`.

use super::tests::temp;
use super::*;
use std::io::Write as _;

/// Links as Windows makes them without Developer Mode: every symlink refused with error 1314.
fn refused(source: &Path, at: &Path) -> Result<(How, Option<String>)> {
    put_with(source, at, |_, at| {
        std::fs::create_dir_all(at.parent().expect("a parent"))?;
        Err(std::io::Error::from_raw_os_error(1314).into())
    })
}

#[cfg(windows)]
#[test]
fn without_the_right_to_symlink_a_folder_gets_a_junction_and_a_file_a_copy() {
    let dir = temp();
    let (own, project) = (dir.join("own"), dir.join("project"));
    let skill = project.join(".claude/skills/review");
    assert_eq!(refused(&skill, &own.join(".claude/skills/review")).unwrap(), (How::Link, None));
    assert!(is_link_to(&own.join(".claude/skills/review"), &skill), "a junction counts as Codync's link");
    std::fs::write(skill.join("SKILL.md"), "edited").unwrap();
    assert_eq!(std::fs::read_to_string(own.join(".claude/skills/review/SKILL.md")).unwrap(), "edited", "live");
    let (how, sum) = refused(&project.join("CLAUDE.md"), &own.join("CLAUDE.md")).unwrap();
    assert_eq!((how, sum.is_some()), (How::Copy, true));
    assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "CLAUDE.md");
    // Removing them never touches the project's.
    remove_link(&own.join(".claude/skills/review")).unwrap();
    remove_link(&own.join("CLAUDE.md")).unwrap();
    assert!(skill.join("SKILL.md").exists() && project.join("CLAUDE.md").exists());
    // Any other error is no reason to copy.
    let other = put_with(&project.join("AGENTS.md"), &own.join("AGENTS.md"), |_, _| anyhow::bail!("no"));
    assert!(other.is_err() && std::fs::symlink_metadata(own.join("AGENTS.md")).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_copy_stays_codyncs_when_its_project_file_is_edited_in_place_and_then_replaced() {
    let dir = temp();
    let (own, project) = (dir.join("own"), dir.join("project"));
    let (how, sum) = refused(&project.join("CLAUDE.md"), &own.join("CLAUDE.md")).unwrap();
    let mut record = Record::default();
    record.links.push(Link { how, sum, ..Link::new("CLAUDE.md".into(), project.join("CLAUDE.md")) });
    // Edited in place (the bot's copy must not follow, or it reads as the user's), then saved as a new file.
    std::fs::OpenOptions::new().append(true).open(project.join("CLAUDE.md")).unwrap().write_all(b" edited").unwrap();
    std::fs::remove_file(project.join("CLAUDE.md")).unwrap();
    std::fs::write(project.join("CLAUDE.md"), "saved anew").unwrap();
    apply(&own, Some(&project), &mut record).unwrap();
    assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "saved anew");
    assert!(record.has("CLAUDE.md"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(windows)]
#[test]
fn a_copied_file_follows_its_project_file_until_the_user_edits_it() {
    let dir = temp();
    let (own, project) = (dir.join("own"), dir.join("project"));
    let (how, sum) = refused(&project.join("CLAUDE.md"), &own.join("CLAUDE.md")).unwrap();
    let mut record = Record::default();
    record.links.push(Link { how, sum, ..Link::new("CLAUDE.md".into(), project.join("CLAUDE.md")) });
    apply(&own, Some(&project), &mut record).unwrap();
    assert!(record.links.iter().any(|l| l.path == "CLAUDE.md" && l.how == How::Copy), "{:?}", record.links);
    // Saved as a new file (an editor's save, a checkout): the copy is behind, and made again.
    std::fs::remove_file(project.join("CLAUDE.md")).unwrap();
    std::fs::write(project.join("CLAUDE.md"), "saved anew").unwrap();
    apply(&own, Some(&project), &mut record).unwrap();
    assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "saved anew");
    assert!(record.has("CLAUDE.md"));
    // Edited in the bot's folder alone: the user's now, never overwritten or removed.
    let link = record.links.iter().find(|l| l.path == "CLAUDE.md").unwrap().clone();
    std::fs::remove_file(own.join("CLAUDE.md")).unwrap();
    std::fs::write(own.join("CLAUDE.md"), "mine").unwrap();
    assert!(link.found(&own).is_none());
    apply(&own, Some(&project), &mut record).unwrap();
    assert!(!record.has("CLAUDE.md"));
    apply(&own, None, &mut record).unwrap();
    assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "mine");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn copying_never_overwrites_a_file_beside_the_place() {
    let dir = temp();
    let (own, project) = (dir.join("own"), dir.join("project"));
    std::fs::write(own.join("CLAUDE.md.codync-partial"), "mine").unwrap();
    refused(&project.join("CLAUDE.md"), &own.join("CLAUDE.md")).unwrap();
    assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "CLAUDE.md");
    assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md.codync-partial")).unwrap(), "mine");
    let left: Vec<_> = std::fs::read_dir(&own).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 3, "no partial file left behind: {left:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
