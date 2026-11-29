//! Creating, changing and deleting bots.

use super::{Hub, patch, projects, sections, validate};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::store::BotConfig;
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::sync::Arc;

/// Merge `before` back into `current` for every field the failed call actually changed—including dependent fields
/// that `patch::patched` or `settle_config` derived—but leave any field a later writer has changed alone.
fn rollback_config(before: &BotConfig, applied: &BotConfig, current: &BotConfig) -> Result<Option<BotConfig>> {
    let before_value = serde_json::to_value(before)?;
    let applied_value = serde_json::to_value(applied)?;
    let current_value = serde_json::to_value(current)?;
    let mut merged = current_value.clone();
    let mut any = false;
    // Include removed optional fields too: they are absent from `applied` after serialization.
    let keys: std::collections::BTreeSet<_> =
        [&before_value, &applied_value].into_iter().filter_map(Value::as_object).flat_map(|map| map.keys()).collect();
    for key in keys {
        if matches!(key.as_str(), "id" | "createdAt" | "createdBy" | "lead")
            || before_value[key] == applied_value[key]
            || current_value[key] != applied_value[key]
        {
            continue; // unchanged by this call, or a later writer now owns the field
        }
        // A dependent field follows a concurrently changed parent, not the failed patch's old parent.
        if (key == "autoName" && current_value["name"] != applied_value["name"])
            || (key == "modelOptions"
                && (current_value["model"] != applied_value["model"]
                    || current_value["backend"] != applied_value["backend"]))
        {
            continue;
        }
        let mut candidate = merged.clone();
        candidate[key] = before_value[key].clone();
        let candidate: BotConfig = serde_json::from_value(candidate)?;
        // For example, don't re-hide a bot made lead during the upload. Only that conflicting rollback is
        // skipped; unrelated safe fields still revert. No settling or workspace preparation is needed here.
        if validate(&candidate).is_ok() {
            merged = serde_json::to_value(candidate)?;
            any = true;
        }
    }
    let restored: BotConfig = serde_json::from_value(merged)?;
    validate(&restored)?;
    Ok(any.then_some(restored))
}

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

    pub fn create_bot(self: &Arc<Self>, mut cfg: BotConfig) -> Result<Value> {
        cfg.id = uuid::Uuid::new_v4().to_string();
        cfg.created_at = crate::store::now_ms();
        cfg.position = self.new_bot_position()?;
        // No name yet (Grok Bot's flow): it gets one after its first few conversations.
        cfg.auto_name = !cfg.is_group() && cfg.name.trim().is_empty();
        if cfg.auto_name {
            crate::chat::naming::PLACEHOLDER.clone_into(&mut cfg.name);
        }
        if cfg.is_group() {
            cfg.members = crate::chat::group::valid_members(&self.store, &cfg.id, &cfg.members)?;
            // The same bots again: open the group they already share (Grok Bot's rule).
            if let Some(existing) = crate::chat::group::with_members(&self.store, &cfg.members)? {
                return Ok(self.bot_value(&existing).unwrap_or(Value::Null));
            }
        }
        {
            let _g = self.emit_lock.locked();
            self.settle_config(&mut cfg, None)?;
            self.store.save_bot(&cfg)?;
        }
        projects::changed(self, &[], &cfg.projects);
        crate::network::publish(self);
        if !cfg.is_group() {
            self.spawn_bot(cfg.clone());
            crate::market::agent_sign_in::ask_before_first_message(self, &cfg);
        }
        self.emit_bot(&cfg.id);
        crate::usage::bots_changed(self);
        Ok(self.bot_value(&cfg.id).unwrap_or(Value::Null))
    }

    /// Reverses every field this call actually changed (including dependent fields such as `modelOptions`
    /// cleared by a new `model` or `autoName` cleared by a rename), but only where the stored value still equals
    /// what this call applied. A later writer keeps its value. Returns the restored config when anything was
    /// rolled back.
    pub(crate) fn restore_bot_fields(
        &self,
        id: &str,
        before: &BotConfig,
        applied: &BotConfig,
    ) -> Result<Option<BotConfig>> {
        let (previous, restored) = {
            let _g = self.emit_lock.locked();
            let row = self.store.bot(id)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
            let Some(restored) = rollback_config(before, applied, &row.config)? else { return Ok(None) };
            self.store.save_bot(&restored)?;
            (row.config, restored)
        };
        projects::changed(self, &previous.projects, &restored.projects);
        crate::network::publish(self);
        if !restored.is_group() {
            if crate::chat::memory::shared(&previous) != crate::chat::memory::shared(&restored) {
                crate::chat::memory::changed(self, Some(id));
            }
            if previous.fallbacks != restored.fallbacks
                || previous.thread_agent != restored.thread_agent
                || previous.thread_fallbacks != restored.thread_fallbacks
            {
                crate::chat::work::fallbacks_changed(self, &restored);
            }
            self.send_cmd(id, Cmd::Reconfigure(Box::new(restored.clone())))?;
        }
        self.emit_bot(id);
        crate::usage::bots_changed(self);
        Ok(Some(restored))
    }

    pub fn update_bot(&self, patch: &Value) -> Result<Value> {
        let (_, applied) = self.update_bot_snapshot(patch)?;
        Ok(self.bot_value(&applied.id).unwrap_or(Value::Null))
    }

    /// Captures the exact before/applied pair under the same lock as the write. Re-reading the store after
    /// `update_bot` returns could accidentally capture a concurrent writer's config as this call's own.
    pub(crate) fn update_bot_snapshot(&self, patch: &Value) -> Result<(BotConfig, BotConfig)> {
        let id = patch["id"].as_str().ok_or_else(|| anyhow!("id required"))?.to_owned();
        // Read, merge and save under one lock: a section rename in between would otherwise be written back.
        let (before, cfg) = {
            let _g = self.emit_lock.locked();
            let row = self.store.bot(&id)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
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
        crate::network::publish(self);
        if !cfg.is_group() {
            if crate::chat::memory::shared(&cfg) != crate::chat::memory::shared(&before) {
                crate::chat::memory::changed(self, Some(&id));
            }
            if cfg.fallbacks != before.fallbacks
                || cfg.thread_agent != before.thread_agent
                || cfg.thread_fallbacks != before.thread_fallbacks
            {
                crate::chat::work::fallbacks_changed(self, &cfg);
            }
            self.send_cmd(&id, Cmd::Reconfigure(Box::new(cfg.clone())))?;
        }
        self.emit_bot(&id);
        crate::usage::bots_changed(self);
        Ok((before, cfg))
    }

    pub fn delete_bot(&self, id: &str) -> Result<()> {
        // Its threads go first: they are the bot's own work. Its box goes below.
        for thread in crate::chat::work::of(&self.store, id) {
            self.delete_bot(&thread.id)?;
        }
        self.routines.disable_bot(&self.store, id)?;
        crate::workflows::clear_bot(self, id);
        self.team.end_turn(id);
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
        crate::network::publish(self);
        // Its shared files, artifacts and the files sent to it (a thread's, a group's) are unreachable once it is deleted.
        let folders =
            [crate::chat::files::root(id), crate::chat::artifacts::root(id), crate::chat::uploads::data_root(id)];
        let bot = id.to_owned();
        tokio::task::spawn_blocking(move || {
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
