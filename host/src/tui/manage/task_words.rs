//! A task's details (`taskWords`): what it was handed out with and what was said about it since, over its thread (`w`)
//! or over the Details page from a task that waits (`↵`).

use std::cell::Cell;

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use super::super::app::{App, Overlay, WorkTask};
use super::super::l10n::tr;
use super::{Reply, ctrl};

/// Something said about a task: who, when, and the words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub by: Who,
    /// When (ms); 0 for what a computer kept before it kept that.
    pub at: i64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    User,
    /// The task's bot; one this terminal doesn't know reads as it too.
    Bot,
    /// An outside app, by its name.
    App(String),
    Routine,
}

impl Said {
    fn of(v: &Value, text: &str) -> Self {
        let by = match (v["by"].as_str(), v["name"].as_str()) {
            (Some("user"), _) => Who::User,
            (Some("routine"), _) => Who::Routine,
            (Some("app"), Some(name)) => Who::App(name.to_owned()),
            _ => Who::Bot,
        };
        Self { by, at: v["at"].as_i64().unwrap_or_default(), text: v[text].as_str().unwrap_or_default().to_owned() }
    }

    /// Who said it: `bot` is the task's bot's name.
    pub fn who(&self, bot: &str) -> String {
        match &self.by {
            Who::User => tr("You").into_owned(),
            Who::Routine => tr("Routine").into_owned(),
            Who::App(name) => name.clone(),
            Who::Bot => bot.to_owned(),
        }
    }
}

/// How the words stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WordsFetched {
    Loading,
    Failed(String),
    /// What was said since, oldest first.
    Loaded {
        brief: Said,
        later: Vec<Said>,
    },
}

pub struct TaskWordsSheet {
    pub bot: String,
    pub task: String,
    pub title: String,
    pub fetched: WordsFetched,
    /// How often something had been said about it when its words were asked for.
    later: usize,
    /// Lines down from the top.
    pub scroll: usize,
    /// Set by the last draw, for clamping the scroll and paging.
    pub max_scroll: Cell<usize>,
    pub page: Cell<usize>,
}

impl App {
    pub(in crate::tui) fn open_task_words(&mut self, bot: &str, task: &WorkTask) {
        self.read_task_words(bot, &task.id, true);
        self.overlays.push(Overlay::TaskWords(TaskWordsSheet {
            bot: bot.to_owned(),
            task: task.id.clone(),
            title: task.title.clone(),
            fetched: WordsFetched::Loading,
            later: task.later,
            scroll: 0,
            max_scroll: Cell::default(),
            page: Cell::default(),
        }));
    }

    /// `opened`: not read again for something new.
    fn read_task_words(&self, bot: &str, task: &str, opened: bool) {
        self.sheet(
            "taskWords",
            json!({"botId": bot, "taskId": task, "opened": opened}),
            Reply::TaskWords(task.to_owned()),
        );
    }

    /// `taskWords` answered for `task`: its open page shows them, or why they couldn't load.
    pub(in crate::tui) fn task_words_read(&mut self, task: &str, answer: Result<&Value, &str>) {
        let fetched = match answer {
            Ok(v) => WordsFetched::Loaded {
                brief: Said::of(v, "brief"),
                later: v["later"].as_array().into_iter().flatten().map(|one| Said::of(one, "text")).collect(),
            },
            Err(e) => WordsFetched::Failed(e.to_owned()),
        };
        for o in &mut self.overlays {
            if let Overlay::TaskWords(p) = o
                && p.task == task
                // A read that fails takes nothing away that is there.
                && !(answer.is_err() && matches!(p.fetched, WordsFetched::Loaded { .. }))
            {
                p.fetched = fetched.clone();
            }
        }
    }

    /// `bot`'s box changed: an open page follows its task's title, and is read again when something was said about it.
    pub(in crate::tui) fn follow_task_words(&mut self, bot: &str) {
        let Some(work) = self.bots.get(bot).map(|b| &b.work) else { return };
        let mut grown = Vec::new();
        for o in &mut self.overlays {
            if let Overlay::TaskWords(p) = o
                && p.bot == bot
                && let Some(task) = work.iter().find(|task| task.id == p.task)
            {
                p.title.clone_from(&task.title);
                if p.later != task.later {
                    p.later = task.later;
                    grown.push(task.id.clone());
                }
            }
        }
        for task in grown {
            self.read_task_words(bot, &task, false);
        }
    }

    pub(in crate::tui) fn task_words_key(&mut self, mut p: TaskWordsSheet, k: KeyEvent) -> Option<Overlay> {
        let max = p.max_scroll.get();
        let half = (p.page.get() / 2).max(1);
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => return None,
            KeyCode::Char('r') if matches!(p.fetched, WordsFetched::Failed(_)) => {
                self.read_task_words(&p.bot, &p.task, false);
                p.fetched = WordsFetched::Loading;
            }
            KeyCode::Down | KeyCode::Char('j') => p.scroll = (p.scroll + 1).min(max),
            KeyCode::Up | KeyCode::Char('k') => p.scroll = p.scroll.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') => p.scroll = (p.scroll + half).min(max),
            KeyCode::PageUp => p.scroll = p.scroll.saturating_sub(half),
            KeyCode::Char('d') if ctrl(k) => p.scroll = (p.scroll + half).min(max),
            KeyCode::Char('u') if ctrl(k) => p.scroll = p.scroll.saturating_sub(half),
            _ => {}
        }
        Some(Overlay::TaskWords(p))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::{HelpSheet, Msg, next_request, recording_host, test_app};
    use super::super::super::net::Client;
    use super::super::work::tests::key;
    use super::*;

    fn page(app: &App) -> &TaskWordsSheet {
        match app.overlays.last() {
            Some(Overlay::TaskWords(p)) => p,
            _ => panic!("no task's words are open"),
        }
    }

    #[tokio::test]
    async fn a_tasks_words_open_from_its_thread_and_from_its_row_while_it_waits_and_follow_what_is_said() {
        let (url, mut host) = recording_host().await;
        let mut app = test_app();
        app.client = Client::new(&url, Some("token"));
        let bot = |later: u64, title: &str| {
            Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "Ada", "work": [
                {"id": "q", "title": title, "status": "waiting", "wait": {"kind": "next"}, "later": later},
                {"id": "w", "title": "Sync", "status": "working", "thread": "thread-w", "talk": true}]}}))
        };
        app.on_msg(bot(0, "Docs"));
        let task = app.bots["a"].work.iter().find(|t| t.id == "q").cloned().expect("it waits");
        app.work_act("a", super::super::WorkAct::Open, &task, Overlay::Help(HelpSheet::default()));
        assert_eq!((page(&app).task.as_str(), &page(&app).fetched), ("q", &WordsFetched::Loading));
        let first = next_request(&mut host).await;
        assert!(first.starts_with("POST /api/taskWords") && first.contains(r#""opened":true"#), "{first}");
        app.task_words_read("q", Err("offline"));
        assert_eq!(page(&app).fetched, WordsFetched::Failed("offline".into()));
        key(&mut app, 'r');
        assert_eq!(page(&app).fetched, WordsFetched::Loading);
        next_request(&mut host).await;
        let words = json!({"by": "routine", "at": 5, "brief": "Write them.",
            "later": [{"by": "app", "name": "Linear", "at": 7, "text": "the API too"}, {"by": "user", "text": "short"}]});
        app.task_words_read("q", Ok(&words));
        let WordsFetched::Loaded { brief, later } = &page(&app).fetched else { panic!("they show") };
        let who: Vec<_> = [brief].into_iter().chain(later).map(|said| said.who("Ada")).collect();
        assert_eq!(who, ["Routine", "Linear", "You"]);

        app.on_msg(bot(3, "Docs and site"));
        assert_eq!(page(&app).title, "Docs and site");
        let again = next_request(&mut host).await;
        assert!(again.starts_with("POST /api/taskWords") && again.contains(r#""opened":false"#), "new words: {again}");
        app.task_words_read("q", Err("offline"));
        assert!(matches!(page(&app).fetched, WordsFetched::Loaded { .. }), "what is there stays");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(matches!(app.overlays.last(), Some(Overlay::Help(_))), "esc: back to where it opened");

        app.overlays.clear();
        let live = app.bots["a"].work.iter().find(|t| t.id == "w").cloned().expect("it works");
        app.open_thread("a", &live);
        key(&mut app, 'w');
        assert_eq!(page(&app).task, "w");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(_))), "esc: back to the thread");
    }
}
