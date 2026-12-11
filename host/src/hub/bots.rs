//! Creating, changing and deleting bots.

use super::{Hub, patch, projects, sections, validate};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::store::BotConfig;
use anyhow::{Result, anyhow, bail};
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
        // A model picked for an agent the computer no longer has: nothing in the apps could clear it.
        cfg.dream_models.retain(|agent, _| codync_agent::backends::is_known(agent));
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
        self.create_bot_if(cfg, || Ok(()))
    }

    /// Creates `cfg` like [`Self::create_bot`], but runs `check` inside the same `emit_lock` as the save: a caller
    /// that waited on an approval card can refuse what changed meanwhile without a read-then-write gap
    /// (`chat::manage::writes`).
    pub fn create_bot_if(self: &Arc<Self>, mut cfg: BotConfig, check: impl FnOnce() -> Result<()>) -> Result<Value> {
        cfg.id = uuid::Uuid::new_v4().to_string();
        cfg.created_at = crate::store::now_ms();
        cfg.position = self.new_bot_position()?;
        // Only the host makes two bots' conversation.
        cfg.conversation = None;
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
        let closed = !cfg.reachable_by_assistants && !cfg.plain && !cfg.is_thread();
        {
            let _g = self.emit_lock.locked();
            self.settle_config(&mut cfg, None)?;
            // Codync's memory goes off only beside the harness's own, as an edit settles it (`own_memory::settle`).
            cfg.codync_memory |= !crate::agent::own_memory::kept(&cfg);
            check()?;
            // Closed to cloud assistants right before its row is saved: a refused rule (a full table) refuses the
            // bot, instead of leaving it saved live without its actor (#715).
            if closed {
                crate::access::set_open_to_cloud(&self.store, &cfg.id, false)?;
            }
            if let Err(refused) = self.store.save_bot(&cfg) {
                if closed && let Err(e) = crate::access::forget(&self.store, crate::access::Kind::Cloud, &cfg.id) {
                    tracing::warn!(bot = %cfg.id, error = format!("{e:#}"), "couldn't drop a refused bot's access row");
                }
                return Err(refused);
            }
        }
        projects::changed(self, &[], &cfg.projects);
        crate::agent::project_settings::offer(self, None, &cfg);
        if closed {
            crate::access::api::applied(self);
        } else {
            crate::network::publish(self);
        }
        if !cfg.is_group() {
            self.start_actor(&cfg.id)?;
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
        self: &Arc<Self>,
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
        crate::agent::project_settings::offer(self, Some(&previous), &restored);
        crate::network::publish(self);
        if !restored.is_group() {
            if crate::chat::memory::shared(&restored) != crate::chat::memory::shared(&previous) {
                crate::chat::memory::shared_switched(self, &restored);
            }
            if crate::chat::memory::person(&restored) != crate::chat::memory::person(&previous) {
                crate::chat::memory::person_switched(self, &restored);
            }
            if crate::chat::memory::on(&restored) != crate::chat::memory::on(&previous) {
                crate::chat::memory::codync_switched(self, &restored);
            }
            if restored.fallbacks != previous.fallbacks
                || restored.thread_agent != previous.thread_agent
                || restored.thread_fallbacks != previous.thread_fallbacks
                || restored.computer != previous.computer
                || restored.manage_team != previous.manage_team
                || restored.compaction != previous.compaction
                || restored.harness_memory != previous.harness_memory
                || restored.codync_memory != previous.codync_memory
                || restored.remember_person != previous.remember_person
                || restored.mode != previous.mode
                || restored.backend != previous.backend
            {
                crate::chat::work::bot_changed(self, &restored);
            }
            crate::chat::group::chats::follow(self, &restored);
            self.reconfigure(id, restored.clone())?;
        }
        self.emit_bot(id);
        crate::usage::bots_changed(self);
        Ok(Some(restored))
    }

    pub fn update_bot(self: &Arc<Self>, patch: &Value) -> Result<Value> {
        self.update_bot_if(patch, |_| Ok(()))
    }

    /// Applies `patch` like [`Self::update_bot`], but runs `check` on the live row inside the same `emit_lock` as
    /// the write: a caller that waited on an approval card can refuse a stale edit without another read-then-write
    /// window.
    pub fn update_bot_if(
        self: &Arc<Self>,
        patch: &Value,
        check: impl FnOnce(&crate::store::BotRow) -> Result<()>,
    ) -> Result<Value> {
        let (_, cfg) = self.update_bot_if_snapshot(patch, check)?;
        Ok(self.bot_value(&cfg.id).unwrap_or(Value::Null))
    }

    /// Captures the exact before/applied pair under the same lock as `update_bot_if`. Re-reading the store after
    /// `update_bot_if` returns could accidentally capture a concurrent writer's config as this call's own.
    pub(crate) fn update_bot_if_snapshot(
        self: &Arc<Self>,
        patch: &Value,
        check: impl FnOnce(&crate::store::BotRow) -> Result<()>,
    ) -> Result<(BotConfig, BotConfig)> {
        let id = patch["id"].as_str().ok_or_else(|| anyhow!("id required"))?.to_owned();
        // Read, check, merge and save under one lock: a section rename in between would otherwise be written back.
        let (before, cfg) = {
            let _g = self.emit_lock.locked();
            let row = self.store.bot(&id)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
            check(&row)?;
            let mut cfg = patch::patched(&row.config, patch)?;
            // A conversation is its two sides: they and its name aren't the user's to change.
            cfg.conversation.clone_from(&row.config.conversation);
            if cfg.conversation.is_some() {
                if cfg.members != row.config.members || cfg.name != row.config.name || !cfg.is_group() {
                    return Err(anyhow!("a conversation between two bots can't be renamed or have its bots changed"));
                }
            } else if cfg.is_group() {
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
        if cfg.name != before.name && !cfg.is_group() {
            crate::chat::team::conversation::renamed(self, &id);
        }
        crate::agent::project_settings::offer(self, Some(&before), &cfg);
        if let Some(open) = patch["reachableByAssistants"].as_bool() {
            crate::access::set_open_to_cloud(&self.store, &id, open)?;
            crate::access::api::applied(self);
        } else {
            crate::network::publish(self);
        }
        // A bot taken out of a group loses its group chat there.
        for gone in before.members.iter().filter(|m| !cfg.members.contains(m)) {
            crate::chat::group::chats::forget(self, &id, gone);
        }
        if !cfg.is_group() {
            if crate::chat::memory::shared(&cfg) != crate::chat::memory::shared(&before) {
                crate::chat::memory::shared_switched(self, &cfg);
            }
            if crate::chat::memory::person(&cfg) != crate::chat::memory::person(&before) {
                crate::chat::memory::person_switched(self, &cfg);
            }
            if crate::chat::memory::on(&cfg) != crate::chat::memory::on(&before) {
                crate::chat::memory::codync_switched(self, &cfg);
            }
            if cfg.fallbacks != before.fallbacks
                || cfg.thread_agent != before.thread_agent
                || cfg.thread_fallbacks != before.thread_fallbacks
                || cfg.thread_mode != before.thread_mode
                || cfg.thread_fast_mode != before.thread_fast_mode
                || cfg.thread_compaction != before.thread_compaction
                || cfg.fast_mode != before.fast_mode
                || cfg.computer != before.computer
                || cfg.manage_team != before.manage_team
                || cfg.compaction != before.compaction
                || cfg.harness_memory != before.harness_memory
                || cfg.codync_memory != before.codync_memory
                || cfg.remember_person != before.remember_person
                || cfg.mode != before.mode
                || cfg.backend != before.backend
            {
                crate::chat::work::bot_changed(self, &cfg);
            }
            crate::chat::group::chats::follow(self, &cfg);
            self.reconfigure(&id, cfg.clone())?;
        }
        self.emit_bot(&id);
        crate::usage::bots_changed(self);
        Ok((before, cfg))
    }

    /// Hands bot `id`'s actor its saved `cfg`. A bot (not a thread) found without one gets one, reported
    /// (`bot_actor_missing`): every bot gets its actor at start or creation, and only a delete takes it away.
    fn reconfigure(self: &Arc<Self>, id: &str, cfg: BotConfig) -> Result<()> {
        if self.offer_cmd(id, Cmd::Reconfigure(Box::new(cfg))).is_ok() {
            return Ok(());
        }
        if crate::store::is_side_id(id) {
            if self.has_actor(id) {
                bail!("bot stopped");
            }
            // A resting thread has no actor on purpose: its next wake reads the saved config.
            return Ok(());
        }
        if self.start_actor(id)? {
            tracing::warn!(bot = %id, "a live bot had no actor; started it");
            crate::analytics::capture(self, crate::analytics::Event::BotActorMissing, serde_json::Map::new());
        }
        Ok(())
    }

    /// Starts live bot `id`'s actor from its saved row, under `actors`, or hands a running one that row's config
    /// (another change started it meanwhile, maybe from an older save). Whether it started one: never for a deleted
    /// bot, nor once the host stops.
    fn start_actor(self: &Arc<Self>, id: &str) -> Result<bool> {
        let _actors = self.actors.locked();
        if self.is_stopping() {
            return Ok(false);
        }
        let Some(row) = self.store.bot(id)?.filter(|row| !row.deleted) else { return Ok(false) };
        if self.has_actor(id) {
            self.send_cmd(id, Cmd::Reconfigure(Box::new(row.config)))?;
            return Ok(false);
        }
        self.spawn_bot(row.config);
        Ok(true)
    }

    pub fn delete_bot(&self, id: &str) -> Result<()> {
        // Its threads go first: they are the bot's own work (a delete that then fails has lost them). Its box goes
        // below. A group's members lose their group chats there; a member's go as it leaves its groups
        // (`leave_groups`).
        for thread in crate::chat::work::of(&self.store, id) {
            self.delete_bot(&thread.id)?;
        }
        let row = self.store.bot(id)?;
        {
            // Marked deleted before its actor stops, under the lock `start_actor` starts one under: a delete that
            // fails leaves the bot live and running, and no change starts a deleted bot again.
            let _actors = self.actors.locked();
            {
                let _g = self.emit_lock.locked();
                let rev = self.store.delete_bot(id)?;
                // No client ever listed a thread bot, so none hears it go.
                if !crate::store::is_side_id(id) {
                    let deleted = json!({"type": "bot", "rev": rev, "bot": {"id": id, "deleted": true, "rev": rev}});
                    let _ = self.events.send(deleted);
                }
            }
            self.stop_actor(id);
        }
        // The rest goes only once its row is gone: a delete that fails leaves a live bot as it was, still under its
        // ceiling, running its routines and closed to cloud assistants (#715).
        self.end_turn(id);
        self.ceilings.set(id, codync_network::Access::Allow);
        crate::chat::group::stop(self, id);
        if let Some(group) = row.as_ref().filter(|row| row.config.is_group()) {
            for member in &group.config.members {
                crate::chat::group::chats::forget(self, id, member);
            }
        }
        // A group chat's member lists it in `groupChats` while it works: the member goes out without it.
        let member = row.as_ref().filter(|row| row.config.is_group_chat()).and_then(|row| row.config.thread_of.clone());
        // What its project's agent settings made outside its data: its links, and Codex's trust in its folder.
        let project_settings = row.map(|row| crate::agent::project_settings::forget(self, &row.config));
        if let Err(e) = self.routines.disable_bot(&self.store, id) {
            tracing::warn!(bot = %id, error = format!("{e:#}"), "couldn't disable a deleted bot's routines");
        }
        crate::workflows::clear_bot(self, id);
        let had_rows = !crate::store::is_side_id(id)
            && crate::access::forget(&self.store, crate::access::Kind::Cloud, id).unwrap_or_else(|e| {
                tracing::warn!(bot = %id, error = format!("{e:#}"), "couldn't drop a deleted bot's access rows");
                false
            });
        self.runtime.locked().remove(id);
        if let Some(member) = member.filter(|m| self.store.bot(m).ok().flatten().is_some_and(|row| !row.deleted)) {
            self.emit_bot(&member);
        }
        self.dev_servers.forget_bot(&self.store, id);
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
                    tracing::warn!(
                        error = format!("{error:#}"),
                        "couldn't remove a deleted bot's shared files or artifacts"
                    );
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

    /// A started hub with fixture bots `ids`, in a folder of its own.
    fn started(ids: &[&str]) -> (Arc<Hub>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-actors-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let store = crate::store::Store::open(&dir.join("t.db")).expect("store");
        for id in ids {
            store.save_bot(&fixture(id, &dir)).expect("save bot");
        }
        let identity = crate::remote::identity::Identity::load_or_create(&dir).expect("identity");
        let hub = Hub::new(store, "test".into(), identity, "test".into(), 19222);
        hub.start().expect("start");
        (hub, dir)
    }

    fn fixture(id: &str, dir: &std::path::Path) -> BotConfig {
        serde_json::from_value(json!({
            "id": id, "name": id, "backend": "fixture", "command": "true", "cwd": dir, "notify": false
        }))
        .expect("bot config")
    }

    #[tokio::test]
    async fn a_resting_thread_is_changed_without_waking_it() {
        let thread = format!("{}{}", crate::store::THREAD_PREFIX, uuid::Uuid::new_v4());
        let (hub, dir) = started(&[]);
        // Saved after the start, as a thread whose task ended rests: a live row with no actor.
        hub.store.save_bot(&fixture(&thread, &dir)).expect("save thread");
        hub.update_bot(&json!({"id": thread, "name": "renamed"})).expect("a resting thread takes the change");
        assert!(!hub.has_actor(&thread), "it rests: its next wake reads the saved config");
        assert_eq!(hub.store.bot(&thread).expect("read").expect("row").config.name, "renamed");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The store can't mark a bot deleted (a busy DB, say).
    fn refuse_deletes(dir: &std::path::Path) {
        rusqlite::Connection::open(dir.join("t.db"))
            .expect("open")
            .execute_batch(
                "CREATE TRIGGER refuse BEFORE UPDATE OF deleted ON bots BEGIN SELECT RAISE(ABORT, 'busy'); END",
            )
            .expect("trigger");
    }

    #[tokio::test]
    async fn a_delete_that_fails_leaves_the_bot_running() {
        let id = uuid::Uuid::new_v4().to_string();
        let (hub, dir) = started(&[&id]);
        refuse_deletes(&dir);
        assert!(hub.delete_bot(&id).is_err());
        assert!(hub.has_actor(&id), "a bot that stays live keeps its actor");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_deleted_bot_is_not_started_again() {
        let id = uuid::Uuid::new_v4().to_string();
        let (hub, dir) = started(&[&id]);
        hub.delete_bot(&id).expect("deleted");
        assert!(!hub.has_actor(&id));
        // What an update that saved just before the delete does next.
        assert!(!hub.start_actor(&id).expect("nothing to start"));
        assert!(!hub.has_actor(&id), "a deleted bot gets no actor again");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A bot closed to cloud assistants, in `dir`.
    fn closed_bot(dir: &std::path::Path) -> BotConfig {
        BotConfig { reachable_by_assistants: false, ..fixture("", dir) }
    }

    fn live_bots(hub: &Hub) -> Vec<String> {
        hub.store.bots().expect("bots").into_iter().filter(|row| !row.deleted).map(|row| row.config.id).collect()
    }

    /// Bot `id`'s routines that are not deleted, as `(id, enabled)`.
    fn routines(hub: &Hub, id: &str) -> Vec<(String, bool)> {
        let listed = hub.routines.list(id);
        let routines = listed["routines"].as_array().expect("routines");
        routines.iter().map(|r| (r["id"].as_str().expect("id").to_owned(), r["enabled"] == true)).collect()
    }

    /// How many workflow steps name bot `id`.
    fn steps_of(dir: &std::path::Path, id: &str) -> i64 {
        rusqlite::Connection::open(dir.join("t.db"))
            .expect("open")
            .query_row("SELECT COUNT(*) FROM workflow_nodes WHERE bot_id = ?1", [id], |r| r.get(0))
            .expect("count")
    }

    /// A closed bot `hub` creates in `dir`, with a routine and a workflow step of its own: its id and its routine's.
    fn closed_bot_at_work(hub: &Arc<Hub>, dir: &std::path::Path) -> (String, String) {
        let id = hub.create_bot(closed_bot(dir)).expect("created")["id"].as_str().expect("id").to_owned();
        let routine = json!({"name": "Check", "instruction": "x", "triggers": [{"type": "interval", "seconds": 1800}]});
        let saved = hub.routines.save(hub, &id, &routine).expect("routine");
        let script = format!(
            "export const meta = {{ name: \"W\", description: \"\" }}\nexport default async function ({{ agent, args }}) {{\n  const a = await agent(\"{id}\", args.input);\n  return \"\"\n}}\n"
        );
        hub.workflows.create(hub, "W", None, Some(&script), None, None).expect("workflow");
        assert_eq!(steps_of(dir, &id), 1);
        (id, saved["routine"]["id"].as_str().expect("routine id").to_owned())
    }

    /// Issue #715: a closed bot's cloud rule is written before its row is saved, so a refused rule (a full table)
    /// refuses the create instead of leaving a live row without an actor.
    #[tokio::test]
    async fn a_refused_cloud_rule_refuses_the_bot() {
        use crate::access::{Level, Row, change, load};
        let (hub, dir) = started(&[]);
        change(&hub.store, |rows| {
            rows.extend((0..400).map(|i| Row::new("cloud:*", format!("other-{i}"), Level::Deny)));
            Ok(())
        })
        .expect("fill the table");

        assert!(hub.create_bot(closed_bot(&dir)).is_err(), "the table is full");
        assert_eq!(live_bots(&hub), Vec::<String>::new(), "no row saved without its actor");
        assert_eq!(load(&hub.store).len(), 400, "only the filler rows");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A closed bot gets its actor and its cloud row; a create refused before its save writes no row.
    #[tokio::test]
    async fn a_closed_bot_has_its_cloud_row_only_once_it_is_saved() {
        use crate::access::{Level, Row, load};
        let (hub, dir) = started(&[]);

        assert!(hub.create_bot_if(closed_bot(&dir), || Err(anyhow!("refused"))).is_err());
        assert_eq!(live_bots(&hub), Vec::<String>::new());
        assert_eq!(load(&hub.store), vec![]);

        let id = hub.create_bot(closed_bot(&dir)).expect("created")["id"].as_str().expect("id").to_owned();
        assert!(hub.has_actor(&id));
        assert_eq!(load(&hub.store), vec![Row::new("cloud:*", id, Level::Deny)]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Issue #715: a delete that fails leaves the bot as it was: closed to cloud assistants, under its ceiling, its
    /// routine running and its workflow step assigned.
    #[tokio::test]
    async fn a_delete_that_fails_keeps_the_bot_as_it_was() {
        use crate::access::{Level, Row, load};
        let (hub, dir) = started(&[]);
        let (id, routine) = closed_bot_at_work(&hub, &dir);
        hub.ceilings.set(&id, codync_network::Access::Ask);
        refuse_deletes(&dir);

        assert!(hub.delete_bot(&id).is_err());
        assert!(hub.has_actor(&id));
        assert_eq!(load(&hub.store), vec![Row::new("cloud:*", id.clone(), Level::Deny)], "still closed to the cloud");
        assert!(hub.ceilings.holds(&id), "still under its ceiling");
        assert_eq!(routines(&hub, &id), vec![(routine, true)], "its routine still runs");
        assert_eq!(steps_of(&dir, &id), 1, "its workflow step still names it");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A delete that works takes the bot's routines, workflow steps, ceiling and cloud row with it.
    #[tokio::test]
    async fn a_deleted_bot_leaves_no_routines_steps_or_cloud_row() {
        let (hub, dir) = started(&[]);
        let (id, _) = closed_bot_at_work(&hub, &dir);
        hub.ceilings.set(&id, codync_network::Access::Ask);

        hub.delete_bot(&id).expect("deleted");
        assert_eq!(crate::access::load(&hub.store), vec![]);
        assert!(!hub.ceilings.holds(&id));
        assert_eq!(routines(&hub, &id), vec![]);
        assert_eq!(steps_of(&dir, &id), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
