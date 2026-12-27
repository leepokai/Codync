//! When an agent's saved sign-in on this computer last changed, so one done outside Codync is told from the one a
//! prompt was refused on (#1635). Never what is saved: the files' times and sizes, and the Keychain item's date.

use super::sign_in::agent_checks_off;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

/// How long the Keychain may take to answer.
const KEYCHAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// A login's saved sign-in as it was at one moment.
#[derive(Clone, Debug, Default)]
pub(super) struct LoginStamp {
    files: Vec<(PathBuf, Option<(SystemTime, u64)>)>,
    /// The Keychain item's date (`None`: no such item). Unset: not read, or not yet.
    keychain: Arc<OnceLock<Option<String>>>,
}

impl LoginStamp {
    /// Agent `id`'s own login now, started with `env`. A login profile (any other id) has none: nobody signs one in
    /// outside Codync.
    pub(super) async fn read(id: &str, env: &[(String, String)]) -> Self {
        let stamp = Self::of_files(&files_of(id, env));
        if let Some(service) = keychain_service(id, env) {
            date_keychain(service, stamp.keychain.clone()).await;
        }
        stamp
    }

    /// [`Self::read`] for a caller that can't wait: the Keychain's date follows.
    pub(super) fn start(id: &str, env: &[(String, String)]) -> Self {
        let stamp = Self::of_files(&files_of(id, env));
        if let Some(service) = keychain_service(id, env) {
            tokio::spawn(date_keychain(service, stamp.keychain.clone()));
        }
        stamp
    }

    pub(super) fn of_files(files: &[PathBuf]) -> Self {
        let time = |file: &PathBuf| {
            let meta = std::fs::metadata(file).ok()?;
            Some((meta.modified().ok()?, meta.len()))
        };
        Self { files: files.iter().map(|file| (file.clone(), time(file))).collect(), keychain: Arc::default() }
    }

    /// Whether the two are of logins kept in different places.
    pub(super) fn elsewhere(&self, other: &Self) -> bool {
        !self.files.iter().map(|(file, _)| file).eq(other.files.iter().map(|(file, _)| file))
    }

    /// Whether the login was saved after `at`. A Keychain that didn't answer tells nothing.
    pub(super) fn saved_since(&self, at: SystemTime) -> bool {
        let in_file = self.files.iter().filter_map(|(_, saved)| *saved).any(|(time, _)| time > at);
        let in_keychain = self.keychain.get().and_then(|date| time_of(date.as_deref()?));
        in_file || in_keychain.is_some_and(|time| time > at)
    }

    /// Whether somebody signed in, out or renewed the login between the two. A Keychain that didn't answer tells
    /// nothing.
    pub(super) fn differs_from(&self, other: &Self) -> bool {
        let dates = self.keychain.get().zip(other.keychain.get());
        self.files != other.files || dates.is_some_and(|(a, b)| a != b)
    }
}

fn files_of(id: &str, env: &[(String, String)]) -> Vec<PathBuf> {
    if agent_checks_off() { Vec::new() } else { crate::footprint::credentials_of(id, env) }
}

/// The Keychain item Claude Code keeps its login in on a Mac. Never read by this crate's tests.
fn keychain_service(id: &str, env: &[(String, String)]) -> Option<String> {
    let reads = cfg!(all(target_os = "macos", not(test))) && id == "claude" && !agent_checks_off();
    reads.then(|| claude_item(crate::user_config::var(env, "CLAUDE_CONFIG_DIR")))
}

/// Its item's name: a config folder of its own has one named after the folder's path.
fn claude_item(folder: Option<PathBuf>) -> String {
    use sha2::{Digest, Sha256};
    let Some(folder) = folder else { return "Claude Code-credentials".into() };
    let hash = Sha256::digest(folder.to_string_lossy().as_bytes());
    format!("Claude Code-credentials-{:08x}", u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]))
}

/// Fills `date` with the last change of Keychain item `service`. Asking for an item's attributes alone never reads the
/// secret, so macOS asks the user nothing.
async fn date_keychain(service: String, date: Arc<OnceLock<Option<String>>>) {
    /// `security`'s exit code for an item that isn't there.
    const NOT_FOUND: i32 = 44;
    let mut command = tokio::process::Command::new("/usr/bin/security");
    command.args(["find-generic-password", "-s", &service]).stdin(std::process::Stdio::null()).kill_on_drop(true);
    match tokio::time::timeout(KEYCHAIN_TIMEOUT, command.output()).await {
        Ok(Ok(out)) if out.status.success() || out.status.code() == Some(NOT_FOUND) => {
            date.get_or_init(|| modified(&String::from_utf8_lossy(&out.stdout)));
        }
        Ok(Ok(out)) => tracing::warn!(status = %out.status, "the Keychain didn't date Claude Code's login"),
        Ok(Err(e)) => tracing::warn!(error = format!("{e:#}"), "couldn't ask the Keychain about Claude Code's login"),
        Err(_) => tracing::warn!("the Keychain took too long to date Claude Code's login"),
    }
}

/// The modification date in what `security find-generic-password` prints.
fn modified(attributes: &str) -> Option<String> {
    attributes.lines().map(str::trim).find(|line| line.starts_with("\"mdat\"")).map(str::to_owned)
}

/// When a line of [`modified`] says the item changed: its last quoted text, `20261227000000Z` and maybe a `\000`.
fn time_of(line: &str) -> Option<SystemTime> {
    let date = line.rsplit('"').nth(1)?.split_once('Z')?.0;
    Some(chrono::NaiveDateTime::parse_from_str(date, "%Y%m%d%H%M%S").ok()?.and_utc().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_keychain_items_date_is_read_as_a_time() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_798_333_323);
        assert_eq!(time_of("\"mdat\"<timedate>=0x33  \"20261227010203Z\\000\""), Some(at));
        assert_eq!(time_of("\"mdat\"<timedate>=<NULL>"), None);
    }

    #[test]
    fn a_keychain_item_is_dated_by_its_last_change() {
        let printed = "keychain: \"login.keychain-db\"\nattributes:\n    \"cdat\"<timedate>=0x32 \"20260101000000Z\"\n    \"mdat\"<timedate>=0x33 \"20261227000000Z\"\n";
        assert_eq!(modified(printed).as_deref(), Some("\"mdat\"<timedate>=0x33 \"20261227000000Z\""));
        assert_eq!(modified("security: the item could not be found"), None);
    }

    #[test]
    fn a_keychain_that_did_not_answer_is_no_new_login() {
        let dated = |date: Option<&str>| LoginStamp {
            files: Vec::new(),
            keychain: Arc::new(OnceLock::from(date.map(str::to_owned))),
        };
        assert!(dated(None).differs_from(&dated(Some("a"))));
        assert!(dated(Some("a")).differs_from(&dated(Some("b"))));
        assert!(!dated(Some("a")).differs_from(&dated(Some("a"))));
        assert!(!dated(Some("a")).differs_from(&LoginStamp::default()));
        assert!(!LoginStamp::default().differs_from(&dated(Some("a"))));
    }

    #[test]
    fn a_config_folder_of_its_own_has_its_own_files_and_keychain_item() {
        let env = [("CLAUDE_CONFIG_DIR".to_owned(), "/work/claude".to_owned())];
        assert_eq!(files_of("claude", &env), [PathBuf::from("/work/claude/.credentials.json")]);
        assert_eq!(claude_item(None), "Claude Code-credentials");
        // `printf /work/claude | shasum -a 256`
        assert_eq!(claude_item(Some("/work/claude".into())), "Claude Code-credentials-f458baa8");
        let env = [("GEMINI_CLI_HOME".to_owned(), "/work".to_owned())];
        assert_eq!(files_of("gemini", &env)[0], PathBuf::from("/work/.gemini/oauth_creds.json"));
    }
}
