//! Bot snapshots shared by full, incremental and live synchronization.

use super::Hub;
use crate::LockExt;
use crate::store::{BotConfig, BotRow, LastMessage};
use anyhow::Result;
use serde_json::{Value, json};

impl Hub {
    pub fn bot_json(&self, row: &BotRow) -> Value {
        let cfg = &row.config;
        let mut v = serde_json::to_value(cfg).expect("BotConfig is plain data and always serializes");
        // What is in effect beside what the user chose (`sandbox::wire`).
        v["sandbox"] = crate::sandbox::wire(&self.store, cfg);
        v["managedWorkspace"] = crate::agent::workspace::is_managed(cfg).into();
        // The bot editor's switch: a view of the bot's `cloud:* → <bot> deny` row.
        v["reachableByAssistants"] = crate::access::open_to_cloud(&crate::access::load(&self.store), cfg).into();
        // `worktreeMode` as the bool older apps read and send back.
        v["threadWorktrees"] = cfg.worktree_mode.as_bool().into();
        // Null where there is no switch to show.
        v["harnessMemory"] =
            (!cfg.is_group() && crate::agent::own_memory::switchable(cfg)).then_some(cfg.harness_memory).into();
        // Null where there is no switch to show: an agent without its own session messaging to close.
        v["agentMessaging"] = crate::agent::session_messaging::switchable(cfg).then_some(cfg.agent_messaging).into();
        // Null where Codync doesn't summarize the chat. The sizes it may take: none until the agent tells its window.
        let compacts = crate::agent::bot::offers_threshold(&self.store, cfg);
        v["compaction"] = if compacts { v["compaction"].take() } else { Value::Null };
        let window = compacts.then(|| crate::agent::bot::context_window(&self.store, cfg)).flatten();
        v["compactionTokens"] = json!(window.and_then(codync_mem::compaction::sizes));
        // *Compact while idle* sits beside it, and goes where it goes.
        let session = row.session_id.as_deref();
        let idle = compacts.then(|| crate::agent::idle_compaction::wire(&self.store, cfg, session));
        for (key, value) in idle.unwrap_or_else(crate::agent::idle_compaction::hidden) {
            v[key] = value;
        }
        // *Keep the cache warm*: only for agents that send pings of their own.
        (v["cacheWarming"], v["cacheWarmingFrom"]) = crate::agent::warming::wire(&self.store, cfg);
        // Where the agent compacts on its own by the user's settings, shown beside Auto ("Default · 400K").
        v["agentCompactSize"] =
            compacts.then(|| crate::agent::bot::agents_own_size(&self.store, &cfg.id)).flatten().into();
        if cfg.conversation.is_some() {
            v["conversation"] = crate::chat::team::conversation::wire(self, cfg);
        }
        if cfg.is_group() {
            // Who has a turn there now or still to come, and which of them goes last and sums up.
            let open = self.store.open_round(&cfg.id).ok().flatten();
            let answering = open.map(|round| round.answering()).unwrap_or_default().into_iter();
            v["answering"] = answering
                .filter_map(|one| {
                    let mut shown = crate::chat::team::conversation::party(&self.store, cfg, &one.side)?;
                    (shown["working"], shown["sumsUp"]) = (one.working.into(), one.sums_up.into());
                    if one.working {
                        let now = self.runtime(&crate::chat::group::chats::id(&cfg.id, &one.side));
                        shown["activity"] = now.activity.into();
                        shown["startedAt"] = now.started_at.into();
                        shown["needsYou"] = (now.status == super::BotStatus::NeedsYou).into();
                    }
                    Some(shown)
                })
                .collect();
        }
        if !cfg.is_group() {
            v["harnessMemoryShared"] = crate::agent::own_memory::shared(cfg).into();
            v["sharedMemory"] = crate::chat::memory::shared(cfg).into();
            v["codyncMemory"] = crate::chat::memory::on(cfg).into();
            // Whether the bot keeps what the user says about themselves, as its switch and its memories make it: the
            // line under "Remember things about you".
            v["rememberingPerson"] = crate::chat::memory::person(cfg).into();
            v["memoryRev"] = self.store.memory_rev().into();
            v["devServers"] = self.dev_servers.wire(&cfg.id);
            // What the bot works on away from the chat, and what waits for it.
            v["work"] = crate::chat::work::wire(self, cfg);
            // Its group chats that work now: threads too, but outside its box and its seats.
            v["groupChats"] = crate::chat::group::chats::working(self, &cfg.id);
            // Which of its projects are in a git repository (`projectGitRepos`, in `projects`' order): where the
            // worktree mode matters, and a client shows it. `gitRepo`, for older apps: its default project is one
            // (the bot's own folder never gets worktrees).
            let repos: Vec<bool> = cfg.projects.iter().map(|p| crate::chat::work::in_repo(p)).collect();
            // Its default project's own agent config and whether the chat uses it (`agent::project_settings`), as
            // last built off this lock.
            v["projectSettings"] = crate::agent::project_settings::snapshot(self, cfg);
            v["gitRepo"] = repos.first().copied().unwrap_or_default().into();
            v["projectGitRepos"] = repos.into();
            // Whether the host can run git at all: without it a repository gets no worktrees either.
            v["gitInstalled"] = crate::git::installed().into();
            // Why the chat offers no plan mode (`/plan`), where the OS sandbox can't hold its agent there.
            v["planUnavailable"] = crate::chat::work::plan::unavailable_in_chat(&self.store, cfg)
                .map(|u| json!({"reason": u.why, "text": crate::chat::work::plan::unavailable_message(&u)}))
                .into();
        }
        let rt = if cfg.is_group() {
            // A group has no agent: Fast mode belongs to its members.
            crate::hub::Runtime {
                fast_mode: codync_agent::config::FastModeSupport::default(),
                ..self.group_runtime(cfg)
            }
        } else {
            self.runtime.locked().get(&cfg.id).cloned().unwrap_or_default()
        };
        let last = self.store.last_message(&cfg.id);
        v["rev"] = row.rev.into();
        v["deleted"] = row.deleted.into();
        v["status"] = json!(rt.status);
        v["activity"] = rt.activity.clone().into();
        v["startedAt"] = rt.started_at.into();
        v["workingChat"] = rt.lane.as_ref().map(|l| l.chat.clone()).into();
        // Native Codex lists Speed on the model. Until the first session, don't also offer
        // the provisional session-wide Fast switch that other adapters can announce later.
        v["fastModeSupport"] = if cfg.backend == "codex"
            && cfg.command.is_none()
            && rt.fast_mode == codync_agent::config::FastModeSupport::Unknown
        {
            "unsupported"
        } else {
            rt.fast_mode.as_str()
        }
        .into();
        if !cfg.is_group() {
            // The commands of the agent the bot runs on now: a fallback's while it answers.
            v["agentCommands"] = json!(crate::agent::bot::agent_commands(&self.store, cfg, rt.agent(cfg)));
            // Why side questions don't run for it on this computer (no OS sandbox holds its agent): every client shows
            // it on `/side`. Absent where they run.
            v["sideUnavailable"] = crate::chat::side::unavailable(&self.store, cfg).into();
            // How it stands to what shows it outside its chat (a Live Activity, an ongoing notification, a tray):
            // the chat's status with its work in the background, as the pushes say it.
            let (status, started_at) = crate::chat::work::outside(self, cfg, &rt);
            v["outside"] = json!({"status": status, "startedAt": started_at});
            v["agentStep"] = json!(rt.agent_step);
            // While `modeWaits` is set, `runningMode` is what the running turn works in, and the bot's own mode waits for
            // the next one: clients offer to stop and apply it now (`applyModeNow`).
            if let Some(step) = &rt.agent_step {
                // The step's model settings, for the message box's model panel; how the agent heading the chain rests
                // (`headRest`: its login, or its own model on it), and whether it stopped (`headBack`): its next turn
                // goes back to it.
                let on = crate::agent::fallback::effective(cfg, step.step);
                v["runningMode"] = crate::agent::bot::running_mode(self, &on).into();
                v["modeWaits"] = crate::agent::bot::mode_waits(self, &on);
                v["agentStep"]["modelOptions"] = json!(on.model_options);
                let head_rest = crate::agent::fallback::head_rest(&self.store, cfg, crate::store::now_ms());
                v["agentStep"]["headRest"] =
                    head_rest.as_ref().map(|r| json!({"until": r.until, "reason": r.reason})).into();
                v["agentStep"]["headBack"] = head_rest.is_none().into();
            } else {
                v["runningMode"] = crate::agent::bot::running_mode(self, cfg).into();
                v["modeWaits"] = crate::agent::bot::mode_waits(self, cfg);
            }
            v["resting"] = json!(crate::agent::fallback::resting(&self.store, cfg, crate::store::now_ms()));
        }
        v["fastModeIssue"] = rt.fast_mode.issue().into();
        let badge = self.store.badge(&cfg.id, row.read_rev);
        v["unread"] = badge.unread.into();
        // How many of those are cards waiting on the user: the badge turns amber.
        v["waiting"] = badge.waiting.into();
        // The one mark the roster shows for it: amber while a card waits, else white while something is unread.
        v["dot"] = json!(crate::hub::Dot::of_chat(badge));
        // Apps since `lastMine` say "You" in their own language, and drop the one here.
        v["lastMine"] = last.as_ref().is_some_and(|l| l.author.is_none()).into();
        v["lastMessage"] = last.as_ref().map(|last| self.preview(cfg, last)).into();
        v["lastAt"] = last.map_or(cfg.created_at, |l| l.at).into();
        crate::chat::group::across::reading::show(self, cfg, &mut v);
        v
    }

    /// `last` as the row of `cfg` shows it.
    pub fn preview(&self, cfg: &BotConfig, last: &LastMessage) -> String {
        let line = match &last.author {
            // A group names who spoke.
            Some(author) if cfg.is_group() => format!("{}: {}", self.bot_name(author), last.text),
            Some(_) => last.text.clone(),
            None => format!("You: {}", last.text),
        };
        codync_agent::acp::truncate(&line, 280)
    }

    /// Full refreshes retain cached client state, so they need deletion records too. A group another computer has is in
    /// every one: an app keeps its row without what was said there.
    pub fn bots_json(&self, since: i64) -> Result<Vec<Value>> {
        let bots = self.store.bots()?;
        let is_told = |b: &&BotRow| b.rev > since || (!b.deleted && b.config.owned_by.is_some());
        Ok(bots.iter().filter(is_told).map(|b| self.bot_json(b)).collect())
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::Hub;
    use crate::remote::identity::Identity;
    use crate::store::{EntryKind, Lane, Store};
    use serde_json::json;

    #[test]
    fn native_codex_does_not_offer_a_second_fast_switch_before_its_first_session() {
        let dir = std::env::temp_dir().join(format!("codync-speed-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        let bot = json!({"id":"c","name":"c","backend":"codex","cwd":"/tmp"});
        store.save_bot(&serde_json::from_value(bot).unwrap()).unwrap();
        let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0);
        assert_eq!(hub.bot_value_for_test("c")["fastModeSupport"], "unsupported");
        drop(hub);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_bot_offers_compaction_sizes_once_its_agent_tells_the_window() {
        let dir = std::env::temp_dir().join(format!("codync-compaction-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(&dir.join("t.db")).unwrap();
        for (id, backend) in [("c", "claude"), ("g", "gemini")] {
            let bot = json!({"id": id, "name": id, "backend": backend, "cwd": "/tmp", "compaction": 300_000});
            store.save_bot(&serde_json::from_value(bot).unwrap()).unwrap();
        }
        let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0);

        let claude = hub.bot_value_for_test("c");
        assert_eq!(claude["compaction"], 300_000);
        assert_eq!(claude["idleCompaction"], true, "on unless the user turns it off");
        assert_eq!(claude["idleCompactionVia"], "/compact", "Claude Code's own command");
        assert!(claude["compactionTokens"].is_null(), "no window reported yet");
        hub.store.kv_set("fallback.window.c.claude", "1000000").unwrap();
        assert_eq!(
            hub.bot_value_for_test("c")["compactionTokens"],
            json!({"min": 50_000, "max": 960_000, "step": 10_000, "presets": (1..=9).map(|n| n * 100_000).collect::<Vec<u64>>()})
        );

        let gemini = hub.bot_value_for_test("g");
        assert!(gemini["compaction"].is_null() && gemini["compactionTokens"].is_null(), "not known to report its use");
        assert!(gemini["idleCompaction"].is_null(), "shown only beside the threshold");
        assert!(gemini["idleCompactionVia"].is_null(), "goes where the switch goes");
        hub.store.kv_set("fallback.window.g.codex", "200000").unwrap();
        assert!(hub.bot_value_for_test("g")["compaction"].is_null(), "a window another agent reported");
        hub.store.kv_set("fallback.window.g.gemini", "1000000").unwrap();
        let gemini = hub.bot_value_for_test("g");
        assert_eq!(gemini["compaction"], 300_000, "it reports how full its context is");
        assert_eq!(gemini["compactionTokens"]["max"], 960_000);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_waiting_card_keeps_its_badge_until_answered() {
        // Issue #366.
        let dir = std::env::temp_dir().join(format!("codync-waiting-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let bot = json!({"id": "b", "name": "b", "backend": "claude", "cwd": "/tmp"});
        store.save_bot(&serde_json::from_value(bot).unwrap()).unwrap();
        let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0);
        let card = || hub.add_entry(&Lane::main("b"), EntryKind::Permission, 1, &json!({"status": "pending"})).unwrap();
        let (first, _second) = (card(), card());
        let mut events = hub.events.subscribe();
        let mut badges = || {
            std::iter::from_fn(|| events.try_recv().ok())
                .filter(|e| e["type"] == "bot")
                .map(|e| (e["bot"]["unread"].clone(), e["bot"]["waiting"].clone()))
                .collect::<Vec<_>>()
        };

        let rev = hub.store.bot("b").unwrap().unwrap().rev;
        hub.mark_read("b").unwrap();
        assert_eq!((badges(), hub.store.bot("b").unwrap().unwrap().rev), (vec![], rev), "only cards wait: a no-op");
        assert_eq!(hub.bot_value("b").unwrap()["unread"], 2, "both still counted");

        hub.set_entry(&first.id, &json!({"status": "answered"})).unwrap();
        assert_eq!(badges(), [(json!(1), json!(1))], "answering one card sends the bot");

        // A choice, a sign-in and a password request wait on the user too.
        let notice = |data| hub.add_entry(&Lane::main("b"), EntryKind::Notice, 1, &data).unwrap();
        notice(json!({"decision": true, "status": "pending"}));
        notice(json!({"connectionRequest": {"kind": "agent", "status": "pending"}}));
        let password = notice(json!({"connectionRequest": {"kind": "login", "status": "pending"}}));
        assert_eq!(badges().last(), Some(&(json!(4), json!(4))));
        assert_eq!(hub.bot_value("b").unwrap()["dot"], "needsYou");
        assert_eq!(hub.store.totals().waiting, 4, "the icon counts them");
        assert!(hub.store.waiting_cards("b").unwrap().iter().all(crate::store::Entry::waits_on_user));
        // A restart keeps the requests: only approvals and choices expire.
        hub.store.expire_pending().unwrap();
        assert_eq!(hub.store.badge("b", 0).waiting, 2);
        assert!(hub.store.entry(&password.id).unwrap().waits_on_user());
        std::fs::remove_dir_all(&dir).ok();
    }
}
