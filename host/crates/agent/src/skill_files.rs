//! Where an agent keeps the skills it lists as `/` commands: a `<name>/SKILL.md` in its skills folders, in the
//! project (the [`project_config`](crate::project_config) skills items) and under the user's home, in the order the
//! agent itself picks between two of the same name. Claude Code reads only its own `.claude/skills`, the user's
//! before the project's; other agents also read the Agent Skills convention's `.agents/skills`, the project's first.
//! An app can hand an agent the file of one it lists, so the skill applies where the agent wouldn't run it as a
//! command (later in a prompt). Skills a plugin or the agent itself brings aren't found: their files are the agent's
//! own business.

use crate::project_config::{Category, ITEMS};
use std::path::{Path, PathBuf};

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
    let plain = !name.is_empty()
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !plain {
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
    let user_dirs = user_dirs.into_iter().map(|dir| home.join(dir));
    let dirs: Vec<PathBuf> =
        if own_only { user_dirs.chain(project_dirs).collect() } else { project_dirs.chain(user_dirs).collect() };
    dirs.into_iter().map(|dir| dir.join(name).join("SKILL.md")).find(|f| f.is_file())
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
}
