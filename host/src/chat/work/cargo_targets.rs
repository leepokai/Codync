//! Cargo build output in a task worktree. A kept worktree is source control, not a build cache: its `target`
//! folders are reproducible output, and on Windows MSVC one debug build can hold tens of GB of incremental state and
//! program databases. Finding them here keeps the lifecycle code in `worktree.rs` free of filesystem walking.

use std::path::{Path, PathBuf};

/// How deep below the worktree a Cargo workspace root may be (`host/target` here, `crates/foo/target` in a small
/// repository). A `target` folder itself is never entered: it holds nearly every file this scan would otherwise see.
const MOST_DEPTH: usize = 6;

/// What looking for cargo target folders found. `errors` are scan failures: a target behind one is left alone, but
/// the failure is never silent.
pub(super) struct Scan {
    pub targets: Vec<PathBuf>,
    pub errors: Vec<ScanError>,
}

/// One folder or entry the scan couldn't read.
pub(super) struct ScanError {
    pub path: PathBuf,
    pub step: &'static str,
    pub error: std::io::Error,
}

/// The cargo target folders of `root`: a folder named `target` beside a `Cargo.toml`. Links are
/// passed over: a shared target is not this worktree's to empty.
pub(super) fn find(root: &Path) -> Scan {
    let mut scan = Scan { targets: Vec::new(), errors: Vec::new() };
    walk(root, 0, &mut scan);
    scan.targets.sort();
    scan
}

fn walk(dir: &Path, depth: usize, found: &mut Scan) {
    if depth > MOST_DEPTH {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            found.errors.push(ScanError { path: dir.to_owned(), step: "read_dir", error });
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                found.errors.push(ScanError { path: dir.to_owned(), step: "entry", error });
                continue;
            }
        };
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(error) => {
                found.errors.push(ScanError { path: entry.path(), step: "file_type", error });
                continue;
            }
        };
        if !kind.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let path = entry.path();
        if name == "target" {
            if dir.join("Cargo.toml").is_file() {
                found.targets.push(path);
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

        let scan = find(&root);
        assert!(scan.errors.is_empty(), "{:?}", scan.errors.iter().map(|e| &e.path).collect::<Vec<_>>());
        assert!(scan.targets.contains(&target));
        assert!(scan.targets.contains(&nested_target), "{:?}", scan.targets);
        assert!(!scan.targets.iter().any(|p| p.ends_with("notes/target")), "no Cargo.toml beside it");
        assert!(!scan.targets.iter().any(|p| p.ends_with("debug")), "a target folder is never entered");
        std::fs::remove_dir_all(root).expect("cleaned up");
    }

    #[test]
    fn a_scan_error_is_reported_instead_of_passing_as_no_targets() {
        let missing = std::env::temp_dir().join(format!("codync-cargo-targets-missing-{}", uuid::Uuid::new_v4()));
        let scan = find(&missing);
        assert_eq!(scan.targets, Vec::<PathBuf>::new());
        assert_eq!(scan.errors.len(), 1);
        assert_eq!(scan.errors[0].step, "read_dir");
        assert_eq!(scan.errors[0].path, missing);
    }
}
