//! The account's cloud assistants' mailboxes on this computer (docs/features/cloud-assistants.md#mailboxes): each one a
//! session-like record of kind `cloud`, keyed `cloud:<clientId>`, under its account address (`chatgpt` for
//! `chatgpt@cloud`), with its letters in the same mail as sessions'. Kept while the account lists the assistant;
//! never offered to a network, listed as a session or forgotten for being unseen.

use super::{Session, Sessions, Tier, load, load_mail, save, save_mail};
use crate::LockExt;
use crate::store::{Store, now_ms};
use anyhow::Result;
use codync_network::AgentKind;

/// Unread letters to a cloud assistant go after this long.
const CLOUD_KEPT_FOR_MS: i64 = 30 * super::DAY_MS;

/// How many letters from sessions to cloud assistants are remembered for the assistants' answers.
const ASKED_KEPT: usize = 256;

/// How long unread letters to a mailbox of `kind` are kept: a cloud assistant's 30 days, a session's while it lasts.
pub(super) fn kept_for(kind: AgentKind) -> Option<i64> {
    (kind == AgentKind::Cloud).then_some(CLOUD_KEPT_FOR_MS)
}

/// The mailbox key of the assistant app `client` (its OAuth client).
pub fn cloud_key(client: &str) -> String {
    format!("cloud:{client}")
}

impl Sessions {
    /// The mailbox of `client`, made or brought up to date with its account `address` and `label`.
    pub fn keep_cloud(&self, store: &Store, client: &str, address: &str, label: &str) -> Result<Session> {
        let _one = self.lock.locked();
        let mut all = load(store);
        let key = cloud_key(client);
        let title = Some(label.to_owned());
        if let Some(known) = all.get(&key)
            && known.address == address
            && known.title == title
        {
            return Ok(known.clone());
        }
        let seen = all.get(&key).map_or_else(now_ms, |s| s.seen);
        let session = Session {
            key: key.clone(),
            kind: AgentKind::Cloud,
            address: address.to_owned(),
            cwd: String::new(),
            title,
            busy: None,
            temporary: false,
            named: None,
            seen,
            // Nothing can wake it: it reads its mail when the user next talks to it.
            tier: Tier::Pull,
            announced: None,
            running: None,
        };
        all.insert(key, session.clone());
        save(store, &all)?;
        Ok(session)
    }

    /// Forgets the cloud mailboxes `which` picks, with their letters and the sessions' letters they may answer; true
    /// when it forgot any.
    pub fn forget_clouds(&self, store: &Store, which: impl Fn(&Session) -> bool) -> Result<bool> {
        let _one = self.lock.locked();
        let mut all = load(store);
        let gone: Vec<String> =
            all.values().filter(|s| s.kind == AgentKind::Cloud && which(s)).map(|s| s.key.clone()).collect();
        if gone.is_empty() {
            return Ok(false);
        }
        let mut mail = load_mail(store);
        for key in &gone {
            all.remove(key);
            mail.remove(key);
        }
        save(store, &all)?;
        save_mail(store, &mail)?;
        self.cloud_asked.locked().retain(|(_, cloud, _)| !gone.contains(cloud));
        Ok(true)
    }

    /// The cloud assistant whose address is `address` (`chatgpt`, of `chatgpt@cloud`).
    pub fn cloud_by_address(&self, store: &Store, address: &str) -> Option<Session> {
        let _one = self.lock.locked();
        load(store).into_values().find(|s| s.kind == AgentKind::Cloud && s.address.eq_ignore_ascii_case(address))
    }

    /// A session here (`session`, its key) wrote `letter` to the cloud assistant `cloud`, which may answer it.
    /// ponytail: in memory, the newest `ASKED_KEPT`; a restart forgets them, and the assistant then can't answer.
    pub fn asked_cloud(&self, letter: &str, cloud: &str, session: &str) {
        let mut asked = self.cloud_asked.locked();
        asked.push_back((letter.to_owned(), cloud.to_owned(), session.to_owned()));
        if asked.len() > ASKED_KEPT {
            asked.pop_front();
        }
    }

    /// The session whose letter `letter` to the cloud assistant `cloud` was.
    pub fn cloud_asker(&self, letter: &str, cloud: &str) -> Option<String> {
        let asked = self.cloud_asked.locked();
        asked.iter().find(|(l, c, _)| l == letter && c == cloud).map(|(.., s)| s.clone())
    }

    /// The cloud assistants' mailboxes.
    pub fn clouds(&self, store: &Store) -> Vec<Session> {
        let _one = self.lock.locked();
        load(store).into_values().filter(|s| s.kind == AgentKind::Cloud).collect()
    }
}
