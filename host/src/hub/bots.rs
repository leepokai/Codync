//! Creating, changing and deleting bots.

use super::{Hub, patch, projects, sections, validate};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::store::BotConfig;
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::sync::Arc;

impl Hub {
    /// Makes `cfg` ready to save over `before` (none: a new bot). Called under `emit_lock`, with the save: its login
    /// profile can't be removed in between (`login_profiles::remove`).
    fn settle_config(&self, cfg: &mut BotConfig, before: Option<&BotConfig>) -> Result<()> {
        crate::agent::login_profiles::settle(&self.store, cfg)?;
        crate::agent::fallback::tidy(cfg);
        cfg.section = sections::normalize_section(cfg.section.as_deref())?;
        projects::settle(cfg, before)?;
        // ponytail: validated under the lock, so a workspace folder on a hung network share (its `is_dir`)
        // stalls every bot's events until it answers. Upgrade: build and validate outside the lock from a
        // snapshot, then save under it only if the stored config is unchanged (compare the serialized configs,
        // not rev), else retry.
        validate(cfg)?;
        crate::agent::workspace::prepare(cfg)
    }

    pub fn create_bot(self: &Arc<Self>, cfg: BotConfig) -> Result<Value> {
        self.create_bot_if(cfg, |_, _| Ok(()))
    }

    /// Creates `cfg` like [`Self::create_bot`], but runs `check` inside the same `emit_lock` as the save,
    /// handing it the config and the **original** member list: a caller that waited on an approval card can
    /// refuse a member deleted meanwhile without a read-then-write gap (`chat::manage::groups`). Group member
    /// normalization and the "open the existing group" lookup happen after that check, under the same lock,
    /// so neither can turn a vanished member into a shorter group.
    pub fn create_bot_if(
        self: &Arc<Self>,
        mut cfg: BotConfig,
        check: impl FnOnce(&BotConfig, &[String]) -> Result<()>,
    ) -> Result<Value> {
        cfg.id = uuid::Uuid::new_v4().to_string();
        cfg.created_at = crate::store::now_ms();
        cfg.position = self.new_bot_position()?;
        // No name yet (Grok Bot's flow): it gets one after its first few conversations.
        cfg.auto_name = !cfg.is_group() && cfg.name.trim().is_empty();
        if cfg.auto_name {
            crate::chat::naming::PLACEHOLDER.clone_into(&mut cfg.name);
        }
        let requested_members = cfg.members.clone();
        {
            let _g = self.emit_lock.locked();
            self.settle_config(&mut cfg, None)?;
            check(&cfg, &requested_members)?;
            if cfg.is_group() {
                cfg.members = crate::chat::group::valid_members(&self.store, &cfg.id, &cfg.members)?;
                // The same bots again: open the group they already share (Grok Bot's rule).
                if let Some(existing) = crate::chat::group::with_members(&self.store, &cfg.members)? {
                    return Ok(self.bot_value(&existing).unwrap_or(Value::Null));
                }
            }
            self.store.save_bot(&cfg)?;
        }
        projects::changed(self, &[], &cfg.projects);
        crate::agent::project_settings::offer(self, None, &cfg);
        if !cfg.reachable_by_assistants && !cfg.plain && !cfg.is_thread() {
            crate::access::set_open_to_cloud(&self.store, &cfg.id, false)?;
            crate::access::api::applied(self);
        } else {
            crate::network::publish(self);
        }
        if !cfg.is_group() {
            self.spawn_bot(cfg.clone());
            crate::market::agent_sign_in::ask_before_first_message(self, &cfg);
        }
        self.emit_bot(&cfg.id);
        crate::usage::bots_changed(self);
        Ok(self.bot_value(&cfg.id).unwrap_or(Value::Null))
    }

    pub fn update_bot(&self, patch: &Value) -> Result<Value> {
        self.update_bot_if(patch, |_| Ok(()))
    }

    /// Applies `patch` like [`Self::update_bot`], but runs `check` on the live row inside the same `emit_lock` as
    /// the write: a caller that waited on an approval card can refuse a stale edit without another read-then-write
    /// window, whether it changes a bot or a group.
    pub fn update_bot_if(
        &self,
        patch: &Value,
        check: impl FnOnce(&crate::store::BotRow) -> Result<()>,
    ) -> Result<Value> {
        let id = patch["id"].as_str().ok_or_else(|| anyhow!("id required"))?.to_owned();
        // Read, check, merge and save under one lock: a section rename or group edit in between would otherwise be
        // written back over.
        let (before, cfg) = {
            let _g = self.emit_lock.locked();
            let row = self.store.bot(&id)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
            check(&row)?;
            let mut cfg = patch::patched(&row.config, patch)?;
            if cfg.is_group() {
                cfg.members = crate::chat::group::valid_members(&self.store, &cfg.id, &cfg.members)?;
            }
            // Only the host makes the box of threads without a bot (`chat::work::plain`).
            cfg.plain = row.config.plain;
            self.settle_config(&mut cfg, Some(&row.config))?;
            crate::agent::own_memory::settle(&mut cfg, &row.config, patch);
            self.store.save_bot(&cfg)?;
            (row.config, cfg)
        };
        projects::changed(self, &before.projects, &cfg.projects);
        crate::agent::project_settings::offer(self, Some(&before), &cfg);
        if let Some(open) = patch["reachableByAssistants"].as_bool() {
            crate::access::set_open_to_cloud(&self.store, &id, open)?;
            crate::access::api::applied(self);
        } else {
            crate::network::publish(self);
        }
        // A bot taken out of a group loses its reply thread there.
        for gone in before.members.iter().filter(|m| !cfg.members.contains(m)) {
            crate::chat::group::thread::forget(self, &id, gone);
        }
        if !cfg.is_group() {
            if crate::chat::memory::shared(&cfg) != crate::chat::memory::shared(&before) {
                crate::chat::memory::changed(self, Some(&id));
            }
            if cfg.fallbacks != before.fallbacks
                || cfg.thread_agent != before.thread_agent
                || cfg.thread_fallbacks != before.thread_fallbacks
                || cfg.computer != before.computer
                || cfg.manage_team != before.manage_team
                || cfg.permission != before.permission
                || cfg.mode != before.mode
                || cfg.backend != before.backend
            {
                crate::chat::work::bot_changed(self, &cfg);
            }
            crate::chat::group::thread::follow(self, &cfg);
            self.send_cmd(&id, Cmd::Reconfigure(Box::new(cfg)))?;
        }
        self.emit_bot(&id);
        crate::usage::bots_changed(self);
        Ok(self.bot_value(&id).unwrap_or(Value::Null))
    }

    pub fn delete_bot(&self, id: &str) -> Result<()> {
        // Its threads go first: they are the bot's own work. Its box goes below. A group's members lose their reply
        // threads there; a member's go as it leaves its groups (`leave_groups`).
        for thread in crate::chat::work::of(&self.store, id) {
            self.delete_bot(&thread.id)?;
        }
        let row = self.store.bot(id)?;
        if let Some(group) = row.as_ref().filter(|row| row.config.is_group()) {
            for member in &group.config.members {
                crate::chat::group::thread::forget(self, id, member);
            }
        }
        // What its project's agent settings made outside its data: its links, and Codex's trust in its folder.
        let project_settings = row.map(|row| crate::agent::project_settings::forget(self, &row.config));
        self.routines.disable_bot(&self.store, id)?;
        crate::workflows::clear_bot(self, id);
        let had_rows =
            !crate::store::is_thread_id(id) && crate::access::forget(&self.store, crate::access::Kind::Cloud, id)?;
        self.end_turn(id);
        self.ceilings.set(id, codync_network::Access::Allow);
        crate::chat::group::stop(self, id);
        let _ = self.send_cmd(id, Cmd::Shutdown);
        self.bots.locked().remove(id);
        self.runtime.locked().remove(id);
        self.dev_servers.forget_bot(&self.store, id);
        {
            let _g = self.emit_lock.locked();
            let rev = self.store.delete_bot(id)?;
            // No client ever listed a thread bot, so none hears it go.
            if !crate::store::is_thread_id(id) {
                let deleted = json!({"type": "bot", "rev": rev, "bot": {"id": id, "deleted": true, "rev": rev}});
                let _ = self.events.send(deleted);
            }
        }
        crate::chat::work::forget(self, id);
        if had_rows {
            crate::access::api::applied(self);
        } else {
            crate::network::publish(self);
        }
        // Its shared files, artifacts and the files sent to it (a thread's, a group's) are unreachable once it is deleted.
        let folders =
            [crate::chat::files::root(id), crate::chat::artifacts::root(id), crate::chat::uploads::data_root(id)];
        let bot = id.to_owned();
        tokio::task::spawn_blocking(move || {
            if let Some(forget) = project_settings {
                forget();
            }
            crate::chat::memory::files::remove_bot(&bot);
            for folder in folders {
                if let Err(error) = std::fs::remove_dir_all(&folder)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!(error = %error, "couldn't remove a deleted bot's shared files or artifacts");
                }
            }
        });
        crate::usage::bots_changed(self);
        self.leave_groups(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::remote::identity::Identity;
    use crate::store::Store;
    use anyhow::bail;

    /// A check that refuses under the save lock leaves no bot behind: the caller saw a card, not a half create.
    #[test]
    fn a_create_whose_check_refuses_saves_nothing() {
        let dir = std::env::temp_dir().join(format!("codync-create-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "create-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let member: BotConfig = serde_json::from_value(json!({
            "id": "a", "name": "Alice", "backend": "claude", "cwd": "/tmp",
        }))
        .unwrap();
        hub.store.save_bot(&member).unwrap();
        let crew: BotConfig = serde_json::from_value(json!({
            "id": "", "name": "Crew", "kind": "group", "members": ["a"],
        }))
        .unwrap();

        let error = hub
            .create_bot_if(crew.clone(), |_, _| {
                Err(anyhow!("a member of the group was removed while your card was up"))
            })
            .unwrap_err();
        assert!(error.to_string().contains("was removed"), "{error}");
        assert!(hub.store.bots().unwrap().iter().all(|r| r.config.name != "Crew"), "nothing was saved");
        assert!(hub.create_bot(crew).is_ok(), "and the same create without that check still works");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A delete landing in the lock window is visible against the original roster, not the normalized
    /// one `valid_members` would have already shortened before the check ran.
    #[test]
    fn a_member_deleted_in_the_create_lock_is_seen_in_the_original_roster() {
        let dir = std::env::temp_dir().join(format!("codync-create-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "create-test".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        for id in ["a", "b"] {
            let member: BotConfig = serde_json::from_value(json!({
                "id": id, "name": id, "backend": "claude", "cwd": "/tmp",
            }))
            .unwrap();
            hub.store.save_bot(&member).unwrap();
        }
        let crew: BotConfig = serde_json::from_value(json!({
            "id": "", "name": "Crew", "kind": "group", "members": ["a", "b"],
        }))
        .unwrap();
        let checking = hub.clone();
        let error = hub
            .create_bot_if(crew.clone(), move |_, requested| {
                assert_eq!(requested, &["a".to_owned(), "b".to_owned()], "the check gets the original roster");
                checking.store.delete_bot("b")?;
                let kept = crate::chat::group::valid_members(&checking.store, "", requested)?;
                if kept.len() != requested.len() {
                    bail!("a member of the group was removed while your card was up");
                }
                Ok(())
            })
            .unwrap_err();
        assert!(error.to_string().contains("was removed"), "{error}");
        assert!(hub.store.bots().unwrap().iter().all(|r| r.config.name != "Crew"), "nothing was saved");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
