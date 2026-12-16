//! The agent config a project folder keeps for itself, which an agent reads from the folder it starts in: instruction
//! files (`CLAUDE.md`, `AGENTS.md`), settings (`.claude/settings.json`, `.codex/config.toml`), skills and MCP servers
//! (`.mcp.json`). An app that starts an agent somewhere else (its own folder for the agent) can [`find`] them in the
//! project and link them in, so the agent reads the project's as if it started there.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// The most entries a folder of them (`.claude/skills`) gives; past it the rest are left out.
const MAX_ENTRIES: usize = 200;

/// How an [`Item`] reaches an agent that starts elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One file, linked by its own name.
    File,
    /// A folder whose entries (one skill, one agent each) are linked one by one, so the starting folder's own entries
    /// of other names stay beside them.
    Entries,
    /// Claude Code's `.mcp.json`: its servers start in the project folder, which a link can't do (their relative
    /// paths would resolve in the starting folder), so the app reads them and hands them to the session itself.
    McpServers,
}

/// What a project's agent file is for, so an app can group them (an agent's skills apart from its instructions); on
/// the wire by its lowercase name (`skills`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    /// `CLAUDE.md`, `AGENTS.md`, `GEMINI.md`.
    Instructions,
    /// `.claude/settings.json`, `.codex/config.toml`, `opencode.json`.
    Settings,
    /// MCP servers: `.mcp.json`, `.cursor/mcp.json`.
    Mcp,
    Skills,
    /// Subagents (`.claude/agents`).
    Agents,
    /// Slash commands (`.claude/commands`).
    Commands,
    Rules,
}

/// A file or folder of a project's agent config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// Relative to the project, `/`-separated.
    pub path: &'static str,
    /// The agent whose file it is (the ids in [`crate::backends`]); `AGENTS.md` names Codex, the first of many.
    pub agent: &'static str,
    pub kind: Kind,
    pub category: Category,
    /// Where the agent also reads a file like it, under the starting folder's own: when that folder has its own
    /// file at `path`, the project's goes here and the agent reads both (Claude Code reads `./CLAUDE.md` and
    /// `./.claude/CLAUDE.md`). That place can be an item of its own too (the project's `.claude/CLAUDE.md`): an app
    /// that links them gives it to the first that claims it.
    pub layer: Option<&'static str>,
    /// The item's file this one stands in for: an agent reads this file only in a folder without that one (Claude
    /// Code reads `AGENTS.md` only where there is no `CLAUDE.md`). A folder with its own file there hides this one
    /// from that agent, so an app that links it puts it at that item's `layer` too.
    pub stands_in_for: Option<&'static str>,
    /// The agent reads it only in a folder the user trusted (Codex's `.codex/config.toml`).
    pub needs_trust: bool,
}

const fn item(path: &'static str, agent: &'static str, kind: Kind, category: Category) -> Item {
    Item { path, agent, kind, category, layer: None, stands_in_for: None, needs_trust: false }
}

/// Every project file or folder an agent reads from the folder it starts in, in the order they are shown.
pub const ITEMS: &[Item] = &[
    Item { layer: Some(".claude/CLAUDE.md"), ..item("CLAUDE.md", "claude", Kind::File, Category::Instructions) },
    item(".claude/CLAUDE.md", "claude", Kind::File, Category::Instructions),
    item("CLAUDE.local.md", "claude", Kind::File, Category::Instructions),
    item(".mcp.json", "claude", Kind::McpServers, Category::Mcp),
    item(".claude/settings.json", "claude", Kind::File, Category::Settings),
    item(".claude/settings.local.json", "claude", Kind::File, Category::Settings),
    item(".claude/skills", "claude", Kind::Entries, Category::Skills),
    item(".claude/agents", "claude", Kind::Entries, Category::Agents),
    item(".claude/commands", "claude", Kind::Entries, Category::Commands),
    item(".claude/rules", "claude", Kind::Entries, Category::Rules),
    Item { stands_in_for: Some("CLAUDE.md"), ..item("AGENTS.md", "codex", Kind::File, Category::Instructions) },
    Item { needs_trust: true, ..item(".codex/config.toml", "codex", Kind::File, Category::Settings) },
    item(".agents/skills", "codex", Kind::Entries, Category::Skills),
    item("GEMINI.md", "gemini", Kind::File, Category::Instructions),
    item(".gemini/settings.json", "gemini", Kind::File, Category::Settings),
    item(".cursor/mcp.json", "cursor", Kind::File, Category::Mcp),
    item(".cursor/rules", "cursor", Kind::Entries, Category::Rules),
    item("opencode.json", "opencode", Kind::File, Category::Settings),
    item(".dsh/skills", "dsh", Kind::Entries, Category::Skills),
];

/// The item at `path`.
pub fn item_at(path: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|item| item.path == path)
}

/// One file or folder entry of a project's agent config that is there now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Relative to the project, `/`-separated: the item's path, or an entry of it (`.claude/skills/review`).
    pub path: String,
    /// The item it belongs to.
    pub item: &'static Item,
}

impl Found {
    /// Its name among its category's: a folder's entry by its own name (`review` for `.claude/skills/review`), a
    /// file by its path.
    pub fn name(&self) -> &str {
        match self.item.kind {
            Kind::Entries => self.path.strip_prefix(self.item.path).map_or(&self.path, |n| n.trim_start_matches('/')),
            Kind::File | Kind::McpServers => &self.path,
        }
    }

    /// Where it is in `project`.
    pub fn source(&self, project: &Path) -> PathBuf {
        project.join(&self.path)
    }
}

/// The agent config `project` has, in [`ITEMS`]' order (a folder's entries by name). Hidden entries (`.DS_Store`)
/// are left out. Blocking: it reads the folder.
pub fn find(project: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    for item in ITEMS {
        let path = project.join(item.path);
        match item.kind {
            Kind::File | Kind::McpServers if path.is_file() => found.push(Found { path: item.path.into(), item }),
            Kind::Entries if path.is_dir() => {
                let Ok(entries) = std::fs::read_dir(&path) else { continue };
                let mut names: Vec<String> = entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|name| !name.starts_with('.'))
                    .take(MAX_ENTRIES)
                    .collect();
                names.sort();
                found.extend(names.into_iter().map(|name| Found { path: format!("{}/{name}", item.path), item }));
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_each_agents_files_and_each_skill_on_its_own() {
        let project = std::env::temp_dir().join(format!("codync-agent-project-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(project.join(".claude/skills/review")).expect("skills");
        std::fs::create_dir_all(project.join(".claude/skills/deploy")).expect("skills");
        std::fs::create_dir_all(project.join(".codex")).expect("codex");
        for file in [
            "CLAUDE.md",
            ".claude/CLAUDE.md",
            ".mcp.json",
            "AGENTS.md",
            ".codex/config.toml",
            ".claude/skills/.DS_Store",
        ] {
            std::fs::write(project.join(file), "x").expect("file");
        }
        let all = find(&project);
        let named: Vec<(&str, Category)> = all.iter().map(|f| (f.name(), f.item.category)).collect();
        assert_eq!(
            named[..4],
            [
                ("CLAUDE.md", Category::Instructions),
                (".claude/CLAUDE.md", Category::Instructions),
                (".mcp.json", Category::Mcp),
                ("deploy", Category::Skills),
            ]
        );
        let found: Vec<(String, &str)> = all.into_iter().map(|f| (f.path, f.item.agent)).collect();
        assert_eq!(
            found,
            [
                ("CLAUDE.md".into(), "claude"),
                (".claude/CLAUDE.md".into(), "claude"),
                (".mcp.json".into(), "claude"),
                (".claude/skills/deploy".into(), "claude"),
                (".claude/skills/review".into(), "claude"),
                ("AGENTS.md".into(), "codex"),
                (".codex/config.toml".into(), "codex"),
            ]
        );
        assert_eq!(find(&project.join("missing")), [] as [Found; 0]);
        std::fs::remove_dir_all(project).expect("cleanup");
    }

    #[test]
    fn finds_dsh_project_skills_as_entries() {
        let project = std::env::temp_dir().join(format!("codync-agent-project-dsh-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(project.join(".dsh/skills/triage")).expect("skills");
        std::fs::create_dir_all(project.join(".dsh/skills/review")).expect("skills");
        std::fs::write(project.join(".dsh/skills/.DS_Store"), "x").expect("hidden");
        let found = find(&project);
        let summary: Vec<(&str, &str, &str, Kind, Category)> =
            found.iter().map(|f| (f.path.as_str(), f.name(), f.item.agent, f.item.kind, f.item.category)).collect();
        assert_eq!(
            summary,
            [
                (".dsh/skills/review", "review", "dsh", Kind::Entries, Category::Skills),
                (".dsh/skills/triage", "triage", "dsh", Kind::Entries, Category::Skills),
            ]
        );
        std::fs::remove_dir_all(project).expect("cleanup");
    }
}
