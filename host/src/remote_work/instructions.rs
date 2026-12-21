//! The `instructions` op: what a granted folder tells an agent about itself, which the caller's agent can't find on
//! its own (it reads `AGENTS.md`, `CLAUDE.md` and skills from its cwd at home): the instruction files in the folder and
//! each folder above it up to the granted one, and the skills there, by name and description.

use super::files::{Answer, Fence, OpError};
use serde_json::{Value, json};
use std::path::Path;

/// The instruction files' text sent at most; past it a file is named, to read with `remote_read`.
pub const MOST: usize = 32 * 1024;
const FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];
const SKILLS: [&str; 2] = [".claude/skills", ".agents/skills"];
const MAX_SKILLS: usize = 100;

/// `instructions {path}`: `{files: [{path, text?, size}], skills: [{name, description, path}]}`, outermost first.
pub fn read(fence: &Fence, args: &Value) -> Result<Answer, OpError> {
    let at = fence.place(args, "path")?;
    let target = at.path.to_string_lossy().into_owned();
    let folders: Vec<&Path> = at.path.ancestors().take_while(|p| p.starts_with(&at.folder)).collect();
    let (mut files, mut room) = (Vec::new(), MOST);
    for folder in folders.iter().rev() {
        for name in FILES {
            let path = folder.join(name);
            if !fence.keeps(&at.folder, &path) {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let size = usize::try_from(meta.len()).unwrap_or(usize::MAX);
            let mut file = json!({"path": path, "size": size});
            if meta.is_file()
                && size <= room
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                room -= size;
                file["text"] = text.into();
            }
            files.push(file);
        }
    }
    let skills = skills(fence, &at.folder, &folders);
    Ok(Answer::of(json!({"files": files, "skills": skills}), target))
}

/// The skills in `folders` (`<folder>/.claude/skills/<name>/SKILL.md`), each with its frontmatter's description.
fn skills(fence: &Fence, granted: &Path, folders: &[&Path]) -> Vec<Value> {
    let mut found = Vec::new();
    for dir in folders.iter().flat_map(|f| SKILLS.map(|s| f.join(s))) {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path().join("SKILL.md");
            if found.len() >= MAX_SKILLS || !fence.keeps(granted, &path) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            found.push(json!({"name": name, "description": description(&text), "path": path}));
        }
    }
    found
}

/// A skill's `description:` from its frontmatter, cut to a line's worth.
fn description(text: &str) -> String {
    let front = text.strip_prefix("---").and_then(|rest| rest.split_once("\n---")).map(|(front, _)| front);
    let line = front.into_iter().flat_map(str::lines).find_map(|l| l.trim().strip_prefix("description:"));
    let said = line.unwrap_or_default().trim().trim_matches('"');
    said.chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote_work::grants::Grant;

    #[test]
    fn a_folder_brings_its_instruction_files_up_to_the_granted_one_and_its_skills() {
        let root = crate::remote_work::paths::real(
            &std::env::temp_dir().join(format!("codync-instr-{}", uuid::Uuid::new_v4().simple())),
        );
        let app = root.join("app");
        std::fs::create_dir_all(app.join(".claude/skills/deploy")).expect("made");
        std::fs::create_dir_all(&root).expect("made");
        std::fs::write(root.join("AGENTS.md"), "root rules").expect("written");
        std::fs::write(app.join("CLAUDE.md"), "x".repeat(MOST + 1)).expect("written");
        let skill = "---\nname: deploy\ndescription: Ship it to the VPS\n---\nsteps";
        std::fs::write(app.join(".claude/skills/deploy/SKILL.md"), skill).expect("written");
        let grant = Grant { files: true, folders: vec![root.to_string_lossy().into_owned()], ..Grant::default() };
        let answer = read(&Fence::new(&grant), &json!({"path": app})).expect("read").result;
        assert_eq!(answer["files"][0]["text"], "root rules");
        assert!(answer["files"][1].get("text").is_none(), "too long: named, not sent");
        assert_eq!(answer["skills"][0]["description"], "Ship it to the VPS");
        std::fs::remove_dir_all(root).ok();
    }
}
