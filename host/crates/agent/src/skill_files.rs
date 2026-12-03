//! Where an agent keeps the skills it lists as `/` commands: a `<name>/SKILL.md` in its skills folder, the project's
//! (the [`project_config`](crate::project_config) skills items) before the user's own, and the shared `.agents/skills`
//! of the Agent Skills convention, which any agent may read. An app can hand an agent the
//! file of one it lists, so the skill applies where the agent wouldn't run it as a command (later in a prompt).
//! Skills a plugin or the agent itself brings aren't found: their files are the agent's own business.

use crate::project_config::{Category, ITEMS};
use std::path::{Path, PathBuf};

/// The skills folders under the user's home, per agent (the ids in [`crate::backends`]).
const USER_DIRS: &[(&str, &str)] = &[("claude", ".claude/skills"), ("codex", ".codex/skills")];

/// The Agent Skills convention's folder, in a project and under the user's home, for every agent.
const SHARED_DIR: &str = ".agents/skills";

/// The `SKILL.md` of `agent`'s skill `name`, in the `project` it starts in or under the user's `home`; `None` when
/// there's no such file, or `name` isn't a plain folder name. Blocking: it looks at the disk.
pub fn find(agent: &str, project: &Path, home: &Path, name: &str) -> Option<PathBuf> {
    let plain = !name.is_empty()
        && !name.starts_with('.')
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !plain {
        return None;
    }
    let own = ITEMS.iter().filter(|i| i.agent == agent && i.category == Category::Skills).map(|i| i.path);
    let project_dirs = own.chain([SHARED_DIR]).map(|dir| project.join(dir));
    let user_dirs = USER_DIRS.iter().filter(|(a, _)| *a == agent).map(|(_, dir)| *dir).chain([SHARED_DIR]);
    project_dirs
        .chain(user_dirs.map(|dir| home.join(dir)))
        .map(|dir| dir.join(name).join("SKILL.md"))
        .find(|f| f.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_skill_is_found_in_the_project_before_the_users_own() {
        let root = std::env::temp_dir().join(format!("codync-skill-files-{}", std::process::id()));
        let (project, home) = (root.join("project"), root.join("home"));
        for dir in [
            project.join(".claude/skills/review"),
            home.join(".claude/skills/review"),
            home.join(".claude/skills/eli5"),
        ] {
            std::fs::create_dir_all(&dir).expect("a skill folder");
            std::fs::write(dir.join("SKILL.md"), "# Skill").expect("a skill file");
        }
        std::fs::create_dir_all(home.join(".claude/skills/empty")).expect("a folder without a skill");
        assert_eq!(find("claude", &project, &home, "review"), Some(project.join(".claude/skills/review/SKILL.md")));
        assert_eq!(find("claude", &project, &home, "eli5"), Some(home.join(".claude/skills/eli5/SKILL.md")));
        assert_eq!(find("claude", &project, &home, "empty"), None, "a folder without SKILL.md isn't a skill");
        assert_eq!(find("claude", &project, &home, "compact"), None, "a built-in command has no file");
        assert_eq!(find("codex", &project, &home, "eli5"), None, "another agent's skills aren't this one's");
        let shared = home.join(".agents/skills/tidy");
        std::fs::create_dir_all(&shared).expect("a shared skill folder");
        std::fs::write(shared.join("SKILL.md"), "# Tidy").expect("a shared skill");
        assert_eq!(find("custom", &project, &home, "tidy"), Some(shared.join("SKILL.md")), "any agent's");
        assert_eq!(find("claude", &project, &home, "../home/.claude/skills/eli5"), None, "only a plain name");
        let _ = std::fs::remove_dir_all(&root);
    }
}
