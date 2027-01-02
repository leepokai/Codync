//! Replies to the sheets' commands.

use serde_json::{Value, json};
use std::time::{Duration, Instant};

use super::super::app::{After, AgentModel, App, BotWork, Entry, ModelKey, Overlay, Toggle, rename_fold};
use super::super::l10n::tr;
use super::{Market, MemoryMode, Reply, Shell, Submit, connect_signs_in, open_browser, s};
use crate::analytics::reported::{ConnectFailure, ConnectOutcome, ConnectorFrom, Reported};

/// Whether `o` is the form that connects the registry's connector `name`.
fn connects(o: &Overlay, name: &str) -> bool {
    matches!(o, Overlay::Fields(f) if matches!(&f.submit, Submit::Connector(item) if item["name"] == name))
}

impl App {
    pub(in crate::tui) fn on_sheet_reply(&mut self, r: Reply, res: Result<Value, String>) {
        let v = match res {
            Ok(v) => v,
            Err(e) => {
                self.sheet_error(&r, e);
                return;
            }
        };
        match r {
            Reply::Memory(bot) => {
                for o in &mut self.overlays {
                    if let Overlay::Memory(m) = o
                        && m.bot == bot
                    {
                        m.show(v.clone());
                        m.busy = false;
                        m.error = None;
                    }
                }
                self.fetch_main_memory(&bot);
            }
            Reply::MemoryMain(bot) => {
                for o in &mut self.overlays {
                    if let Overlay::Memory(m) = o
                        && m.bot == bot
                    {
                        m.main[usize::from(v["shared"] == true)] = Some(v.clone());
                    }
                }
            }
            Reply::MemorySaved(bot) => {
                for o in &mut self.overlays {
                    if let Overlay::Memory(m) = o
                        && m.bot == bot
                    {
                        m.busy = false;
                    }
                }
                self.refresh_sheets();
            }
            Reply::MemoryFile(bot) => {
                for o in &mut self.overlays {
                    if let Overlay::Memory(m) = o
                        && m.bot == bot
                        && let MemoryMode::File { detail, .. } = &mut m.mode
                    {
                        *detail = Some(v.clone());
                        m.busy = false;
                    }
                }
            }
            Reply::MemoryEdited(bot) => self.memory_edited(&bot, &v),
            Reply::MemoryNote(bot) => self.memory_note_fetched(&bot, &v),
            Reply::MemoryImportSources(bot) => self.import_sources(&bot, &v),
            Reply::MemoryImported(bot) => self.memory_imported(&bot, &v),
            Reply::SkillDetails(id) => {
                for o in &mut self.overlays {
                    if let Overlay::Skill(s) = o
                        && s.id == id
                    {
                        s.markdown = Some(v["markdown"].as_str().unwrap_or_default().to_owned());
                    }
                }
            }
            Reply::ConnectorDetails(id, check) => self.connector_loaded(&id, check, Ok(&v)),
            Reply::ConnectorKeysSaved(id) => {
                self.fields_saved(v);
                self.connector_keys_saved(&id);
            }
            Reply::CallEntries(call) => {
                self.call_entries.insert(call, entries_of(&v));
            }
            Reply::ThreadEntries(thread) => self.thread_fetched(&thread, Ok(&v)),
            Reply::Plan(task) => self.plan_read(&task, Ok(&v)),
            Reply::TaskWords(task) => self.task_words_read(&task, Ok(&v)),
            Reply::ThreadSent(task) => self.thread_sent(&task, Ok(())),
            Reply::DevServerLogs(id) => {
                let text = v["text"].as_str().unwrap_or_default().to_owned();
                self.dev_server_logs(&id, Ok(text));
            }
            Reply::Workflow(reply) => self.workflow_reply(reply, &v),
            Reply::Routines(bot) => {
                if v["routines"].is_array() {
                    let w = BotWork::of(self.bots.get(&bot));
                    for o in &mut self.overlays {
                        if let Overlay::Details(l) = o
                            && l.bot == bot
                        {
                            // Follow-ups come and go with no key pressed: the cursor stays on the row it picked.
                            let picked = l.picked(w).map(|row| row.id().to_owned());
                            l.routines = Some(v["routines"].as_array().cloned().unwrap_or_default());
                            l.follow_ups = v["followUps"].as_array().cloned().unwrap_or_default();
                            l.runs = v["runs"].as_array().cloned().unwrap_or_default();
                            l.keep_cursor(picked.as_deref(), w);
                        }
                    }
                } else {
                    // A change: the list comes again.
                    self.sheet("routines", json!({"botId": bot}), Reply::Routines(bot.clone()));
                }
            }
            Reply::OlderThreads(bot, asked) => self.older_threads(&bot, asked, Some(&v)),
            Reply::FindThread { bot, task, asked } => self.thread_looked_for(&bot, &task, asked, &v),
            Reply::Library(bot) => self.library_loaded(&bot, v["items"].as_array().map_or(&[], Vec::as_slice)),
            Reply::BotComputers(bot) => self.bot_computers_listed(&bot, Ok(&v)),
            Reply::RemoteBrowse { bot, computer } => self.remote_browsed(&bot, &computer, Ok(&v)),
            Reply::RemoteJobStopped(bot) => self.remote_job_stopped(&bot, Ok(())),
            Reply::Gear(backend) => {
                let lists = super::gear::GearLists {
                    skills: super::gear::items(&v["skills"]),
                    connectors: super::gear::items(&v["connectors"]),
                    rules: super::gear::items(&v["rules"]),
                    plugins: super::gear::items(&v["plugins"]),
                };
                for overlay in &mut self.overlays {
                    if let Overlay::Gear(gear) = overlay
                        && gear.backend == backend
                    {
                        gear.lists = Some(lists.clone());
                        gear.failed = false;
                    }
                }
            }
            Reply::Mcp(backend, login, ask_id) => {
                for overlay in &mut self.overlays {
                    if let Overlay::Gear(gear) = overlay
                        && gear.backend == backend
                        && gear.login() == login.as_deref()
                        && gear.ask_id == ask_id
                    {
                        gear.mcp = super::Mcp::parse(&v);
                    }
                }
            }
            Reply::FollowUpCancelled(bot) => {
                self.flash("Follow-up cancelled");
                self.reload_details(&bot);
            }
            Reply::RoutineSaved => {
                if let Some(i) = self.overlays.iter().rposition(|o| matches!(o, Overlay::Routine(_))) {
                    self.overlays.truncate(i);
                }
                self.refresh_sheets();
            }
            Reply::Webhook => {
                let url = v["url"].as_str().or_else(|| v["localUrl"].as_str()).unwrap_or_default();
                let text = format!(
                    // interface-text-ok: a command to run
                    "curl -X POST '{url}' -H 'Authorization: Bearer {}' -H 'Content-Type: application/json' -d '{{}}'",
                    s(&v, "key")
                );
                super::super::app::copy(&text);
                self.flash(webhook_copied(&v));
            }
            Reply::Registry { search, cursor } => self.with_market(|app, m| {
                if !m.awaits(&search, cursor.as_deref()) {
                    return;
                }
                let items = v["items"].as_array().cloned().unwrap_or_default();
                if cursor.is_some() {
                    m.registry.extend(items);
                } else {
                    m.registry = items;
                }
                m.next = v["nextCursor"].as_str().filter(|c| !c.is_empty()).map(str::to_owned);
                m.searched.get_or_insert_with(String::new);
                m.loading = false;
                m.error = None;
                app.load_near_end(m);
            }),
            Reply::Skills => {
                if let Some(Overlay::Market(m)) =
                    self.overlays.iter_mut().rev().find(|o| matches!(o, Overlay::Market(_)))
                {
                    m.skills = Some(v["items"].as_array().cloned().unwrap_or_default());
                }
            }
            Reply::Auth(backend) => {
                for o in &mut self.overlays {
                    if let Overlay::Agent(a) = o
                        && a.backend == backend
                    {
                        a.auth = Some(v.clone());
                        a.busy = false;
                        a.error = None;
                        a.cursor = 0;
                    }
                }
                self.call("refreshBackends", json!({}), After::Nothing);
            }
            Reply::LoginProfiles(backend) => self.login_profiles_changed(&backend, &v),
            Reply::LoginProfileAdded(backend) => {
                self.login_profiles_changed(&backend, &v);
                if let Some(id) = v["loginProfile"]["id"].as_str() {
                    self.sign_in_login_profile(&backend, id);
                }
            }
            Reply::LoginKeys(backend) => self.login_keys_saved(&backend, &v),
            Reply::ShellVariables(login_profile) => self.shell_variables(&login_profile, Ok(&v)),
            Reply::Setup { login_profile, install } => {
                let Some(id) = v["term"].as_str() else { return };
                let backend = match self.overlays.last() {
                    Some(Overlay::Agent(a)) => a.backend.clone(),
                    _ => String::new(),
                };
                let input = self.client.spawn_term(id.to_owned(), self.tx.clone());
                // Said once over the output: leaving doesn't stop an install.
                let out = if install {
                    let note = tr("Runs on this computer on its own: ^] goes back to Codync and it keeps going.");
                    format!("\x1b[2m{note}\x1b[0m\r\n").into_bytes()
                } else {
                    vec![]
                };
                self.shell =
                    Some(Shell { id: id.to_owned(), input, backend, login_profile, install, exited: None, out });
            }
            Reply::FieldsSaved => self.fields_saved(v),
            Reply::ConnectorInstalled(name) => self.connector_installed(name, &v["connector"]),
            Reply::ConnectorChecked(name) => {
                self.connect_finished(ConnectOutcome::Connected, None);
                self.connector_form_done(&name, "Connected");
            }
            Reply::ThreadRenamed { bot, task, title } => {
                self.retitle_older(&bot, &task, &title);
                self.on_sheet_reply(Reply::FieldsSaved, Ok(v));
            }
            Reply::SectionRenamed { from, to } => {
                rename_fold(&mut self.folded, &from, to.as_deref());
                self.rename_section_order(&from, to.as_deref());
                self.on_sheet_reply(Reply::FieldsSaved, Ok(v));
            }
            Reply::SignIn => {
                let url = s(&v, "url");
                let opened = open_browser(&url, &self.url);
                // A sign-in with a code (GitHub): the code is what to paste, and it stays up meanwhile.
                if let Some(code) = v["code"].as_str() {
                    super::super::app::copy(code);
                    let text = if opened {
                        tr("Code {code} copied: paste it on the page that opened, then ^r refreshes")
                    } else {
                        tr("Code {code} copied: paste it at {url}, then ^r refreshes")
                    };
                    let text = text.replace("{code}", code).replace("{url}", &url);
                    self.hint = Some((text, Instant::now() + Duration::from_mins(2)));
                } else {
                    super::super::app::copy(&url);
                    self.flash(if opened {
                        "Finish in the browser, then ^r refreshes"
                    } else {
                        "Sign-in link copied: open it on this computer, then ^r refreshes"
                    });
                }
            }
            Reply::Models(key) => self.keep_models(key, &v),
            Reply::ScopedModes(key) => {
                self.scoped_modes.insert(key, Some(crate::tui::app::parse_modes(&v)));
            }
            Reply::Downloaded => {
                let paths: Vec<String> =
                    v["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_owned)).collect();
                let names: Vec<&str> =
                    paths.iter().filter_map(|p| std::path::Path::new(p).file_name()?.to_str()).collect();
                let dir = paths.first().and_then(|p| std::path::Path::new(p).parent()).map(|d| d.to_string_lossy());
                let home = dirs::home_dir().map(|h| h.to_string_lossy().into_owned()).unwrap_or_default();
                let dir = dir.map(|d| super::super::app::tilde(&d, &home)).unwrap_or_default();
                self.flash(&format!("{}: {} ({dir})", tr("Saved"), names.join(", ")));
            }
            Reply::Changed => self.refresh_sheets(),
        }
    }

    /// An agent login's model list (`agentModels`, or a `models` event's), its Fast mode and modes.
    pub(in crate::tui) fn keep_models(&mut self, key: ModelKey, v: &Value) {
        let mut list: Vec<_> = v["models"].as_array().into_iter().flatten().filter_map(AgentModel::parse).collect();
        if v["defaultModelOptions"] == true
            && let Some(default) = v["models"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|m| m["id"] == v["currentModelId"])
                .and_then(AgentModel::parse)
        {
            list.insert(
                0,
                AgentModel {
                    id: String::new(),
                    name: String::new(),
                    options: default.options,
                    options_error: default.options_error,
                },
            );
        }
        if v["fastMode"] == true {
            self.fast_mode.insert(key.clone());
        } else {
            self.fast_mode.remove(&key);
        }
        self.modes.insert(key.clone(), crate::tui::app::parse_modes(v));
        self.models.insert(key, Some(list));
    }

    /// A Fields sheet's call went through: the sheet closes.
    fn fields_saved(&mut self, v: Value) {
        if let Some(i) = self.overlays.iter().rposition(|o| matches!(o, Overlay::Fields(_))) {
            self.overlays.truncate(i);
        }
        // A renamed login profile comes back with the agents.
        if let Some(agents) = v["backends"].as_array() {
            self.backends.clone_from(agents);
        }
        if let Some(Overlay::Agent(a)) = self.overlays.last_mut()
            && v.get("signedIn").is_some()
        {
            a.auth = Some(v);
            a.busy = false;
        }
        self.flash("Saved");
        self.refresh_sheets();
    }

    /// Connect on the form of the registry's connector `name` added it as `connector`: on to its sign-in page when it
    /// waits for one, else to its check, as on the apps. That check also completes the cards of the bots that wait for
    /// it (`market::requests::connected`).
    fn connector_installed(&mut self, name: String, connector: &Value) {
        let id = s(connector, "id");
        if connect_signs_in(connector) {
            self.connector_form_done(&name, "Saved");
            self.connector_sign_in(&id);
        } else {
            self.sheet("connectorVerify", json!({"id": id}), Reply::ConnectorChecked(name));
        }
    }

    /// Closes connector `name`'s form and flashes `note`. Esc closed it meanwhile, maybe: another form stays open.
    fn connector_form_done(&mut self, name: &str, note: &str) {
        self.overlays.retain(|o| !connects(o, name));
        self.flash(note);
        self.refresh_sheets();
    }

    /// Connect on connector `name`'s form failed at `step`: the form says why, or the bottom line once Esc closed it.
    fn connect_failed(&mut self, name: &str, step: ConnectFailure, why: String) {
        self.connect_finished(ConnectOutcome::Failed, Some(step));
        match self.overlays.iter_mut().find(|o| connects(o, name)) {
            Some(Overlay::Fields(f)) => {
                f.saving = false;
                f.error = Some(why);
            }
            _ => self.flash(&why),
        }
    }

    /// `connector_connect_finished` for a connector form's Connect (the terminal UI has only the Extensions one).
    fn connect_finished(&mut self, outcome: ConnectOutcome, error: Option<ConnectFailure>) {
        self.track(Reported::ConnectorConnectFinished { from: ConnectorFrom::Extensions, outcome, error });
    }

    fn sheet_error(&mut self, r: &Reply, e: String) {
        match r {
            // The page keeps what it has; the next try comes when the page opens again.
            Reply::OlderThreads(bot, asked) => self.older_threads(bot, *asked, None),
            Reply::Models(key) => {
                self.models.insert(key.clone(), Some(vec![]));
            }
            Reply::ScopedModes(key) => {
                self.scoped_modes.remove(key);
            }
            Reply::RoutineSaved => {
                if let Some(Overlay::Routine(f)) = self.overlays.last_mut() {
                    f.saving = false;
                    f.error = Some(e);
                }
            }
            Reply::ConnectorInstalled(name) => self.connect_failed(name, ConnectFailure::Install, e),
            // It stays added: the list under the form has it from now on, and the next Connect checks it again.
            Reply::ConnectorChecked(name) => {
                self.connect_failed(name, ConnectFailure::Verify, e);
                self.refresh_sheets();
            }
            Reply::ConnectorDetails(id, check) => self.connector_loaded(id, *check, Err(&e)),
            // The keys are saved even when the check after them fails: the form says why, the page checks again.
            Reply::ConnectorKeysSaved(id) => {
                self.connector_keys_saved(id);
                self.sheet_error(&Reply::FieldsSaved, e);
            }
            Reply::FieldsSaved | Reply::SectionRenamed { .. } | Reply::ThreadRenamed { .. } => {
                match self.overlays.last_mut() {
                    Some(Overlay::Fields(f)) => {
                        f.saving = false;
                        f.error = Some(e);
                    }
                    _ => self.flash(&e),
                }
            }
            Reply::LoginKeys(_) => self.login_keys_failed(e),
            Reply::ShellVariables(login_profile) => self.shell_variables(login_profile, Err(e)),
            Reply::Auth(backend) | Reply::LoginProfiles(backend) | Reply::LoginProfileAdded(backend) => {
                for o in &mut self.overlays {
                    if let Overlay::Agent(a) = o
                        && a.backend == *backend
                    {
                        a.busy = false;
                        a.signing_in = None;
                        a.error = Some(e.clone());
                    }
                }
            }
            Reply::Registry { search, cursor } => self.with_market(|_, m| {
                if m.awaits(search, cursor.as_deref()) {
                    m.loading = false;
                    m.error = Some(e);
                }
            }),
            Reply::Skills => self.with_market(|_, m| {
                m.skills.get_or_insert_with(Vec::new);
                m.error = Some(e);
            }),
            Reply::CallEntries(call) => {
                // The call's line folds again with nothing kept, so the next `o` asks again.
                let lines: Vec<String> = self
                    .entries
                    .values()
                    .flat_map(|m| m.values())
                    .filter(|l| l.unfolds() && l.call() == Some(call.as_str()))
                    .map(|l| l.id.clone())
                    .collect();
                self.unfolded.retain(|id| !lines.contains(id));
                self.flash(&e);
            }
            Reply::ThreadEntries(thread) => self.thread_fetched(thread, Err(e)),
            Reply::Plan(task) => self.plan_read(task, Err(&e)),
            Reply::TaskWords(task) => self.task_words_read(task, Err(&e)),
            Reply::ThreadSent(task) => self.thread_sent(task, Err(e)),
            Reply::DevServerLogs(id) => self.dev_server_logs(id, Err(e)),
            Reply::SkillDetails(id) => {
                for o in &mut self.overlays {
                    if let Overlay::Skill(s) = o
                        && s.id == *id
                    {
                        s.error = Some(e.clone());
                    }
                }
            }
            Reply::BotComputers(bot) => self.bot_computers_listed(bot, Err(&e)),
            Reply::RemoteBrowse { bot, computer } => self.remote_browsed(bot, computer, Err(&e)),
            Reply::RemoteJobStopped(bot) => self.remote_job_stopped(bot, Err(e)),
            Reply::Library(bot) => {
                for o in &mut self.overlays {
                    if let Overlay::Library(l) = o
                        && l.bot == *bot
                    {
                        l.items.get_or_insert_with(Vec::new);
                    }
                }
                self.flash(&e);
            }
            Reply::Gear(backend) => {
                for o in &mut self.overlays {
                    if let Overlay::Gear(gear) = o
                        && gear.backend == *backend
                    {
                        gear.lists.get_or_insert_with(|| super::gear::GearLists {
                            skills: Vec::new(),
                            connectors: Vec::new(),
                            rules: Vec::new(),
                            plugins: Vec::new(),
                        });
                        gear.failed = true;
                    }
                }
                self.flash(&e);
            }
            Reply::Mcp(backend, login, ask_id) => {
                for o in &mut self.overlays {
                    if let Overlay::Gear(gear) = o
                        && gear.backend == *backend
                        && gear.login() == login.as_deref()
                        && gear.ask_id == *ask_id
                    {
                        gear.mcp = super::Mcp::Failed;
                    }
                }
            }
            Reply::Workflow(reply) => self.workflow_failed(reply, &e),
            Reply::MemoryEdited(_)
            | Reply::MemoryNote(_)
            | Reply::MemoryImportSources(_)
            | Reply::MemoryImported(_) => {
                self.memory_edit_failed(e);
            }
            Reply::Memory(_)
            | Reply::MemoryMain(_)
            | Reply::MemorySaved(_)
            | Reply::MemoryFile(_)
            | Reply::Routines(_) => {
                for o in &mut self.overlays {
                    match o {
                        Overlay::Memory(m) => {
                            m.busy = false;
                            m.error = Some(e.clone());
                        }
                        Overlay::Details(l) => {
                            l.routines.get_or_insert_with(Vec::new);
                        }
                        _ => {}
                    }
                }
                self.flash(&e);
            }
            _ => self.flash(&e),
        }
    }

    /// Runs `f` on the open marketplace, with the rest of the app readable beside it.
    fn with_market(&mut self, f: impl FnOnce(&Self, &mut Market)) {
        let Some(i) = self.overlays.iter().rposition(|o| matches!(o, Overlay::Market(_))) else { return };
        let overlay = match self.overlays.remove(i) {
            Overlay::Market(mut m) => {
                f(self, &mut m);
                Overlay::Market(m)
            }
            other => other,
        };
        self.overlays.insert(i, overlay);
    }

    /// Loads what every open sheet shows again, after a change.
    pub(in crate::tui) fn refresh_sheets(&mut self) {
        let mut calls: Vec<(&'static str, Value, After)> = vec![];
        let mut gear_ids = Vec::new();
        for o in &self.overlays {
            match o {
                Overlay::Memory(m) => {
                    calls.push(("memory", m.body(), After::Sheet(Reply::Memory(m.bot.clone()))));
                    if let Some(body) = m.file_body() {
                        calls.push(("memoryFile", body, After::Sheet(Reply::MemoryFile(m.bot.clone()))));
                    }
                }
                Overlay::Details(l) => {
                    calls.push(("routines", json!({"botId": l.bot}), After::Sheet(Reply::Routines(l.bot.clone()))));
                }
                Overlay::Library(l) => {
                    calls.push(("library", json!({"botId": l.bot}), After::Sheet(Reply::Library(l.bot.clone()))));
                }
                Overlay::Gear(gear) => gear_ids.push(gear.backend.clone()),
                Overlay::Market(_) | Overlay::Form(_) => {
                    calls.push(("connectors", json!({}), After::Connectors));
                    calls.push(("skills", json!({}), After::Skills));
                }
                _ => {}
            }
        }
        for backend in gear_ids {
            calls.push(("agentGear", json!({"backend": backend}), After::Sheet(Reply::Gear(backend))));
        }
        calls.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
        for (m, body, after) in calls {
            self.call(m, body, after);
        }
    }

    /// Keeps the installed lists the marketplace and the bot form show.
    pub(in crate::tui) fn set_plugins(&mut self, connectors: bool, items: Vec<Value>) -> Vec<Toggle> {
        let list = items
            .iter()
            .filter_map(|c| {
                let id = c["id"].as_str()?.to_owned();
                let name = c["name"].as_str().unwrap_or(&id).to_owned();
                Some(Toggle { id, name, on: false })
            })
            .collect();
        if connectors {
            self.plugins.0 = items;
        } else {
            self.plugins.1 = items;
        }
        list
    }
}

/// What copying a routine's curl command says about where it works.
fn webhook_copied(v: &Value) -> &'static str {
    if v["url"].is_string() {
        "Copied a curl command for the public URL (with its key)"
    } else if v["needsAccount"] == true {
        "Copied a curl command (not in an account: this computer only)"
    } else {
        "Copied a curl command (the cloud is off: this computer only)"
    }
}

/// The entries in a host reply (`callEntries`).
fn entries_of(v: &Value) -> Vec<Entry> {
    v["entries"].as_array().into_iter().flatten().filter_map(Entry::parse).map(|(_, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_webhook_says_where_it_works() {
        assert!(webhook_copied(&json!({"url": "https://x"})).contains("public URL"));
        assert!(webhook_copied(&json!({"url": null, "needsAccount": true})).contains("not in an account"));
        assert!(webhook_copied(&json!({"url": null, "needsAccount": false})).contains("the cloud is off"));
    }
}
