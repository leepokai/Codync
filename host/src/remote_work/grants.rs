//! What this computer lets bots of the user's other computers do on it: one grant per bot (or every bot of a computer,
//! `*`), off unless the user sets it here ([the grant](../../../docs/features/remote-computers.md#the-grant)). Kept in kv
//! `remote_grants`; the computer is named by its network key, so a computer renamed, or another that takes its old
//! name, never inherits a grant. A computer that leaves the network loses its grants ([`prune`]).

use crate::LockExt;
use crate::hub::Hub;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

const KV: &str = "remote_grants";
/// Folders one grant may name.
pub const MAX_FOLDERS: usize = 32;
/// Every bot of the computer.
pub const ANY_BOT: &str = "*";

/// One computer's bot's grant here.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Grant {
    /// The network (this computer's id for it) the computer is a member of.
    pub network: String,
    /// The computer's network key.
    pub computer_id: String,
    /// Its name when the grant was set, for showing.
    pub computer: String,
    /// The bot's address name there, or `*` for every one of its bots.
    pub bot: String,
    /// Read, write and search files inside `folders`.
    pub files: bool,
    /// Run commands with a granted folder as the working directory; implies `files`.
    pub shell: bool,
    /// See and control this computer's screen; separate from files and shell.
    pub screen: bool,
    /// Whether `shell`'s commands run in this computer's sandbox: on unless the user turned it off here (always on
    /// without shell). Grants saved before the switch read as on.
    #[serde(default)]
    pub sandbox: Sandbox,
    /// Canonical folders on this computer the file and shell tools stay in.
    #[serde(default)]
    pub folders: Vec<String>,
    /// The worktrees made here for the bot's threads (`worktrees::covered`), in `folders` too: inside Codync's data
    /// folder, yet the bot's to use. Worked out for each call, never saved.
    #[serde(skip)]
    pub made: Vec<String>,
    /// The [`generation`] its computer's grants had when it was read: a job started under it runs only while it holds.
    #[serde(skip)]
    pub generation: u64,
    /// When it was last set (ms).
    #[serde(default)]
    pub at: i64,
}

/// Whether a grant's commands run in this computer's sandbox (`sandbox::remote_shell`). Off is the user's choice
/// here, never a bot's: asking for it from another computer waits for Allow ([`super::requests`]).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Sandbox {
    #[default]
    On,
    Off,
}

impl Sandbox {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
        }
    }
}

impl Grant {
    /// Whether its commands run without the sandbox, by the user's choice: shell on, the sandbox turned off.
    pub fn unsandboxed(&self) -> bool {
        self.shell && self.sandbox == Sandbox::Off
    }

    /// Grants nothing: kept as no grant at all.
    pub fn is_empty(&self) -> bool {
        !self.files && !self.shell && !self.screen
    }

    fn is_for(&self, computer_id: &str, bot: &str) -> bool {
        self.computer_id == computer_id && self.bot == bot
    }
}

/// One change to the grants at a time.
static CHANGING: Mutex<()> = Mutex::new(());

/// How many times each computer's grants changed since the host started, raised before the jobs a change stops are
/// looked over.
static GENERATIONS: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Mutex::default);

/// How many times the grants of computer `computer_id` changed since the host started.
pub fn generation(computer_id: &str) -> u64 {
    GENERATIONS.locked().get(computer_id).copied().unwrap_or(0)
}

fn changed(computer_id: &str) {
    *GENERATIONS.locked().entry(computer_id.to_owned()).or_default() += 1;
}

/// Every grant here; none while the saved ones can't be read (no bot gets more than the user set).
pub fn all(hub: &Hub) -> Vec<Grant> {
    saved(hub).unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the grants");
        Vec::new()
    })
}

/// The saved grants, or why they can't be read: a change never writes over grants it couldn't read.
fn saved(hub: &Hub) -> Result<Vec<Grant>> {
    let Some(text) = hub.store.kv_read(KV).context("couldn't read the saved grants")? else { return Ok(Vec::new()) };
    serde_json::from_str(&text).context("the saved grants don't read")
}

/// The grant `bot` of computer `computer_id` works under: its own, else its computer's `*`.
pub fn of(hub: &Hub, computer_id: &str, bot: &str) -> Option<Grant> {
    let grants = all(hub);
    let own = grants.iter().find(|g| g.is_for(computer_id, bot));
    own.or_else(|| grants.iter().find(|g| g.is_for(computer_id, ANY_BOT))).cloned()
}

/// What changed, for analytics and the activity list.
pub struct Changed {
    pub before: Option<Grant>,
    pub after: Option<Grant>,
}

/// Sets one bot's grant (`grant.is_empty()` revokes it), its folders checked and made canonical. A grant with shell
/// also has files.
pub fn set(hub: &Hub, mut grant: Grant) -> Result<Changed> {
    if grant.network.is_empty() || grant.computer_id.is_empty() || grant.bot.is_empty() {
        bail!("a grant names a network, a computer and a bot");
    }
    grant.files |= grant.shell;
    // The sandbox's switch belongs to shell: without it, the next shell starts sandboxed again.
    if !grant.shell {
        grant.sandbox = Sandbox::On;
    }
    grant.folders = if grant.files { folders(&grant.folders)? } else { Vec::new() };
    if grant.files && grant.folders.is_empty() {
        bail!("files and shell need at least one folder on this computer");
    }
    grant.at = crate::store::now_ms();
    let grant_key = grant.computer_id.clone();
    let _one = CHANGING.locked();
    let mut grants = saved(hub)?;
    let before = grants.iter().position(|g| g.is_for(&grant.computer_id, &grant.bot)).map(|i| grants.remove(i));
    let after = (!grant.is_empty()).then_some(grant);
    grants.extend(after.clone());
    hub.store.kv_set_json(KV, &grants).context("couldn't save the grants")?;
    changed(&grant_key);
    Ok(Changed { before, after })
}

/// Turns the sandbox of `bot` of computer `computer_id` back on, leaving the rest of its grant as it is now: read and
/// written under the same lock as [`set`], so a change made meanwhile (a grant lowered or revoked) is never undone, and
/// its folders kept as saved (one deleted since doesn't hold it up). Under the computer's `*` grant the bot gets its
/// own copy with the sandbox on. `None` when its commands already run sandboxed, or it has no grant.
pub fn sandbox_back_on(hub: &Hub, computer_id: &str, bot: &str) -> Result<Option<Changed>> {
    let _one = CHANGING.locked();
    let mut grants = saved(hub)?;
    let own = grants.iter().position(|g| g.is_for(computer_id, bot));
    let Some(now) = own.map(|i| &grants[i]).or_else(|| grants.iter().find(|g| g.is_for(computer_id, ANY_BOT))) else {
        return Ok(None);
    };
    if !now.unsandboxed() {
        return Ok(None);
    }
    let after = Grant { bot: bot.to_owned(), sandbox: Sandbox::On, at: crate::store::now_ms(), ..now.clone() };
    let before = own.map(|i| grants.remove(i));
    grants.push(after.clone());
    hub.store.kv_set_json(KV, &grants).context("couldn't save the grants")?;
    changed(computer_id);
    Ok(Some(Changed { before, after: Some(after) }))
}

/// Drops the grants of network `network`'s computers that are no longer in it (`members`: the keys of its computers
/// now), or all of them when `members` is `None` (this computer left it). Grants of other networks stay: one still
/// starting has no members to read yet. Answers the grants that went.
pub fn prune(hub: &Hub, network: &str, members: Option<&[String]>) -> Vec<Grant> {
    let _one = CHANGING.locked();
    let grants = match saved(hub) {
        Ok(grants) => grants,
        Err(error) => {
            tracing::warn!(error = format!("{error:#}"), "couldn't drop the grants of computers that left");
            return Vec::new();
        }
    };
    let (kept, gone): (Vec<Grant>, Vec<Grant>) = grants
        .into_iter()
        .partition(|g| g.network != network || members.is_some_and(|keys| keys.contains(&g.computer_id)));
    if !gone.is_empty()
        && let Err(error) = hub.store.kv_set_json(KV, &kept)
    {
        tracing::warn!(error = format!("{error:#}"), "couldn't drop the grants of computers that left");
        return Vec::new();
    }
    for grant in &gone {
        changed(&grant.computer_id);
    }
    gone
}

/// `folders` as canonical paths of folders that exist here, each once.
fn folders(given: &[String]) -> Result<Vec<String>> {
    if given.len() > MAX_FOLDERS {
        bail!("a grant names at most {MAX_FOLDERS} folders");
    }
    let mut out: Vec<String> = Vec::new();
    for folder in given {
        let path = canonical_folder(Path::new(folder.trim()))?;
        let text = path.to_string_lossy().into_owned();
        if !out.contains(&text) {
            out.push(text);
        }
    }
    Ok(out)
}

fn canonical_folder(path: &Path) -> Result<PathBuf> {
    if !path.is_absolute() {
        bail!("{} isn't a full path", path.display());
    }
    let canonical = dunce::canonicalize(path).with_context(|| format!("no folder {} here", path.display()))?;
    if !canonical.is_dir() {
        bail!("{} isn't a folder", path.display());
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grant(computer: &str, bot: &str) -> Grant {
        Grant {
            network: "home".into(),
            computer_id: computer.into(),
            computer: "laptop".into(),
            bot: bot.into(),
            files: true,
            folders: vec![std::env::temp_dir().to_string_lossy().into_owned()],
            ..Grant::default()
        }
    }

    #[test]
    fn a_grant_is_per_bot_falls_back_to_its_computers_and_goes_when_emptied() {
        let hub = crate::chat::calls::context::tests::hub();
        let any = set(&hub, grant("k1", ANY_BOT)).expect("set");
        assert!(any.before.is_none() && any.after.is_some());
        let mut lead = grant("k1", "lead");
        lead.shell = true;
        lead.files = false;
        let set_lead = set(&hub, lead).expect("set").after.expect("kept");
        assert!(set_lead.files, "shell implies files");
        assert!(of(&hub, "k1", "lead").expect("its own").shell);
        assert!(!of(&hub, "k1", "coder").expect("the computer's").shell);
        assert!(of(&hub, "k2", "lead").is_none(), "another computer's key, whatever its name");

        let revoked = set(&hub, Grant { files: false, shell: false, ..grant("k1", "lead") }).expect("revoked");
        assert!(revoked.before.is_some() && revoked.after.is_none());
        assert!(!of(&hub, "k1", "lead").expect("back to the computer's").shell);
    }

    #[test]
    fn the_sandbox_is_on_unless_turned_off_and_comes_back_without_shell() {
        let hub = crate::chat::calls::context::tests::hub();
        let shell = Grant { shell: true, ..grant("k1", "lead") };
        assert_eq!(set(&hub, shell.clone()).expect("set").after.expect("kept").sandbox, Sandbox::On, "on by default");
        let off = set(&hub, Grant { sandbox: Sandbox::Off, ..shell }).expect("set").after.expect("kept");
        assert!(off.unsandboxed());
        let files_only = Grant { sandbox: Sandbox::Off, ..grant("k1", "lead") };
        assert_eq!(
            set(&hub, files_only).expect("set").after.expect("kept").sandbox,
            Sandbox::On,
            "no shell, no switch"
        );
    }

    #[test]
    fn the_sandbox_back_on_changes_only_the_switch_of_the_grant_saved_now() {
        let hub = crate::chat::calls::context::tests::hub();
        let bare = Grant { shell: true, screen: true, sandbox: Sandbox::Off, ..grant("k1", "lead") };
        set(&hub, bare.clone()).expect("set");
        // Lowered here after the request read it: the screen taken away stays away.
        set(&hub, Grant { screen: false, ..bare.clone() }).expect("lowered");
        let on = sandbox_back_on(&hub, "k1", "lead").expect("saved").expect("changed").after.expect("kept");
        assert_eq!((on.sandbox, on.screen, on.shell), (Sandbox::On, false, true));
        assert!(sandbox_back_on(&hub, "k1", "lead").expect("saved").is_none(), "already on");
        // Revoked meanwhile: nothing comes back.
        set(&hub, Grant { files: false, shell: false, screen: false, ..bare.clone() }).expect("revoked");
        assert!(sandbox_back_on(&hub, "k1", "lead").expect("saved").is_none());
        assert!(of(&hub, "k1", "lead").is_none());
        // Under the computer's grant the bot gets its own, the others keep theirs.
        set(&hub, Grant { bot: ANY_BOT.into(), ..bare }).expect("set");
        let own = sandbox_back_on(&hub, "k1", "lead").expect("saved").expect("changed");
        assert!(own.before.is_none());
        assert_eq!(of(&hub, "k1", "lead").expect("its own").sandbox, Sandbox::On);
        assert_eq!(of(&hub, "k1", "coder").expect("the computer's").sandbox, Sandbox::Off);
    }

    #[test]
    fn grants_saved_before_the_switch_read_with_the_sandbox_on() {
        let hub = crate::chat::calls::context::tests::hub();
        let old = r#"[{"network":"home","computerId":"k1","computer":"laptop","bot":"lead","files":true,"shell":true,
            "screen":false,"folders":["/tmp"],"at":1}]"#;
        hub.store.kv_set(KV, old).expect("saved");
        let read = of(&hub, "k1", "lead").expect("read");
        assert_eq!(read.sandbox, Sandbox::On);
        assert!(!read.unsandboxed());
    }

    #[test]
    fn folders_must_exist_and_are_kept_canonical() {
        let hub = crate::chat::calls::context::tests::hub();
        let missing = Grant { folders: vec!["/no/such/folder/here".into()], ..grant("k1", "lead") };
        assert!(set(&hub, missing).is_err());
        assert!(set(&hub, Grant { folders: vec!["relative".into()], ..grant("k1", "lead") }).is_err());
        assert!(set(&hub, Grant { folders: Vec::new(), ..grant("k1", "lead") }).is_err(), "files needs a folder");
        let screen_only = Grant { files: false, screen: true, folders: Vec::new(), ..grant("k1", "lead") };
        assert!(set(&hub, screen_only).is_ok(), "the screen needs no folder");
        let temp = dunce::canonicalize(std::env::temp_dir()).expect("temp");
        let twice = vec![temp.to_string_lossy().into_owned(), format!("{}/.", temp.display())];
        let kept = set(&hub, Grant { folders: twice, ..grant("k1", "lead") }).expect("set").after.expect("kept");
        assert_eq!(kept.folders, [temp.to_string_lossy().into_owned()]);
    }

    #[test]
    fn grants_saved_unreadable_are_never_written_over() {
        let hub = crate::chat::calls::context::tests::hub();
        hub.store.kv_set(KV, "[{\"network\": 1}]").expect("saved");
        assert!(set(&hub, grant("k1", "lead")).is_err(), "a change refuses what it can't read");
        assert_eq!(prune(&hub, "home", None), []);
        assert_eq!(hub.store.kv_get(KV).as_deref(), Some("[{\"network\": 1}]"), "what was saved stays");
        assert!(of(&hub, "k1", "lead").is_none(), "and grants nothing meanwhile");
    }

    #[test]
    fn a_computer_that_left_its_network_loses_its_grants() {
        let hub = crate::chat::calls::context::tests::hub();
        set(&hub, grant("k1", "lead")).expect("set");
        set(&hub, grant("k2", "lead")).expect("set");
        set(&hub, Grant { network: "work".into(), ..grant("k3", "lead") }).expect("set");
        let gone = prune(&hub, "home", Some(&["k2".into()]));
        assert_eq!(gone.iter().map(|g| g.computer_id.as_str()).collect::<Vec<_>>(), ["k1"]);
        assert!(of(&hub, "k1", "lead").is_none() && of(&hub, "k2", "lead").is_some());
        assert!(of(&hub, "k3", "lead").is_some(), "another network's grants stay, also while it starts");
        let left = prune(&hub, "home", None);
        assert_eq!(left.len(), 1, "leaving a network drops its grants");
        assert!(of(&hub, "k3", "lead").is_some());
    }
}
