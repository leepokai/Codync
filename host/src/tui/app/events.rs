//! Host messages: the event stream and command replies.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::super::l10n::{fill, tr};
use super::{After, App, Bot, BotWork, Dir, Entry, Focus, Kind, Msg, Overlay, RemoteBot, merge_toggles};

/// An entry the mirror doesn't hold, below the floor its bot's loaded chat had when this
/// connection began: `seq` grows with insertion, so it predates the window and only arrived because
/// its rev was bumped (a rewrite, a reaction). History paging brings it.
fn outside_window(floor: Option<i64>, held: bool, e: &Entry) -> bool {
    !held && floor.is_some_and(|f| e.seq < f)
}

#[derive(PartialEq, Eq)]
struct WorkScopeKey<'a> {
    id: &'a str,
    thread: Option<&'a str>,
    is_plan: bool,
    talk: bool,
    started_by: Option<&'a str>,
    permissions: Option<(&'a str, Option<&'a str>)>,
}

fn thread_agent_key(b: &Bot) -> Option<(&str, Option<&str>, Option<&str>)> {
    b.thread_agent.as_ref().map(|a| (a.backend.as_str(), a.login_profile.as_deref(), a.command.as_deref()))
}

fn work_scope_keys(b: &Bot) -> impl Iterator<Item = WorkScopeKey<'_>> {
    b.work.iter().map(|t| WorkScopeKey {
        id: t.id.as_str(),
        thread: t.thread.as_deref(),
        is_plan: t.is_plan(),
        talk: t.talk,
        started_by: t.started_by.as_deref(),
        permissions: t.permissions.as_ref().map(|p| (p.agent.as_str(), p.login_profile.as_deref())),
    })
}

/// Whether a `"bot"` event changes something that gates bot- or thread-scoped permission modes (such as Turbo),
/// so routine activity/status/unread updates never drop an already-loaded Turbo choice in an open editor.
fn bot_scoped_eligibility_changed(old: &Bot, new: &Bot) -> bool {
    old.backend != new.backend
        || old.login_profile != new.login_profile
        || old.group != new.group
        || old.offered_to_network != new.offered_to_network
        || old.reachable_by_assistants != new.reachable_by_assistants
        || thread_agent_key(old) != thread_agent_key(new)
        || old.work.len() != new.work.len()
        || !work_scope_keys(old).eq(work_scope_keys(new))
}

impl App {
    pub fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::Online(on) => {
                self.online = on;
                if !on {
                    // The next connection may reach another host: nothing goes by this one's version.
                    self.host_version.clear();
                }
                if !on && self.error.is_none() && self.bots.is_empty() {
                    // Say why instead of spinning on "Connecting…".
                    self.call("hello", json!({}), After::Hello);
                }
                if on {
                    self.error = None;
                    // Every reconnect: the host may have been updated (or replaced) meanwhile.
                    self.call("hello", json!({}), After::Hello);
                }
            }
            Msg::Rewind => {
                self.bots.clear();
                self.entries.clear();
                self.history_done.clear();
                self.floors.clear();
            }
            Msg::Connected { since } => {
                self.stream_since = since;
                self.read_groups_again();
                self.floors.clear();
                self.reload_workflows();
            }
            // Hosts before 2.51.0: goes when MIN_HOST reaches 2.51.0.
            Msg::Event(mut v) => {
                crate::tui::net::old_host::incoming(&mut v);
                self.on_event(&v);
            }
            Msg::Reply(after, mut r) => {
                if let Ok(v) = &mut r {
                    crate::tui::net::old_host::incoming(v);
                }
                self.on_reply(after, r);
            }
            Msg::FileDownload { id, status, done } => {
                if self.download.as_ref().is_some_and(|job| job.id == id) {
                    let failed =
                        |error: String| tr(&fill("Download failed: {error}", &[("error", &error)])).into_owned();
                    self.flash(&status.unwrap_or_else(failed));
                    if done {
                        self.download = None;
                    }
                }
            }
            Msg::Term(id, v) => self.on_term(&id, &v),
        }
    }

    fn on_event(&mut self, v: &Value) {
        match v["type"].as_str() {
            Some("hello") => {
                self.snapshot_floors();
                self.network = v["network"].clone();
                self.setups_changed(&v["agentSetups"], false);
                self.workflows = v["workflows"].as_bool().unwrap_or(false);
                if !v["usage"].is_null() {
                    self.usage = v["usage"].clone();
                }
            }
            // Not a rev event. An open workflow page loads again; every other screen ignores it.
            Some("workflow") => self.on_workflow_event(v),
            Some("usage") => self.usage = v["usage"].clone(),
            // Live only, as a desktop app gets it: what the host would push.
            Some("alert") => self.on_alert(&v["alert"]),
            // Not a rev event: a model list the computer read again.
            Some("models") => {
                if let Some(backend) = v["backend"].as_str() {
                    self.keep_models(Self::model_key(backend, v["loginProfile"].as_str()), &v["models"]);
                }
            }
            Some("browser") => self.browser = v["browser"].clone(),
            Some("screen") => self.screen = v["screen"].clone(),
            Some("network") => {
                self.scoped_modes.clear();
                self.network_changed(&v["network"]);
                self.refresh_open_scoped_modes(None);
            }
            Some("agentSetups") => {
                self.scoped_modes.clear();
                self.setups_changed(&v["setups"], true);
                self.refresh_open_scoped_modes(None);
            }
            Some("cloud") => self.cloud = v["cloud"].clone(),
            Some("name") => {
                if let Some(name) = v["name"].as_str() {
                    name.clone_into(&mut self.host);
                }
            }
            Some("autoOrder") => self.auto_order = v["enabled"].as_bool(),
            Some("autoResend") => self.auto_resend = v["enabled"].as_bool(),
            Some("threadKeepDays") => {
                self.thread_keep_days = super::thread_keep::days(&v["days"]);
                self.relist_older();
            }
            Some("pairingRequests") => self.pairing_requests_changed(v),
            Some("bot") => {
                self.upsert_bot(&v["bot"]);
                self.close_idle_work_page();
                self.memory_moved(&v["bot"]);
            }
            Some("artifact") => self.artifact_changed(&v["artifact"]),
            // Not a rev event: a bot's other computers changed, which its open Computer page lists again.
            Some("botComputers") => self.bot_computers_changed(v["botId"].as_str().unwrap_or_default()),
            Some("threadEntry") => self.thread_entries.keep(v["thread"].as_str(), &v["entry"]),
            Some("entry") => {
                if let Some((bot, e)) = Entry::parse(&v["entry"])
                    && !self.outside_window(&bot, &e)
                {
                    if !self.entries.get(&bot).is_some_and(|m| m.contains_key(&e.seq)) {
                        self.entry_added(&bot, &e);
                        // A routine's run and a follow-up say in the chat that they began or were dropped.
                        if e.kind == Kind::Notice {
                            self.reload_details(&bot);
                        }
                    }
                    if let Some(news) = self.news.get_mut(&bot) {
                        news.insert(e.seq);
                    }
                    self.entries.entry(bot).or_default().insert(e.seq, e);
                }
            }
            _ => {}
        }
    }

    /// A catch-up from `since > 0` starts: remember where each bot's loaded chat begins.
    fn snapshot_floors(&mut self) {
        self.floors = if self.stream_since > 0 {
            self.entries
                .iter()
                .filter_map(|(bot, loaded)| {
                    let oldest = loaded.values().filter(|e| e.seq > 0).map(|e| e.seq).min();
                    Some((bot.clone(), oldest?))
                })
                .collect()
        } else {
            HashMap::new()
        };
    }

    fn outside_window(&self, bot: &str, e: &Entry) -> bool {
        let held = self.entries.get(bot).is_some_and(|m| m.contains_key(&e.seq));
        outside_window(self.floors.get(bot).copied(), held, e)
    }

    fn upsert_bot(&mut self, v: &Value) {
        let Some(id) = v["id"].as_str() else { return };
        if v["deleted"].as_bool().unwrap_or(false) {
            self.invalidate_scoped_modes_for(id);
            if let Some(gone) = self.bots.remove(id) {
                self.threads_ended(&gone.work, &[]);
            }
            self.entries.remove(id);
            self.to_read.remove(id);
            self.floors.remove(id);
            self.drafts.remove(id);
            self.files.remove(id);
            self.uploaded.remove(id);
            self.recalled_text.remove(id);
            if self.selected.as_deref() == Some(id) {
                self.close_find();
                self.selected = None;
                self.reply = None;
                self.pick = None;
                self.chat_page = false;
                self.typing = false;
            }
            return;
        }
        let Some(new) = Bot::parse(v) else { return };
        self.reach_moved(id, &new);
        // Marked read once per change.
        if self.bots.get(&new.id).is_none_or(|old| old.unread != new.unread) {
            self.reading.remove(&new.id);
        }
        for task in &new.work {
            let before = self.bots.get(&new.id).and_then(|old| old.work.iter().find(|t| t.id == task.id));
            if let Some(thread) = &task.thread
                && before.is_none_or(|old| old.dot != task.dot)
            {
                self.reading.remove(thread);
            }
        }
        let old = self.bots.insert(new.id.clone(), new.clone());
        if old.as_ref().is_none_or(|old| bot_scoped_eligibility_changed(old, &new)) {
            if let Some(old) = &old {
                for thread in old.work.iter().filter_map(|t| t.thread.as_deref()) {
                    self.scoped_modes.retain(|(id, ..), _| id != thread);
                }
            }
            self.invalidate_scoped_modes_for(&new.id);
            self.refresh_open_scoped_modes(Some(&new.id));
        }
        let Some(old) = old else { return };
        self.threads_ended(&old.work, &new.work);
        self.follow_threads(&new.id);
        self.follow_task_words(&new.id);
        self.keep_details_cursor(&new.id, BotWork::of(Some(&old)));
    }

    fn on_reply(&mut self, after: After, r: Result<Value, String>) {
        if let After::Connection(id, step) = after {
            self.connection_reply(&id, step, r);
            return;
        }
        if let After::Sent(key) = after {
            self.sent(&key, r);
            return;
        }
        if let After::Answered(entry) = after {
            self.answering.remove(&entry);
            if let Err(e) = r {
                self.flash(&e);
            }
            return;
        }
        if let After::Sheet(s) = after {
            self.on_sheet_reply(s, r);
            return;
        }
        if let After::Network(n) = after {
            self.network_reply(n, r);
            return;
        }
        if let After::Mcp(m) = after {
            self.mcp_reply(m, r);
            return;
        }
        if let After::UsageOrder(to) = after {
            self.usage_order_answered(to, r);
            return;
        }
        if let After::ProjectSettings { bot, before } = after {
            self.project_settings_answered(&bot, before, r);
            return;
        }
        if matches!(after, After::Pairing | After::Cloud | After::PairingRequests | After::PairingDecided) {
            self.pair_reply(&after, r);
            return;
        }
        if matches!(after, After::SandboxSaved | After::SandboxItem(..)) {
            self.sandbox_saving = false;
        }
        let v = match r {
            Ok(v) => v,
            Err(_) if matches!(after, After::BrowserDetails(_)) => json!({"open": false}),
            Err(e) => {
                match after {
                    After::Hello => self.error = Some(e),
                    After::Recalled(to) => {
                        if let Some(id) = to["entryId"].as_str() {
                            self.answering.remove(id);
                        }
                        self.flash(&e);
                    }
                    After::Tracked | After::ThreadPr { .. } => {}
                    After::History(id) => {
                        self.history_busy.remove(&id);
                        self.led_to = None;
                    }
                    After::GroupRead(id) => self.group_read(id, None),
                    // A background receipt: it is retried, not shown.
                    After::Read(id) => self.read_failed(id),
                    After::Saved => match self.overlays.last_mut() {
                        Some(Overlay::Form(f)) => {
                            f.saving = false;
                            f.error = Some(e);
                        }
                        Some(Overlay::NewBot(n)) => {
                            n.saving = false;
                            n.error = Some(e);
                        }
                        Some(Overlay::Group(g)) => {
                            g.saving = false;
                            g.error = Some(e);
                        }
                        _ => {}
                    },
                    After::Dirs(id) | After::WorkspaceSelected(id) => {
                        if let Some(Overlay::Folder(p)) = self.overlays.last_mut()
                            && p.request_id == id
                        {
                            p.error = Some(e);
                            p.busy = false;
                        }
                    }
                    After::SandboxItem(field, typed) => {
                        self.sandbox_item_refused(field, &typed);
                        self.flash(&e);
                    }
                    _ => self.flash(&e),
                }
                return;
            }
        };
        match after {
            After::ThreadPr { thread, asked } => self.thread_pr_answered(&thread, asked, &v),
            After::Rewound(bot) => self.rewound(&bot, &v),
            After::Recalled(to) => self.recalled(&to, &v),
            After::BotSandbox | After::SandboxSaved | After::SandboxItem(..) => self.sandbox_answered(&v),
            After::Nothing
            | After::Read(_)
            | After::Tracked
            | After::Answered(_)
            | After::Sheet(_)
            | After::Network(_)
            | After::Mcp(_)
            | After::UsageOrder(_)
            | After::ProjectSettings { .. }
            | After::Sent(_)
            | After::Connection(_, _)
            | After::Pairing
            | After::Cloud
            | After::PairingRequests
            | After::PairingDecided => {}
            After::Installed => {
                self.error = None;
                self.flash("Host installed; connecting…");
                self.call("hello", json!({}), After::Hello);
            }
            After::Hello => {
                self.custom_icons = v["icons"].is_object();
                self.sandbox_gaps = serde_json::from_value(v["sandbox"]["gaps"].clone()).unwrap_or_default();
                self.mismatch = crate::compat::check(env!("CARGO_PKG_VERSION"), crate::compat::MIN_HOST, &v);
                v["name"].as_str().unwrap_or("computer").clone_into(&mut self.host);
                v["version"].as_str().unwrap_or_default().clone_into(&mut self.host_version);
                v["home"].as_str().unwrap_or_default().clone_into(&mut self.home);
                self.backends = v["backends"].as_array().cloned().unwrap_or_default();
                self.analytics_hello(&v);
                self.auto_order = v["autoOrder"].as_bool();
                self.auto_resend = v["autoResend"].as_bool();
                self.thread_keep_days = super::thread_keep::days(&v["threadKeepDays"]);
                self.workflows = v["workflows"].as_bool().unwrap_or(false);
                self.credentials_reset = v["credentialsReset"].as_bool().unwrap_or(false);
                self.routine_folder = v["routineFolder"].as_bool().unwrap_or(false);
                self.projects = v["projects"].as_bool().unwrap_or(false);
                self.worktree_fill = v["worktreeFill"] == true;
                self.unlimited_threads = v["unlimitedThreads"] == true;
                self.threads_limit = v["maxThreadsLimit"].as_u64().and_then(|n| u8::try_from(n).ok()).unwrap_or(6);
                self.rename_threads = v["renameThreads"] == true;
                self.routine_runs_talk = v["routineRunsTalk"] == true;
                self.plan_threads = v["planThreads"] == true;
                self.notification_levels = v["notificationLevels"] == true;
                self.thread_options = v["threadOptions"] == true;
                self.keeps_work = v["keepsWork"] == true;
                self.groups_across = v["groupsAcross"] == true;
                self.screen = v["screen"].clone();
                self.browser = v["browser"].clone();
                // A thread's entries aren't in a connection's catch-up: the open transcripts ask for what they
                // missed, now that the host's version says which name `threadEntries` goes by.
                self.reload_thread_details();
            }
            After::BrowserDetails(id) => {
                if let Some(Overlay::Browsers { details: Some((selected, value)), .. }) = self.overlays.last_mut()
                    && self.online
                    && *selected == id
                {
                    *value = v;
                }
            }
            After::Analytics => self.analytics_set(&v),
            After::AutoOrder => self.auto_order_set(&v),
            After::AutoResend => self.auto_resend_set(&v),
            After::ThreadKeep => self.thread_keep_set(&v),
            After::CredentialsReset => {
                self.backends = v["backends"].as_array().cloned().unwrap_or_default();
                self.flash("Saved credentials reset. Enter them again where you use them.");
            }
            After::Backends => {
                self.backends = v["backends"].as_array().cloned().unwrap_or_default();
                self.flash("Agents refreshed");
            }
            After::Update => match v["state"]["availableVersion"].as_str() {
                Some(version) if self.keeps_work => self.flash(&format!(
                    "Version {version} is available: run codync-host update. Bots and threads won't be interrupted."
                )),
                Some(version) => self.flash(&format!("Version {version} is available: run codync-host update")),
                None => self.flash("The host is up to date."),
            },
            After::History(id) => {
                self.history_busy.remove(&id);
                let list = v["entries"].as_array().cloned().unwrap_or_default();
                if list.is_empty() {
                    self.history_done.insert(id);
                }
                for e in &list {
                    if let Some((bot, e)) = Entry::parse(e) {
                        self.entries.entry(bot).or_default().entry(e.seq).or_insert(e);
                    }
                }
                self.reveal_led_to();
            }
            After::GroupRead(id) => self.group_read(id, Some(&v)),
            After::GroupBots => self.elsewhere = RemoteBot::all(&v["bots"]),
            After::WorkspaceSelected(id) => {
                if matches!(self.overlays.last(), Some(Overlay::Folder(p)) if p.request_id == id)
                    && let Some(path) = v["path"].as_str().filter(|p| !p.is_empty())
                {
                    self.overlays.pop();
                    self.folder_chosen(path.to_owned());
                }
            }
            After::Dirs(id) => {
                if let Some(Overlay::Folder(p)) = self.overlays.last_mut()
                    && p.request_id == id
                {
                    v["path"].as_str().unwrap_or_default().clone_into(&mut p.path);
                    p.busy = false;
                    p.remembers = v["recent"].is_array();
                    p.recent = v["recent"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|item| {
                            let path = item["path"].as_str()?;
                            Some(Dir { name: path.to_owned(), path: path.to_owned(), git: false })
                        })
                        .collect();
                    p.parent = v["parent"].as_str().map(str::to_owned);
                    p.dirs = v["dirs"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|d| Dir {
                            name: d["name"].as_str().unwrap_or_default().to_owned(),
                            path: d["path"].as_str().unwrap_or_default().to_owned(),
                            git: d["isGit"].as_bool().unwrap_or(false),
                        })
                        .collect();
                    p.query.clear();
                    p.cursor = 0;
                    p.error = None;
                }
            }
            After::Saved => {
                let saved = self
                    .overlays
                    .iter()
                    .rposition(|o| matches!(o, Overlay::Form(_) | Overlay::NewBot(_) | Overlay::Group(_)));
                // A new bot or group opens ready to type; an edit goes back to where it was.
                let created = saved.is_some_and(|i| match &self.overlays[i] {
                    Overlay::NewBot(_) => true,
                    Overlay::Group(g) => g.group_id.is_none(),
                    _ => false,
                });
                if let Some(i) = saved {
                    self.overlays.truncate(i);
                }
                if let Some(id) = v["bot"]["id"].as_str() {
                    let id = id.to_owned();
                    self.upsert_bot(&v["bot"]);
                    if created {
                        self.select(&id);
                        self.chat_page = true;
                        self.focus = Focus::Chat;
                        self.typing = true;
                    }
                }
            }
            After::Connectors | After::Skills => {
                let connectors = matches!(after, After::Connectors);
                let list = self.set_plugins(connectors, v["items"].as_array().cloned().unwrap_or_default());
                if connectors {
                    self.market.0 = list;
                } else {
                    self.market.1 = list;
                }
                for o in &mut self.overlays {
                    if let Overlay::Form(f) = o {
                        if connectors {
                            merge_toggles(&mut f.connectors, &self.market.0);
                        } else {
                            merge_toggles(&mut f.skills, &self.market.1);
                        }
                    }
                }
            }
        }
    }

    fn sent(&mut self, key: &str, result: Result<Value, String>) {
        let Some(sent) = self.sends.get_mut(key) else { return };
        sent.busy = false;
        match result {
            Ok(value) => {
                if self.drafts.get(key).is_some_and(|d| d.text.trim() == sent.text)
                    && self.files.get(key).map_or(&[][..], Vec::as_slice) == sent.files
                {
                    self.drafts.remove(key);
                    self.files.remove(key);
                    self.uploaded.remove(key);
                    self.recalled_text.remove(key);
                    self.pasted.remove(key);
                }
                self.sends.remove(key);
                if self.selected.as_deref() == Some(key) {
                    self.reply = None;
                }
                // The stream may already hold a newer copy (its delivery status).
                if let Some((bot, e)) = Entry::parse(&value["entry"]) {
                    super::kofi::sent();
                    self.entries.entry(bot).or_default().entry(e.seq).or_insert(e);
                }
                self.flash("Message sent.");
            }
            Err(error) => self.flash(&format!("{error} Draft kept; Enter retries, Ctrl+C clears text.")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Editor, FIELDS, Field, PendingSend, test_app};
    use super::*;
    use crate::analytics::reported::LevelPick;

    fn entry_event(seq: i64) -> Value {
        json!({"type": "entry", "entry": {"botId": "a", "id": format!("e{seq}"), "seq": seq, "turn": seq,
            "kind": "user"}})
    }

    fn seqs(app: &App) -> Vec<i64> {
        app.entries.get("a").map(|m| m.keys().copied().collect()).unwrap_or_default()
    }

    fn connect(app: &mut App, since: i64) {
        app.on_msg(Msg::Connected { since });
        app.on_event(&json!({"type": "hello"}));
    }

    #[test]
    fn an_alert_event_toasts_only_at_a_level_that_sounds_for_it() {
        let mut app = test_app();
        let alert = json!({"type": "alert", "alert": {"botId": "z", "kind": "done", "title": "Builder",
            "body": "Done.", "rings": ["all", "important"]}});
        app.notification_level = LevelPick::Needed;
        app.on_event(&alert);
        assert!(app.toasts.is_empty());
        app.notification_level = LevelPick::All;
        app.on_event(&alert);
        assert_eq!(app.toasts.len(), 1);
    }

    #[test]
    fn rewritten_entry_below_the_floor_waits_for_paging() {
        let mut app = test_app();
        for seq in [5, 6] {
            app.on_event(&entry_event(seq));
        }
        connect(&mut app, 40);
        app.on_event(&entry_event(2));
        assert_eq!(seqs(&app), [5, 6], "below the floor: dropped");
        let mut update = entry_event(5);
        update["entry"]["reactions"] = json!(["x"]);
        app.on_event(&update);
        app.on_event(&entry_event(7));
        assert_eq!(seqs(&app), [5, 6, 7], "held updates and newer entries apply");
        app.on_reply(After::History("a".into()), Ok(json!({"entries": [entry_event(3)["entry"]]})));
        assert_eq!(seqs(&app), [3, 5, 6, 7], "history inserts older entries");
    }

    #[test]
    fn a_full_catch_up_accepts_entries_in_rev_order() {
        let mut app = test_app();
        app.on_event(&entry_event(9)); // a sent message's reply, before catch-up
        connect(&mut app, 0);
        for seq in [4, 2, 7] {
            app.on_event(&entry_event(seq));
        }
        assert_eq!(seqs(&app), [2, 4, 7, 9]);
        connect(&mut app, 40);
        app.on_event(&entry_event(1));
        assert_eq!(seqs(&app), [2, 4, 7, 9], "a later resume floors at the loaded window");
        connect(&mut app, 0);
        app.on_event(&entry_event(1));
        assert_eq!(seqs(&app), [1, 2, 4, 7, 9], "each connection replaces the floors");
    }

    #[test]
    fn a_model_list_the_computer_read_again_replaces_the_one_shown() {
        let mut app = test_app();
        let key = App::model_key("codex", None);
        app.keep_models(key.clone(), &json!({"models": [{"id": "old", "name": "Old"}], "fastMode": true}));
        app.on_event(&json!({"type": "models", "backend": "codex", "loginProfile": null,
            "models": {"models": [{"id": "new", "name": "New"}]}}));
        let ids: Vec<_> = app
            .models_for("codex", None)
            .and_then(Option::as_ref)
            .into_iter()
            .flatten()
            .map(|m| m.id.clone())
            .collect();
        assert_eq!(ids, ["new"]);
        assert!(!app.has_fast_mode("codex", None), "Fast mode goes with the list that dropped it");
        app.on_event(&json!({"type": "models", "loginProfile": null, "models": {"models": []}}));
        assert!(app.models_for("codex", None).is_some(), "an event without its agent is passed over");
    }

    #[test]
    fn a_model_of_an_agent_with_several_providers_is_named_with_its_own() {
        let mut app = test_app();
        app.keep_models(
            App::model_key("opencode", None),
            &json!({"models": [{"id": "plain", "name": "Plain"}, {"id": "or/gpt", "name": "OpenRouter / GPT-5.4",
                "group": {"name": "OpenRouter", "model": "GPT-5.4", "label": "GPT-5.4"}}]}),
        );
        let names: Vec<_> =
            app.models_for("opencode", None).and_then(Option::as_ref).into_iter().flatten().map(|m| &m.name).collect();
        assert_eq!(names, ["Plain", "GPT-5.4 · OpenRouter"]);
    }

    #[test]
    fn floor_rule_is_pure() {
        let (_, e) = Entry::parse(&entry_event(3)["entry"]).expect("parses");
        assert!(outside_window(Some(5), false, &e));
        assert!(!outside_window(Some(5), true, &e));
        assert!(!outside_window(Some(3), false, &e));
        assert!(!outside_window(None, false, &e));
    }

    #[test]
    fn send_failure_keeps_text_files_and_nonce_for_retry() {
        let mut app = test_app();
        let key = "bot";
        let files = vec![std::path::PathBuf::from("/tmp/report.txt")];
        app.drafts.insert(key.into(), Editor::with("draft"));
        app.files.insert(key.into(), files.clone());
        app.sends.insert(
            key.into(),
            PendingSend { text: "draft".into(), files: files.clone(), nonce: "same-nonce".into(), busy: true },
        );
        app.on_reply(After::Sent(key.into()), Err("Disconnected".into()));
        assert_eq!(app.drafts[key].text, "draft");
        assert_eq!(app.files[key], files);
        assert_eq!(app.sends[key].nonce, "same-nonce");
        assert!(!app.sends[key].busy);
        app.on_reply(After::Sent(key.into()), Ok(json!({})));
        assert!(!app.drafts.contains_key(key));
        assert!(!app.files.contains_key(key));
    }

    #[test]
    fn late_send_success_does_not_erase_a_new_draft() {
        let mut app = test_app();
        app.drafts.insert("bot".into(), Editor::with("new draft"));
        app.sends.insert(
            "bot".into(),
            PendingSend { text: "old draft".into(), files: vec![], nonce: "n".into(), busy: true },
        );
        app.on_reply(After::Sent("bot".into()), Ok(json!({})));
        assert_eq!(app.drafts["bot"].text, "new draft");
    }

    #[test]
    fn computer_permission_survives_loading_the_editor() {
        let mut app = test_app();
        app.upsert_bot(&json!({"id":"b", "computer":true}));
        assert!(app.bots["b"].computer);
        assert!(FIELDS.contains(&Field::Computer));
    }

    #[test]
    fn fast_mode_survives_loading_the_editor() {
        let mut app = test_app();
        app.upsert_bot(&json!({"id":"b", "fastMode":true}));
        assert!(app.bots["b"].fast_mode);
        assert!(FIELDS.contains(&Field::Fast(crate::tui::app::Scope::Chat)));
    }

    #[test]
    fn a_refused_fast_mode_reads_its_reason() {
        let mut app = test_app();
        app.upsert_bot(
            &json!({"id":"b", "fastMode":true, "fastModeSupport":"refused", "fastModeIssue":"requires extra usage"}),
        );
        assert!(app.bots["b"].fast_shown());
        assert!(app.bots["b"].fast_refusal().is_some_and(|why| why.contains("requires extra usage")));
        app.upsert_bot(&json!({"id":"g", "kind":"group", "fastModeSupport":"offered"}));
        assert!(!app.bots["g"].fast_shown());
    }

    #[tokio::test]
    async fn a_dropped_connection_forgets_the_hosts_version() {
        let mut app = test_app();
        app.host_version = "2.50.1".into();
        app.on_msg(Msg::Online(false));
        assert!(app.host_version.is_empty(), "the host that answers next may be another build");
    }
}
