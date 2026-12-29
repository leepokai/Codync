//! The Details page's rows (what the bot does: its threads, its event box, what it does later, its routines, what
//! ended) and what the keys do to a task of the box (`docs/features/work/in-the-apps.md`).

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

#[cfg(test)]
use super::super::app::Source;
use super::super::app::{
    After, App, Background, Bot, BotWork, Confirm, ConfirmAct, GroupChat, Overlay, Sections, WorkStatus, WorkTask,
    can_cut_in, threads_at_once,
};
use super::super::l10n::tr;
use super::{DetailsPage, Scroll};
use crate::analytics::reported::{NeedsYouTarget, OutsideThread, Reported};
use crate::tui::app::{FIELDS, Field};

/// A row of the Details page.
pub enum DetailRow<'a> {
    /// A plan thread, live or ended.
    Plan(&'a WorkTask),
    /// A task a thread has: it needs the user, or works.
    Thread(&'a WorkTask),
    /// A waiting task and its place in line, from 1.
    Waiting(usize, &'a WorkTask),
    FollowUp(&'a Value),
    Routine(&'a Value),
    /// A task that ended in the last day.
    Recent(&'a WorkTask),
    /// A group chat at work: it opens its group.
    GroupChat(&'a GroupChat),
}

impl<'a> DetailRow<'a> {
    /// A live task's row: a plan's own, else a thread's.
    pub(in crate::tui) fn of(task: &'a WorkTask) -> Self {
        if task.is_plan() { Self::Plan(task) } else { Self::Thread(task) }
    }

    pub fn id(&self) -> &'a str {
        match self {
            Self::Plan(task) | Self::Thread(task) | Self::Waiting(_, task) | Self::Recent(task) => &task.id,
            Self::FollowUp(v) | Self::Routine(v) => v["id"].as_str().unwrap_or_default(),
            Self::GroupChat(chat) => &chat.group,
        }
    }

    /// It runs outside the bot's thread limit: a live thread that takes no seat, or a group chat. Its row
    /// carries the ⓘ marker.
    pub(in crate::tui) fn outside(&self) -> bool {
        match self {
            Self::Plan(task) | Self::Thread(task) => task.status.live() && !task.takes_seat(),
            Self::GroupChat(_) => true,
            Self::Waiting(..) | Self::Recent(_) | Self::FollowUp(_) | Self::Routine(_) => false,
        }
    }

    pub(super) fn task(&self) -> Option<&'a WorkTask> {
        match self {
            Self::Plan(task) | Self::Thread(task) | Self::Waiting(_, task) | Self::Recent(task) => Some(task),
            Self::FollowUp(_) | Self::Routine(_) | Self::GroupChat(_) => None,
        }
    }
}

/// A section of the Details page: its heading and rows.
pub struct DetailSection<'a> {
    /// A catalog phrase.
    pub title: &'static str,
    /// What the heading carries after its title: `2 / 3` threads of the most allowed, how many wait.
    pub count: String,
    pub rows: Vec<DetailRow<'a>>,
    /// Threads: the bot's threads not in use, one faint row each.
    pub free: usize,
}

impl DetailsPage {
    /// The page top to bottom, empty sections left out: Threads (while it has a row: the seated threads, then those
    /// outside the limit, plan threads among them, then the group chats at work; the free seats while
    /// anything is live or waiting, drawn after the seated threads), Event box, Later, Routines (always: it says when
    /// there are none), Recent.
    pub fn sections<'a>(&'a self, w: BotWork<'a>) -> Vec<DetailSection<'a>> {
        let BotWork { work, max_threads, group_chats } = w;
        let Sections { threads, outside, waiting, recent } = Sections::of(work);
        let (running, waits, most) = (threads.len() + outside.len(), waiting.len(), threads_at_once(max_threads));
        // As the host says: a thread the user started takes no seat.
        let taken = work.iter().filter(|i| i.takes_seat()).count();
        let section = |title, count, rows| DetailSection { title, count, rows, free: 0 };
        let mut out = vec![];
        // No ceiling: no Free rows, and `2 / ∞`; an idle bot shows none.
        let free =
            if running + waits + group_chats.len() > 0 { most.map_or(0, |most| most.saturating_sub(taken)) } else { 0 };
        let seated = threads.into_iter().map(DetailRow::Thread);
        let rows: Vec<_> = seated
            .chain(outside.into_iter().map(DetailRow::of))
            .chain(group_chats.iter().map(DetailRow::GroupChat))
            .collect();
        if !rows.is_empty() || free > 0 {
            let of = most.map_or_else(|| "∞".to_owned(), |most| most.to_string());
            out.push(DetailSection { free, ..section("Threads", format!("{taken} / {of}"), rows) });
        }
        if waits > 0 {
            let rows = waiting.into_iter().enumerate().map(|(i, task)| DetailRow::Waiting(i + 1, task)).collect();
            out.push(section("Event box", waits.to_string(), rows));
        }
        if !self.follow_ups.is_empty() {
            out.push(section("Later", String::new(), self.follow_ups.iter().map(DetailRow::FollowUp).collect()));
        }
        out.push(section("Routines", String::new(), self.routines.iter().flatten().map(DetailRow::Routine).collect()));
        let older = self.older.rows.iter().filter(|o| !work.iter().any(|w| w.id == o.id));
        let ended: Vec<DetailRow<'a>> = recent
            .into_iter()
            .chain(older)
            .map(|t| if t.is_plan() { DetailRow::Plan(t) } else { DetailRow::Recent(t) })
            .collect();
        if !ended.is_empty() {
            out.push(section("Recent", String::new(), ended));
        }
        out
    }

    /// Every row the cursor moves over, top to bottom.
    pub fn rows<'a>(&'a self, w: BotWork<'a>) -> Vec<DetailRow<'a>> {
        self.sections(w).into_iter().flat_map(|s| s.rows).collect()
    }

    /// The row the cursor is on.
    pub fn picked<'a>(&'a self, w: BotWork<'a>) -> Option<DetailRow<'a>> {
        self.rows(w).into_iter().nth(self.cursor)
    }

    /// Rows come and go with no key pressed: the cursor stays on the row `picked` (an id) while it is there, else
    /// where it was, on a row that exists.
    pub(in crate::tui) fn keep_cursor(&mut self, picked: Option<&str>, w: BotWork<'_>) {
        let rows = self.rows(w);
        let kept = picked.and_then(|id| rows.iter().position(|row| row.id() == id));
        self.cursor = kept.unwrap_or(self.cursor).min(rows.len().saturating_sub(1));
    }
}

/// What a key does to the task on a row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WorkAct {
    /// Its thread's transcript; for one that needs the user, the chat at its card; for one no thread took, what it was
    /// given.
    Open,
    Stop,
    First,
    CutIn,
    /// A task waiting near the usage limit starts now, beside the thread that works (`workStartAnyway`).
    StartAnyway,
    /// The bot's Settings, where Slow down near usage limit is, from a task that waits near the limit.
    UsageSetting,
    Drop,
    Retry,
}

/// What a bot's rows may offer beyond what each row holds.
#[derive(Clone, Copy, Default)]
pub struct Offers {
    /// The first in line may cut in (`can_cut_in`).
    pub cut_in: bool,
    /// The host has the usage guard's setting (`slowNearLimit`): a task it holds starts anyway, or opens the setting.
    /// An older host has no `workStartAnyway`.
    pub usage_guard: bool,
}

impl Offers {
    /// What `bot`'s rows offer; none for a bot this terminal doesn't have.
    pub fn of(bot: Option<&Bot>) -> Self {
        bot.map_or_else(Self::default, |bot| Self {
            cut_in: can_cut_in(&bot.work, bot.max_threads),
            usage_guard: bot.slow_near_limit.is_some(),
        })
    }
}

impl WorkAct {
    /// Each act's key and what the page's last line says of it.
    const KEYS: [(Self, KeyCode, &str); 8] = [
        (Self::Open, KeyCode::Enter, "↵ open"),
        (Self::Stop, KeyCode::Char('X'), "X stop"),
        (Self::StartAnyway, KeyCode::Char('S'), "S start anyway"),
        (Self::UsageSetting, KeyCode::Char('U'), "U slow down near usage limit"),
        (Self::First, KeyCode::Char('F'), "F first"),
        (Self::CutIn, KeyCode::Char('C'), "C cut in"),
        (Self::Drop, KeyCode::Char('D'), "D drop"),
        (Self::Retry, KeyCode::Char('A'), "A try again"),
    ];

    /// Whether `row` offers it, of a bot whose rows offer `offers`.
    fn offered(self, row: &DetailRow<'_>, offers: Offers) -> bool {
        match (self, row) {
            (Self::Open, DetailRow::Thread(task) | DetailRow::Recent(task)) => {
                task.thread.is_some() || task.status == WorkStatus::NeedsYou
            }
            // A plan's cards are in its own thread, never the bot's chat.
            (Self::Open, DetailRow::Plan(task)) => task.thread.is_some(),
            (Self::Stop, DetailRow::Plan(task)) => task.status.live(),
            (Self::Drop, DetailRow::Plan(task)) => task.status.ended(),
            (Self::Open, DetailRow::GroupChat(_) | DetailRow::Waiting(..))
            | (Self::Stop, DetailRow::Thread(_))
            | (Self::Drop, DetailRow::Waiting(..) | DetailRow::Recent(_)) => true,
            (Self::First, DetailRow::Waiting(place, _)) => *place > 1,
            (Self::CutIn, DetailRow::Waiting(1, _)) => offers.cut_in,
            (Self::StartAnyway | Self::UsageSetting, DetailRow::Waiting(_, task)) => {
                offers.usage_guard && task.near_limit()
            }
            (Self::Retry, DetailRow::Recent(task)) => task.can_retry(),
            _ => false,
        }
    }

    /// What `key` does on `row`.
    pub(super) fn of(key: KeyCode, row: &DetailRow<'_>, offers: Offers) -> Option<Self> {
        Self::KEYS.iter().find(|(act, code, ..)| *code == key && act.offered(row, offers)).map(|(act, ..)| *act)
    }

    /// The keys `row` offers, as the page's last line lists them; empty on a row that isn't a task's.
    pub fn keys(row: &DetailRow<'_>, offers: Offers) -> Vec<&'static str> {
        Self::KEYS.iter().filter(|(act, ..)| act.offered(row, offers)).map(|(.., keys)| *keys).collect()
    }

    /// The host call of an act that needs no question first.
    fn method(self) -> Option<&'static str> {
        match self {
            Self::First => Some("workFirst"),
            Self::Drop => Some("dropWork"),
            Self::Retry => Some("retryWork"),
            Self::StartAnyway => Some("workStartAnyway"),
            Self::Open | Self::Stop | Self::CutIn | Self::UsageSetting => None,
        }
    }
}

/// The question a first-in-line task asks when every thread is busy: which working task gives way.
pub struct CutIn {
    pub bot: String,
    /// The waiting task that cuts in.
    pub task: String,
    /// Over the tasks that give way.
    pub cursor: usize,
}

/// The threads that may give way to a task that cuts in, in the Threads section's order: only work the bot added.
pub fn giving_way(work: &[WorkTask]) -> Vec<&WorkTask> {
    Sections::of(work).threads.into_iter().filter(|i| i.gives_way()).collect()
}

/// `workCutIn`: `task` cuts in and `instead_of` gives way (none: the host picks the one that started last).
fn cut_in_body(bot: &str, task: &str, instead_of: Option<&str>) -> Value {
    let mut body = json!({"botId": bot, "taskId": task});
    if let Some(gives_way) = instead_of {
        body["insteadOf"] = gives_way.into();
    }
    body
}

impl App {
    /// `bot`'s box and the most agents it runs at once.
    pub(in crate::tui) fn box_of(&self, bot: &str) -> BotWork<'_> {
        BotWork::of(self.bots.get(bot))
    }

    /// A bot's box changed: the cursor of its open Details page stays on its row.
    pub(in crate::tui) fn keep_details_cursor(&mut self, bot: &str, before: BotWork<'_>) {
        let Some(b) = self.bots.get(bot) else { return };
        for o in &mut self.overlays {
            if let Overlay::Details(l) = o
                && l.bot == bot
            {
                let picked = l.picked(before).map(|row| row.id().to_owned());
                l.keep_cursor(picked.as_deref(), BotWork::of(Some(b)));
            }
        }
    }

    /// A key on the Details page's picked row, when it is a task's and the key is one of its own: what became of the
    /// page. `Err` hands the page back for the page's other keys.
    pub(super) fn work_key(&mut self, l: DetailsPage, k: KeyEvent) -> Result<Option<Overlay>, Box<DetailsPage>> {
        let picked = l.picked(self.box_of(&l.bot));
        let offers = Offers::of(self.bots.get(&l.bot));
        let act = picked.as_ref().and_then(|row| WorkAct::of(k.code, row, offers));
        if let (Some(WorkAct::Open), Some(DetailRow::GroupChat(chat))) = (act, &picked) {
            let group = chat.group.clone();
            self.open_group_chat(&group);
            return Ok(None);
        }
        let (Some(act), Some(task)) = (act, picked.and_then(|row| row.task().cloned())) else {
            return Err(Box::new(l));
        };
        // A thread outside the bot's seats, opened from its section.
        if act == WorkAct::Open && task.status.live() && !task.takes_seat() {
            self.track(Reported::OutsideThreadOpened { kind: OutsideThread::Thread });
        }
        let bot = l.bot.clone();
        Ok(self.work_act(&bot, act, &task, Overlay::Details(l)))
    }

    /// A group chat's row: its group's chat, where its words and cards are.
    fn open_group_chat(&mut self, group: &str) {
        self.track(Reported::OutsideThreadOpened { kind: OutsideThread::Reply });
        self.show_chat(group, None);
    }

    /// Does `act` to `task` of `bot` from `page` (the bot's Details, or the page of every bot's work): what became
    /// of the page.
    pub(super) fn work_act(&mut self, bot: &str, act: WorkAct, task: &WorkTask, page: Overlay) -> Option<Overlay> {
        if let Some(method) = act.method() {
            self.call(method, json!({"botId": bot, "taskId": task.id}), After::Nothing);
            return Some(page);
        }
        if act == WorkAct::Open && task.status == WorkStatus::NeedsYou && !task.is_plan() {
            // Its thread, which shows the card it waits on (a usage limit's resend has none); without one, its card in
            // the bot's chat, picked: on screen, and the chat's keys answer it.
            if task.thread.is_none() {
                let card = self.card_of(bot, task).map(|e| e.id.clone());
                let target = if card.is_some() { NeedsYouTarget::Card } else { NeedsYouTarget::NoCard };
                self.track(Reported::NeedsYouOpened { target });
                self.show_chat(bot, card);
                return None;
            }
            self.track(Reported::NeedsYouOpened { target: NeedsYouTarget::Thread });
        }
        self.overlays.push(page);
        match act {
            WorkAct::Open if task.status == WorkStatus::Waiting && task.thread.is_none() => {
                self.open_task_words(bot, task);
            }
            WorkAct::Open => self.open_thread(bot, task),
            WorkAct::Stop => self.confirm_stop(bot.to_owned(), task),
            WorkAct::UsageSetting => {
                self.edit_bot_of(bot);
                // At the switch itself.
                if let Some(Overlay::Form(f)) = self.overlays.last_mut()
                    && let Some(at) = FIELDS.iter().position(|field| *field == Field::SlowNearLimit)
                {
                    f.field = at;
                }
            }
            _ => self.overlays.push(Overlay::CutIn(CutIn { bot: bot.to_owned(), task: task.id.clone(), cursor: 0 })),
        }
        None
    }

    /// `X` in the chat: stops the one task a thread has, after asking; with several, the Details page lists them.
    pub(in crate::tui) fn ask_stop_work(&mut self) {
        let Some(b) = self.bot() else { return };
        let Some(background) = Background::of(&b.work) else {
            self.flash("No work");
            return;
        };
        match b.work.iter().find(|i| background.stops.as_deref() == Some(i.id.as_str())).cloned() {
            Some(task) => self.confirm_stop(b.id.clone(), &task),
            None => self.open_details(),
        }
    }

    /// Asks before stopping `task` of `bot`.
    pub(super) fn confirm_stop(&mut self, bot: String, task: &WorkTask) {
        self.overlays.push(Overlay::Confirm(Confirm {
            title: tr("Stop this task?").into_owned(),
            detail: "What it already changed stays.".into(),
            note: String::new(),
            button: "Stop",
            act: ConfirmAct::StopWork { bot, task: task.id.clone() },
            scroll: Scroll::default(),
        }));
    }

    pub(in crate::tui) fn stop_work(&mut self, bot: &str, task: &str) {
        self.call("stopWork", json!({"botId": bot, "taskId": task}), After::Nothing);
        self.flash("Stopping…");
    }

    pub(in crate::tui) fn cut_in_key(&mut self, mut c: CutIn, k: KeyEvent) -> Option<Overlay> {
        let threads = giving_way(self.box_of(&c.bot).work);
        let last = threads.len().saturating_sub(1);
        c.cursor = c.cursor.min(last);
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => return None,
            KeyCode::Down | KeyCode::Char('j') => c.cursor = (c.cursor + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => c.cursor = c.cursor.saturating_sub(1),
            KeyCode::Enter => {
                let body = cut_in_body(&c.bot, &c.task, threads.get(c.cursor).map(|i| i.id.as_str()));
                self.call("workCutIn", body, After::Nothing);
                return None;
            }
            _ => {}
        }
        Some(Overlay::CutIn(c))
    }
}

#[cfg(test)]
pub(in crate::tui) mod tests {
    use super::super::super::app::{Msg, Threads, test_app};
    use super::*;
    use crossterm::event::KeyModifiers;

    pub(in crate::tui) fn key(app: &mut App, c: char) {
        let modifiers = if c.is_uppercase() { KeyModifiers::SHIFT } else { KeyModifiers::NONE };
        app.on_key(KeyEvent::new(KeyCode::Char(c), modifiers));
    }

    /// `task` as a routine's run.
    fn run_of(task: &WorkTask) -> WorkTask {
        WorkTask { id: "run".into(), source: Some(Source::Routine), ..task.clone() }
    }

    fn hint(app: &mut App) -> String {
        app.hint.take().map(|(text, _)| text).unwrap_or_default()
    }

    /// A bot `a`, selected, with these tasks (id, status), each `Fix login` of thread `thread-<id>`.
    pub(in crate::tui) fn bot_with(app: &mut App, tasks: &[(&str, &str)]) {
        let work: Vec<Value> = tasks
            .iter()
            .map(|(id, status)| {
                let thread = if *status == "waiting" { Value::Null } else { format!("thread-{id}").into() };
                json!({"id": id, "title": "Fix login", "status": status, "thread": thread})
            })
            .collect();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        app.selected = Some("a".into());
    }

    /// The Details page of bot `a`, with a follow-up `f` and a routine `r`.
    fn details(app: &mut App) {
        app.overlays.push(Overlay::Details(DetailsPage {
            bot: "a".into(),
            routines: Some(vec![json!({"id": "r", "name": "Morning"})]),
            follow_ups: vec![json!({"id": "f", "note": "Check the build"})],
            ..Default::default()
        }));
    }

    fn page(app: &App) -> &DetailsPage {
        let Some(Overlay::Details(l)) = app.overlays.last() else { panic!("the Details page is open") };
        l
    }

    /// The id of the row the cursor is on.
    fn on_row(app: &App) -> String {
        page(app).picked(app.box_of("a")).map(|row| row.id().to_owned()).unwrap_or_default()
    }

    /// Moves the cursor to row `id`.
    fn pick(app: &mut App, id: &str) {
        let at = page(app).rows(app.box_of("a")).iter().position(|row| row.id() == id).expect("a row");
        let Some(Overlay::Details(l)) = app.overlays.last_mut() else { panic!("the Details page is open") };
        l.cursor = at;
    }

    const BOX: [(&str, &str); 7] = [
        ("w1", "working"),
        ("n", "needsYou"),
        ("w2", "working"),
        ("q1", "waiting"),
        ("q2", "waiting"),
        ("ok", "done"),
        ("bad", "failed"),
    ];

    #[tokio::test]
    async fn the_page_lists_its_sections_in_order_and_numbers_what_waits() {
        let mut app = test_app();
        bot_with(&mut app, &BOX);
        details(&mut app);
        let work = app.box_of("a");
        let listed = |max_threads| {
            let sections = page(&app).sections(BotWork { max_threads, ..work });
            sections
                .iter()
                .map(|s| {
                    let rows: Vec<String> = s
                        .rows
                        .iter()
                        .map(|row| match row {
                            DetailRow::Waiting(place, task) => format!("{place}:{}", task.id),
                            row => row.id().to_owned(),
                        })
                        .collect();
                    format!("{} [{}] {} +{}", s.title, s.count, rows.join(" "), s.free)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            listed(work.max_threads),
            [
                "Threads [3 / 3] n w1 w2 +0",
                "Event box [2] 1:q1 2:q2 +0",
                "Later [] f +0",
                "Routines [] r +0",
                "Recent [] ok bad +0"
            ],
            "what needs you first; no maxThreads from the host counts 3"
        );
        assert_eq!(
            listed(Some(Threads::AtMost(5)))[0],
            "Threads [3 / 5] n w1 w2 +2",
            "a free row per thread not in use"
        );
        assert_eq!(
            listed(Some(Threads::AtMost(1)))[0],
            "Threads [3 / 1] n w1 w2 +0",
            "right after the ceiling was lowered"
        );
        assert_eq!(listed(Some(Threads::Unlimited))[0], "Threads [3 / ∞] n w1 w2 +0", "no ceiling: no free rows");

        // An idle bot has no row of free threads, and nothing of the box.
        bot_with(&mut app, &[("ok", "done")]);
        let titles: Vec<&str> = page(&app).sections(app.box_of("a")).iter().map(|s| s.title).collect();
        assert_eq!(titles, ["Later", "Routines", "Recent"]);
        // Only waiting: the threads show their free rows over the box.
        bot_with(&mut app, &[("q1", "waiting")]);
        let sections = page(&app).sections(app.box_of("a"));
        assert_eq!((sections[0].title, sections[0].count.as_str(), sections[0].free), ("Threads", "0 / 3", 3));
        assert_eq!(sections[1].title, "Event box");
    }

    #[tokio::test]
    async fn threads_that_take_no_seat_and_group_chats_are_listed_under_threads_after_the_seated_ones() {
        let mut app = test_app();
        let group = json!({"type": "bot", "bot": {"id": "g", "name": "Crew", "kind": "group", "members": ["a"]}});
        app.on_msg(Msg::Event(group));
        let work = json!([
            {"id": "u", "title": "Mine", "status": "working", "thread": "thread-u", "seat": false},
            {"id": "b", "title": "Fix login", "status": "working", "thread": "thread-b", "seat": true},
        ]);
        let chats = json!([{"group": "g", "status": "working", "activity": "Reading", "startedAt": 1}]);
        let bot = json!({"id": "a", "name": "A", "work": work, "maxThreads": 3, "groupChats": chats});
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": bot})));
        app.selected = Some("a".into());
        details(&mut app);
        let sections = page(&app).sections(app.box_of("a"));
        let listed: Vec<(&str, String, Vec<&str>, usize)> = sections
            .iter()
            .map(|s| (s.title, s.count.clone(), s.rows.iter().map(DetailRow::id).collect(), s.free))
            .collect();
        assert_eq!(
            listed[0],
            ("Threads", "1 / 3".into(), vec!["b", "u", "g"], 2),
            "seated, then no seat, then group chats (the cursor's order); the count is the seats"
        );
        assert_eq!(listed[1].0, "Later", "no section of their own");
        let outside: Vec<bool> = sections[0].rows.iter().map(DetailRow::outside).collect();
        assert_eq!(outside, [false, true, true]);
        pick(&mut app, "g");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(app.selected.as_deref(), Some("g"), "a group chat's row opens its group");
        assert!(app.overlays.is_empty());

        // Only a thread that takes no seat, with no ceiling: Threads has its row.
        let mine = [WorkTask::list(&work)[0].clone()];
        let empty = DetailsPage::default();
        let sections = empty.sections(BotWork { work: &mine, max_threads: Some(Threads::Unlimited), group_chats: &[] });
        assert_eq!((sections[0].title, sections[0].count.as_str(), sections[0].rows.len()), ("Threads", "0 / ∞", 1));
    }

    #[test]
    fn a_group_chat_says_what_it_does() {
        let reply = |status: &str, activity: &str| {
            GroupChat::list(&json!([{"group": "g", "status": status, "activity": activity}])).remove(0)
        };
        assert_eq!(reply("working", "Reading").line(), "Reading");
        assert_eq!(reply("working", "").line(), "Replying in the group");
        assert_eq!(reply("needsYou", "Reading").line(), "Needs you");
    }

    #[test]
    fn the_seats_in_use_are_what_the_host_says() {
        let page = DetailsPage::default();
        let task = |id: &str, status: &str, seat: Option<bool>| json!({"id": id, "title": "Fix login", "status": status, "thread": format!("thread-{id}"), "seat": seat});
        let box_of = |asking: bool| {
            WorkTask::list(&json!([
                task("w", "working", Some(true)),
                task("n", "needsYou", Some(asking)),
                task("q", "waiting", None)
            ]))
        };
        let threads = |work: &[WorkTask]| {
            let sections = page.sections(BotWork { work, max_threads: Some(Threads::AtMost(2)), group_chats: &[] });
            (sections[0].count.clone(), sections[0].free, can_cut_in(work, Some(Threads::AtMost(2))))
        };
        assert_eq!(threads(&box_of(true)), ("2 / 2".into(), 0, true), "the asking thread keeps its seat");
        let work = box_of(false);
        assert_eq!(threads(&work), ("1 / 2".into(), 1, false), "an older host lent it: a free seat, nothing gives way");
        let older: Vec<WorkTask> = work.into_iter().map(|i| WorkTask { seat: None, ..i }).collect();
        assert_eq!(threads(&older), ("2 / 2".into(), 0, true), "an older host's: every live task takes one");
    }

    #[test]
    fn only_a_task_holding_a_seat_gives_way() {
        let task = |id: &str, seat: Option<bool>| json!({"id": id, "title": "Fix login", "status": "working", "thread": format!("thread-{id}"), "seat": seat});
        let work = WorkTask::list(&json!([task("own", Some(true)), task("user", Some(false)), task("old", None)]));
        let ids: Vec<&str> = giving_way(&work).into_iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["own", "old"], "a thread the user started never gives way; an older host doesn't say");
    }

    #[test]
    fn each_row_offers_its_own_keys() {
        use WorkAct::{CutIn, Drop, First, Open, Retry, Stop};
        let task = |status: &str, thread: bool| {
            let v = json!({"id": "i", "title": "Fix login", "status": status, "thread": thread.then_some("thread-1")});
            WorkTask::list(&json!([v])).remove(0)
        };
        let (working, asks, waiting) = (task("working", true), task("needsYou", true), task("waiting", false));
        let (done, failed, stopped) = (task("done", true), task("failed", false), task("stopped", true));
        let acts = |row: &DetailRow<'_>, full: bool| {
            let keys = [KeyCode::Enter, KeyCode::Char('X'), KeyCode::Char('F'), KeyCode::Char('C')];
            let keys = keys.into_iter().chain([KeyCode::Char('D'), KeyCode::Char('A'), KeyCode::Char('x')]);
            keys.filter_map(|key| WorkAct::of(key, row, Offers { cut_in: full, usage_guard: true })).collect::<Vec<_>>()
        };
        assert_eq!(acts(&DetailRow::Thread(&working), true), [Open, Stop]);
        assert_eq!(acts(&DetailRow::Thread(&asks), false), [Open, Stop]);
        assert_eq!(
            acts(&DetailRow::Waiting(1, &waiting), true),
            [Open, CutIn, Drop],
            "first in line, every thread busy"
        );
        assert_eq!(
            acts(&DetailRow::Waiting(1, &waiting), false),
            [Open, Drop],
            "a thread is free: it starts by itself"
        );
        assert_eq!(acts(&DetailRow::Waiting(2, &waiting), true), [Open, First, Drop], "only the first cuts in");
        assert_eq!(acts(&DetailRow::Recent(&done), true), [Open, Drop]);
        assert_eq!(acts(&DetailRow::Recent(&failed), true), [Drop, Retry], "no thread took it: nothing to open");
        assert_eq!(acts(&DetailRow::Recent(&stopped), true), [Open, Drop, Retry]);
        // A routine's run is tried again too.
        let run = WorkTask { source: Some(Source::Routine), ..failed.clone() };
        assert_eq!(acts(&DetailRow::Recent(&run), true), [Drop, Retry]);
        // Only work the bot added gives way to a task that cuts in.
        let live = [
            WorkTask { id: "w".into(), ..working.clone() },
            run_of(&working),
            WorkTask { id: "n".into(), ..asks.clone() },
        ];
        assert_eq!(giving_way(&live).iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["n", "w"]);
        let routine = json!({"id": "r"});
        assert_eq!(acts(&DetailRow::Routine(&routine), true), [], "a routine's keys are its own");
        assert_eq!(acts(&DetailRow::FollowUp(&routine), true), []);

        assert_eq!(
            WorkAct::keys(&DetailRow::Waiting(2, &waiting), Offers { cut_in: true, usage_guard: true }),
            ["↵ open", "F first", "D drop"]
        );
        assert_eq!(
            WorkAct::keys(&DetailRow::Thread(&working), Offers { cut_in: true, usage_guard: true }),
            ["↵ open", "X stop"]
        );
        assert_eq!(
            WorkAct::keys(&DetailRow::Recent(&failed), Offers { cut_in: true, usage_guard: true }),
            ["D drop", "A try again"]
        );
        assert_eq!(WorkAct::keys(&DetailRow::Routine(&routine), Offers { cut_in: true, usage_guard: true }), [""; 0]);
        let methods = [First, Drop, Retry, Open, Stop, CutIn].map(WorkAct::method);
        assert_eq!(methods, [Some("workFirst"), Some("dropWork"), Some("retryWork"), None, None, None]);
        assert_eq!(cut_in_body("a", "q1", Some("w2")), json!({"botId": "a", "taskId": "q1", "insteadOf": "w2"}));
        assert_eq!(cut_in_body("a", "q1", None), json!({"botId": "a", "taskId": "q1"}), "the host picks");
    }

    #[tokio::test]
    async fn a_task_waiting_near_the_usage_limit_starts_anyway_or_opens_the_setting() {
        let mut app = test_app();
        let work = json!([
            {"id": "w", "title": "Fix login", "status": "working", "thread": "thread-w"},
            {"id": "q", "title": "Docs", "status": "waiting", "wait": {"kind": "usage", "agent": "Claude Code"}},
        ]);
        let bot = json!({"id": "a", "name": "A", "work": work, "maxThreads": 3, "slowNearLimit": true, "slowNearLimitPercent": 75});
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": bot})));
        app.selected = Some("a".into());
        let waiting = app.bots["a"].work[1].clone();
        assert_eq!(waiting.line(), "Waiting: Claude Code usage near limit");
        let row = DetailRow::Waiting(1, &waiting);
        let offers = Offers::of(app.bots.get("a"));
        assert_eq!(WorkAct::keys(&row, offers), ["↵ open", "S start anyway", "U slow down near usage limit", "D drop"]);
        // Behind another, it may still go first.
        let second = DetailRow::Waiting(2, &waiting);
        assert_eq!(
            WorkAct::keys(&second, offers),
            ["↵ open", "S start anyway", "U slow down near usage limit", "F first", "D drop"]
        );
        // One that gave way earlier (`cutIn`) and now waits for usage offers the same.
        let mut gave_way = waiting.clone();
        gave_way.cut_in = true;
        assert_eq!(
            WorkAct::keys(&DetailRow::Waiting(1, &gave_way), offers)[..3],
            ["↵ open", "S start anyway", "U slow down near usage limit"]
        );
        // An older host has no Start anyway (its cut-in would close a thread) and no setting to open.
        let old = Offers { usage_guard: false, ..offers };
        assert_eq!(WorkAct::keys(&row, old), ["↵ open", "D drop"]);
        assert_eq!(WorkAct::keys(&second, old), ["↵ open", "F first", "D drop"]);
        assert_eq!(WorkAct::method(WorkAct::StartAnyway), Some("workStartAnyway"));
        details(&mut app);
        pick(&mut app, "q");
        key(&mut app, 'U');
        let Some(Overlay::Form(f)) = app.overlays.last() else { panic!("the bot's Settings are open") };
        assert_eq!((f.current(), f.slow_near_limit.map(|b| b.on)), (Field::SlowNearLimit, Some(true)), "at the switch");
    }

    #[tokio::test]
    async fn the_keys_open_ask_and_steer_from_the_picked_row() {
        let mut app = test_app();
        bot_with(&mut app, &BOX);
        details(&mut app);
        assert_eq!(on_row(&app), "n", "what needs you is first");

        // A working row: its transcript, and X asks before it stops.
        pick(&mut app, "w2");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(s)) if s.thread == "thread-w2" && s.task == "w2"));
        key(&mut app, 'X');
        let asked = |app: &App| match app.overlays.last() {
            Some(Overlay::Confirm(Confirm { act: ConfirmAct::StopWork { bot, task }, .. })) => format!("{bot} {task}"),
            _ => String::new(),
        };
        assert_eq!(asked(&app), "a w2", "from the transcript: that task");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(_))), "cancelled: the transcript stays");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        key(&mut app, 'X');
        assert_eq!(asked(&app), "a w2", "from its row");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(hint(&mut app), "Stopping…");
        assert_eq!(on_row(&app), "w2", "back on the page");

        // The first in line cuts in: it asks which thread gives way, what needs you first.
        pick(&mut app, "q2");
        key(&mut app, 'C');
        assert!(matches!(app.overlays.last(), Some(Overlay::Details(_))), "only the first in line cuts in");
        pick(&mut app, "q1");
        key(&mut app, 'C');
        let choice = |app: &App| match app.overlays.last() {
            Some(Overlay::CutIn(c)) => Some((c.task.clone(), c.cursor)),
            _ => None,
        };
        assert_eq!(choice(&app), Some(("q1".into(), 0)));
        for _ in 0..5 {
            key(&mut app, 'j');
        }
        assert_eq!(choice(&app), Some(("q1".into(), 2)), "one row per thread");
        app.on_key(KeyEvent::from(KeyCode::Esc));
        assert_eq!(on_row(&app), "q1", "cancelled: nothing gives way");
        key(&mut app, 'C');
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(on_row(&app), "q1", "chosen: the page again");

        // First, Drop and Try again leave the page open; a routine's row keeps its own keys.
        for (row, keys) in [("q2", "FD"), ("bad", "AD"), ("ok", "D")] {
            pick(&mut app, row);
            keys.chars().for_each(|c| key(&mut app, c));
            assert_eq!(on_row(&app), row);
        }
        pick(&mut app, "r");
        key(&mut app, 'D');
        key(&mut app, 'x');
        assert!(matches!(
            app.overlays.last(),
            Some(Overlay::Confirm(Confirm { act: ConfirmAct::DeleteRoutine(..), .. }))
        ));
        app.on_key(KeyEvent::from(KeyCode::Esc));

        // With a thread free nothing has to give way: C asks nothing.
        bot_with(&mut app, &[("w1", "working"), ("q1", "waiting")]);
        pick(&mut app, "q1");
        key(&mut app, 'C');
        assert!(matches!(app.overlays.last(), Some(Overlay::Details(_))));

        // What needs you opens its thread, which shows the card it waits on: a usage limit's resend has none in the
        // chat, so the chat would show nothing.
        bot_with(&mut app, &BOX);
        pick(&mut app, "n");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(s)) if s.thread == "thread-n" && s.task == "n"));
    }

    #[tokio::test]
    async fn work_that_needs_you_without_a_thread_opens_at_its_own_card_and_its_keys_answer_it() {
        let mut app = test_app();
        bot_with(&mut app, &BOX);
        let work = json!([{"id": "n", "title": "Fix login", "status": "needsYou", "thread": null, "card": {"id": "its"}},
            {"id": "w1", "title": "Fix login", "status": "working", "thread": "thread-w1"}]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        let allow = json!([{"optionId": "ok", "name": "Allow", "kind": "allow_once"}]);
        // Its card, and a newer one of other work below it.
        for (id, seq, task) in [("its", 1, "n"), ("newer", 2, "w1")] {
            let data = json!({"status": "pending", "task": task, "title": "Edit", "options": allow});
            let entry = json!({"id": id, "botId": "a", "seq": seq, "kind": "permission", "turn": seq, "data": data});
            app.on_msg(Msg::Event(json!({"type": "entry", "entry": entry})));
        }
        details(&mut app);
        pick(&mut app, "n");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(app.pick.as_deref(), Some("its"));
        key(&mut app, 'y');
        assert!(app.answering.contains_key("its") && !app.answering.contains_key("newer"));
    }

    #[tokio::test]
    async fn plans_list_under_threads_outside_the_limit_and_open_their_own_thread() {
        let mut app = test_app();
        let work = json!([
            {"id": "w", "title": "Fix login", "status": "working", "thread": "thread-w"},
            {"id": "old", "title": "Plan docs", "status": "done", "thread": "thread-old", "kind": "plan"},
            {"id": "p", "title": "Plan login", "status": "needsYou", "thread": "thread-p", "kind": "plan",
                "startCard": true, "seat": false},
            {"id": "d", "title": "Done", "status": "done", "thread": "thread-d"},
            {"id": "o", "title": "Plan sync", "status": "done", "thread": "thread-o", "kind": "plan", "seat": false,
                "planOpen": true},
        ]);
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
        app.selected = Some("a".into());
        details(&mut app);
        let listed: Vec<String> = page(&app)
            .sections(app.box_of("a"))
            .iter()
            .map(|s| format!("{} {}", s.title, s.rows.iter().map(DetailRow::id).collect::<Vec<_>>().join(" ")))
            .collect();
        // A plan takes no seat: it lists after the seated threads while it works or waits to be started (`o`), and
        // with the rest once it ended (work started from it).
        assert_eq!(listed, ["Threads w p o", "Later f", "Routines r", "Recent old d"]);
        assert_eq!(app.bots["a"].work[4].line(), "Planning", "an open plan isn't done");
        assert!(app.bots["a"].work[2].start_card, "its start card waits");
        let offers = Offers::default();
        let plan = |id: &str| app.bots["a"].work.iter().find(|t| t.id == id).cloned().expect("a plan");
        assert_eq!(WorkAct::keys(&DetailRow::Plan(&plan("p")), offers), ["↵ open", "X stop"]);
        assert_eq!(WorkAct::keys(&DetailRow::Plan(&plan("old")), offers), ["↵ open", "D drop"]);
        // A plan that needs you opens its own thread, where its card is: not the bot's chat.
        pick(&mut app, "p");
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(matches!(app.overlays.last(), Some(Overlay::Thread(s)) if s.task == "p"));
    }

    #[tokio::test]
    async fn the_cursor_stays_on_its_row_while_the_box_changes() {
        let mut app = test_app();
        bot_with(&mut app, &[("w1", "working"), ("q1", "waiting")]);
        details(&mut app);
        pick(&mut app, "r");
        bot_with(&mut app, &BOX);
        assert_eq!(on_row(&app), "r", "rows came in above it");
        pick(&mut app, "q1");
        bot_with(&mut app, &[("q1", "working"), ("w1", "done")]);
        assert_eq!(on_row(&app), "q1", "it began: now a thread");
        bot_with(&mut app, &[]);
        assert_eq!(on_row(&app), "f", "it is gone: a row that exists");
    }

    #[tokio::test]
    async fn b_opens_the_details_and_x_stops_the_one_task_a_thread_has() {
        let mut app = test_app();
        bot_with(&mut app, &[]);
        key(&mut app, 'X');
        assert_eq!(hint(&mut app), "No work");
        assert!(app.overlays.is_empty(), "nothing to stop, nothing asked");
        key(&mut app, 'B');
        assert!(matches!(app.overlays.pop(), Some(Overlay::Details(l)) if l.bot == "a"), "B is the bot's Details");

        bot_with(&mut app, &[("w1", "working"), ("q1", "waiting")]);
        // Typing: the letters are the message's.
        app.typing = true;
        key(&mut app, 'B');
        key(&mut app, 'X');
        assert!(app.overlays.is_empty());
        assert_eq!(app.drafts["a"].text, "BX");
        app.typing = false;

        key(&mut app, 'X');
        assert!(
            matches!(app.overlays.pop(), Some(Overlay::Confirm(Confirm { act: ConfirmAct::StopWork { task, .. }, .. })) if task == "w1"),
            "one task a thread has: asked once"
        );
        bot_with(&mut app, &[("w1", "working"), ("w2", "working")]);
        key(&mut app, 'X');
        assert!(matches!(app.overlays.pop(), Some(Overlay::Details(_))), "several: the page lists them");
        bot_with(&mut app, &[("q1", "waiting")]);
        key(&mut app, 'X');
        assert!(matches!(app.overlays.pop(), Some(Overlay::Details(_))), "only waiting: the page");
    }
}
