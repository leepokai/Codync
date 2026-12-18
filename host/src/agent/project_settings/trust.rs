//! Codex reads a folder's `.codex/config.toml` only when the folder is trusted in its own config
//! (`[projects."<real path>"] trust_level = "trusted"` in `$CODEX_HOME/config.toml`; a `-c` override isn't read for
//! it). A bot's own folder that links its project's config is trusted as its project is: Codync adds the folder when
//! the user trusted the project in Codex, and takes it out again when the link goes or the project isn't trusted
//! anymore. A project the user didn't trust stays so: the settings say so.
//!
//! The config is the one each Codex login of the bot reads (`CODEX_HOME` of its login profile, else the one saved
//! for Codex, else the host's, else `~/.codex`), and Codex's own file: every change to it is one read, change and
//! write under [`WRITES`], so two bots never write over each other's entry.

use crate::LockExt;
use anyhow::{Context as _, Result};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use toml_edit::{DocumentMut, Item, Table, value};

/// Held for each read, change and write of a Codex config.
static WRITES: Mutex<()> = Mutex::new(());

/// The Codex config a Codex process on `login_profile` (none: the default login) reads: its `CODEX_HOME` as
/// `auth::launch_env` sets it, else the host's, else `~/.codex`.
pub(super) fn config_file(store: &crate::store::Store, login_profile: Option<&str>) -> Option<PathBuf> {
    let set = crate::agent::auth::launch_value(store, "codex", login_profile, "CODEX_HOME").unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read Codex's CODEX_HOME");
        None
    });
    set.map(PathBuf::from)
        .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
        .or_else(|| dirs::home_dir().map(|home| home.join(".codex")))
        .map(|dir| dir.join("config.toml"))
}

/// Whose model Codex on `login_profile` runs: `openai` (no `model_provider` in its config, or `OpenAI`'s), which needs
/// an `OpenAI` sign-in, else `custom` (a local model or a keyed gateway), which may need none. For analytics only.
pub(crate) fn codex_provider(store: &crate::store::Store, login_profile: Option<&str>) -> &'static str {
    let doc = config_file(store, login_profile).map(|config| load(&config)).unwrap_or_default();
    provider_of(&doc)
}

/// [`codex_provider`] for the config `doc`.
fn provider_of(doc: &DocumentMut) -> &'static str {
    match doc.get("model_provider").and_then(Item::as_str) {
        None | Some("openai") => "openai",
        Some(_) => "custom",
    }
}

/// Codex keys a folder by its real path (`/private/tmp/…` for `/tmp/…` on macOS; no `\\?\` on Windows).
fn key(folder: &Path) -> String {
    real(folder).to_string_lossy().into_owned()
}

pub(super) fn real(folder: &Path) -> PathBuf {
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

/// Where the bot's folder stands in a Codex config after [`follow`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Followed {
    /// The project isn't trusted, so neither is the folder by Codync (an entry Codync added is gone).
    Untrusted,
    /// Trusted already: by the user, or by Codync before.
    Trusted,
    /// Codync trusted it now.
    Added,
}

/// Makes `own`'s trust in `config` follow `project`'s: the project is checked first, so a project the user doesn't
/// trust (anymore) never reads through the bot's folder. `ours`: the folder's entry is one Codync added, taken out
/// when the project isn't trusted; the user's own entry is never touched.
pub(super) fn follow(config: &Path, project: &Path, own: &Path, ours: bool) -> Result<Followed> {
    let _g = WRITES.locked();
    let mut doc = load(config);
    if !trusted(&doc, project) {
        if ours {
            remove(config, &mut doc, own)?;
        }
        return Ok(Followed::Untrusted);
    }
    if trusted(&doc, own) {
        return Ok(Followed::Trusted);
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
    Ok(Followed::Added)
}

/// Takes `own` out of `config`, where Codync added it.
pub(super) fn forget(config: &Path, own: &Path) -> Result<()> {
    let _g = WRITES.locked();
    let mut doc = load(config);
    remove(config, &mut doc, own)
}

/// Takes `own`'s entry out of `doc`, the config at `config`, and writes it when there was one. Under [`WRITES`].
fn remove(config: &Path, doc: &mut DocumentMut, own: &Path) -> Result<()> {
    let Some(projects) = doc.get_mut("projects").and_then(Item::as_table_mut) else { return Ok(()) };
    if projects.remove(&key(own)).is_some() {
        write(config, doc)?;
    }
    Ok(())
}

/// Writes `doc` whole into a file beside the config, then puts it in its place, so Codex never reads half of it.
/// A config that is a link (a login profile's to the default one) is written where it points.
fn write(config: &Path, doc: &DocumentMut) -> Result<()> {
    let target = real(config);
    let dir = target.parent().context("the Codex config has no folder")?;
    std::fs::create_dir_all(dir).context("creating the Codex config folder")?;
    let temp = dir.join(format!(".config.toml.codync-{}", uuid::Uuid::new_v4()));
    let written = std::fs::write(&temp, doc.to_string()).context("writing the Codex config").and_then(|()| {
        if let Ok(meta) = std::fs::metadata(&target) {
            std::fs::set_permissions(&temp, meta.permissions()).context("keeping the Codex config's permissions")?;
        }
        std::fs::rename(&temp, &target).context("replacing the Codex config")
    });
    if written.is_err()
        && let Err(error) = std::fs::remove_file(&temp)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't remove a Codex config left half written");
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_on_a_provider_of_its_own_is_told_apart_from_openai() {
        let parse = |text: &str| provider_of(&text.parse().expect("a config"));
        assert_eq!(parse(""), "openai");
        assert_eq!(parse("model_provider = \"openai\""), "openai");
        assert_eq!(parse("model_provider = \"ollama\"\n[model_providers.ollama]\nbase_url = \"x\""), "custom");
    }

    #[test]
    fn a_bot_folder_is_trusted_as_its_project_is_and_forgotten_after() {
        let dir = std::env::temp_dir().join(format!("codync-codex-trust-{}", uuid::Uuid::new_v4()));
        let (project, own, config) = (dir.join("project"), dir.join("own"), dir.join("home/config.toml"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        assert_eq!(follow(&config, &project, &own, false).unwrap(), Followed::Untrusted, "the project isn't trusted");
        assert!(!config.exists(), "nothing written");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        let mine = format!("model = \"gpt-5\"\n\n[projects.'{}']\ntrust_level = \"trusted\"\n", key(&project));
        std::fs::write(&config, &mine).unwrap();
        assert_eq!(follow(&config, &project, &own, false).unwrap(), Followed::Added);
        assert!(trusted(&load(&config), &own));
        assert_eq!(follow(&config, &project, &own, true).unwrap(), Followed::Trusted, "already trusted");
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

    #[test]
    fn withdrawn_trust_takes_codyncs_entry_out_but_never_the_users() {
        let dir = std::env::temp_dir().join(format!("codync-codex-withdrawn-{}", uuid::Uuid::new_v4()));
        let (project, own, config) = (dir.join("project"), dir.join("own"), dir.join("home/config.toml"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        let entry = |folder: &Path| format!("[projects.'{}']\ntrust_level = \"trusted\"\n", key(folder));
        std::fs::write(&config, entry(&project)).unwrap();
        assert_eq!(follow(&config, &project, &own, false).unwrap(), Followed::Added);
        // The user takes the project's trust back: Codync's entry for the bot's folder goes with it.
        std::fs::write(&config, load(&config).to_string().replace(&entry(&project), "")).unwrap();
        assert!(trusted(&load(&config), &own));
        assert_eq!(follow(&config, &project, &own, true).unwrap(), Followed::Untrusted);
        assert!(!trusted(&load(&config), &own), "never kept for a project that isn't trusted");
        // An entry the user made for the folder stays theirs.
        std::fs::write(&config, entry(&own)).unwrap();
        assert_eq!(follow(&config, &project, &own, false).unwrap(), Followed::Untrusted);
        assert!(trusted(&load(&config), &own));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bots_trusting_at_once_keep_each_others_entries() {
        let dir = std::env::temp_dir().join(format!("codync-codex-race-{}", uuid::Uuid::new_v4()));
        let project = dir.join("project");
        let config = dir.join("home/config.toml");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(&config, format!("[projects.'{}']\ntrust_level = \"trusted\"\n", key(&project))).unwrap();
        let bots: Vec<PathBuf> = (0..16).map(|n| dir.join(format!("bot-{n}"))).collect();
        std::thread::scope(|scope| {
            for own in &bots {
                std::fs::create_dir_all(own).unwrap();
                scope.spawn(|| follow(&config, &project, own, false).unwrap());
            }
        });
        let doc = load(&config);
        assert!(bots.iter().all(|own| trusted(&doc, own)), "{doc}");
        std::thread::scope(|scope| {
            for own in &bots[..8] {
                scope.spawn(|| forget(&config, own).unwrap());
            }
        });
        let doc = load(&config);
        assert!(bots[..8].iter().all(|own| !trusted(&doc, own)) && bots[8..].iter().all(|own| trusted(&doc, own)));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
