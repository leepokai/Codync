//! Codex reads a folder's `.codex/config.toml` only when the folder is trusted in its own config
//! (`[projects."<real path>"] trust_level = "trusted"` in `$CODEX_HOME/config.toml`; a `-c` override isn't read for
//! it). A bot's own folder that links its project's config is trusted as its project is: Codync adds the folder when
//! the user trusted the project in Codex, and takes it out again when the link goes. A project the user didn't trust
//! stays so: the settings say so.

use anyhow::{Context as _, Result};
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table, value};

/// The Codex config that decides trust: `CODEX_HOME` saved for Codex in Codync, else the host's, else `~/.codex`.
pub(super) fn config_file(store: &crate::store::Store) -> Option<PathBuf> {
    let saved = crate::agent::auth::saved_value(store, "codex", "CODEX_HOME").unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read Codex's saved environment");
        None
    });
    saved
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
        .or_else(|| dirs::home_dir().map(|home| home.join(".codex")))
        .map(|dir| dir.join("config.toml"))
}

/// Codex keys a folder by its real path (`/private/tmp/…` for `/tmp/…` on macOS; no `\\?\` on Windows).
fn key(folder: &Path) -> String {
    real(folder).to_string_lossy().into_owned()
}

fn real(folder: &Path) -> PathBuf {
    dunce::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}

/// The Codex config at `config`; empty when it's missing or unreadable.
pub(super) fn load(config: &Path) -> DocumentMut {
    std::fs::read_to_string(config).ok().and_then(|text| text.parse().ok()).unwrap_or_default()
}

/// Whether `folder` is trusted in the Codex config `doc`: as Codex looks it up, by its own entry or, without one, its
/// git repository's root's.
pub(super) fn trusted(doc: &DocumentMut, folder: &Path) -> bool {
    let folder = real(folder);
    let root = folder.ancestors().find(|dir| dir.join(".git").exists()).filter(|root| *root != folder);
    let projects = doc.get("projects");
    std::iter::once(folder.as_path())
        .chain(root)
        .find_map(|dir| projects.and_then(|projects| projects.get(dir.to_string_lossy().as_ref())))
        .and_then(|project| project.get("trust_level"))
        .and_then(Item::as_str)
        == Some("trusted")
}

/// Trusts `own` in `config` when `project` is trusted there. Whether `own` is trusted now, and whether Codync added it.
pub(super) fn follow(config: &Path, project: &Path, own: &Path) -> Result<(bool, bool)> {
    let mut doc = load(config);
    if trusted(&doc, own) {
        return Ok((true, false));
    }
    if !trusted(&doc, project) {
        return Ok((false, false));
    }
    let projects = doc.entry("projects").or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    let projects = projects.as_table_mut().context("`projects` in the Codex config isn't a table")?;
    let mut entry = Table::new();
    entry.insert("trust_level", value("trusted"));
    projects.insert(&key(own), Item::Table(entry));
    write(config, &doc)?;
    Ok((true, true))
}

/// Takes `own` out of `config`, where Codync added it.
pub(super) fn forget(config: &Path, own: &Path) -> Result<()> {
    let mut doc = load(config);
    let Some(projects) = doc.get_mut("projects").and_then(Item::as_table_mut) else { return Ok(()) };
    if projects.remove(&key(own)).is_some() {
        write(config, &doc)?;
    }
    Ok(())
}

fn write(config: &Path, doc: &DocumentMut) -> Result<()> {
    if let Some(dir) = config.parent() {
        std::fs::create_dir_all(dir).context("creating the Codex config folder")?;
    }
    std::fs::write(config, doc.to_string()).context("writing the Codex config")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_folder_is_trusted_as_its_project_is_and_forgotten_after() {
        let dir = std::env::temp_dir().join(format!("codync-codex-trust-{}", uuid::Uuid::new_v4()));
        let (project, own, config) = (dir.join("project"), dir.join("own"), dir.join("home/config.toml"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        assert_eq!(follow(&config, &project, &own).unwrap(), (false, false), "the project isn't trusted");
        assert!(!config.exists(), "nothing written");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        let mine = format!("model = \"gpt-5\"\n\n[projects.\"{}\"]\ntrust_level = \"trusted\"\n", key(&project));
        std::fs::write(&config, &mine).unwrap();
        assert_eq!(follow(&config, &project, &own).unwrap(), (true, true));
        assert!(trusted(&load(&config), &own));
        assert_eq!(follow(&config, &project, &own).unwrap(), (true, false), "already trusted");
        forget(&config, &own).unwrap();
        let doc = load(&config);
        assert!(!trusted(&doc, &own) && trusted(&doc, &project));
        assert!(std::fs::read_to_string(&config).unwrap().starts_with("model = \"gpt-5\""), "the user's config kept");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_in_a_trusted_repository_is_trusted_unless_it_has_its_own_entry() {
        let dir = std::env::temp_dir().join(format!("codync-codex-repo-{}", uuid::Uuid::new_v4()));
        let (repo, package) = (dir.join("mono"), dir.join("mono/packages/app"));
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(&package).unwrap();
        let trust = |entries: &[(&Path, &str)]| -> DocumentMut {
            let tables: Vec<String> = entries
                .iter()
                .map(|(folder, level)| format!("[projects.'{}']\ntrust_level = \"{level}\"", key(folder)))
                .collect();
            tables.join("\n").parse().unwrap()
        };
        assert!(trusted(&trust(&[(&repo, "trusted")]), &package));
        assert!(!trusted(&trust(&[(&repo, "trusted"), (&package, "untrusted")]), &package));
        assert!(!trusted(&trust(&[]), &package));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
