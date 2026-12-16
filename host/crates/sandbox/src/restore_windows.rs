//! Putting a locked path back on Windows while the tree may still be running. Each folder from the writable root
//! down is opened without following a reparse point (junction, symlink) and held open without `FILE_SHARE_DELETE`
//! until the restore is done, so none of them can be renamed, removed or swapped for a junction meanwhile; a reparse
//! point standing where a folder was is removed, never followed. Files and folders are made with "create new", which
//! fails on anything the tree made at that name in the meantime instead of writing through it. (The sandboxed tree
//! can't make junctions or symlinks itself, measured; one moved in from elsewhere in the root is what this guards.)

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path};

use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

use crate::locks::Entry;

/// Replaces whatever is at `path` (absolute, resolved, inside `root`) with `entry`, recreating the folders between
/// `root` and it; above `root` nothing is changed.
pub(crate) fn restore(root: &Path, path: &Path, entry: &Entry) -> io::Result<()> {
    let below = path.parent().and_then(|p| p.strip_prefix(root).ok()).ok_or_else(|| invalid("outside its root"))?;
    let mut held = vec![pin(root)?];
    let mut dir = root.to_path_buf();
    for component in below.components() {
        let Component::Normal(name) = component else { return Err(invalid("a locked path must be resolved")) };
        dir.push(name);
        match kind(&dir)? {
            Kind::Dir => {}
            Kind::Missing => fs::create_dir(&dir)?,
            Kind::Other => {
                remove(&dir)?;
                fs::create_dir(&dir)?;
            }
        }
        held.push(pin(&dir)?);
    }
    remove(path)?;
    write(path, entry)
}

/// Opens a real folder (not a reparse point) so it can't be renamed or removed while the handle lives.
fn pin(dir: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir)?;
    let attributes = file.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err(invalid("a folder above a locked path was swapped while it was restored"));
    }
    Ok(file)
}

enum Kind {
    Dir,
    Missing,
    /// A file, or a reparse point (`symlink_metadata` reports a junction as a symlink, not a folder).
    Other,
}

fn kind(path: &Path) -> io::Result<Kind> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(Kind::Dir),
        Ok(_) => Ok(Kind::Other),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Kind::Missing),
        Err(e) => Err(e),
    }
}

/// Removes `path` without following it: a junction or symlink goes, not what it points at.
fn remove(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let directory = meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0;
    match (meta.file_type().is_symlink(), directory) {
        (true, true) => fs::remove_dir(path),
        (true, false) => fs::remove_file(path),
        // `remove_dir_all` deletes junctions inside without following them.
        (false, true) => fs::remove_dir_all(path),
        (false, false) => {
            // A read-only file can't be deleted until the attribute is cleared.
            let mut permissions = meta.permissions();
            if permissions.readonly() {
                #[expect(clippy::permissions_set_readonly_false, reason = "Windows: only clears the attribute")]
                permissions.set_readonly(false);
                fs::set_permissions(path, permissions)?;
            }
            fs::remove_file(path)
        }
    }
}

fn write(path: &Path, entry: &Entry) -> io::Result<()> {
    match entry {
        Entry::Missing => Ok(()),
        Entry::Special => Err(invalid("a special file can't be restored")),
        Entry::Link(_) => Err(invalid("a locked link can't be restored on Windows")),
        Entry::File { bytes, .. } => OpenOptions::new().write(true).create_new(true).open(path)?.write_all(bytes),
        Entry::Dir { children, .. } => {
            fs::create_dir(path)?;
            let _held = pin(path)?;
            children.iter().try_for_each(|(name, child)| write(&path.join(name), child))
        }
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(name: &str) -> std::path::PathBuf {
        let root =
            std::env::current_exe().unwrap().parent().unwrap().join(format!("restore-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(r"project\.git\hooks")).unwrap();
        fs::create_dir_all(root.join("outside")).unwrap();
        fs::write(root.join(r"outside\keep"), "outside").unwrap();
        root
    }

    fn hooks() -> Entry {
        Entry::Dir {
            mode: 0,
            children: vec![("pre-commit.sample".into(), Entry::File { bytes: b"sample".to_vec(), mode: 0 })],
        }
    }

    fn junction(link: &Path, target: &Path) {
        let ok = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .status()
            .unwrap()
            .success();
        assert!(ok, "mklink /J");
    }

    #[test]
    fn a_folder_swapped_for_a_junction_is_replaced_not_followed() {
        let root = tree("junction");
        let project = root.join("project");
        fs::remove_dir_all(project.join(".git")).unwrap();
        junction(&project.join(".git"), &root.join("outside"));
        restore(&project, &project.join(r".git\hooks"), &hooks()).unwrap();
        assert!(!root.join(r"outside\hooks").exists(), "wrote through the junction");
        assert_eq!(fs::read_to_string(root.join(r"outside\keep")).unwrap(), "outside");
        assert!(fs::symlink_metadata(project.join(".git")).unwrap().is_dir(), ".git is a real folder again");
        assert_eq!(fs::read_to_string(project.join(r".git\hooks\pre-commit.sample")).unwrap(), "sample");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_locked_folder_swapped_for_a_junction_is_removed_not_emptied() {
        let root = tree("junction-leaf");
        let project = root.join("project");
        fs::remove_dir_all(project.join(r".git\hooks")).unwrap();
        junction(&project.join(r".git\hooks"), &root.join("outside"));
        restore(&project, &project.join(r".git\hooks"), &hooks()).unwrap();
        assert_eq!(fs::read_to_string(root.join(r"outside\keep")).unwrap(), "outside");
        assert!(fs::symlink_metadata(project.join(r".git\hooks")).unwrap().is_dir());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_snapshot_of_a_locked_folder_holding_a_junction_is_refused() {
        let root = tree("junction-inside");
        let hooks = root.join(r"project\.git\hooks");
        junction(&hooks.join("shared"), &root.join("outside"));
        let taken = crate::locks::Snapshot::take(std::slice::from_ref(&hooks), &[root.join("project")]);
        assert!(taken.is_err(), "it would be deleted on restore and never put back");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_read_only_file_and_a_missing_path_are_put_back() {
        let root = tree("files");
        let project = root.join("project");
        let config = project.join(r".git\config");
        fs::write(&config, "evil").unwrap();
        let mut permissions = fs::metadata(&config).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&config, permissions).unwrap();
        restore(&project, &config, &Entry::File { bytes: b"[core]".to_vec(), mode: 0 }).unwrap();
        assert_eq!(fs::read_to_string(&config).unwrap(), "[core]");
        restore(&project, &project.join(r".claude\settings.json"), &Entry::Missing).unwrap();
        assert!(!project.join(r".claude\settings.json").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
