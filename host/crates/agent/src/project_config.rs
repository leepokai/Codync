//! The agent config a project folder keeps for itself, which an agent reads from the folder it starts in: instruction
//! files (`CLAUDE.md`, `AGENTS.md`), settings (`.claude/settings.json`, `.codex/config.toml`), skills and MCP servers
//! (`.mcp.json`). An app that starts an agent somewhere else (its own folder for the agent) can [`find`] them in the
//! project and link them in, so the agent reads the project's as if it started there.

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

/// A file or folder of a project's agent config.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    /// Relative to the project, `/`-separated.
    pub path: &'static str,
    /// The agent whose file it is (the ids in [`crate::backends`]); `AGENTS.md` names Codex, the first of many.
    pub agent: &'static str,
    pub kind: Kind,
    /// Where the agent also reads a file like it, under the starting folder's own: when that folder has its own
    /// file at `path`, the project's goes here and the agent reads both (Claude Code reads `./CLAUDE.md` and
    /// `./.claude/CLAUDE.md`). That place can be an item of its own too (the project's `.claude/CLAUDE.md`): an app
    /// that links them gives it to the first that claims it.
    pub layer: Option<&'static str>,
    /// The agent reads it only in a folder the user trusted (Codex's `.codex/config.toml`).
    pub needs_trust: bool,
}

const fn item(path: &'static str, agent: &'static str, kind: Kind) -> Item {
    Item { path, agent, kind, layer: None, needs_trust: false }
}

/// Every project file or folder an agent reads from the folder it starts in, in the order they are shown.
pub const ITEMS: &[Item] = &[
    Item { layer: Some(".claude/CLAUDE.md"), ..item("CLAUDE.md", "claude", Kind::File) },
    item(".claude/CLAUDE.md", "claude", Kind::File),
    item("CLAUDE.local.md", "claude", Kind::File),
    item(".mcp.json", "claude", Kind::McpServers),
    item(".claude/settings.json", "claude", Kind::File),
    item(".claude/settings.local.json", "claude", Kind::File),
    item(".claude/skills", "claude", Kind::Entries),
    item(".claude/agents", "claude", Kind::Entries),
    item(".claude/commands", "claude", Kind::Entries),
    item(".claude/rules", "claude", Kind::Entries),
    item("AGENTS.md", "codex", Kind::File),
    Item { needs_trust: true, ..item(".codex/config.toml", "codex", Kind::File) },
    item(".agents/skills", "codex", Kind::Entries),
    item("GEMINI.md", "gemini", Kind::File),
    item(".gemini/settings.json", "gemini", Kind::File),
    item(".cursor/mcp.json", "cursor", Kind::File),
    item(".cursor/rules", "cursor", Kind::Entries),
    item("opencode.json", "opencode", Kind::File),
];

/// One file or folder entry of a project's agent config that is there now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Relative to the project, `/`-separated: the item's path, or an entry of it (`.claude/skills/review`).
    pub path: String,
    /// The item it belongs to.
    pub item: &'static Item,
}

impl Found {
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
        let found: Vec<(String, &str)> = find(&project).into_iter().map(|f| (f.path, f.item.agent)).collect();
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
}
