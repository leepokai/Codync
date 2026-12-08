//! Cargo build output in a task worktree. A kept worktree is source control, not a build cache: its `target`
//! folders are reproducible output, and on Windows MSVC one debug build can hold tens of GB of incremental state and
//! program databases. Finding them here keeps the lifecycle code in `worktree.rs` free of filesystem walking.

use std::path::{Path, PathBuf};

/// How deep below the worktree a Cargo workspace root may be (`host/target` here, `crates/foo/target` in a small
/// repository). A `target` folder itself is never entered: it holds nearly every file this scan would otherwise see.
const MOST_DEPTH: usize = 6;

/// The cargo target folders of `root`: a folder named `target` beside a `Cargo.toml`. Links are
/// passed over: a shared target is not this worktree's to empty.
pub(super) fn find(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(root, 0, &mut found);
    found.sort();
    found
}

fn walk(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if depth > MOST_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if !kind.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let path = entry.path();
        if name == "target" {
            if dir.join("Cargo.toml").is_file() {
                found.push(path);
            }
            continue;
        }
        if name == ".git" || name == "node_modules" {
            continue;
        }
        walk(&path, depth + 1, found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_cargo_target_folders_without_entering_them() {
        let root = std::env::temp_dir().join(format!("codync-cargo-targets-{}", uuid::Uuid::new_v4()));
        let host = root.join("host");
        let target = host.join("target");
        let nested = root.join("a/b/c/d/e/f");
        let nested_target = nested.join("target");
        for dir in [&target, &nested_target, &root.join("notes/target")] {
            std::fs::create_dir_all(dir.join("debug")).unwrap();
        }
        std::fs::create_dir_all(&host).unwrap();
        std::fs::write(host.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        std::fs::write(nested.join("Cargo.toml"), "[workspace]\n").unwrap();
        std::fs::write(target.join("debug/build.o"), "x").unwrap();

        let found = find(&root);
        assert!(found.contains(&target));
        assert!(found.contains(&nested_target), "{found:?}");
        assert!(!found.iter().any(|p| p.ends_with("notes/target")), "no Cargo.toml beside it");
        assert!(!found.iter().any(|p| p.ends_with("debug")), "a target folder is never entered");
        std::fs::remove_dir_all(root).ok();
    }
}
