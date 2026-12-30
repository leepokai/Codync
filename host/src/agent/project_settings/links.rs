//! The links Codync makes in a bot's own folder to its project's agent config, and the record of them
//! (`<data>/bots/<id>/project-links.json`), so they are the only ones it ever removes. A file of the bot's own at a
//! link's place is never touched: it stays, and the project's goes where the agent reads it under the bot's
//! (`Item::layer`) or isn't linked. A link the user made is theirs, even one to the same project file: it counts as
//! linked, but Codync never records or removes it. On Windows without the right to make symlinks (Developer Mode), a
//! folder is linked by a junction and a file by a copy ([`How::Copy`]), brought up to date on every sync so the next
//! session still reads the project's file as it is. So is a settings file with hooks, on every computer
//! ([`How::Hooks`]): Claude Code would run them in the bot's folder, where the project's scripts aren't.

use anyhow::{Context as _, Result};
use codync_agent::project_config::{self, Found, Kind};
use codync_agent::project_hooks;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::update::release::sha256;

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
    #[serde(default, skip_serializing_if = "How::is_link")]
    pub how: How,
    /// For a [`How::Copy`] or [`How::Hooks`]: the SHA-256 of what Codync last put there, so a file the user edited
    /// since is theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sum: Option<String>,
    /// For a [`How::Hooks`]: the SHA-256 of the `hooks` it put there, none when the project's had none left. While a
    /// file edited since still holds them, they are Codync's to keep up to date and to take out; the rest is the
    /// user's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hooks: Option<String>,
}

/// How a link was made.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub(super) enum How {
    /// A symlink, or a junction for a folder on Windows: live.
    #[default]
    Link,
    /// A copy of a file, where Windows refused a symlink: refreshed on every sync. Never a hard link: an in-place edit
    /// of the project's file would change it too, and once that file is replaced it would read as the user's.
    Copy,
    /// A Claude Code settings file with hooks: the project's, its hooks run in the project
    /// ([`project_hooks::in_project`]). Refreshed on every sync.
    Hooks,
}

impl How {
    #[expect(clippy::trivially_copy_pass_by_ref, reason = "serde's skip_serializing_if passes a reference")]
    fn is_link(&self) -> bool {
        *self == Self::Link
    }
}

/// What is at a recorded link's place.
enum At {
    /// Still Codync's, and up to date; for a file of its own, the sum of what it holds now.
    Current(Option<String>),
    /// Codync's, but no longer what the project's file asks for: made again.
    Stale,
    /// A [`How::Hooks`] the user or the agent edited (an *Always allow* adds its rule there): it holds this now, the
    /// hooks still Codync's.
    Edited(Vec<u8>),
}

impl Link {
    fn new(path: String, target: PathBuf) -> Self {
        Self { path, target, how: How::Link, sum: None, hooks: None }
    }

    /// The same place and target, however it was made.
    fn is(&self, other: &Self) -> bool {
        self.path == other.path && self.target == other.target
    }

    /// What is at its place in `own`: none once it is gone or the user's.
    fn found(&self, own: &Path) -> Option<At> {
        let at = own.join(&self.path);
        if self.how == How::Link {
            // A link whose project file got hooks since: it needs a file of its own.
            return is_link_to(&at, &self.target)
                .then(|| if self.with_hooks().is_some() { At::Stale } else { At::Current(None) });
        }
        if !std::fs::symlink_metadata(&at).is_ok_and(|m| m.is_file()) {
            return None;
        }
        let now = std::fs::read(&at).ok()?;
        let sum = sha256(&now);
        let wanted = match self.with_hooks() {
            Some(text) => Some(text.into_bytes()),
            // Without hooks anymore, a link does.
            None if self.how == How::Hooks => None,
            None => std::fs::read(&self.target).ok(),
        };
        if wanted.is_some_and(|wanted| wanted == now) {
            Some(At::Current(Some(sum)))
        } else if self.sum.as_deref() == Some(sum.as_str()) {
            Some(At::Stale)
        } else {
            let still = self.how == How::Hooks && hooks_sum(&now).is_ok_and(|hooks| hooks == self.hooks);
            still.then_some(At::Edited(now))
        }
    }

    /// What goes at its place instead of a link: the project's settings file with its hooks run in the project. None
    /// for a file without hooks that run a command.
    fn with_hooks(&self) -> Option<String> {
        project_config::item_at(&self.path).filter(|item| item.hooks)?;
        self.in_project(&std::fs::read_to_string(&self.target).ok()?)
    }

    /// `settings`, read from the target, with its hooks run in the project.
    fn in_project(&self, settings: &str) -> Option<String> {
        // A settings file goes by its own name, so the project is what is left of the target without it.
        let project = self.target.ancestors().nth(Path::new(&self.path).components().count())?;
        project_hooks::in_project(settings, project)
    }

    /// The hooks an edited file should hold: the project's, those that run a command run in the project. An error
    /// when the project's file can't be read, or isn't settings (saved half-edited).
    fn projects_hooks(&self) -> Result<Option<Value>> {
        let settings = std::fs::read_to_string(&self.target).context("reading the project's settings")?;
        let settings = self.in_project(&settings).unwrap_or(settings);
        project_hooks::hooks(settings.as_bytes()).context("the project's settings aren't JSON")
    }

    /// Puts the project's file at `own`'s place for it, noting how.
    fn make(&mut self, own: &Path) -> Result<()> {
        if let Some(text) = self.with_hooks() {
            self.write_settings(own, &text)?;
            (self.how, self.sum) = (How::Hooks, Some(sha256(text.as_bytes())));
        } else {
            (self.how, self.sum) = put(&self.target, &own.join(&self.path))?;
        }
        Ok(())
    }

    /// Writes `text`, settings with hooks, at its place in `own`, noting the hooks as Codync's.
    fn write_settings(&mut self, own: &Path, text: &str) -> Result<()> {
        let at = own.join(&self.path);
        make_folder(&at)?;
        write_whole(&at, text.as_bytes()).context("writing the settings with their hooks")?;
        self.hooks = hooks_sum(text.as_bytes())?;
        Ok(())
    }

    /// Brings the hooks of an edited file (`now`) in step with the project's, or takes them out when it isn't
    /// `wanted` anymore, and leaves the rest of it. While the project's file can't be read they stay as they are: what
    /// they guard isn't left unguarded, and the next sync tries again.
    fn swap_hooks(&mut self, own: &Path, now: &[u8], wanted: bool) -> Result<()> {
        let hooks = match wanted.then(|| self.projects_hooks()).transpose() {
            Ok(hooks) => hooks.flatten(),
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "couldn't update a project's hooks, kept the last ones");
                return Ok(());
            }
        };
        if hooks == project_hooks::hooks(now)? {
            return Ok(());
        }
        let text = project_hooks::with_hooks(now, hooks).context("the settings aren't JSON")?;
        self.write_settings(own, &text)
    }
}

/// The sum of the `hooks` a settings file holds, however the file is laid out; none without any.
fn hooks_sum(settings: &[u8]) -> serde_json::Result<Option<String>> {
    Ok(project_hooks::hooks(settings)?.map(|hooks| sha256(hooks.to_string().as_bytes())))
}

impl Record {
    /// Whether the link at `place` is still the one Codync made there.
    fn owns(&self, own: &Path, place: &str) -> bool {
        self.links.iter().any(|l| l.path == place && l.found(own).is_some())
    }

    pub(super) fn has(&self, place: &str) -> bool {
        self.links.iter().any(|l| l.path == place)
    }
}

/// Whether `at` is a symlink (on Windows, or a junction) to `target`.
fn is_link_to(at: &Path, target: &Path) -> bool {
    std::fs::symlink_metadata(at).is_ok_and(|m| m.file_type().is_symlink())
        && std::fs::read_link(at).is_ok_and(|t| {
            // A junction may read back in another spelling of the same folder (`\\?\C:\…`).
            t == target
                || (cfg!(windows)
                    && std::fs::canonicalize(at)
                        .ok()
                        .zip(std::fs::canonicalize(target).ok())
                        .is_some_and(|(a, b)| a == b))
        })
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
pub(crate) fn plan(own: &Path, project: &Path, record: &Record, backend: &str) -> Vec<Planned> {
    let mut claimed = HashSet::new();
    let found = project_config::find_for(project, backend);
    let own_context = backend == "pi"
        && project_config::PI_CONTEXT
            .iter()
            .any(|name| place(own, name, &project.join(name), record, &claimed) == Place::Taken);
    let shown: HashSet<String> = found.iter().map(|f| f.path.clone()).collect();
    found
        .into_iter()
        .map(|found| {
            if own_context && project_config::PI_CONTEXT.contains(&found.item.path) {
                return Planned { found, status: Status::Kept, link: None, stand_in: None };
            }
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
            if backend == "pi" && found.via_pi() {
                return Planned { found, status, link: None, stand_in: None };
            }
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
    apply_for(own, project, record, "")
}

pub(super) fn apply_for(own: &Path, project: Option<&Path>, record: &mut Record, backend: &str) -> Result<Applied> {
    let planned = project.map(|p| plan(own, p, record, backend)).unwrap_or_default();
    let wanted: Vec<Link> = planned
        .iter()
        .flat_map(|p| {
            let target = p.found.source(project.expect("a plan has a project"));
            [&p.link, &p.stand_in].into_iter().flatten().map(move |path| Link::new(path.clone(), target.clone()))
        })
        .collect();
    for mut old in std::mem::take(&mut record.links) {
        let at = own.join(&old.path);
        let Some(found) = old.found(own) else {
            continue; // gone, or the user's now
        };
        let still_wanted = wanted.iter().any(|w| w.is(&old));
        match found {
            At::Current(sum) if still_wanted => {
                old.sum = sum;
                record.links.push(old);
            }
            At::Edited(now) => {
                old.swap_hooks(own, &now, still_wanted)
                    .with_context(|| format!("updating the hooks of {}", old.path))?;
                // Another project's, or none, and its hooks gone: the user's. While this project's file is only gone
                // for now (another branch checked out), its hooks come back with it.
                if project.is_some_and(|p| p.join(&old.path) == old.target) {
                    record.links.push(old);
                }
            }
            // Not wanted anymore, or behind its project file: removed, and made again below if wanted.
            _ => remove_link(&at).with_context(|| format!("removing the link {}", old.path))?,
        }
    }
    record.failed.clear();
    let mut failed = Vec::new();
    for mut link in wanted {
        if record.links.iter().any(|l| l.is(&link)) {
            continue;
        }
        // An edited file whose hooks went just now is the user's: never written over.
        if std::fs::symlink_metadata(own.join(&link.path)).is_ok() {
            continue;
        }
        match link.make(own) {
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

/// Puts the project's `source` at `at`: a symlink, or where Windows refuses one ([`put_with`]) a junction or a copy.
fn put(source: &Path, at: &Path) -> Result<(How, Option<String>)> {
    put_with(source, at, make_link)
}

/// As [`put`], making the symlink with `link`. Without the right to make one (Windows' error 1314, no Developer
/// Mode), a folder gets a junction, which needs none and is as live, and a file a copy, which comes back with the sum
/// of what was put there.
fn put_with(source: &Path, at: &Path, link: impl FnOnce(&Path, &Path) -> Result<()>) -> Result<(How, Option<String>)> {
    let Err(error) = link(source, at) else {
        return Ok((How::Link, None));
    };
    if !crate::analytics::LinkFailure::privilege_not_held(&error) {
        return Err(error);
    }
    if source.is_dir() {
        junction(source, at)?;
        return Ok((How::Link, None));
    }
    let bytes = std::fs::read(source).context("reading the project's file")?;
    write_whole(at, &bytes).context("copying the file")?;
    Ok((How::Copy, Some(sha256(&bytes))))
}

/// Writes `bytes` to `at` whole or not at all: a half-written file left there (a full disk) would read as the bot's
/// own, never made again. The partial file gets a name of its own, made new, so no file already there is overwritten
/// or removed.
fn write_whole(at: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut partial = at.as_os_str().to_owned();
    partial.push(format!(".codync-partial-{}", uuid::Uuid::new_v4()));
    let partial = PathBuf::from(partial);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    // A settings file can hold secrets (`env`), and the project's own mode doesn't come with a copy.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&partial)?.write_all(bytes);
    // The file is closed by now: Windows renames no open file.
    written.and_then(|()| std::fs::rename(&partial, at)).inspect_err(|_| {
        // Best effort: the error that matters is the write's or the rename's.
        let _ = std::fs::remove_file(&partial);
    })
}

#[cfg(windows)]
fn junction(source: &Path, at: &Path) -> Result<()> {
    junction::create(source, at).context("making a junction")
}

#[cfg(not(windows))]
fn junction(_source: &Path, _at: &Path) -> Result<()> {
    anyhow::bail!("junctions are Windows'")
}

fn make_folder(at: &Path) -> Result<()> {
    at.parent().map_or(Ok(()), std::fs::create_dir_all).context("creating the link's folder")
}

fn make_link(source: &Path, at: &Path) -> Result<()> {
    make_folder(at)?;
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
#[path = "links_copy_tests.rs"]
mod copy_tests;

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn temp() -> PathBuf {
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
        let linked = plan(&own, &project, &Record::default(), "");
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
