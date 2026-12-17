//! What a repository's git config names that git runs or reads later, outside any sandbox: the hooks folder
//! (`core.hooksPath`, from any config file), every config file git reads for it, the files its `include.path` and
//! `includeIf.*.path` name (whether or not they exist or apply yet), and its `config.worktree`. Read by running git
//! itself (its own parser, includes and all), outside the sandbox, before the agent starts.

use anyhow::{Context as _, Result, bail};
use std::path::{Path, PathBuf};

/// The hooks git runs (`git help hooks`), locked one by one where the hooks folder is the agent's whole folder (a
/// `core.hooksPath` of `.`), which a lock on the folder itself would make read only.
pub(crate) const HOOKS: &[&str] = &[
    "applypatch-msg",
    "pre-applypatch",
    "post-applypatch",
    "pre-commit",
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "pre-rebase",
    "post-checkout",
    "post-merge",
    "pre-push",
    "pre-receive",
    "update",
    "proc-receive",
    "post-receive",
    "post-update",
    "reference-transaction",
    "push-to-checkout",
    "pre-auto-gc",
    "post-rewrite",
    "sendemail-validate",
    "fsmonitor-watchman",
    "p4-changelist",
    "p4-prepare-changelist",
    "p4-post-changelist",
    "p4-pre-submit",
    "post-index-change",
];

/// What the config of the repository at a folder names.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Named {
    /// Every folder a `core.hooksPath` names, absolute.
    pub hooks: Vec<PathBuf>,
    /// Config files git reads, or would once an include applies or the file is made.
    pub files: Vec<PathBuf>,
}

/// What git's config names for the repository `dir` is in (or, outside one, the user's and the system's config).
/// Nothing when git isn't installed (on macOS, `/usr/bin/git` without the command line tools: it would only offer to
/// install them). An error when git can't read the config: the caller can't know what to lock.
pub(crate) fn named(dir: &Path) -> Result<Named> {
    if crate::git::blocking_program().is_none() {
        return Ok(Named::default());
    }
    let listed = match crate::git::blocking_reader(dir).args(["config", "--list", "--show-origin", "-z"]).output() {
        Ok(out) if out.status.success() => out.stdout,
        Ok(out) => bail!("git couldn't read the config: {}", String::from_utf8_lossy(&out.stderr).trim()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Named::default()),
        Err(e) => return Err(e).context("starting git"),
    };
    // Outside a repository there is no top folder or worktree config: a relative hooks path then means nothing.
    let repo = crate::git::blocking_reader(dir)
        .args(["rev-parse", "--show-toplevel", "--git-path", "config.worktree"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).lines().map(|line| dir.join(line)).collect::<Vec<_>>());
    let (top, worktree_config) = match repo.as_deref() {
        Some([top, worktree_config]) => (Some(top.as_path()), Some(worktree_config.clone())),
        _ => (None, None),
    };
    let mut named = parse(&listed, dir, top);
    named.files.extend(worktree_config);
    named.files.sort();
    named.files.dedup();
    named.hooks.sort();
    named.hooks.dedup();
    Ok(named)
}

/// `git config --list --show-origin -z` output (`file:<path>` NUL `<key>` LF `<value>` NUL, or no LF and value for a
/// bare key), run in `dir`, read for the repository whose top folder is `top`: git names a file there relative to it.
fn parse(listed: &[u8], dir: &Path, top: Option<&Path>) -> Named {
    let mut named = Named::default();
    let text = String::from_utf8_lossy(listed);
    let mut fields = text.split('\0');
    while let (Some(origin), Some(entry)) = (fields.next(), fields.next()) {
        // Only files: a `-c` on the command line, a blob or standard input isn't something the agent can change.
        let Some(file) = origin.strip_prefix("file:") else { continue };
        let file = top.unwrap_or(dir).join(file);
        let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
        let key = key.to_ascii_lowercase();
        if key == "core.hookspath" {
            // Relative to where hooks run, the repository's top folder.
            named.hooks.extend(path_value(value, top));
        } else if key == "include.path" || (key.starts_with("includeif.") && key.rsplit('.').next() == Some("path")) {
            // Relative to the folder of the file that includes it.
            named.files.extend(path_value(value, file.parent()));
        }
        named.files.push(file);
    }
    named
}

/// A path-valued config entry made absolute: `~/` under the home, a relative one under `base` (none: dropped).
fn path_value(value: &str, base: Option<&Path>) -> Option<PathBuf> {
    if value.is_empty() {
        return base.map(Path::to_path_buf);
    }
    if let Some(rest) = value.strip_prefix("~/") {
        return dirs::home_dir().map(|home| home.join(rest));
    }
    let path = Path::new(value);
    let path = if path.is_absolute() { path.to_path_buf() } else { base?.join(path) };
    Some(lexical(&path))
}

/// `path` with its `.` and `..` parts taken out by name, as git does for an include before it opens it.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hooks_paths_and_includes_are_made_absolute_where_git_reads_them() {
        let listed = b"file:/etc/gitconfig\0init.defaultbranch\nmain\0\
            file:.git/config\0core.hooksPath\n.githooks\0\
            file:.git/config\0include.path\n../shared.cfg\0\
            file:.git/config\0includeIf.onbranch:x.path\n~/b.cfg\0\
            file:.git/config\0core.bare\0\
            command line:\0core.hookspath\n/dev/null\0";
        let named = parse(listed, Path::new("/r/sub"), Some(Path::new("/r")));
        assert_eq!(named.hooks, vec![PathBuf::from("/r/.githooks")], "relative to the top folder, not the command's");
        let home = dirs::home_dir().unwrap();
        assert!(named.files.contains(&PathBuf::from("/r/.git/config")), "{:?}", named.files);
        assert!(named.files.contains(&PathBuf::from("/r/shared.cfg")), "beside the file that includes it");
        assert!(named.files.contains(&home.join("b.cfg")), "an include that doesn't apply yet");
        assert!(named.files.contains(&PathBuf::from("/etc/gitconfig")));
        assert!(!named.hooks.contains(&PathBuf::from("/dev/null")), "the command line isn't a file");
    }

    #[test]
    fn a_relative_hooks_path_outside_a_repository_names_nothing() {
        let named = parse(b"file:/home/me/.gitconfig\0core.hookspath\nhooks\0", Path::new("/x"), None);
        assert_eq!(named.hooks, Vec::<PathBuf>::new());
    }
}
