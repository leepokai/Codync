//! Plan threads (`docs/features/plan-threads.md`): the plan a plan thread keeps, read over its thread sheet (`P`, one
//! version at a time, `readPlan`), and the links between a plan and the working threads started from it, which the
//! thread's heading lists and `l` / `↵` open. A chat's notice of a plan opens its thread too.

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent};
use serde::Deserialize;
use serde_json::{Value, json};

use super::super::app::{App, Overlay, PlanDoc, WorkTask};
use super::super::l10n::{fill, tr};
use super::{Reply, ThreadSheet, ctrl};
use crate::analytics::reported::{OutsideThread, Reported};

/// What `readPlan` answers: one version of the plan, and every version, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRead {
    pub version: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub saved_at: i64,
    #[serde(default)]
    pub versions: Vec<PlanDoc>,
}

/// How the plan the sheet shows stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanFetched {
    Loading,
    /// The agent hasn't saved one yet.
    NoPlan,
    Failed(String),
    Loaded(PlanRead),
}

/// A plan thread's plan, over its thread sheet.
pub struct PlanSheet {
    pub bot: String,
    /// The plan thread's task.
    pub task: String,
    pub fetched: PlanFetched,
    /// Lines down from the top.
    pub scroll: usize,
    /// Set by the last draw, for clamping the scroll and paging.
    pub max_scroll: Cell<usize>,
    pub page: Cell<usize>,
}

/// The version next to `current` among `versions` (newest first): the one before it (`older`), or after it; none at
/// either end.
pub fn step_version(versions: &[PlanDoc], current: i64, older: bool) -> Option<i64> {
    let at = versions.iter().position(|v| v.version == current)?;
    let next = if older { at.checked_add(1)? } else { at.checked_sub(1)? };
    versions.get(next).map(|v| v.version)
}

/// A line of a thread's heading that opens another thread: a working thread started from this plan, or the plan this
/// working thread was started from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanLink {
    /// The task whose thread it opens.
    pub task: String,
    pub text: String,
}

/// `task`'s links: a plan's `Working · <title>` per thread started from it, a working thread's `From plan · <title> ·
/// v<version>`. `title_of` names a task by id (none: it is gone, and its line with it).
pub fn plan_links<'a>(task: &WorkTask, title_of: impl Fn(&str) -> Option<&'a str>) -> Vec<PlanLink> {
    let working = task.started.iter().filter_map(|id| {
        let title = title_of(id)?;
        Some(PlanLink { task: id.clone(), text: format!("{} · {title}", tr("Working")) })
    });
    let from = task.from_plan.as_ref().and_then(|from| {
        let title = title_of(&from.task)?;
        let text = format!("{} · v{}", fill(&tr("From plan · {title}"), &[("title", title)]), from.version);
        Some(PlanLink { task: from.task.clone(), text })
    });
    working.chain(from).collect()
}

impl App {
    /// `bot`'s task `id`, as its box has it, else as its open Details page paged it (an older thread).
    pub(in crate::tui) fn task_of(&self, bot: &str, id: &str) -> Option<&WorkTask> {
        let older = || {
            self.overlays.iter().find_map(|o| match o {
                Overlay::Details(l) if l.bot == bot => l.older.rows.iter().find(|i| i.id == id),
                _ => None,
            })
        };
        let found = || self.found_threads.iter().find(|(b, t)| b == bot && t.id == id).map(|(_, t)| t);
        self.bots.get(bot)?.work.iter().find(|i| i.id == id).or_else(older).or_else(found)
    }

    /// The links of the thread sheet `s` shows.
    pub(in crate::tui) fn thread_links(&self, s: &ThreadSheet) -> Vec<PlanLink> {
        let Some(task) = s.task(self) else { return vec![] };
        plan_links(task, |id| self.task_of(&s.bot, id).map(|t| t.title.as_str()))
    }

    /// Opens `bot`'s task `task`'s thread over what is open: a plan a chat's notice tells of, or a heading's link.
    pub(in crate::tui) fn open_plan_thread(&mut self, bot: &str, task: &str) {
        self.open_or_find_thread(bot, task, false);
    }

    /// Opens the thread of `task`; one past its bot's `work` is looked for among the older threads first, each time, as
    /// the computer may have deleted it since. `asked`: from the row its question left in the chat, counted once it opens.
    fn open_or_find_thread(&mut self, bot: &str, task: &str, asked: bool) {
        self.found_threads.retain(|(b, t)| b != bot || t.id != task);
        self.open_held_thread(bot, task, asked);
    }

    fn open_held_thread(&mut self, bot: &str, task: &str, asked: bool) {
        match self.task_of(bot, task).cloned() {
            Some(task) if task.thread.is_some() => {
                if asked {
                    self.track(Reported::OutsideThreadOpened { kind: OutsideThread::Question });
                }
                self.open_thread(bot, &task);
            }
            Some(_) => self.flash("It hasn't started yet"),
            None if self.thread_keep_days.is_some() => self.look_for_thread(bot, task, asked, None),
            None => self.flash("That thread is no longer here"),
        }
    }

    fn look_for_thread(&self, bot: &str, task: &str, asked: bool, before: Option<i64>) {
        let reply = Reply::FindThread { bot: bot.to_owned(), task: task.to_owned(), asked };
        self.sheet("olderThreads", json!({"botId": bot, "before": before}), reply);
    }

    /// A page of `bot`'s older threads came: the one looked for opens, else the page before it is asked for.
    pub(in crate::tui) fn thread_looked_for(&mut self, bot: &str, task: &str, asked: bool, page: &Value) {
        let rows: Vec<WorkTask> =
            page["threads"].as_array().into_iter().flatten().filter_map(WorkTask::parse).collect();
        let before = rows.iter().filter_map(|t| t.ended_at).min();
        if let Some(found) = rows.into_iter().find(|t| t.id == task) {
            self.found_threads.retain(|(b, t)| b != bot || t.id != task);
            self.found_threads.push((bot.to_owned(), found));
            self.open_held_thread(bot, task, asked);
        } else if page["more"] == true && before.is_some() {
            self.look_for_thread(bot, task, asked, before);
        } else {
            self.flash("That thread is no longer here");
        }
    }

    /// The thread of `bot`'s that asked, from its name in a conversation: opens it.
    pub(in crate::tui) fn open_thread_ask(&mut self, bot: &str, task: &str) {
        self.open_or_find_thread(bot, task, true);
    }

    /// `P` on a plan thread's sheet: its latest plan over it.
    pub(in crate::tui) fn open_plan(&mut self, bot: &str, task: &str) {
        self.read_plan(bot, task, None);
        self.overlays.push(Overlay::Plan(PlanSheet {
            bot: bot.to_owned(),
            task: task.to_owned(),
            fetched: PlanFetched::Loading,
            scroll: 0,
            max_scroll: Cell::default(),
            page: Cell::default(),
        }));
    }

    fn read_plan(&self, bot: &str, task: &str, version: Option<i64>) {
        let mut body = json!({"botId": bot, "taskId": task});
        if let Some(version) = version {
            body["version"] = version.into();
        }
        self.sheet("readPlan", body, Reply::Plan(task.to_owned()));
    }

    /// `readPlan` answered for plan `task`: its open sheet shows that version, says none is saved yet, or why it
    /// couldn't load.
    pub(in crate::tui) fn plan_read(&mut self, task: &str, answer: Result<&Value, &str>) {
        let fetched = match answer {
            Ok(v) => PlanRead::deserialize(v).map_or_else(|e| PlanFetched::Failed(e.to_string()), PlanFetched::Loaded),
            Err(e) if e.contains("no plan saved yet") => PlanFetched::NoPlan,
            Err(e) => PlanFetched::Failed(e.to_owned()),
        };
        for o in &mut self.overlays {
            if let Overlay::Plan(p) = o
                && p.task == task
            {
                p.fetched = fetched.clone();
                p.scroll = 0;
            }
        }
    }

    pub(in crate::tui) fn plan_key(&mut self, mut p: PlanSheet, k: KeyEvent) -> Option<Overlay> {
        let max = p.max_scroll.get();
        let half = (p.page.get() / 2).max(1);
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => return None,
            KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | 'l') => {
                let older = matches!(k.code, KeyCode::Left | KeyCode::Char('h'));
                if let PlanFetched::Loaded(read) = &p.fetched
                    && let Some(version) = step_version(&read.versions, read.version, older)
                {
                    self.read_plan(&p.bot, &p.task, Some(version));
                    p.fetched = PlanFetched::Loading;
                }
            }
            // `r`: the latest again, also after a load that failed.
            KeyCode::Char('r') => {
                self.read_plan(&p.bot, &p.task, None);
                p.fetched = PlanFetched::Loading;
            }
            KeyCode::Down | KeyCode::Char('j') => p.scroll = (p.scroll + 1).min(max),
            KeyCode::Up | KeyCode::Char('k') => p.scroll = p.scroll.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') => p.scroll = (p.scroll + half).min(max),
            KeyCode::PageUp => p.scroll = p.scroll.saturating_sub(half),
            KeyCode::Char('d') if ctrl(k) => p.scroll = (p.scroll + half).min(max),
            KeyCode::Char('u') if ctrl(k) => p.scroll = p.scroll.saturating_sub(half),
            _ => {}
        }
        Some(Overlay::Plan(p))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::{Msg, next_request, recording_host, test_app};
    use super::super::super::net::Client;
    use super::super::work::tests::{bot_with, key};
    use super::*;

    fn doc(version: i64) -> PlanDoc {
        PlanDoc { version, title: format!("v{version}"), saved_at: version }
    }

    #[test]
    fn versions_step_older_and_newer_and_stop_at_either_end() {
        let versions = [doc(3), doc(2), doc(1)];
        assert_eq!(step_version(&versions, 3, true), Some(2));
        assert_eq!(step_version(&versions, 2, false), Some(3));
        assert_eq!(step_version(&versions, 1, true), None, "the first plan has none older");
        assert_eq!(step_version(&versions, 3, false), None, "the latest has none newer");
        assert_eq!(step_version(&versions, 9, true), None, "a version it doesn't list");
    }

    #[test]
    fn a_plan_links_its_working_threads_and_a_working_thread_its_plan() {
        let plan = WorkTask::parse(&json!({"id": "p", "title": "Plan login", "status": "done", "kind": "plan",
            "started": ["w1", "gone", "w2"], "planDoc": {"version": 3, "title": "Login", "savedAt": 5}}))
        .expect("a plan");
        let titles = |id: &str| match id {
            "w1" => Some("Fix login"),
            "w2" => Some("Add tests"),
            "p" => Some("Plan login"),
            _ => None,
        };
        let links = plan_links(&plan, titles);
        let texts: Vec<&str> = links.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Working · Fix login", "Working · Add tests"], "a thread no longer here has no line");
        assert_eq!(links[1].task, "w2");
        let working = WorkTask::parse(&json!({"id": "w1", "title": "Fix login", "status": "working",
            "fromPlan": {"task": "p", "version": 2}}))
        .expect("a task");
        assert_eq!(
            plan_links(&working, titles),
            [PlanLink { task: "p".into(), text: "From plan · Plan login · v2".into() }]
        );
        let plain = WorkTask::parse(&json!({"id": "x", "title": "Other", "status": "working"})).expect("a task");
        assert_eq!(plan_links(&plain, titles), []);
    }

    fn plan_sheet(app: &App) -> &PlanSheet {
        match app.overlays.last() {
            Some(Overlay::Plan(p)) => p,
            _ => panic!("no plan is open"),
        }
    }

    #[tokio::test]
    async fn p_opens_the_plan_over_its_thread_and_the_arrows_step_through_its_versions() {
        let mut app = test_app();
        let work = json!([{"id": "p", "title": "Plan login", "status": "done", "thread": "thread-p", "talk": true,
            "kind": "plan", "planDoc": {"version": 2, "title": "Login", "savedAt": 5}}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let plan = app.bots["a"].work[0].clone();
        app.open_thread("a", &plan);
        key(&mut app, 'P');
        assert_eq!(plan_sheet(&app).fetched, PlanFetched::Loading, "it loads");
        let n = app.overlays.len();
        assert!(matches!(app.overlays.get(n - 2), Some(Overlay::Thread(_))), "over the thread");
        let read = json!({"version": 2, "title": "Login", "text": "# Login\n\nSteps", "savedAt": 5,
            "versions": [{"version": 2, "title": "Login", "savedAt": 5}, {"version": 1, "title": "First", "savedAt": 1}]});
        app.plan_read("p", Ok(&read));
        assert!(matches!(&plan_sheet(&app).fetched, PlanFetched::Loaded(r) if r.version == 2 && r.versions.len() == 2));
        app.on_key(KeyEvent::from(KeyCode::Right));
        assert!(matches!(plan_sheet(&app).fetched, PlanFetched::Loaded(_)), "nothing newer: it stays");
        app.on_key(KeyEvent::from(KeyCode::Left));
        assert_eq!(plan_sheet(&app).fetched, PlanFetched::Loading, "the older version loads");
        app.plan_read("p", Err("offline"));
        assert_eq!(plan_sheet(&app).fetched, PlanFetched::Failed("offline".into()));
        app.plan_read("p", Err("no plan saved yet"));
        assert_eq!(plan_sheet(&app).fetched, PlanFetched::NoPlan);
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(_))), "esc: back to the thread");
    }

    #[tokio::test]
    async fn a_thread_without_a_plan_saved_says_so_and_a_chat_notice_opens_the_plan_thread() {
        let mut app = test_app();
        let work = json!([{"id": "p", "title": "Plan login", "status": "working", "thread": "thread-p", "talk": true,
            "kind": "plan"}, {"id": "q", "title": "Not yet", "status": "waiting", "kind": "plan"}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        app.selected = Some("a".into());
        let plan = app.bots["a"].work[0].clone();
        app.open_thread("a", &plan);
        key(&mut app, 'P');
        assert_eq!(app.hint.take().map(|(text, _)| text).as_deref(), Some("No plan saved yet"));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(_))));
        app.overlays.clear();

        app.open_plan_thread("a", "p");
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(s)) if s.task == "p" && s.thread == "thread-p"));
        app.overlays.clear();
        app.open_plan_thread("a", "q");
        assert_eq!(app.hint.take().map(|(text, _)| text).as_deref(), Some("It hasn't started yet"));
        app.open_plan_thread("a", "gone");
        assert_eq!(app.hint.take().map(|(text, _)| text).as_deref(), Some("That thread is no longer here"));
        assert!(app.overlays.is_empty());
    }

    #[tokio::test]
    async fn a_thread_past_its_bots_work_opens_from_the_older_ones() {
        let (base, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new(&base, Some("token")), tx, String::new());
        bot_with(&mut app, &[]);
        app.thread_keep_days = Some(0);
        app.open_thread_ask("a", "old");
        assert!(app.overlays.is_empty() && app.hint.is_none(), "looked for first");
        assert!(next_request(&mut requests).await.starts_with("POST /api/olderThreads"));
        let row = |id: &str, at: i64| json!({"id": id, "title": id, "status": "done", "thread": format!("t-{id}"), "endedAt": at});
        app.thread_looked_for("a", "old", true, &json!({"threads": [row("new", 200)], "more": true}));
        assert!(app.overlays.is_empty(), "the page before comes next");
        app.thread_looked_for("a", "old", true, &json!({"threads": [row("old", 100)], "more": false}));
        assert!(
            matches!(app.overlays.last(), Some(Overlay::Thread(s)) if s.task(&app).is_some_and(|t| t.title == "old"))
        );
        app.overlays.clear();
        app.open_thread_ask("a", "old");
        assert!(app.overlays.is_empty(), "asked again: it may be deleted by now");
        app.thread_looked_for("a", "gone", true, &json!({"threads": [row("old", 100)], "more": false}));
        assert_eq!(app.hint.take().map(|(text, _)| text).as_deref(), Some("That thread is no longer here"));
    }
}
