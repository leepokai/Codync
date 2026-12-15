//! The links Codync makes in a bot's own folder to its project's agent config, and the record of them
//! (`<data>/bots/<id>/project-links.json`), so they are the only ones it ever removes. A file of the bot's own at a
//! link's place is never touched: it stays, and the project's goes where the agent reads it under the bot's
//! (`Item::layer`) or isn't linked. A link the user made is theirs, even one to the same project file: it counts as
//! linked, but Codync never records or removes it.

use anyhow::{Context as _, Result};
use codync_agent::project_config::{self, Found, Kind};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The lines Codync keeps in the folder's `.git/info/exclude`, so its versions never save the links.
const EXCLUDE_START: &str = "# codync: project agent settings (managed)";
const EXCLUDE_END: &str = "# codync: end of project agent settings";

/// What Codync made for a bot.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Record {
    /// The links it made.
    #[serde(default)]
    pub links: Vec<Link>,
    /// The links it couldn't make the last time it tried, relative to the bot's own folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<String>,
    /// The Codex configs it added the bot's folder to as trusted (`trust`), one per Codex home the bot runs on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codex_trust: Vec<PathBuf>,
}

/// A link Codync made: where, and what it pointed to then. Once the user points it elsewhere it is theirs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Link {
    /// Relative to the bot's own folder.
    pub path: String,
    pub target: PathBuf,
}

impl Record {
    /// Whether the link at `place` is still the one Codync made there.
    fn owns(&self, own: &Path, place: &str) -> bool {
        self.links.iter().any(|l| l.path == place && is_link_to(&own.join(place), &l.target))
    }

    pub(super) fn has(&self, place: &str) -> bool {
        self.links.iter().any(|l| l.path == place)
    }
}

/// Whether `at` is a symlink to `target`.
fn is_link_to(at: &Path, target: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok_and(|m| m.file_type().is_symlink())
        && std::fs::read_link(at).is_ok_and(|t| t == target)
}

fn record_file(id: &str) -> PathBuf {
    crate::service::data_dir().join("bots").join(id).join("project-links.json")
}

pub(super) fn load(id: &str) -> Record {
    std::fs::read(record_file(id)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
}

pub(super) fn save(id: &str, record: &Record) -> Result<()> {
    let file = record_file(id);
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).context("creating the bot's data folder")?;
    }
    std::fs::write(&file, serde_json::to_vec_pretty(record)?).context("saving the project links")
}

/// Drops the bot's record, once nothing it lists is left.
pub(super) fn remove(id: &str) {
    if let Err(error) = std::fs::remove_file(record_file(id))
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(bot = id, error = format!("{error:#}"), "couldn't remove the project links' record");
    }
}

/// How one project file reaches the chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// Linked by its own name (or, for `.mcp.json`, its servers handed to the session).
    Linked,
    /// The bot has its own file of that name: the project's is linked where the agent reads it under the bot's.
    Layered,
    /// The bot has its own file of that name, which wins: the project's isn't linked.
    Kept,
}

/// One project file and where it goes in the bot's folder.
#[derive(Clone, Debug)]
pub(crate) struct Planned {
    pub found: Found,
    pub status: Status,
    /// The link Codync makes for it, relative to the bot's folder; none when it makes none: kept, `.mcp.json`, or
    /// linked already by a link of the user's own.
    pub link: Option<String>,
    /// A second link, for the agent its file stands in for (`Item::stands_in_for`) when the bot's own file hides
    /// it: the project's `AGENTS.md` at `.claude/CLAUDE.md`, under the bot's own `CLAUDE.md`.
    pub stand_in: Option<String>,
}

/// What is at a link's place in the bot's folder.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Nothing, or a link Codync made: free for its link.
    Free,
    /// A link of the user's own to the same project file: linked, but not Codync's.
    Users,
    /// Something else of the bot's own (or claimed by another of the project's files in this plan).
    Taken,
}

fn place(own: &Path, at: &str, source: &Path, record: &Record, claimed: &HashSet<String>) -> Place {
    if claimed.contains(at) {
        return Place::Taken;
    }
    let path = own.join(at);
    match std::fs::symlink_metadata(&path) {
        Err(_) => Place::Free,
        Ok(_) if record.owns(own, at) => Place::Free,
        Ok(_) if is_link_to(&path, source) => Place::Users,
        Ok(_) => Place::Taken,
    }
}

/// Where each of `project`'s agent config files would go in the bot's folder `own`, in the project's order: a
/// place one file claims (its own name, or its layer under the bot's file) is taken for the later ones, so the
/// root `CLAUDE.md` layered at `.claude/CLAUDE.md` keeps the project's own `.claude/CLAUDE.md` out. Blocking: it
/// reads both.
pub(crate) fn plan(own: &Path, project: &Path, record: &Record) -> Vec<Planned> {
    let mut claimed = HashSet::new();
    let found = project_config::find(project);
    let shown: HashSet<String> = found.iter().map(|f| f.path.clone()).collect();
    found
        .into_iter()
        .map(|found| {
            if found.item.kind == Kind::McpServers {
                return Planned { found, status: Status::Linked, link: None, stand_in: None };
            }
            let source = found.source(project);
            let at = |place_at: &str, claimed: &HashSet<String>| place(own, place_at, &source, record, claimed);
            let (status, link) = match at(&found.path, &claimed) {
                Place::Free => (Status::Linked, Some(found.path.clone())),
                Place::Users => (Status::Linked, None),
                Place::Taken => match found.item.layer.map(|l| (l, at(l, &claimed))) {
                    Some((layer, Place::Free)) => (Status::Layered, Some(layer.to_owned())),
                    Some((_, Place::Users)) => (Status::Layered, None),
                    _ => (Status::Kept, None),
                },
            };
            // What it reaches the chat by is no other file's: its own name, or its layer.
            match status {
                Status::Linked => claimed.insert(found.path.clone()),
                Status::Layered => claimed.insert(found.item.layer.unwrap_or_default().to_owned()),
                Status::Kept => false,
            };
            let stand_in = stand_in(&found, &shown, &|place_at| at(place_at, &claimed));
            if let Some(place_at) = &stand_in {
                claimed.insert(place_at.clone());
            }
            Planned { found, status, link, stand_in }
        })
        .collect()
}

/// Where a file that stands in for another (`AGENTS.md` for `CLAUDE.md`) is also linked: at that file's layer, when
/// the project has no file of that name and the bot's folder has its own there, so the agent that reads the stand-in
/// only in its place would miss it. Not when the bot has only its own of this one (`AGENTS.md`, no `CLAUDE.md`):
/// the agent reads that file, and a link at the layer would hide it. `shown` holds the project's file paths.
fn stand_in(found: &Found, shown: &HashSet<String>, at: &dyn Fn(&str) -> Place) -> Option<String> {
    let instead = found.item.stands_in_for?;
    let layer = project_config::item_at(instead)?.layer?;
    if shown.contains(instead) {
        return None; // the agent reads the project's own file of that name
    }
    (at(instead) == Place::Taken && at(layer) == Place::Free).then(|| layer.to_owned())
}

/// What [`apply`] did.
pub(super) struct Applied {
    /// The project's files that reach the chat.
    pub linked: Vec<Planned>,
    /// Why each link it couldn't make failed (also listed in `Record::failed`).
    pub failed: Vec<anyhow::Error>,
}

/// Makes the links `project` (none: no project settings) asks for in `own`, and removes the ones Codync made that it
/// no longer does. Only a link still as Codync made it is removed; one the user changed is theirs now, and left. A
/// link that can't be made is left out, and listed with why.
pub(super) fn apply(own: &Path, project: Option<&Path>, record: &mut Record) -> Result<Applied> {
    let planned = project.map(|p| plan(own, p, record)).unwrap_or_default();
    let wanted: Vec<Link> = planned
        .iter()
        .flat_map(|p| {
            let target = p.found.source(project.expect("a plan has a project"));
            [&p.link, &p.stand_in]
                .into_iter()
                .flatten()
                .map(move |path| Link { path: path.clone(), target: target.clone() })
        })
        .collect();
    for old in std::mem::take(&mut record.links) {
        let at = own.join(&old.path);
        if !is_link_to(&at, &old.target) {
            continue; // gone, or the user's now
        }
        if wanted.contains(&old) {
            record.links.push(old);
        } else {
            remove_link(&at).with_context(|| format!("removing the link {}", old.path))?;
        }
    }
    record.failed.clear();
    let mut failed = Vec::new();
    for link in wanted {
        if record.links.contains(&link) {
            continue;
        }
        match make_link(&link.target, &own.join(&link.path)) {
            Ok(()) => record.links.push(link),
            Err(error) => {
                failed.push(error.context(format!("linking {}", link.path)));
                record.failed.push(link.path);
            }
        }
    }
    record.links.sort();
    let paths: Vec<&str> = record.links.iter().map(|l| l.path.as_str()).collect();
    exclude(own, &paths)?;
    let linked = planned.into_iter().filter(|p| p.link.as_ref().is_none_or(|l| record.has(l))).collect();
    Ok(Applied { linked, failed })
}

fn make_link(source: &Path, at: &Path) -> Result<()> {
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir).context("creating the link's folder")?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(source, at).context("linking")?;
    #[cfg(windows)]
    if source.is_dir() {
        std::os::windows::fs::symlink_dir(source, at).context("linking a folder")?;
    } else {
        std::os::windows::fs::symlink_file(source, at).context("linking a file")?;
    }
    Ok(())
}

/// Removes a link, never what it points to. A link to a folder is a directory entry on Windows.
fn remove_link(at: &Path) -> std::io::Result<()> {
    std::fs::remove_file(at).or_else(|error| if cfg!(windows) { std::fs::remove_dir(at) } else { Err(error) })
}

/// Lists `links` in `own`'s `.git/info/exclude` (its versions, `agent::versions`), in a block of Codync's own that
/// replaces the last one. No repository: nothing to do.
fn exclude(own: &Path, links: &[&str]) -> Result<()> {
    let info = own.join(".git/info");
    if !own.join(".git").is_dir() {
        return Ok(());
    }
    let file = info.join("exclude");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let kept = without_block(&text);
    let mut out = kept.trim_end().to_owned();
    if !links.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(EXCLUDE_START);
        for link in links {
            out.push_str("\n/");
            out.push_str(link);
        }
        out.push('\n');
        out.push_str(EXCLUDE_END);
    }
    if !out.is_empty() {
        out.push('\n');
    }
    if out != text {
        std::fs::create_dir_all(&info).context("creating .git/info")?;
        std::fs::write(&file, out).context("writing .git/info/exclude")?;
    }
    Ok(())
}

fn without_block(text: &str) -> String {
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        match line {
            EXCLUDE_START => inside = true,
            EXCLUDE_END => inside = false,
            _ if !inside => out.push(line),
            _ => {}
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-project-links-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("project/.claude/skills/review")).unwrap();
        std::fs::create_dir_all(dir.join("own/.git/info")).unwrap();
        for file in ["CLAUDE.md", "AGENTS.md", ".mcp.json", ".claude/skills/review/SKILL.md"] {
            std::fs::write(dir.join("project").join(file), file).unwrap();
        }
        dir
    }

    fn paths(record: &Record) -> Vec<&str> {
        record.links.iter().map(|l| l.path.as_str()).collect()
    }

    fn statuses(planned: &[Planned]) -> Vec<(&str, Status, Option<&str>)> {
        planned.iter().map(|p| (p.found.path.as_str(), p.status, p.link.as_deref())).collect()
    }

    #[test]
    fn links_the_projects_files_and_removes_only_its_own_links() {
        let dir = temp();
        let (own, project) = (dir.join("own"), dir.join("project"));
        let mut record = Record::default();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        assert_eq!(
            statuses(&linked),
            [
                ("CLAUDE.md", Status::Linked, Some("CLAUDE.md")),
                (".mcp.json", Status::Linked, None),
                (".claude/skills/review", Status::Linked, Some(".claude/skills/review")),
                ("AGENTS.md", Status::Linked, Some("AGENTS.md")),
            ]
        );
        assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "CLAUDE.md", "a live link");
        std::fs::write(project.join("CLAUDE.md"), "edited").unwrap();
        assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "edited");
        let exclude = std::fs::read_to_string(own.join(".git/info/exclude")).unwrap();
        assert!(exclude.contains("/CLAUDE.md\n") && exclude.contains("/.claude/skills/review\n"), "{exclude}");
        // Applied again: nothing changes.
        let again = apply(&own, Some(&project), &mut record).unwrap().linked;
        assert_eq!(statuses(&again), statuses(&linked));
        // Off: Codync's links go, the project and the bot's own files stay.
        std::fs::write(own.join("notes.md"), "mine").unwrap();
        apply(&own, None, &mut record).unwrap();
        assert_eq!(paths(&record), [] as [&str; 0]);
        assert!(std::fs::symlink_metadata(own.join("CLAUDE.md")).is_err());
        assert!(own.join("notes.md").exists() && project.join("CLAUDE.md").exists());
        assert!(!std::fs::read_to_string(own.join(".git/info/exclude")).unwrap().contains("codync"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_bots_own_file_wins_and_the_projects_goes_under_it_where_the_agent_reads_both() {
        let dir = temp();
        let (own, project) = (dir.join("own"), dir.join("project"));
        std::fs::write(own.join("CLAUDE.md"), "bot's own").unwrap();
        std::fs::write(own.join("AGENTS.md"), "bot's own").unwrap();
        let mut record = Record::default();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        let by_path = |path: &str| linked.iter().find(|p| p.found.path == path).map(|p| (p.status, p.link.clone()));
        assert_eq!(by_path("CLAUDE.md"), Some((Status::Layered, Some(".claude/CLAUDE.md".into()))));
        assert_eq!(by_path("AGENTS.md"), Some((Status::Kept, None)));
        assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "bot's own");
        assert_eq!(std::fs::read_to_string(own.join("AGENTS.md")).unwrap(), "bot's own");
        assert_eq!(std::fs::read_to_string(own.join(".claude/CLAUDE.md")).unwrap(), "CLAUDE.md");
        // A link of someone else's at the place is the bot's too.
        apply(&own, None, &mut record).unwrap();
        std::fs::remove_file(own.join("AGENTS.md")).unwrap();
        make_link(&dir.join("elsewhere"), &own.join("AGENTS.md")).unwrap();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        assert!(linked.iter().any(|p| p.found.path == "AGENTS.md" && p.status == Status::Kept));
        apply(&own, None, &mut record).unwrap();
        assert!(std::fs::symlink_metadata(own.join("AGENTS.md")).is_ok(), "not Codync's to remove");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_that_cant_be_made_is_listed_with_why() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = temp();
        let (own, project) = (dir.join("own"), dir.join("project"));
        std::fs::create_dir_all(own.join(".claude")).unwrap();
        std::fs::set_permissions(own.join(".claude"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let mut record = Record::default();
        let applied = apply(&own, Some(&project), &mut record).unwrap();
        std::fs::set_permissions(own.join(".claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(record.failed, [".claude/skills/review"]);
        assert_eq!(applied.failed.len(), 1);
        assert!(format!("{:#}", applied.failed[0]).starts_with("linking .claude/skills/review"));
        assert!(!applied.linked.iter().any(|p| p.found.path == ".claude/skills/review"));
        assert_eq!(paths(&record), ["AGENTS.md", "CLAUDE.md"]);
        // Made the next time: no longer listed.
        apply(&own, Some(&project), &mut record).unwrap();
        assert_eq!(record.failed, [] as [String; 0]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_project_replaces_the_old_ones_links() {
        let dir = temp();
        let own = dir.join("own");
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("CLAUDE.md"), "other").unwrap();
        let mut record = Record::default();
        apply(&own, Some(&dir.join("project")), &mut record).unwrap();
        apply(&own, Some(&other), &mut record).unwrap();
        assert_eq!(paths(&record), ["CLAUDE.md"]);
        assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "other");
        assert!(std::fs::symlink_metadata(own.join("AGENTS.md")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_link_the_user_made_is_theirs_even_to_the_same_file() {
        let dir = temp();
        let (own, project) = (dir.join("own"), dir.join("project"));
        make_link(&project.join("CLAUDE.md"), &own.join("CLAUDE.md")).unwrap();
        let mut record = Record::default();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        assert_eq!(statuses(&linked)[0], ("CLAUDE.md", Status::Linked, None), "linked, by the user's link");
        assert!(!record.has("CLAUDE.md"), "never recorded as Codync's");
        apply(&own, None, &mut record).unwrap();
        assert!(is_link_to(&own.join("CLAUDE.md"), &project.join("CLAUDE.md")), "turning it off leaves it");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_link_the_user_pointed_elsewhere_is_no_longer_codyncs() {
        let dir = temp();
        let (own, project) = (dir.join("own"), dir.join("project"));
        let mut record = Record::default();
        apply(&own, Some(&project), &mut record).unwrap();
        std::fs::remove_file(own.join("AGENTS.md")).unwrap();
        make_link(&dir.join("elsewhere"), &own.join("AGENTS.md")).unwrap();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        assert!(linked.iter().any(|p| p.found.path == "AGENTS.md" && p.status == Status::Kept));
        assert!(!record.has("AGENTS.md"));
        apply(&own, None, &mut record).unwrap();
        assert!(is_link_to(&own.join("AGENTS.md"), &dir.join("elsewhere")), "the user's link stays");
        assert!(std::fs::symlink_metadata(own.join("CLAUDE.md")).is_err(), "Codync's went");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_projects_claude_folder_instructions_give_way_to_the_layered_root_file() {
        let dir = temp();
        let (own, project) = (dir.join("own"), dir.join("project"));
        std::fs::write(project.join(".claude/CLAUDE.md"), "project .claude").unwrap();
        let mut record = Record::default();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        assert_eq!(statuses(&linked)[1], (".claude/CLAUDE.md", Status::Linked, Some(".claude/CLAUDE.md")));
        // With a CLAUDE.md of the bot's own, the root file takes `.claude/CLAUDE.md`: the other is kept out.
        apply(&own, None, &mut record).unwrap();
        std::fs::write(own.join("CLAUDE.md"), "bot's own").unwrap();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        assert_eq!(
            statuses(&linked)[..2],
            [("CLAUDE.md", Status::Layered, Some(".claude/CLAUDE.md")), (".claude/CLAUDE.md", Status::Kept, None)]
        );
        assert_eq!(std::fs::read_to_string(own.join(".claude/CLAUDE.md")).unwrap(), "CLAUDE.md");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_projects_agents_md_reaches_claude_code_under_the_bots_own_claude_md() {
        let dir = temp();
        let (own, project) = (dir.join("own"), dir.join("project"));
        std::fs::remove_file(project.join("CLAUDE.md")).unwrap();
        let mut record = Record::default();
        // No CLAUDE.md of the bot's own: Claude Code reads the linked AGENTS.md itself.
        apply(&own, Some(&project), &mut record).unwrap();
        assert!(!record.has(".claude/CLAUDE.md"), "{:?}", paths(&record));
        // The bot's own CLAUDE.md hides it: the project's AGENTS.md also goes under it, and the bot's file stays.
        std::fs::write(own.join("CLAUDE.md"), "bot's own").unwrap();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        let agents = linked.iter().find(|p| p.found.path == "AGENTS.md").expect("AGENTS.md planned");
        assert_eq!((agents.status, agents.stand_in.as_deref()), (Status::Linked, Some(".claude/CLAUDE.md")));
        assert_eq!(std::fs::read_to_string(own.join(".claude/CLAUDE.md")).unwrap(), "AGENTS.md");
        assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "bot's own");
        assert!(std::fs::read_to_string(own.join(".git/info/exclude")).unwrap().contains("/.claude/CLAUDE.md\n"));
        // The bot's own file gone: so is the second link.
        std::fs::remove_file(own.join("CLAUDE.md")).unwrap();
        apply(&own, Some(&project), &mut record).unwrap();
        assert!(std::fs::symlink_metadata(own.join(".claude/CLAUDE.md")).is_err());
        assert_eq!(paths(&record), [".claude/skills/review", "AGENTS.md"]);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_projects_claude_md_wins_over_its_agents_md_under_the_bots_own() {
        let dir = temp();
        let (own, project) = (dir.join("own"), dir.join("project"));
        std::fs::write(own.join("CLAUDE.md"), "bot's own").unwrap();
        let linked = plan(&own, &project, &Record::default());
        let agents = linked.iter().find(|p| p.found.path == "AGENTS.md").expect("AGENTS.md planned");
        assert_eq!(agents.stand_in, None, "Claude Code reads the project's CLAUDE.md, layered");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_bots_own_agents_md_stays_the_one_claude_code_reads() {
        let dir = temp();
        let (own, project) = (dir.join("own"), dir.join("project"));
        std::fs::remove_file(project.join("CLAUDE.md")).unwrap();
        // Claude Code reads the bot's own AGENTS.md while the folder has no CLAUDE.md, `.claude/CLAUDE.md` included:
        // a link there would hide the bot's file behind the project's.
        std::fs::write(own.join("AGENTS.md"), "bot's own").unwrap();
        let mut record = Record::default();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        let agents = linked.iter().find(|p| p.found.path == "AGENTS.md").expect("AGENTS.md planned");
        assert_eq!((agents.status, agents.stand_in.as_deref()), (Status::Kept, None));
        assert!(std::fs::symlink_metadata(own.join(".claude/CLAUDE.md")).is_err());
        // With a CLAUDE.md of its own too, Claude Code reads that one: the project's AGENTS.md goes under it.
        std::fs::write(own.join("CLAUDE.md"), "bot's own").unwrap();
        let linked = apply(&own, Some(&project), &mut record).unwrap().linked;
        let agents = linked.iter().find(|p| p.found.path == "AGENTS.md").expect("AGENTS.md planned");
        assert_eq!((agents.status, agents.stand_in.as_deref()), (Status::Kept, Some(".claude/CLAUDE.md")));
        assert_eq!(std::fs::read_to_string(own.join(".claude/CLAUDE.md")).unwrap(), "AGENTS.md");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
