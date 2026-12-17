//! Where an agent keeps the skills it lists as `/` commands: a `<name>/SKILL.md` in its skills folders, in the
//! project (the [`project_config`](crate::project_config) skills items) and under the user's home, in the order the
//! agent itself picks between two of the same name. Claude Code reads only its own `.claude/skills`, the user's
//! before the project's; other agents also read the Agent Skills convention's `.agents/skills`, the project's first.
//! An app can hand an agent the file of one it lists, so the skill applies where the agent wouldn't run it as a
//! command (later in a prompt). A plugin's skill, listed as `<plugin>:<skill>`, is found in the plugin's own folder
//! ([`plugin_entry`]); skills the agent itself brings aren't found: their files are the agent's own business.

use crate::project_config::{Category, ITEMS};
use std::path::{Component, Path, PathBuf};

/// The skills folders under the user's home, per agent (the ids in [`crate::backends`]).
const USER_DIRS: &[(&str, &str)] = &[("claude", ".claude/skills"), ("codex", ".codex/skills")];

/// The Agent Skills convention's folder, in a project and under the user's home.
const SHARED_DIR: &str = ".agents/skills";

/// Agents that read only their own skills folders (not [`SHARED_DIR`]) and take the user's skill over the project's
/// of the same name.
const USER_FIRST_OWN_ONLY: &[&str] = &["claude"];

/// The `SKILL.md` of `agent`'s skill `name`, in the `project` it starts in or under the user's `home`, where the agent
/// itself would take it from; `None` when there's no such file, or `name` isn't a plain folder name. Blocking: it
/// looks at the disk.
pub fn find(agent: &str, project: &Path, home: &Path, name: &str) -> Option<PathBuf> {
    find_with_codex_home(agent, project, home, None, name)
}

/// Like [`find`], with Codex's own `codex_home` (`CODEX_HOME`, e.g. a login profile's slot) in place of
/// `<home>/.codex`.
pub fn find_with_codex_home(
    agent: &str,
    project: &Path,
    home: &Path,
    codex_home: Option<&Path>,
    name: &str,
) -> Option<PathBuf> {
    let agent = crate::backends::agent_id(agent);
    if name.contains(':') {
        return match plugin_entry_with_codex_home(agent, home, codex_home, name) {
            Some(PluginEntry::Skill(file)) => Some(file),
            _ => None,
        };
    }
    if !plain(name) {
        return None;
    }
    let own_only = USER_FIRST_OWN_ONLY.contains(&agent);
    let with_shared = |mut dirs: Vec<&'static str>| {
        if !own_only && !dirs.contains(&SHARED_DIR) {
            dirs.push(SHARED_DIR);
        }
        dirs
    };
    let project_dirs = with_shared(
        ITEMS.iter().filter(|i| i.agent == agent && i.category == Category::Skills).map(|i| i.path).collect(),
    );
    let user_dirs = with_shared(USER_DIRS.iter().filter(|(a, _)| *a == agent).map(|(_, dir)| *dir).collect());
    let project_dirs = project_dirs.into_iter().map(|dir| project.join(dir));
    let custom_codex = codex_home.filter(|p| !p.as_os_str().is_empty());
    let user_dirs = user_dirs.into_iter().map(|dir| match (agent, dir, custom_codex) {
        ("codex", ".codex/skills", Some(custom)) => custom.join("skills"),
        _ => home.join(dir),
    });
    let dirs: Vec<PathBuf> =
        if own_only { user_dirs.chain(project_dirs).collect() } else { project_dirs.chain(user_dirs).collect() };
    dirs.into_iter().map(|dir| dir.join(name).join("SKILL.md")).find(|f| f.is_file())
}

/// A plain folder name: nothing that could climb out of the folder it is looked up in.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// What a `<plugin>:<name>` an agent lists is in that plugin's folder.
#[derive(Debug, PartialEq, Eq)]
pub enum PluginEntry {
    /// One of its skills, with its `SKILL.md`.
    Skill(PathBuf),
    /// One of its commands (`commands/<name>.md`): Claude Code lists that one when a skill has the same name.
    Command,
    /// Neither, where the plugin is installed: a layout Codync doesn't know.
    Unknown,
}

/// What `agent`'s `<plugin>:<name>` is, from where the agent installs its plugins under the user's `home`: Claude
/// Code's `installed_plugins.json` (each install's `installPath`, shared by every login's config folder), Codex's
/// `plugins/cache/<marketplace>/<plugin>/<version>`. The first install folder that has the name decides, so other
/// versions count only when the one in use lacks it. `None` for a name that isn't a plugin's, or an agent without
/// plugins Codync knows. Blocking: it looks at the disk. (`host/src/agent/gear/plugins.rs` reads the same layouts
/// for the plugins' list.)
pub fn plugin_entry(agent: &str, home: &Path, name: &str) -> Option<PluginEntry> {
    plugin_entry_with_codex_home(agent, home, None, name)
}

/// Like [`plugin_entry`], with Codex's own `codex_home` (`CODEX_HOME`) in place of `<home>/.codex`.
pub fn plugin_entry_with_codex_home(
    agent: &str,
    home: &Path,
    codex_home: Option<&Path>,
    name: &str,
) -> Option<PluginEntry> {
    let agent = crate::backends::agent_id(agent);
    let (plugin, item) = name.split_once(':')?;
    if !plain(plugin) || !plain(item) {
        return None;
    }
    let (installs, manifest) = match agent {
        "claude" => (claude_installs(home, plugin), ".claude-plugin/plugin.json"),
        "codex" => (codex_installs(&codex_dir(home, codex_home), plugin), ".codex-plugin/plugin.json"),
        _ => return None,
    };
    if installs.is_empty() {
        return None;
    }
    Some(installs.iter().find_map(|dir| entry_in(dir, manifest, item)).unwrap_or(PluginEntry::Unknown))
}

/// Codex's config folder: `codex_home` when set, else `<home>/.codex`.
fn codex_dir(home: &Path, codex_home: Option<&Path>) -> PathBuf {
    codex_home.filter(|p| !p.as_os_str().is_empty()).map_or_else(|| home.join(".codex"), Path::to_path_buf)
}

/// What `item` is in the plugin installed in `dir`, if the plugin has it: a command, or a skill in `skills/` or in a
/// skills path its `manifest` declares (a folder of skills, or the skill's own folder).
fn entry_in(dir: &Path, manifest: &str, item: &str) -> Option<PluginEntry> {
    if dir.join("commands").join(format!("{item}.md")).is_file() {
        return Some(PluginEntry::Command);
    }
    let declared = declared_skills(&dir.join(manifest));
    let own = declared.iter().filter(|path| path.file_name().is_some_and(|n| n == item)).map(|path| dir.join(path));
    let folders =
        std::iter::once(PathBuf::from("skills")).chain(declared.iter().cloned()).map(|path| dir.join(path).join(item));
    folders.chain(own).map(|folder| folder.join("SKILL.md")).find(|f| f.is_file()).map(PluginEntry::Skill)
}

/// The skills paths a plugin's manifest declares (`"skills"`: one or a list), each inside the plugin's folder.
fn declared_skills(manifest: &Path) -> Vec<PathBuf> {
    let Some(value) =
        std::fs::read_to_string(manifest).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    else {
        return Vec::new();
    };
    let paths = match value.get("skills") {
        Some(serde_json::Value::String(path)) => vec![path.as_str()],
        Some(serde_json::Value::Array(paths)) => paths.iter().filter_map(serde_json::Value::as_str).collect(),
        _ => Vec::new(),
    };
    paths.into_iter().map(PathBuf::from).filter(|path| inside(path)).collect()
}

/// A relative path that stays inside the folder it is joined to.
fn inside(path: &Path) -> bool {
    path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// The folders Claude Code installed `plugin` in (any marketplace, any scope), each followed by the other versions
/// beside it in the cache, newest first: the index can still name a version the cache has replaced.
fn claude_installs(home: &Path, plugin: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for install in claude_indexed(home, plugin) {
        let versions = install.parent().map(subdirs).unwrap_or_default();
        for dir in std::iter::once(install).chain(versions) {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs
}

/// The `installPath`s `installed_plugins.json` gives `plugin`.
fn claude_indexed(home: &Path, plugin: &str) -> Vec<PathBuf> {
    let index = home.join(".claude/plugins/installed_plugins.json");
    let Some(value) =
        std::fs::read_to_string(index).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
    else {
        return Vec::new();
    };
    let Some(plugins) = value.get("plugins").and_then(serde_json::Value::as_object) else { return Vec::new() };
    plugins
        .iter()
        .filter(|(key, _)| key.split('@').next() == Some(plugin))
        .flat_map(|(_, rows)| match rows {
            serde_json::Value::Array(rows) => rows.iter().collect(),
            row => vec![row],
        })
        .filter_map(|row| row.get("installPath").and_then(serde_json::Value::as_str))
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// The versions of `plugin` in Codex's plugin cache, newest first, from the marketplaces `config.toml` enables it
/// from before the others.
fn codex_installs(codex_home: &Path, plugin: &str) -> Vec<PathBuf> {
    let enabled = codex_enabled(codex_home, plugin);
    let mut markets = subdirs(&codex_home.join("plugins/cache"));
    markets.sort_by_key(|market| !market.file_name().is_some_and(|m| enabled.iter().any(|e| e.as_str() == m)));
    markets.into_iter().flat_map(|market| subdirs(&market.join(plugin))).collect()
}

/// The marketplaces Codex's `config.toml` turns `plugin` on from (`[plugins."<plugin>@<marketplace>"]`, not
/// `enabled = false`).
fn codex_enabled(codex_home: &Path, plugin: &str) -> Vec<String> {
    let Some(doc) = std::fs::read_to_string(codex_home.join("config.toml"))
        .ok()
        .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
    else {
        return Vec::new();
    };
    let Some(plugins) = doc.get("plugins").and_then(toml_edit::Item::as_table_like) else { return Vec::new() };
    plugins
        .iter()
        .filter(|(_, table)| table.get("enabled").and_then(toml_edit::Item::as_bool) != Some(false))
        .filter_map(|(key, _)| key.split_once('@').filter(|(name, _)| *name == plugin).map(|(_, m)| m.to_owned()))
        .collect()
}

/// The folders in `dir`, newest version first (numbers compared as numbers: 1.10.0 after 1.9.0).
fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    let key = |path: &PathBuf| -> Vec<Result<u64, String>> {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        name.split('.').map(|part| part.parse().map_err(|_| part.to_owned())).collect()
    };
    dirs.sort_by_key(|dir| std::cmp::Reverse(key(dir)));
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(dir: &Path) {
        std::fs::create_dir_all(dir).expect("a skill folder");
        std::fs::write(dir.join("SKILL.md"), "# Skill").expect("a skill file");
    }

    #[test]
    fn a_skill_is_found_where_its_agent_would_take_it_from() {
        let root = std::env::temp_dir().join(format!("codync-skill-files-{}", std::process::id()));
        let (project, home) = (root.join("project"), root.join("home"));
        for dir in [
            project.join(".claude/skills/review"),
            home.join(".claude/skills/review"),
            home.join(".claude/skills/eli5"),
            project.join(".claude/skills/deploy"),
            project.join(".agents/skills/deploy"),
            home.join(".codex/skills/deploy"),
        ] {
            skill(&dir);
        }
        std::fs::create_dir_all(home.join(".claude/skills/empty")).expect("a folder without a skill");
        assert_eq!(
            find("claude", &project, &home, "review"),
            Some(home.join(".claude/skills/review/SKILL.md")),
            "Claude Code takes the user's own over the project's"
        );
        assert_eq!(find("claude", &project, &home, "deploy"), Some(project.join(".claude/skills/deploy/SKILL.md")));
        assert_eq!(
            find("codex", &project, &home, "deploy"),
            Some(project.join(".agents/skills/deploy/SKILL.md")),
            "Codex takes the project's first"
        );
        assert_eq!(find("claude", &project, &home, "eli5"), Some(home.join(".claude/skills/eli5/SKILL.md")));
        assert_eq!(find("claude", &project, &home, "empty"), None, "a folder without SKILL.md isn't a skill");
        assert_eq!(find("claude", &project, &home, "compact"), None, "a built-in command has no file");
        assert_eq!(find("codex", &project, &home, "eli5"), None, "another agent's skills aren't this one's");
        let shared = home.join(".agents/skills/tidy");
        skill(&shared);
        assert_eq!(find("custom", &project, &home, "tidy"), Some(shared.join("SKILL.md")), "any other agent's");
        assert_eq!(find("codex", &project, &home, "tidy"), Some(shared.join("SKILL.md")));
        assert_eq!(find("claude", &project, &home, "tidy"), None, "Claude Code doesn't read the shared folder");
        assert_eq!(find("claude", &project, &home, "../home/.claude/skills/eli5"), None, "only a plain name");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_plugins_skill_is_found_in_the_plugins_folder_and_its_commands_are_not() {
        let root = std::env::temp_dir().join(format!("codync-plugin-skills-{}", std::process::id()));
        let (project, home) = (root.join("project"), root.join("home"));
        let eli5 = root.join("cache/community/eli5/1.0.0");
        let vercel = root.join("cache/official/vercel/0.56.0");
        skill(&eli5.join("skills/eli5"));
        skill(&vercel.join("skills/bootstrap"));
        std::fs::create_dir_all(vercel.join("commands")).unwrap();
        for command in ["bootstrap", "deploy"] {
            std::fs::write(vercel.join("commands").join(format!("{command}.md")), "# Command").unwrap();
        }
        std::fs::create_dir_all(home.join(".claude/plugins")).unwrap();
        let index = serde_json::json!({"version": 2, "plugins": {
            "eli5@community": [{"scope": "user", "installPath": eli5}],
            "vercel@official": [{"scope": "project", "installPath": vercel}],
        }});
        std::fs::write(home.join(".claude/plugins/installed_plugins.json"), index.to_string()).unwrap();
        let codex = home.join(".codex/plugins/cache/market/tools/2.0.0/skills/lint");
        skill(&codex);

        assert_eq!(find("claude", &project, &home, "eli5:eli5"), Some(eli5.join("skills/eli5/SKILL.md")));
        assert_eq!(plugin_entry("claude", &home, "vercel:deploy"), Some(PluginEntry::Command));
        assert_eq!(find("claude", &project, &home, "vercel:bootstrap"), None, "the command takes the name");
        assert_eq!(plugin_entry("claude", &home, "eli5:other"), Some(PluginEntry::Unknown));
        assert_eq!(find("claude", &project, &home, "eli5:../eli5"), None, "only plain names");
        assert_eq!(plugin_entry("claude", &home, "eli5"), None, "not a plugin's name");
        assert_eq!(plugin_entry("claude", &home, "other:eli5"), None, "a plugin Claude Code didn't install");
        let newer = root.join("cache/community/eli5/1.2.0/skills/explain");
        skill(&newer);
        assert_eq!(
            find("claude", &project, &home, "eli5:explain"),
            Some(newer.join("SKILL.md")),
            "a version the index doesn't name yet"
        );
        assert_eq!(find("codex", &project, &home, "tools:lint"), Some(codex.join("SKILL.md")));

        // A skills path the manifest declares: the skill's own folder, or a folder of skills; never outside.
        let ux = root.join("cache/ux/ux-pro/2.0.1");
        skill(&ux.join(".claude/skills/ux-pro"));
        skill(&ux.join("extra/audit"));
        skill(&root.join("cache/ux/outside"));
        std::fs::create_dir_all(ux.join(".claude-plugin")).unwrap();
        let manifest = serde_json::json!({"skills": ["./.claude/skills/ux-pro", "extra", "../../outside"]});
        std::fs::write(ux.join(".claude-plugin/plugin.json"), manifest.to_string()).unwrap();
        // An older version beside the one in use had `explain` as a command, the one in use has it as a skill.
        let old = root.join("cache/community/eli5/0.9.0/commands");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("explain.md"), "# Command").unwrap();
        std::fs::write(old.join("legacy.md"), "# Command").unwrap();
        let index = serde_json::json!({"plugins": {
            "eli5@community": [{"installPath": root.join("cache/community/eli5/1.2.0")}],
            "ux-pro@ux": {"installPath": ux},
        }});
        std::fs::write(home.join(".claude/plugins/installed_plugins.json"), index.to_string()).unwrap();
        assert_eq!(find("claude", &project, &home, "ux-pro:ux-pro"), Some(ux.join(".claude/skills/ux-pro/SKILL.md")));
        assert_eq!(find("claude", &project, &home, "ux-pro:audit"), Some(ux.join("extra/audit/SKILL.md")));
        assert_eq!(plugin_entry("claude", &home, "ux-pro:outside"), Some(PluginEntry::Unknown), "only inside");
        assert_eq!(
            find("claude", &project, &home, "eli5:explain"),
            Some(newer.join("SKILL.md")),
            "the one in use wins"
        );
        assert_eq!(plugin_entry("claude", &home, "eli5:legacy"), Some(PluginEntry::Command), "an older one fills in");

        // Codex takes the marketplace its config turns the plugin on from, and the newest version in it.
        let bundled = home.join(".codex/plugins/cache/bundled/tools");
        skill(&bundled.join("1.9.0/skills/lint"));
        skill(&bundled.join("1.10.0/skills/lint"));
        assert_eq!(find("codex", &project, &home, "tools:lint"), Some(codex.join("SKILL.md")), "by name at first");
        std::fs::write(
            home.join(".codex/config.toml"),
            "[plugins.\"tools@market\"]\nenabled = false\n\n[plugins.\"tools@bundled\"]\nenabled = true\n",
        )
        .unwrap();
        assert_eq!(find("codex", &project, &home, "tools:lint"), Some(bundled.join("1.10.0/skills/lint/SKILL.md")));
        assert_eq!(find("custom", &project, &home, "eli5:eli5"), None, "an agent without plugins Codync knows");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn codex_custom_home_is_used_for_user_and_plugin_skills() {
        let root = std::env::temp_dir().join(format!("codync-codex-home-skills-{}", std::process::id()));
        let (project, home, custom) = (root.join("project"), root.join("home"), root.join("profile"));
        skill(&home.join(".codex/skills/default-only"));
        skill(&home.join(".agents/skills/shared"));
        skill(&project.join(".agents/skills/repo"));
        skill(&custom.join("skills/profile-skill"));
        let plug = custom.join("plugins/cache/market/tools/1.0.0/skills/lint");
        skill(&plug);
        std::fs::write(custom.join("config.toml"), "[plugins.\"tools@market\"]\nenabled = true\n").unwrap();

        assert_eq!(
            find_with_codex_home("codex", &project, &home, Some(&custom), "profile-skill"),
            Some(custom.join("skills/profile-skill/SKILL.md"))
        );
        assert_eq!(
            find_with_codex_home("codex", &project, &home, Some(&custom), "default-only"),
            None,
            "an isolated CODEX_HOME doesn't read ~/.codex/skills"
        );
        assert_eq!(
            find_with_codex_home("codex", &project, &home, Some(&custom), "repo"),
            Some(project.join(".agents/skills/repo/SKILL.md"))
        );
        assert_eq!(
            find_with_codex_home("codex", &project, &home, Some(&custom), "shared"),
            Some(home.join(".agents/skills/shared/SKILL.md"))
        );
        assert_eq!(
            find_with_codex_home("codex", &project, &home, Some(&custom), "tools:lint"),
            Some(plug.join("SKILL.md"))
        );
        assert_eq!(
            plugin_entry_with_codex_home("codex", &home, Some(&custom), "tools:lint"),
            Some(PluginEntry::Skill(plug.join("SKILL.md")))
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
