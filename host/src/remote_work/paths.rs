//! Where another computer's bot may reach on this one: inside the folders its grant names, never into Codync's data
//! folder or the user's credentials, and never out through a symlink. File ops run in the host's own process, so
//! this check is their only fence ([the grant](../../../docs/features/remote-computers.md#the-grant)).

use super::grants::Grant;
use anyhow::{Result, bail};
use std::path::{Component, Path, PathBuf};

/// A path a remote file op may use: the real one (links resolved as far as it exists) and the granted folder it is in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inside {
    pub path: PathBuf,
    pub folder: PathBuf,
}

/// Why a path was refused: counted (`remote_call_served`'s `failure`) and said to the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Not a full path, or it has `..`.
    NotFull,
    /// Outside every granted folder (also through a link).
    Outside,
    /// Codync's data folder, or the user's credentials.
    Private,
    /// A change inside git's own files (`.git`: hooks and config run commands), which files alone never allow.
    Git,
    /// What the bot's own sandbox keeps it from, on its own computer (`copy`).
    Sandbox,
}

impl Refusal {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotFull => "not_full",
            Self::Outside => "outside_folder",
            Self::Private => "private",
            Self::Git => "git_internals",
            Self::Sandbox => "sandbox",
        }
    }
}

/// Codync's data folder and the credentials the sandbox hides (`sandbox::policy`), resolved once for an op.
pub struct Private(pub(super) Vec<PathBuf>);

impl Private {
    pub fn here() -> Self {
        let home = dirs::home_dir().unwrap_or_default();
        let mut places = vec![real(&crate::service::data_dir())];
        places.extend(crate::sandbox::private_paths(&home).iter().map(|p| real(p)));
        Self(places)
    }

    /// Whether `real` is in a private place, but for the worktrees made here for the caller (`made`), which are in
    /// Codync's data folder.
    pub(super) fn holds(&self, real: &Path, made: &[String]) -> bool {
        let made_in = |p: &Path| made.iter().any(|m| real.starts_with(m) && Path::new(m).starts_with(p));
        self.0.iter().any(|p| real.starts_with(p) && !made_in(p))
    }
}

/// `path` checked against `grant`'s folders and this computer's private places.
pub fn inside(grant: &Grant, private: &Private, path: &str) -> Result<Inside, (Refusal, String)> {
    let given = Path::new(path.trim());
    if !given.is_absolute() || given.components().any(|c| c == Component::ParentDir) {
        return Err((Refusal::NotFull, format!("{path} isn't a full path without `..`")));
    }
    let real = real(given);
    let folder = grant.folders.iter().map(PathBuf::from).find(|f| real.starts_with(f));
    let Some(folder) = folder else {
        let folders = grant.folders.join(", ");
        return Err((Refusal::Outside, format!("{path} is outside the folders granted here ({folders})")));
    };
    if private.holds(&real, &grant.made) {
        return Err((
            Refusal::Private,
            format!("{path} is in Codync's data or the user's credentials, never reachable"),
        ));
    }
    Ok(Inside { path: real, folder })
}

/// Refuses changing git's own files and what the shell's sandbox locks in the folder (`sandbox::remote_shell`): the
/// hooks folder and config files git names, and what git, editors and agents run from a project (`.husky`,
/// `.vscode/tasks.json`, `.envrc`, `.claude/settings.json`, …). File ops run outside any sandbox, so one of these
/// written here would run on this computer's next `git` or editor start, and a files grant would become a shell one.
pub fn changeable(at: &Inside) -> Result<(), (Refusal, String)> {
    let git = at.path.components().any(|c| c.as_os_str().eq_ignore_ascii_case(".git"));
    let locked = || {
        crate::sandbox::remote_shell(std::slice::from_ref(&at.folder))
            .locked
            .iter()
            .any(|l| at.path.starts_with(l) || at.path.starts_with(real(l)))
    };
    if git || locked() {
        return Err((
            Refusal::Git,
            format!(
                "{} is in git's own files or what git, editors and agents run here, which remote tools never change",
                at.path.display()
            ),
        ));
    }
    Ok(())
}

/// A path `walk` found (glob, grep, copy): inside the folder by name and by where it really is.
pub fn still_inside(grant: &Grant, folder: &Path, private: &Private, found: &Path) -> bool {
    let real = real(found);
    real.starts_with(folder) && !private.holds(&real, &grant.made)
}

/// `path` with links resolved as far as it exists, the rest appended as named (a file about to be written).
pub fn real(path: &Path) -> PathBuf {
    for above in path.ancestors() {
        if let (Ok(found), Ok(rest)) = (dunce::canonicalize(above), path.strip_prefix(above)) {
            return if rest.as_os_str().is_empty() { found } else { found.join(rest) };
        }
    }
    path.to_path_buf()
}

/// `vps:/srv/app` as its computer and path; none for a path alone (`C:` is a Windows drive, not a computer).
pub fn split(path: &str) -> Option<(&str, &str)> {
    path.split_once(':').filter(|(before, _)| before.len() > 1 && !before.contains(['/', '\\']))
}

/// Refuses a path that names a computer (`vps:/srv/app`): the computer goes in its own argument.
pub fn plain(path: &str) -> Result<&str> {
    if split(path).is_some() {
        bail!("`{path}` names a computer: pass the computer as `computer` and the path alone as `path`");
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(folder: &Path) -> Grant {
        Grant { files: true, folders: vec![real(folder).to_string_lossy().into_owned()], ..Grant::default() }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-paths-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("made");
        dir
    }

    #[test]
    fn a_path_stays_inside_the_granted_folders() {
        let (granted, other) = (temp("granted"), temp("other"));
        let g = grant(&granted);
        let file = granted.join("src/a.rs");
        assert_eq!(
            inside(&g, &Private::here(), &file.to_string_lossy()).expect("inside").path,
            real(&file),
            "a file not made yet"
        );
        assert_eq!(inside(&g, &Private::here(), &other.to_string_lossy()).map_err(|e| e.0), Err(Refusal::Outside));
        assert_eq!(inside(&g, &Private::here(), "relative/a.rs").map_err(|e| e.0), Err(Refusal::NotFull));
        let up = format!("{}/../{}", granted.display(), other.file_name().expect("a name").to_string_lossy());
        assert_eq!(inside(&g, &Private::here(), &up).map_err(|e| e.0), Err(Refusal::NotFull));
        let _ = (std::fs::remove_dir_all(granted), std::fs::remove_dir_all(other));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_out_of_the_folder_is_refused() {
        let (granted, other) = (temp("link"), temp("target"));
        std::fs::write(other.join("secret"), "x").expect("written");
        std::os::unix::fs::symlink(&other, granted.join("out")).expect("linked");
        let g = grant(&granted);
        let through = granted.join("out/secret");
        assert_eq!(inside(&g, &Private::here(), &through.to_string_lossy()).map_err(|e| e.0), Err(Refusal::Outside));
        assert!(!still_inside(&g, &real(&granted), &Private::here(), &through), "a walk doesn't follow it out either");
        let _ = (std::fs::remove_dir_all(granted), std::fs::remove_dir_all(other));
    }

    #[test]
    fn codyncs_data_folder_is_never_reachable_even_inside_a_granted_one() {
        let data = crate::service::data_dir();
        std::fs::create_dir_all(&data).expect("made");
        let above = data.parent().expect("a parent");
        let g = grant(above);
        let token = data.join("token");
        assert_eq!(inside(&g, &Private::here(), &token.to_string_lossy()).map_err(|e| e.0), Err(Refusal::Private));
    }

    #[test]
    fn a_path_naming_a_computer_is_refused_with_how_to_call() {
        assert!(plain("vps:/srv/app").is_err());
        assert_eq!(plain("/srv/app").expect("plain"), "/srv/app");
        assert_eq!(plain("C:/Users/me").expect("a drive"), "C:/Users/me");
    }
}
