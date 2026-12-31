//! The agent config a project folder keeps for itself, which an agent reads from the folder it starts in: instruction
//! files (`CLAUDE.md`, `AGENTS.md`), settings (`.claude/settings.json`, `.codex/config.toml`), skills and MCP servers
//! (`.mcp.json`). An app that starts an agent somewhere else (its own folder for the agent) can [`find`] them in the
//! project and link them in, so the agent reads the project's as if it started there.

use crate::user_config::opencode_file;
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
    /// It can hold Claude Code hooks, which run where the agent started: an app that brings it elsewhere has them run
    /// in the project ([`crate::project_hooks`]).
    pub hooks: bool,
}

const fn item(path: &'static str, agent: &'static str, kind: Kind, category: Category) -> Item {
    Item { path, agent, kind, category, layer: None, stands_in_for: None, needs_trust: false, hooks: false }
}

/// Every project file or folder an agent reads from the folder it starts in, in the order they are shown.
pub const ITEMS: &[Item] = &[
    Item { layer: Some(".claude/CLAUDE.md"), ..item("CLAUDE.md", "claude", Kind::File, Category::Instructions) },
    item(".claude/CLAUDE.md", "claude", Kind::File, Category::Instructions),
    item("CLAUDE.local.md", "claude", Kind::File, Category::Instructions),
    item(".mcp.json", "claude", Kind::McpServers, Category::Mcp),
    Item { hooks: true, ..item(".claude/settings.json", "claude", Kind::File, Category::Settings) },
    Item { hooks: true, ..item(".claude/settings.local.json", "claude", Kind::File, Category::Settings) },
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
    // OpenCode reads all of these that are there, a later one over an earlier one.
    item("opencode.json", "opencode", Kind::File, Category::Settings),
    item("opencode.jsonc", "opencode", Kind::File, Category::Settings),
    item(".opencode/opencode.json", "opencode", Kind::File, Category::Settings),
    item(".opencode/opencode.jsonc", "opencode", Kind::File, Category::Settings),
    item(".dsh/skills", "dsh", Kind::Entries, Category::Skills),
];

/// What Antigravity reads its config from in every folder it works in, one it was given besides its own included
/// (<https://antigravity.google/docs/customization-discovery>; 1.5.32 did).
pub(crate) const ANTIGRAVITY: &[&str] = &["AGENTS.md", "GEMINI.md", ".agents", ".agent", "_agents", "_agent"];

/// Where any agent keeps config in a project: the file or folder each of [`ITEMS`] is in (all of `.claude`),
/// Antigravity's, and what else Copilot reads there.
pub(crate) fn any_agents() -> Vec<&'static str> {
    let items = ITEMS.iter().map(|item| item.path.split('/').next().unwrap_or(item.path));
    items.chain(ANTIGRAVITY.iter().copied()).chain([".github/copilot-instructions.md"]).collect()
}

/// Whether `folder` holds one of `paths`, or a folder above it in the same repository does: where an agent looks for
/// config from a folder it works in. Blocking.
pub(crate) fn reaches(folder: &Path, paths: &[&str]) -> bool {
    let holds = |dir: &Path, names: &[&str]| names.iter().any(|name| dir.join(name).exists());
    let looks_from = |folder: &Path| {
        // Outside a repository, only in the folder itself.
        let root = folder.ancestors().find(|dir| holds(dir, &[".git", ".jj"])).unwrap_or(folder);
        folder.ancestors().take_while(|dir| dir.starts_with(root)).any(|dir| holds(dir, paths))
    };
    // A linked folder has two sets of folders above it.
    looks_from(folder) || std::fs::canonicalize(folder).is_ok_and(|real| real != folder && looks_from(&real))
}

/// The item at `path`.
pub fn item_at(path: &str) -> Option<&'static Item> {
    ITEMS.iter().find(|item| item.path == path)
}

/// Whether `project`'s own OpenCode config is why an OpenCode that starts elsewhere, without these files, doesn't have
/// `model` (`company/coder`): it lists that model, or sets up a provider that OpenCode has no model of. Where it has
/// others of the provider (`has_provider`), an entry that doesn't list the model only changes their settings. Blocking.
pub fn sets_up_model(project: &Path, model: &str, has_provider: bool) -> bool {
    let Some((provider, name)) = model.split_once('/') else { return false };
    let settings = ITEMS.iter().filter(|item| item.agent == "opencode" && item.category == Category::Settings);
    settings.filter_map(|item| opencode_file(&project.join(item.path))).any(|config| {
        // `provider` in the older shape, which OpenCode 2 still reads.
        ["providers", "provider"].iter().any(|key| {
            let entry = &config[key][provider];
            if has_provider { entry["models"][name].is_object() } else { entry.is_object() }
        })
    })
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

    /// Its guide tells people to add a provider of their own in the project's `opencode.jsonc` (#1690).
    #[test]
    fn finds_every_config_file_opencode_reads() {
        let project = std::env::temp_dir().join(format!("codync-agent-project-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(project.join(".opencode/plugins")).expect("folders");
        let files = ["opencode.json", "opencode.jsonc", ".opencode/opencode.json", ".opencode/opencode.jsonc"];
        for file in files {
            std::fs::write(project.join(file), "{}").expect("file");
        }
        let found = find(&project);
        assert_eq!(found.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), files);
        assert!(found.iter().all(|f| (f.item.agent, f.item.category) == ("opencode", Category::Settings)));
        std::fs::remove_dir_all(project).expect("cleanup");
    }

    #[test]
    fn a_projects_own_provider_is_read_from_any_of_opencodes_files() {
        let project = std::env::temp_dir().join(format!("codync-agent-project-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(project.join(".opencode")).expect("folders");
        let guide = "{\n  \"providers\": {\n    \"company\": { \"models\": { \"coder\": {}, }, },\n  }, // ours\n}";
        std::fs::write(project.join("opencode.jsonc"), guide).expect("file");
        std::fs::write(project.join(".opencode/opencode.json"), r#"{"provider": {"older": {}}}"#).expect("file");
        assert!(sets_up_model(&project, "company/coder", false));
        assert!(sets_up_model(&project, "older/x/y", false));
        for other in ["openai/gpt-6.1-sol", "company", ""] {
            assert!(!sets_up_model(&project, other, false), "{other}");
        }
        assert!(!sets_up_model(&project.join("missing"), "company/coder", false));
        std::fs::remove_dir_all(project).expect("cleanup");
    }

    /// OpenCode's docs have people set a model's options in a project's config, for a provider they are signed in to.
    #[test]
    fn a_provider_opencode_has_elsewhere_too_is_set_up_only_for_the_models_the_project_lists() {
        let project = std::env::temp_dir().join(format!("codync-agent-project-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&project).expect("folder");
        let options = r#"{"provider": {"openai": {"models": {"gpt-6.1-sol": {"options": {}}}}}}"#;
        std::fs::write(project.join("opencode.json"), options).expect("file");
        assert!(!sets_up_model(&project, "openai/gpt-old", true));
        assert!(sets_up_model(&project, "openai/gpt-6.1-sol", true));
        assert!(
            sets_up_model(&project, "openai/gpt-old", false),
            "nothing of openai there: its key may be the project's"
        );
        std::fs::remove_dir_all(project).expect("cleanup");
    }

    #[test]
    fn config_is_looked_for_up_to_the_repositorys_root() {
        let above = std::env::temp_dir().join(format!("codync-agent-reaches-{}", uuid::Uuid::new_v4()));
        let app = above.join("repo/packages/app");
        std::fs::create_dir_all(&app).expect("folders");
        std::fs::write(above.join("AGENTS.md"), "x").expect("a file above the repository");
        let reads = |folder: &Path| reaches(folder, ANTIGRAVITY);
        assert!(reads(&above), "in the folder itself");
        assert!(!reads(&app), "outside a repository, only there");
        std::fs::create_dir(above.join("repo/.git")).expect("a repository");
        assert!(!reads(&app), "never above the repository");
        std::fs::write(app.join("CLAUDE.md"), "x").expect("another agent's file");
        assert!(!reads(&app), "not what this agent leaves");
        std::fs::create_dir(above.join("repo/.agents")).expect("the repository's config");
        assert!(reads(&app), "at the repository's root");
        #[cfg(unix)]
        {
            let link = above.join("linked");
            std::os::unix::fs::symlink(&app, &link).expect("a link to the folder");
            assert!(reads(&link), "above the folder a link leads to");
        }
        std::fs::remove_dir_all(above).expect("cleanup");
    }
}
