//! Creating, changing and deleting bots.

use super::{Hub, patch, projects, sections, validate};
use crate::LockExt;
use crate::agent::bot::Cmd;
use crate::store::BotConfig;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::sync::Arc;

/// Who changes a bot: a client saving its bot form, or the host itself (a chat's agent pick, a bot's own tools).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Form,
    Host,
}

impl Hub {
    /// Whether `id` (a bot, or one of its threads) is paused: it answers nothing and spends nothing until it is
    /// resumed. A thread stands for its bot's pause.
    pub fn paused(&self, id: &str) -> bool {
        let owner = if crate::store::is_side_id(id) {
            self.store.bot(id).ok().flatten().filter(|b| !b.deleted).and_then(|b| b.config.thread_of)
        } else {
            Some(id.to_owned())
        };
        owner.is_some_and(|owner| {
            self.store.bot(&owner).ok().flatten().filter(|b| !b.deleted).is_some_and(|b| b.config.paused)
        })
    }

    /// Makes `cfg` ready to save over `before` (none: a new bot). Called under `emit_lock`, with the save: its login
    /// profile can't be removed in between (`login_profiles::remove`).
    fn settle_config(&self, cfg: &mut BotConfig, before: Option<&BotConfig>) -> Result<()> {
        // ponytail: validated under the lock, so a workspace folder on a hung network share (its `is_dir`)
        // stalls every bot's events until it answers. Upgrade: build and validate outside the lock from a
        // snapshot, then save under it only if the stored config is unchanged (compare the serialized configs,
        // not rev), else retry.
        self.check_config(cfg, before)?;
        crate::agent::workspace::prepare(cfg)
    }

    /// What `settle_config` holds a change to before it prepares the workspace: the checks a save refuses on, with
    /// nothing written and no folder made. A dry run calls this outside the lock.
    fn check_config(&self, cfg: &mut BotConfig, before: Option<&BotConfig>) -> Result<()> {
        crate::agent::login_profiles::settle(&self.store, cfg)?;
        crate::agent::fallback::tidy(cfg);
        // A model picked for an agent the computer no longer has: nothing in the apps could clear it.
        cfg.dream_models.retain(|agent, _| codync_agent::backends::is_known(agent));
        cfg.section = sections::normalize_section(cfg.section.as_deref())?;
        projects::settle(cfg, before)?;
        validate(cfg)
    }

    /// The config `patch` would save over its bot, checked the way `update_bot` checks it, without saving, emitting
    /// or preparing a workspace folder (`validateOnly` and `dryRun`).
    pub(crate) fn preview_update(&self, patch: &Value) -> Result<BotConfig> {
        let id = patch["id"].as_str().ok_or_else(|| anyhow!("id required"))?.to_owned();
        let row = self.store.bot(&id)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
        let mut cfg = patch::patched(&row.config, patch)?;
        if cfg.is_group() {
            cfg.members = crate::chat::group::valid_members(&self.store, &cfg.id, &cfg.members)?;
        }
        // Only the host makes the box of threads without a bot (`chat::work::plain`).
        cfg.plain = row.config.plain;
        self.check_config(&mut cfg, Some(&row.config))?;
        // A dry run doesn't make the folder `workspace::prepare` would: it only refuses an id that can't become one.
        if !cfg.is_group() && cfg.cwd.is_empty() {
            uuid::Uuid::parse_str(&cfg.id).context("invalid bot workspace id")?;
        }
        Ok(cfg)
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
        // A paused creation is one pause transaction: the flag is saved and admission closes before the transition
        // ends, so a resume that runs meanwhile cannot unblock a bot this save then re-blocks, leaving the stored
        // flag and the gate disagreeing. Taken before the save, like `update_bot`, and released before `start_actor`,
        // which calls `spawn_bot` and that takes the transition itself.
        let transition = (!cfg.is_group() && cfg.paused).then(|| self.pause.transition());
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
            // Created paused: the gate has to be closed before the actor can take a message, as `start` does for a
            // bot paused before a restart. Otherwise a message to it is queued rather than refused, and runs (and
            // spends) after the resume although it arrived during the pause.
            if cfg.paused {
                self.pause.block(&cfg.id);
            }
            drop(transition);
            self.start_actor(&cfg.id)?;
            crate::market::agent_sign_in::ask_before_first_message(self, &cfg);
        }
        self.emit_bot(&cfg.id);
        crate::usage::bots_changed(self);
        Ok(self.bot_value(&cfg.id).unwrap_or(Value::Null))
    }

    pub fn update_bot(self: &Arc<Self>, patch: &Value) -> Result<Value> {
        self.update_bot_if(patch, |_| Ok(()))
    }

    /// Applies `patch` from a client's bot form (`updateBot`): the one save that can carry an old copy of the bot, so
    /// the one whose putting an agent straight back is reported (`agent_flip`).
    pub fn save_bot_form(self: &Arc<Self>, patch: &Value) -> Result<Value> {
        self.apply_bot_patch(patch, |_| Ok(()), Source::Form)
    }

    /// Applies `patch` like [`Self::update_bot`], but runs `check` on the live row inside the same `emit_lock` as
    /// the write: a caller that waited on an approval card can refuse a stale edit without another read-then-write
    /// window.
    pub fn update_bot_if(
        self: &Arc<Self>,
        patch: &Value,
        check: impl FnOnce(&crate::store::BotRow) -> Result<()>,
    ) -> Result<Value> {
        self.apply_bot_patch(patch, check, Source::Host)
    }

    fn apply_bot_patch(
        self: &Arc<Self>,
        patch: &Value,
        check: impl FnOnce(&crate::store::BotRow) -> Result<()>,
        source: Source,
    ) -> Result<Value> {
        let id = patch["id"].as_str().ok_or_else(|| anyhow!("id required"))?.to_owned();
        // A pause and a resume are transactions: the older one finishes every effect before the newer one starts.
        let transition = self.pause.transition();
        // `paused` and kind change only in this function, which already holds the transition, so the wait is
        // decided from the stored row. The merge happens after the wait and is what gets saved.
        let pausing = {
            let row = self.store.bot(&id)?.filter(|b| !b.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
            // A group has no actor and no admission of its own: its members take the work, so a flag on it would be
            // saved and honoured by nothing. Refuse it rather than half-pause a room.
            if row.config.is_group() && patch.get("paused").is_some() {
                bail!("a group can't be paused: pause its members instead");
            }
            let asks_for_pause = patch.get("paused").and_then(Value::as_bool) == Some(true);
            !row.config.is_group() && !row.config.paused && asks_for_pause
        };
        // Drain admitted writes before taking the event lock. Keep admission closed through the checked save.
        let pending_pause = pausing.then(|| self.pause.prepare_pause(&id));
        // The pause has closed admission and has not saved yet: a message that arrives here is not one that
        // arrived at a paused bot, and a refused save must leave it free to run (`Pause::settled`).
        if pending_pause.is_some() {
            crate::agent::bot::race_gate::hold_blocking("after_prepare_pause");
        }
        // Read, check, merge and save under one lock: a section rename in between would otherwise be written back.
        let (before, cfg, reverted) = {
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
            if let Some(pause) = pending_pause {
                pause.commit();
            }
            // Noted in save order, under the save's lock; every change is noted, a form's revert alone reported.
            let flipped = cfg.backend != row.config.backend
                && super::agent_flip::reverted(&id, &row.config.backend, &cfg.backend);
            (row.config, cfg, flipped && source == Source::Form)
        };
        if cfg.backend != before.backend {
            tracing::info!(bot = %id, from = %before.backend, to = %cfg.backend, "a bot's agent changed");
        }
        projects::changed(self, &before.projects, &cfg.projects);
        if reverted {
            let properties = serde_json::Map::from_iter([("agent".to_owned(), cfg.backend.clone().into())]);
            crate::analytics::capture(self, crate::analytics::Event::BotAgentReverted, properties);
        }
        if cfg.name != before.name && !cfg.is_group() {
            crate::chat::team::conversation::renamed(self, &id);
        }
        crate::agent::project_settings::offer(self, Some(&before), &cfg);
        // A bot taken out of a group loses its group chat there.
        for gone in before.members.iter().filter(|m| !cfg.members.contains(m)) {
            crate::chat::group::chats::forget(self, &id, gone);
        }
        if !cfg.is_group() {
            let pause_changed = before.paused != cfg.paused;
            if pause_changed && !cfg.paused {
                // Resume starts nothing from the pause: runs and due schedules that lived through it are discarded
                // before admission opens. Routine work is held by the same transition while this runs.
                if let Err(error) = self.routines.resume_after_pause(&self.store, &id) {
                    tracing::error!(
                        bot = %id, error = format!("{error:#}"),
                        "couldn't settle a resumed bot's routine runs"
                    );
                }
                self.pause.unblock(&id);
            }
            if pause_changed && cfg.paused {
                // A pause reaches every worker, not only the bot's own actor: an active routine run (boxed or
                // delivered by a webhook) is cancelled, and a request still waiting in the box is answered now.
                if let Err(error) = self.routines.cancel_for_pause(&self.store, &id) {
                    tracing::error!(
                        bot = %id, error = format!("{error:#}"),
                        "couldn't cancel a paused bot's routine runs"
                    );
                }
                crate::chat::work::paused(self, &id);
            }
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
            // The successful save has published the generation these notices carry.
            let pause_epoch = self.pause.epoch(&id);
            if pause_changed {
                // The flag reaches no actor in a config snapshot (`Cmd::Reconfigure`), only on the notice below: a
                // snapshot built before this pause, or during it and delivered after the resume, cannot move it. So
                // the bot's own actor is told here, as each live thread that reads its owner's pause (`Actor::paused`)
                // is, so a running turn stops now too. The group chats count as well: a member's in-flight group turn
                // is a turn of its group chat there, outside the box (`work::pause_targets`).
                for thread in crate::chat::work::pause_targets(&self.store, &id) {
                    if self.has_actor(&thread.id)
                        && let Err(error) = self.send_cmd(&thread.id, Cmd::Paused { paused: cfg.paused, pause_epoch })
                    {
                        tracing::warn!(
                            thread = %thread.id, error = format!("{error:#}"),
                            "couldn't give a thread its bot's pause"
                        );
                    }
                }
            }
            let paused = cfg.paused;
            // An actor already running takes the snapshot, then the pause notice, while this transition is still
            // held. A live bot with none is started only after the guard drops: `spawn_bot` takes that lock itself.
            if self.has_actor(&id) {
                self.send_cmd(&id, Cmd::Reconfigure(Box::new(cfg.clone())))?;
                if pause_changed {
                    self.send_cmd(&id, Cmd::Paused { paused, pause_epoch })?;
                }
            } else {
                drop(transition);
                self.reconfigure(&id, cfg.clone())?;
                if pause_changed && self.has_actor(&id) {
                    self.send_cmd(&id, Cmd::Paused { paused, pause_epoch })?;
                }
            }
        }
        // The access switch answers the Assistants page, so it is applied here, after the pause's own effects (the
        // saved flag, the cancelled runs, the notices): `paused` is already saved by now, and this can fail (the
        // table's 400-rule cap). The pause's effects must not be skipped by that failure, or a bot would read paused
        // while its turns kept answering and spending.
        //
        // It is applied BEFORE the bot goes out because `reachableByAssistants` is read from this table
        // (`hub::sync::bot_value`): a bot emitted first carries the switch's old value to every other client, which
        // shows it reachable when it is not (or the reverse) until something else bumps its rev. The switch's error is
        // still returned last, so a failed switch neither skips the pause nor keeps the paused bot from going out.
        let switched = patch["reachableByAssistants"]
            .as_bool()
            .map(|open| crate::access::set_open_to_cloud(&self.store, &id, open));
        if switched.as_ref().is_some_and(Result::is_ok) {
            crate::access::api::applied(self);
        }
        // Once every step that can fail is done, so a card is never cancelled with its messages left unsent, and after
        // the actor has its new agent, so they don't go to the one the bot left.
        let held = crate::market::agent_sign_in::agent_changed(self, &before, &cfg);
        if let Err(error) = crate::market::agent_sign_in::send_again(self, held.iter().map(String::as_str)) {
            tracing::warn!(bot = %id, error = format!("{error:#}"), "couldn't send held messages again");
        }
        self.emit_bot(&id);
        crate::usage::bots_changed(self);
        // `access::api::applied` published the network with the new rules; every other case still publishes this save.
        if !switched.as_ref().is_some_and(Result::is_ok) {
            crate::network::publish(self);
        }
        if let Some(switched) = switched {
            switched?;
        }
        Ok(self.bot_value(&id).unwrap_or(Value::Null))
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
    ///
    /// The pause transition is taken **before** `actors`, never the other way round. `update_bot` holds that
    /// transition for its whole save and reaches `actors` through a member taken out of a group
    /// (`chat::group::chats::forget` → `delete_bot`); an actor started here used to hold `actors` and then wait for the
    /// transition, so the two waited on each other and froze every later bot update and routine delivery until the
    /// host restarted. Held together with `actors`, the startup pair and the registration have no pause in between.
    /// No caller holds the transition when it reaches this: `create_bot` drops it first, and `update_bot` drops it
    /// before `reconfigure`.
    fn start_actor(self: &Arc<Self>, id: &str) -> Result<bool> {
        let _transition = self.pause.transition();
        let _actors = self.actors.locked();
        if self.is_stopping() {
            return Ok(false);
        }
        let Some(row) = self.store.bot(id)?.filter(|row| !row.deleted) else { return Ok(false) };
        if self.has_actor(id) {
            self.send_cmd(id, Cmd::Reconfigure(Box::new(row.config)))?;
            return Ok(false);
        }
        // What `spawn_bot` reads under this same transition, taken here so `actors` is not held while waiting for it.
        let startup = crate::agent::bot::startup_pair(self, &row.config);
        self.spawn_bot_with(row.config, startup);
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
        self.ceilings.forget(id);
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
    use crate::hub::Hub;
    use crate::remote::identity::Identity;
    use crate::store::{BotConfig, Store};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// A pause waits out an admitted prompt write with `emit_lock` released, then reads and saves.
    /// Two properties: the rename during that wait does not sit on the pause's lock, and the save
    /// keeps the renamed section.
    #[test]
    fn a_section_rename_during_a_pause_wait_is_not_written_back() {
        let dir = std::env::temp_dir().join(format!("codync-pause-rename-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let cwd = dir.join("work");
        std::fs::create_dir_all(&cwd).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "pause-rename".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "b", "backend": "claude", "cwd": cwd, "section": "Old",
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();

        let admitted = hub.pause.admit_prompt("b", hub.pause.epoch("b")).expect("the prompt is admitted");
        let pausing = hub.clone();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let handle = runtime.handle().clone();
        let saved = std::thread::spawn(move || {
            let _enter = handle.enter();
            pausing.update_bot(&json!({"id": "b", "paused": true}))
        });
        let started = Instant::now();
        while !hub.pause.blocked("b") {
            assert!(started.elapsed() < Duration::from_secs(2), "the pause never closed admission");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Time only the rename, and only while the pause is still inside block(). The lock is free
        // during that wait, so the rename returns at once. If the pause held emit_lock across the
        // wait, this would sit until the admitted write was dropped.
        let renaming = hub.clone();
        let (finished, waited) = mpsc::channel();
        let rename_thread = std::thread::spawn(move || {
            let rename_started = Instant::now();
            let result = renaming.rename_section("Old", Some("Kept"));
            let _ = finished.send((rename_started.elapsed(), result));
        });
        let rename_finished = waited.recv_timeout(Duration::from_secs(1));
        assert!(!saved.is_finished(), "the pause finished before the rename, so the timing says nothing");
        drop(admitted);
        let _ = rename_thread.join();
        let (rename_wait, renamed) = rename_finished.expect("the rename waited on the pause's emit_lock");
        renamed.expect("the section rename");
        assert!(rename_wait < Duration::from_secs(1), "the rename waited on the pause's emit_lock ({rename_wait:?})");
        let saved = saved.join().expect("the pause thread panicked");
        saved.expect("a live bot with no actor is started");
        assert!(hub.has_actor("b"), "the missing actor was started");
        hub.stop_actor("b");
        drop(runtime);
        let row = hub.store.bot("b").unwrap().unwrap();
        assert!(row.config.paused, "the pause was saved");
        assert_eq!(
            row.config.section.as_deref(),
            Some("Kept"),
            "the rename during the pause wait was written back over"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pause's effects must land even when another field of the same `updateBot` fails after the row is saved.
    /// The access switch can fail (the table's 400-rule cap) and it is written after the row, so the pause still
    /// has to reach the bot's work: a bot that reads paused while a request it had not started sits waiting in its
    /// box, unanswered, is exactly what the pause exists to prevent.
    #[tokio::test]
    async fn a_pause_whose_access_switch_fails_still_cancels_the_queued_run() {
        let dir = std::env::temp_dir().join(format!("codync-pause-access-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("work")).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "pause-access".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "b", "backend": "claude", "cwd": dir.join("work"),
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();
        let saved = hub
            .routines
            .save(
                &hub,
                "b",
                &json!({
                    "name": "Check", "instruction": "check",
                    "triggers": [{"type": "interval", "seconds": 60}], "enabled": true,
                }),
            )
            .unwrap();
        let routine = saved["routine"]["id"].as_str().unwrap().to_owned();
        let run = hub.routines.enqueue(&hub.store, "b", &routine, Value::Null, None, false).unwrap();
        let run = run["run"]["id"].as_str().unwrap().to_owned();
        // Fill the table to its cap so the switch's extra row is refused.
        let full: Vec<crate::access::Row> = (0..400)
            .map(|i| crate::access::Row::new(format!("bot:b{i}"), "other", crate::access::Level::Deny))
            .collect();
        crate::access::change(&hub.store, |rows| {
            *rows = full;
            Ok(())
        })
        .unwrap();

        let failed = hub.update_bot(&json!({"id": "b", "paused": true, "reachableByAssistants": false}));
        assert!(failed.is_err(), "the access switch reports the refusal");
        let row = hub.store.bot("b").unwrap().unwrap();
        assert!(row.config.paused, "the pause was saved");
        let runs = hub.routines.list("b");
        let cancelled = runs["runs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"].as_str() == Some(run.as_str()) && r["status"] != "pending");
        assert!(cancelled, "the pause cancelled the queued run although the access switch failed after the save");
        hub.stop_actor("b");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The bot's `reachableByAssistants` is read from the access table (`hub::sync::bot_value`), so the switch has to
    /// be applied before the bot goes out: an `emit_bot` first hands every other client the switch's old value, and
    /// that client shows the bot as reachable when it is not (or the reverse) until something else bumps its rev.
    #[tokio::test]
    async fn a_reachability_change_reaches_clients_in_the_bot_it_emits() {
        let dir = std::env::temp_dir().join(format!("codync-reachability-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("work")).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "reachability".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "b", "backend": "claude", "cwd": dir.join("work"),
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();
        assert!(crate::access::open_to_cloud(&crate::access::load(&hub.store), &cfg), "open to start");
        let mut events = hub.events.subscribe();

        hub.update_bot(&json!({"id": "b", "reachableByAssistants": false})).unwrap();

        // The first bot event a client sees is the one it keeps: it must carry the switch's new value.
        let bot = std::iter::from_fn(|| events.try_recv().ok())
            .find(|e| e["type"] == "bot" && e["bot"]["id"] == "b")
            .expect("the change goes out as a bot event");
        assert_eq!(
            bot["bot"]["reachableByAssistants"],
            json!(false),
            "another client hears the switch it was told about, not the one before it: {bot}"
        );
        assert!(!crate::access::open_to_cloud(&crate::access::load(&hub.store), &cfg), "and the table has it too");
        hub.stop_actor("b");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A pause is saved in the bot's config, but the gate that refuses messages is in memory: at start it has to be
    /// closed again, or a message that arrives after a restart is queued and answered on resume instead of refused.
    #[tokio::test]
    async fn a_pause_saved_before_the_restart_is_closed_again_at_start() {
        let dir = std::env::temp_dir().join(format!("codync-pause-start-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("work")).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let hub = Hub::new(store, "pause-start".into(), Identity::load_or_create(&dir).unwrap(), "test".into(), 0);
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "b", "name": "b", "backend": "claude", "cwd": dir.join("work"), "paused": true,
        }))
        .unwrap();
        hub.store.save_bot(&cfg).unwrap();
        assert!(!hub.pause.blocked("b"), "a fresh host has not blocked anything yet");

        hub.start().unwrap();

        assert!(hub.pause.blocked("b"), "a message that arrives after the restart is refused, not queued");
        assert_eq!(hub.pause.epoch("b"), 1, "the start is the one pause generation this bot is on");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A started hub with fixture bots `ids`, in a folder of its own.
    fn started(ids: &[&str]) -> (Arc<Hub>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("codync-actors-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let store = Store::open(&dir.join("t.db")).expect("store");
        for id in ids {
            store.save_bot(&fixture(id, &dir)).expect("save bot");
        }
        let identity = Identity::load_or_create(&dir).expect("identity");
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

    #[tokio::test]
    async fn only_a_form_save_putting_the_agent_back_is_reported() {
        let dir = std::env::temp_dir().join(format!("codync-flip-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let store = Store::open(&dir.join("t.db")).expect("store");
        let (picked, form) = (uuid::Uuid::new_v4().to_string(), uuid::Uuid::new_v4().to_string());
        for id in [&picked, &form] {
            store.save_bot(&fixture(id, &dir)).expect("save bot");
        }
        let identity = Identity::load_or_create(&dir).expect("identity");
        // Not started: the analytics queue stays here to be read.
        let hub = Hub::new(store, "test".into(), identity, "test".into(), 0);
        let set = |id: &str, agent: &str| json!({"id": id, "backend": agent});

        // A chat's agent pick switched back and forth is the user's own choice.
        hub.update_bot(&set(&picked, "custom")).expect("picked");
        hub.update_bot(&set(&picked, "fixture")).expect("picked back");
        // A form opened before the host's change writes the old agent back.
        hub.update_bot(&set(&form, "custom")).expect("changed");
        hub.save_bot_form(&set(&form, "fixture")).expect("stale form saved");

        let sent = crate::analytics::tests::drained(&hub);
        let reverted: Vec<_> = sent.iter().filter(|e| e["event"] == "bot_agent_reverted").collect();
        assert_eq!(reverted.len(), 1, "only the form's revert counts");
        assert_eq!(reverted[0]["properties"]["agent"], "fixture");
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

    /// A dry run refuses what the save refuses: `check_config` runs `validate`, which turns down a group's pause, so a
    /// manager's `validateOnly` does not report a save the save itself would turn down.
    #[tokio::test]
    async fn a_dry_run_refuses_a_groups_pause_as_the_save_does() {
        let member = uuid::Uuid::new_v4().to_string();
        let (hub, dir) = started(&[&member]);
        let group: BotConfig = serde_json::from_value(json!({
            "id": "g1", "name": "Crew", "kind": "group", "members": [member],
        }))
        .expect("group config");
        hub.store.save_bot(&group).expect("save");
        let error = hub.preview_update(&json!({"id": "g1", "paused": true})).expect_err("refused");
        assert!(format!("{error}").contains("a group can't be paused"), "{error}");
        // The same group previews a change that names no pause.
        hub.preview_update(&json!({"id": "g1", "name": "Crew Two"})).expect("a name alone is fine");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A start waits for a pause transaction without holding `actors`. `update_bot` holds that transition and reaches
    /// `actors` through a member taken out of a group (`chats::forget` → `delete_bot`), so an actor started under
    /// `actors` waits for it in the opposite order and the two freeze every later bot update and routine delivery
    /// until the host restarts. Take `actors` first in `start_actor` and this test fails after two seconds: the
    /// waiting start keeps `actors` held.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_actor_start_waits_for_a_pause_without_holding_the_actors_lock() {
        let (hub, dir) = started(&[]);
        // A live row with no actor, as a save that found none finds it.
        hub.store.save_bot(&fixture("later", &dir)).expect("save a row with no actor");
        // A pause transaction runs on another thread, as `update_bot` holds it for its whole save.
        let (held_tx, held) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let pausing = {
            let hub = hub.clone();
            std::thread::spawn(move || {
                let _transition = hub.pause.transition();
                held_tx.send(()).expect("the test waits for it");
                let _ = released.recv();
            })
        };
        held.recv_timeout(Duration::from_secs(5)).expect("the transition is held");
        let starting = {
            let hub = hub.clone();
            tokio::task::spawn_blocking(move || hub.start_actor("later"))
        };
        // Long enough for the start to be inside `start_actor`, waiting for the transition.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if hub.actors.try_lock().is_ok() {
                break;
            }
            assert!(Instant::now() < deadline, "an actor start held `actors` while it waited for the pause transition");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        release.send(()).expect("the pause ends");
        starting.await.expect("the start task ran").expect("the actor started");
        pausing.join().expect("the pause thread ended");
        assert!(hub.has_actor("later"), "the actor is registered");
        hub.stop_actor("later");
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
