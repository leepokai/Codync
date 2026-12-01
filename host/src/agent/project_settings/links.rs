//! The links Codync makes in a bot's own folder to its project's agent config, and the record of them
//! (`<data>/bots/<id>/project-links.json`), so they are the only ones it ever removes. A file of the bot's own at a
//! link's place is never touched: it stays, and the project's goes where the agent reads it under the bot's
//! (`Item::layer`) or isn't linked.

use anyhow::{Context as _, Result};
use codync_agent::project_config::{self, Found, Kind};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The lines Codync keeps in the folder's `.git/info/exclude`, so its versions never save the links.
const EXCLUDE_START: &str = "# codync: project agent settings (managed)";
const EXCLUDE_END: &str = "# codync: end of project agent settings";

/// What Codync made for a bot.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Record {
    /// The links it made, relative to the bot's own folder.
    #[serde(default)]
    pub links: Vec<String>,
    /// The links it couldn't make the last time it tried, relative to the bot's own folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<String>,
    /// The Codex config it added the bot's folder to as trusted (`trust`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_trust: Option<PathBuf>,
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
        tracing::warn!(bot = id, error = %error, "couldn't remove the project links' record");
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
    /// Its link, relative to the bot's folder; none when it isn't linked (kept, or `.mcp.json`).
    pub link: Option<String>,
}

/// Whether `place` is free for a link to `source`: nothing there, a link Codync made (`record`), or that same link.
fn free(own: &Path, place: &str, source: &Path, record: &Record) -> bool {
    let at = own.join(place);
    match std::fs::symlink_metadata(&at) {
        Err(_) => true,
        Ok(meta) => {
            meta.file_type().is_symlink()
                && (record.links.iter().any(|l| l == place) || std::fs::read_link(&at).is_ok_and(|t| t == source))
        }
    }
}

/// Where each of `project`'s agent config files would go in the bot's folder `own`. Blocking: it reads both.
pub(crate) fn plan(own: &Path, project: &Path, record: &Record) -> Vec<Planned> {
    project_config::find(project)
        .into_iter()
        .map(|found| {
            if found.item.kind == Kind::McpServers {
                return Planned { found, status: Status::Linked, link: None };
            }
            let source = found.source(project);
            let (status, link) = if free(own, &found.path, &source, record) {
                (Status::Linked, Some(found.path.clone()))
            } else if let Some(layer) = found.item.layer.filter(|l| free(own, l, &source, record)) {
                (Status::Layered, Some(layer.to_owned()))
            } else {
                (Status::Kept, None)
            };
            Planned { found, status, link }
        })
        .collect()
}

/// What [`apply`] did.
pub(super) struct Applied {
    /// The project's files that reach the chat.
    pub linked: Vec<Planned>,
    /// Why each link it couldn't make failed (also listed in `Record::failed`).
    pub failed: Vec<anyhow::Error>,
}

/// Makes the links `project` (none: no project settings) asks for in `own`, and removes the ones Codync made that it
/// no longer does. A link that can't be made is left out, and listed with why.
pub(super) fn apply(own: &Path, project: Option<&Path>, record: &mut Record) -> Result<Applied> {
    let planned = project.map(|p| plan(own, p, record)).unwrap_or_default();
    let wanted: Vec<(String, PathBuf)> = planned
        .iter()
        .filter_map(|p| Some((p.link.clone()?, p.found.source(project.expect("a plan has a project")))))
        .collect();
    for old in std::mem::take(&mut record.links) {
        let at = own.join(&old);
        let same =
            wanted.iter().any(|(link, source)| *link == old && std::fs::read_link(&at).is_ok_and(|t| t == *source));
        if same {
            record.links.push(old);
        } else if std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
            remove_link(&at).with_context(|| format!("removing the link {old}"))?;
        }
    }
    record.failed.clear();
    let mut failed = Vec::new();
    for (link, source) in &wanted {
        if record.links.contains(link) {
            continue;
        }
        match make_link(source, &own.join(link)) {
            Ok(()) => record.links.push(link.clone()),
            Err(error) => {
                record.failed.push(link.clone());
                failed.push(error.context(format!("linking {link}")));
            }
        }
    }
    record.links.sort();
    exclude(own, &record.links)?;
    let linked = planned.into_iter().filter(|p| p.link.as_ref().is_none_or(|l| record.links.contains(l))).collect();
    Ok(Applied { linked, failed })
}

fn make_link(source: &Path, at: &Path) -> Result<()> {
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir).context("creating the link's folder")?;
    }
    // Ours from before, to another target: replaced.
    if std::fs::symlink_metadata(at).is_ok_and(|m| m.file_type().is_symlink()) {
        remove_link(at)?;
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
fn exclude(own: &Path, links: &[String]) -> Result<()> {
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
        assert_eq!(record.links, [] as [String; 0]);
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
        assert_eq!(record.links, ["AGENTS.md", "CLAUDE.md"]);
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
        assert_eq!(record.links, ["CLAUDE.md"]);
        assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "other");
        assert!(std::fs::symlink_metadata(own.join("AGENTS.md")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
