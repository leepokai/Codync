//! Once, before any bot starts: Antigravity bots saved in Codync's former Bypass permissions (Auto, with the host
//! approving every request) now mean Turbo, the official `agy acp --dangerously-skip-permissions`, under the same id
//! ([`BYPASS`](codync_agent::modes::BYPASS)). Where Turbo can't run (a custom command, or a login the official CLI can't serve), the bot moves to
//! Antigravity's own default mode instead, with a notice in its chat: Codync never answers its requests any more.

use crate::analytics::{self, Event};
use crate::hub::Hub;
use crate::store::{BotConfig, EntryKind, Lane};
use serde_json::{Map, json};
use std::sync::Arc;

/// Set once the bots were moved, so this runs on one start only.
const DONE: &str = "migrated.bypassToTurbo";

/// Antigravity's own default mode, which asks before it edits or runs anything.
const DEFAULT: &str = "default";

/// Why a bot's Turbo can't run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blocked {
    /// It runs its own command: the flag is only added to the official CLI.
    OwnCommand,
    /// The official `agy` CLI is missing or can't serve its login (registry build only).
    Cli,
}

impl Blocked {
    fn notice(self) -> &'static str {
        match self {
            Self::OwnCommand => {
                "Bypass permissions for Antigravity is gone: Codync no longer approves Antigravity's requests for it. \
                 Its replacement, Turbo (agy's own --dangerously-skip-permissions), doesn't run with a custom command, \
                 so this bot now works in Antigravity's Default mode and asks before it acts. You can pick another \
                 mode under Permissions."
            }
            Self::Cli => {
                "Bypass permissions for Antigravity is gone: Codync no longer approves Antigravity's requests for it. \
                 Its replacement, Turbo (agy's own --dangerously-skip-permissions), needs the official agy CLI signed \
                 in to this bot's login, so this bot now works in Antigravity's Default mode and asks before it acts. \
                 Install or sign in to agy, then pick Turbo under Permissions."
            }
        }
    }
}

/// What became of one saved bot.
#[derive(Debug, Default, PartialEq, Eq)]
struct Moved {
    turbo: usize,
    default: usize,
}

/// Moves the saved bots, once. Errors are logged: a bot left in Bypass fails its turns with Turbo's own message.
pub async fn run(hub: &Arc<Hub>) {
    if hub.store.kv_get(DONE).is_some() {
        return;
    }
    let task = hub.clone();
    let moved = tokio::task::spawn_blocking(move || {
        let store = &task.store;
        migrate(&task, |login| crate::agent::bot::antigravity_cli_usable(store, login))
    })
    .await;
    match moved {
        Ok(Ok(moved)) => {
            if let Err(e) = hub.store.kv_set(DONE, "1") {
                tracing::warn!(error = format!("{e:#}"), "couldn't record the Bypass to Turbo move");
            }
            if moved != Moved::default() {
                tracing::info!(turbo = moved.turbo, default = moved.default, "moved Antigravity Bypass bots");
                let mut p = Map::new();
                p.insert("turbo".into(), moved.turbo.into());
                p.insert("default".into(), moved.default.into());
                analytics::capture(hub, Event::BypassMigrated, p);
            }
        }
        Ok(Err(e)) => tracing::warn!(error = format!("{e:#}"), "couldn't move Antigravity Bypass bots"),
        Err(e) => tracing::warn!(error = format!("{e:#}"), "couldn't move Antigravity Bypass bots"),
    }
}

/// Moves every saved bot and thread bot whose Antigravity runs in [`BYPASS`](codync_agent::modes::BYPASS) (its own
/// mode, or its threads' on Antigravity): kept where `usable` says the official CLI serves its login, else to
/// [`DEFAULT`] with a notice. The approvals threads were started with move the same way: a thread takes its mode from
/// them (`chat::work::align_threads`, right after), so leaving them would bring the old mode back.
fn migrate(hub: &Hub, usable: impl Fn(Option<&str>) -> bool) -> anyhow::Result<Moved> {
    let mut moved = Moved::default();
    let rows = hub.store.bots()?.into_iter().chain(hub.store.thread_bots()?);
    for row in rows.filter(|row| !row.deleted && !row.config.is_group()) {
        let mut cfg = row.config;
        if !cfg.is_thread() {
            crate::chat::work::rewrite_approvals(hub, &cfg, |on, mode| {
                let blocked = is_bypass(&on.backend, mode.as_deref())
                    && turbo_blocked(on.command.as_deref(), on.login_profile.as_deref(), &usable).is_some();
                if blocked {
                    *mode = Some(DEFAULT.into());
                }
                blocked
            })?;
        }
        let mut blocked = None;
        if is_bypass(&cfg.backend, cfg.mode.as_deref()) {
            match turbo_blocked(cfg.command.as_deref(), cfg.login_profile.as_deref(), &usable) {
                None => moved.turbo += 1,
                Some(why) => {
                    cfg.mode = Some(DEFAULT.into());
                    blocked = Some(why);
                }
            }
        }
        let (backend, command, login) = match &cfg.thread_agent {
            Some(step) => (step.backend.clone(), step.command.clone(), step.login_profile.clone()),
            None => (cfg.backend.clone(), cfg.command.clone(), cfg.login_profile.clone()),
        };
        if is_bypass(&backend, cfg.thread_mode.as_deref()) {
            match turbo_blocked(command.as_deref(), login.as_deref(), &usable) {
                None => moved.turbo += 1,
                Some(why) => {
                    cfg.thread_mode = Some(DEFAULT.into());
                    blocked = blocked.or(Some(why));
                }
            }
        }
        if let Some(why) = blocked {
            moved.default += 1;
            hub.store.save_bot(&cfg)?;
            notify(hub, &cfg, why);
        }
    }
    Ok(moved)
}

fn is_bypass(backend: &str, mode: Option<&str>) -> bool {
    backend == codync_agent::turbo::BACKEND && mode == Some(codync_agent::modes::BYPASS)
}

fn turbo_blocked(command: Option<&str>, login: Option<&str>, usable: impl Fn(Option<&str>) -> bool) -> Option<Blocked> {
    if command.is_some_and(|c| !c.trim().is_empty()) {
        Some(Blocked::OwnCommand)
    } else if usable(login) {
        None
    } else {
        Some(Blocked::Cli)
    }
}

fn notify(hub: &Hub, cfg: &BotConfig, why: Blocked) {
    let lane = Lane::main(&cfg.id);
    hub.add_entry(&lane, EntryKind::Notice, hub.store.max_turn(&cfg.id), &json!({"text": why.notice()}));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::hub;
    use codync_agent::modes::BYPASS;

    fn bot(id: &str, extra: &serde_json::Value) -> BotConfig {
        let mut v = json!({"id": id, "name": id, "backend": "antigravity", "cwd": "/nowhere"});
        v.as_object_mut().expect("object").extend(extra.as_object().cloned().unwrap_or_default());
        serde_json::from_value(v).expect("a bot")
    }

    fn notices(hub: &Hub, id: &str) -> Vec<String> {
        hub.store
            .last_of_kind(&Lane::main(id), EntryKind::Notice, 0)
            .map(|e| e.data["text"].as_str().unwrap_or_default().to_owned())
            .into_iter()
            .collect()
    }

    #[test]
    fn bypass_bots_become_turbo_where_the_official_cli_serves_them_else_default_with_a_notice() {
        let hub = hub();
        for cfg in [
            bot("served", &json!({"mode": BYPASS})),
            bot("unserved", &json!({"mode": BYPASS, "loginProfile": "registry-only"})),
            bot("own-command", &json!({"mode": BYPASS, "command": "agy acp"})),
            bot("threads", &json!({"mode": "auto", "threadMode": BYPASS, "loginProfile": "registry-only"})),
            bot("claude", &json!({"backend": "claude", "mode": BYPASS})),
            bot("auto", &json!({"mode": "auto"})),
        ] {
            hub.store.save_bot(&cfg).expect("saved");
        }
        let usable = |login: Option<&str>| login != Some("registry-only");
        let moved = migrate(&hub, usable).expect("moved");
        assert_eq!(moved, Moved { turbo: 1, default: 3 });

        let mode = |id: &str| hub.store.bot(id).unwrap().unwrap().config;
        assert_eq!(mode("served").mode.as_deref(), Some(BYPASS), "Turbo, under the same id");
        assert_eq!(notices(&hub, "served"), Vec::<String>::new());
        assert_eq!(mode("unserved").mode.as_deref(), Some(DEFAULT));
        assert_eq!(notices(&hub, "unserved"), [Blocked::Cli.notice()]);
        assert_eq!(mode("own-command").mode.as_deref(), Some(DEFAULT));
        assert_eq!(notices(&hub, "own-command"), [Blocked::OwnCommand.notice()]);
        let threads = mode("threads");
        assert_eq!((threads.mode.as_deref(), threads.thread_mode.as_deref()), (Some("auto"), Some(DEFAULT)));
        assert_eq!(notices(&hub, "threads"), [Blocked::Cli.notice()]);
        assert_eq!(mode("claude").mode.as_deref(), Some(BYPASS), "Claude's own bypass mode is never touched");
        assert_eq!(notices(&hub, "claude"), Vec::<String>::new());
        assert_eq!(mode("auto").mode.as_deref(), Some("auto"));
    }

    #[test]
    fn a_threads_own_approval_moves_with_it_so_aligning_the_threads_keeps_the_move() {
        let hub = hub();
        let owner = bot("owner", &json!({"mode": "auto", "loginProfile": "registry-only"}));
        hub.store.save_bot(&owner).expect("saved");
        let thread = bot("thread-m", &json!({"mode": BYPASS, "loginProfile": "registry-only", "threadOf": "owner"}));
        hub.store.save_bot(&thread).expect("saved");
        let tasks = json!([{"id": "m", "title": "m", "brief": "x", "status": "working", "order": 1, "createdAt": 1,
            "startedAt": 1, "thread": "thread-m", "setup": {"approval": {"mode": BYPASS}}}]);
        hub.store.kv_set("work.owner", &tasks.to_string()).expect("saved");
        migrate(&hub, |login| login != Some("registry-only")).expect("moved");
        let saved: serde_json::Value =
            serde_json::from_str(&hub.store.kv_get("work.owner").expect("box")).expect("json");
        assert_eq!(saved[0]["setup"]["approval"]["mode"], DEFAULT, "the approval it was started with moved too");
        assert_eq!(hub.store.bot("thread-m").unwrap().unwrap().config.mode.as_deref(), Some(DEFAULT));
        assert_eq!(notices(&hub, "thread-m"), [Blocked::Cli.notice()]);
    }

    #[tokio::test]
    async fn it_runs_once() {
        let hub = hub();
        hub.store.kv_set(DONE, "1").expect("set");
        hub.store.save_bot(&bot("unserved", &json!({"mode": BYPASS, "command": "agy acp"}))).expect("saved");
        run(&hub).await;
        assert_eq!(hub.store.bot("unserved").unwrap().unwrap().config.mode.as_deref(), Some(BYPASS));
    }
}
