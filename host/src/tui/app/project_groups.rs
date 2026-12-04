//! The project's agent files grouped for the bot form and the Project files sheet
//! (`docs/features/project-agent-settings.md`, Clients → Groups): by agent, then category, each with a status summary,
//! and the filter over them.

use serde::Deserialize;

use super::project_settings::{FileStatus, ProjectFile, ProjectSettings};
use crate::tui::l10n::tr;

/// What kind of config a file is; the order its groups show in.
#[derive(Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Instructions,
    Settings,
    Mcp,
    Skills,
    /// Subagents.
    Agents,
    Commands,
    Rules,
    /// None, or one this terminal doesn't know: the files group as "Files".
    #[default]
    #[serde(other)]
    Unknown,
}

impl Category {
    /// Its group's name, untranslated.
    pub fn label(self) -> &'static str {
        match self {
            Self::Instructions => "Instructions",
            Self::Settings => "Settings",
            Self::Mcp => "MCP servers",
            Self::Skills => "Skills",
            Self::Agents => "Subagents",
            Self::Commands => "Commands",
            Self::Rules => "Rules",
            Self::Unknown => "Files",
        }
    }
}

/// One agent's files of one category.
#[derive(Debug, PartialEq, Eq)]
pub struct Group<'a> {
    pub agent: &'a str,
    pub category: Category,
    pub files: Vec<&'a ProjectFile>,
}

/// A group's key, which its fold is kept under.
pub type GroupKey = (String, Category);

/// The statuses a group's summary counts, most problematic last.
const SUMMARY: [(FileStatus, &str); 5] = [
    (FileStatus::Linked, "{count} linked"),
    (FileStatus::Layered, "{count} under the bot's own"),
    (FileStatus::Kept, "{count} not used"),
    (FileStatus::Untrusted, "{count} not trusted"),
    (FileStatus::Failed, "{count} couldn't link"),
];

impl Group<'_> {
    pub fn key(&self) -> GroupKey {
        (self.agent.to_owned(), self.category)
    }

    /// A file the bot doesn't use as it is, or one that couldn't be read: the group starts open, in amber.
    pub fn has_problem(&self) -> bool {
        self.files.iter().any(|f| f.problem())
    }

    /// "11 linked · 1 not used".
    pub fn summary(&self) -> String {
        summary(&self.files)
    }
}

/// Each status `files` have, in [`SUMMARY`]'s order: the status, its phrase and how many.
fn counts<'a>(files: &'a [&ProjectFile]) -> impl Iterator<Item = (FileStatus, &'static str, usize)> + 'a {
    SUMMARY
        .iter()
        .map(|&(status, phrase)| (status, phrase, files.iter().filter(|f| f.status == status).count()))
        .filter(|&(_, _, n)| n > 0)
}

/// "11 linked · 1 not used": a group's, or a folded agent's over all its files.
fn summary(files: &[&ProjectFile]) -> String {
    counts(files).map(|(_, phrase, n)| tr(phrase).replace("{count}", &n.to_string())).collect::<Vec<_>>().join(" · ")
}

/// A folded agent's heading: whether any of its files has a problem, and the summary over all of them.
pub fn agent_summary(groups: &[Group<'_>], agent: &str) -> (bool, String) {
    let files: Vec<&ProjectFile> =
        groups.iter().filter(|g| g.agent == agent).flat_map(|g| g.files.iter().copied()).collect();
    (files.iter().any(|f| f.problem()), summary(&files))
}

impl ProjectSettings {
    /// The files matching `filter` (case-insensitively, by name or path; empty: all), grouped by agent in the order
    /// the host lists them, then by category in [`Category`]'s order. A group without a match doesn't show.
    pub fn groups(&self, filter: &str) -> Vec<Group<'_>> {
        let filter = filter.trim().to_lowercase();
        let mut agents: Vec<&str> = Vec::new();
        let mut groups: Vec<Group<'_>> = Vec::new();
        for file in self.files.iter().filter(|f| f.matches(&filter)) {
            if !agents.contains(&file.agent.as_str()) {
                agents.push(&file.agent);
            }
            match groups.iter_mut().find(|g| g.agent == file.agent && g.category == file.category) {
                Some(group) => group.files.push(file),
                None => groups.push(Group { agent: &file.agent, category: file.category, files: vec![file] }),
            }
        }
        groups.sort_by_key(|g| (agents.iter().position(|a| *a == g.agent), g.category));
        groups
    }
}

impl ProjectFile {
    /// Not used as it is (kept, untrusted, failed), or unreadable.
    pub fn problem(&self) -> bool {
        matches!(self.status, FileStatus::Kept | FileStatus::Untrusted | FileStatus::Failed) || self.error.is_some()
    }

    /// `filter` is lowercase; empty matches every file.
    fn matches(&self, filter: &str) -> bool {
        filter.is_empty()
            || self.path.to_lowercase().contains(filter)
            || self.name.as_ref().is_some_and(|n| n.to_lowercase().contains(filter))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Files as a host with categories sends them, in its order: Codex first.
    fn categorized() -> ProjectSettings {
        ProjectSettings::parse(&json!({"project": "/code/app", "state": "on", "files": [
            {"path": "AGENTS.md", "name": "AGENTS.md", "agent": "codex", "category": "instructions", "status": "kept"},
            {"path": ".claude/skills/animate", "name": "animate", "agent": "claude", "category": "skills",
             "status": "linked"},
            {"path": ".claude/agents/reviewer.md", "name": "reviewer", "agent": "claude", "category": "agents",
             "status": "linked"},
            {"path": "CLAUDE.md", "name": "CLAUDE.md", "agent": "claude", "category": "instructions",
             "status": "layered"},
            {"path": ".claude/skills/Deploy", "name": "Deploy", "agent": "claude", "category": "skills",
             "status": "failed"},
            {"path": ".mcp.json", "name": ".mcp.json", "agent": "claude", "category": "mcp", "status": "linked",
             "error": "bad JSON"},
            {"path": ".claude/hooks", "name": "hooks", "agent": "claude", "category": "hooks", "status": "linked"},
            {"path": ".claude/settings.json", "name": "settings.json", "agent": "claude", "category": "settings",
             "status": "linked"},
            {"path": ".claude/skills/animate-more", "name": "animate-more", "agent": "claude", "category": "skills",
             "status": "linked"},
        ]}))
        .expect("parsed")
    }

    fn shape(groups: &[Group<'_>]) -> Vec<(String, Category, Vec<String>)> {
        groups
            .iter()
            .map(|g| (g.agent.to_owned(), g.category, g.files.iter().map(|f| f.path.clone()).collect()))
            .collect()
    }

    #[test]
    fn files_group_by_agent_in_the_hosts_order_then_by_category() {
        let s = categorized();
        let groups = s.groups("");
        let order: Vec<(&str, Category)> = groups.iter().map(|g| (g.agent, g.category)).collect();
        assert_eq!(
            order,
            [
                ("codex", Category::Instructions),
                ("claude", Category::Instructions),
                ("claude", Category::Settings),
                ("claude", Category::Mcp),
                ("claude", Category::Skills),
                ("claude", Category::Agents),
                ("claude", Category::Unknown),
            ]
        );
        let labels: Vec<&str> = groups.iter().map(|g| g.category.label()).collect();
        assert_eq!(labels, ["Instructions", "Instructions", "Settings", "MCP servers", "Skills", "Subagents", "Files"]);
        assert_eq!(groups[4].files.len(), 3, "a category's files stay in the host's order");
        assert_eq!(groups[4].files[1].name.as_deref(), Some("Deploy"));

        let problems: Vec<bool> = groups.iter().map(Group::has_problem).collect();
        assert_eq!(problems, [true, false, false, true, true, false, false], "kept, an error, a failed link");
        let counts: Vec<(FileStatus, usize)> = counts(&groups[4].files).map(|(status, _, n)| (status, n)).collect();
        assert_eq!(counts, [(FileStatus::Linked, 2), (FileStatus::Failed, 1)]);
        assert_eq!(groups[4].summary(), "2 linked · 1 couldn't link", "most problematic last");
        assert_eq!(groups[0].summary(), "1 not used");
        assert_eq!(groups[1].summary(), "1 under the bot's own");
        let claude = agent_summary(&groups, "claude");
        assert_eq!(claude, (true, "6 linked · 1 under the bot's own · 1 couldn't link".to_owned()), "a folded agent's");
        assert_eq!(agent_summary(&groups, "codex"), (true, "1 not used".to_owned()));
    }

    #[test]
    fn the_filter_matches_a_name_or_path_case_insensitively() {
        let s = categorized();
        assert_eq!(
            shape(&s.groups("ANIMATE")),
            [(
                "claude".to_owned(),
                Category::Skills,
                vec![".claude/skills/animate".to_owned(), ".claude/skills/animate-more".to_owned()]
            )]
        );
        let by_path = shape(&s.groups(".claude/agents"));
        assert_eq!(by_path.len(), 1);
        assert_eq!(by_path[0].1, Category::Agents);
        assert_eq!(shape(&s.groups("deploy"))[0].2, [".claude/skills/Deploy"]);
        assert_eq!(s.groups("nothing like it").len(), 0);
        assert_eq!(s.groups("  ").len(), 7, "blank filters nothing");

        // An older host: no names, no categories; the path still matches and every file is in "Files".
        let older = ProjectSettings::parse(&json!({"project": "/p", "state": "on", "files": [
            {"path": "CLAUDE.md", "agent": "claude", "status": "linked"}]}))
        .expect("parsed");
        assert_eq!(older.files[0].category, Category::Unknown);
        assert_eq!(
            shape(&older.groups("claude")),
            [("claude".to_owned(), Category::Unknown, vec!["CLAUDE.md".into()])]
        );
    }
}
