//! A task's thread: its thread's transcript, with what the thread put in the bot's chat (a card, a file, an artifact)
//! drawn as the chat draws it, and the composer that writes to it, or why it takes no message.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::text::{Line, Span};

use super::super::app::{App, Entry, Folder, Kind, ThreadItem, WorkStatus, WorkTask, tilde};
use super::super::l10n::{self, fill, tr};
use super::super::manage::{Fetched, PlanLink, ThreadSheet};
use super::super::md::{self, truncate};
use super::buffer::{centered, frame_box, hline, put, put_line, put_lines, put_text, rput, u};
use super::chat::{composer_lines, file_names};
use super::conversation::held_word;
use super::foot::draw_keys;
use super::queue::{QueueKeys, draw_queued, queued_rows};
use super::set_cursor;
use super::step::{push_nested, thread_user_step};
use super::style::theme;
use super::time::elapsed;
use super::transcript::{shared_entry_lines, thread_capsule_lines, thread_request_lines, thread_talks_lines};
use super::work::{mark, pull_style, standing};
use crate::chat::work::pull::{Checks, Pull, State};
use crate::usage::{Level, Ring};
use codync_mem::compaction::Threshold;

/// A thread's plan ring as the heading says it, "Weekly 42% used", its window named as the apps' Usage names it
/// ("Session" for the 5-hour one, the model for a model's own week): amber near the limit, coral used up; grey, then
/// "(out of date)", when its agent's checks fail, as the apps grey a stale ring.
fn plan_spans(plan: &Ring) -> Vec<Span<'static>> {
    let t = theme();
    let secondary = t.secondary.patch(t.panel);
    let style = match plan.level {
        _ if plan.out_of_date => secondary,
        Level::Low => secondary,
        Level::Near => t.amber.patch(t.panel),
        Level::Exhausted => t.dot_failed.patch(t.panel),
    };
    let used = fill(&tr("{percent}% used"), &[("percent", &plan.percent.to_string())]);
    let mut spans = vec![Span::styled(format!("{} {used}", tr(window_title(&plan.label))), style)];
    if plan.out_of_date {
        spans.push(Span::styled(format!(" ({})", tr("Out of date").to_lowercase()), secondary));
    }
    spans
}

/// "Session" for the 5-hour window, "Opus" for "Weekly · Opus", else the label (the apps' `windowTitle`).
fn window_title(label: &str) -> &str {
    if label == "5-hour" {
        return "Session";
    }
    label.split_once(" · ").map_or(label, |(_, model)| model)
}

/// A plan thread's heading lines under how it stands: that it only reads, and that the OS sandbox holds it where its
/// host says so; then, on a plan or a working thread started from one, a line per link (`picked`: the one `l` picked,
/// which `↵` opens).
fn plan_heading(task: &WorkTask, links: &[PlanLink], picked: Option<usize>, width: usize) -> Vec<Line<'static>> {
    let t = theme();
    let mut out = vec![];
    if task.is_plan() {
        let mut line = vec![Span::styled(format!("▤ {}", tr("Planning · read only")), t.secondary.patch(t.panel))];
        if task.sandboxed {
            line.push(Span::styled(format!(" · {}", tr(super::super::app::PLAN_HOLD)), t.dim.patch(t.panel)));
        }
        out.extend(md::wrap(&line, width, &[], &[Span::raw("  ")]));
    }
    for (i, link) in links.iter().enumerate() {
        let on = picked == Some(i);
        let (mark, mark_style, style) = if on { ("▌", t.amber, t.bold) } else { ("↳", t.dim, t.secondary) };
        out.push(Line::from(vec![
            Span::styled(format!("{mark} "), mark_style.patch(t.panel)),
            Span::styled(link.text.clone(), style.patch(t.panel)),
        ]));
    }
    out
}

/// What a thread was told shows this many lines until `T` unfolds it.
const TOLD_LINES: usize = 6;

/// Where a task's thread works, for its transcript's heading in `room` cells: the branch of its worktree while it has
/// one, else its folder, cut in the middle so its last name stays ("Own folder" for the one Codync made for it).
fn place(app: &App, task: &WorkTask, room: usize) -> Option<String> {
    let branch = task.branch.as_ref().map(|branch| truncate(&format!("⎇ {branch}"), room));
    branch.or_else(|| {
        Some(match task.folder.as_ref()? {
            Folder::Own => truncate(&tr("Own folder"), room),
            Folder::Path(folder) => md::truncate_path(&tilde(folder, &app.home), room),
            Folder::Remote(folder) => md::truncate_path(folder, room),
        })
    })
}

/// The pull request a task's thread is tied to, for its heading: its number, then its state and its checks' mark.
fn pull_words(pr: &Pull) -> (String, String) {
    let state = match pr.state {
        State::Open => tr("In review"),
        State::Draft => tr("Draft"),
        State::Merged => tr("Merged"),
        State::Closed => tr("Closed"),
    };
    let checks = pr.checks.map_or("", |checks| match checks {
        Checks::Passing => " ✓",
        Checks::Failing => " ✗",
        Checks::Pending => " …",
    });
    (format!("#{}", pr.number), format!("{state}{checks}"))
}

/// What the transcript's keys are for.
#[derive(Clone, Copy)]
enum Keys {
    /// The composer's: the message waits behind a turn that runs.
    Typing,
    /// What the thread put in the chat is picked: `opens` an artifact, `saves` its file or artifact.
    Picked { opens: bool, saves: bool },
    /// A conversation's capsule is picked: `↵` opens it.
    Conversation,
    /// A link of the heading is picked.
    Link,
    /// The page's, with `tab` when it has such entries.
    Reading { lines: bool },
}

/// What the page's keys do about its fallback: `X` cancels a resend that waits for a limit to reset (instead of
/// stopping), `b` switches back while it runs on a fallback, `F` follows the bot while it's pinned.
#[derive(Clone, Copy, Default)]
struct FallbackKeys {
    resend: bool,
    back: bool,
    follow: bool,
}

impl FallbackKeys {
    fn of(task: &WorkTask) -> Self {
        Self { resend: task.limit_reset().is_some(), back: task.fallback.is_some(), follow: task.pinned }
    }
}

/// What the page's keys change of the thread's settings: `change`, `m` / `v` / `c` its permissions, Fast mode and
/// summarize setting; `follow`, `U` the bot's settings again, where it keeps any of its own; `apply`, `V` the mode that
/// waits for its next turn, now.
#[derive(Clone, Copy, Default)]
struct OptionKeys {
    change: bool,
    follow: bool,
    apply: bool,
}

impl OptionKeys {
    fn of(app: &App, task: &WorkTask) -> Self {
        app.thread_options_of(task).map_or_else(Self::default, |p| Self {
            change: true,
            follow: p.own,
            apply: p.waits.is_some(),
        })
    }
}

/// What a plan thread's page offers: `plan`, its plan, which `P` shows; `links`, heading links `l` picks.
#[derive(Clone, Copy, Default)]
struct PlanKeys {
    plan: bool,
    links: bool,
}

/// The transcript's keys, on its last line; `pr`: the thread is tied to a pull request, which `p` opens; `renames`: `R`
/// names it anew; `fallback`: what it does about its fallback; `plan`: what it has of a plan's; `options`: what it changes
/// of its settings.
fn thread_keys(
    live: bool,
    pr: bool,
    renames: bool,
    keys: Keys,
    fallback: FallbackKeys,
    plan: PlanKeys,
    options: OptionKeys,
) -> String {
    let lines = match keys {
        Keys::Typing => {
            return if live { "↵ send after this reply · esc back" } else { "↵ send · esc back" }.to_owned();
        }
        Keys::Picked { opens, saves } => {
            let own = [opens.then_some("o open"), saves.then_some("f download")];
            let line = own.into_iter().flatten().chain(["↵ show in the chat", "tab/⇧tab next", "esc back"]);
            return line.collect::<Vec<_>>().join(" · ");
        }
        Keys::Conversation => return "↵ open · tab/⇧tab next · esc back".to_owned(),
        Keys::Link => return "↵ open · l next · esc back".to_owned(),
        Keys::Reading { lines } => lines,
    };
    let stop = if fallback.resend { Some("X cancel the resend") } else { live.then_some("X stop") };
    let keys = [
        stop,
        options.apply.then_some("V stop and apply now"),
        fallback.back.then_some("b switch back"),
        fallback.follow.then_some("F follow the bot"),
        options.change.then_some("m permissions · v Fast · c summarize"),
        options.follow.then_some("U use the bot's settings"),
        plan.plan.then_some("P plan"),
        plan.links.then_some("l links"),
        lines.then_some("tab cards and files"),
        pr.then_some("p open pull request"),
        renames.then_some("R rename"),
        Some("w details"),
        Some("T full text · ↑↓ scroll · esc close"),
    ];
    keys.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The thread's composer over `bottom`, under the messages that wait for their turn, as in a chat. Where it starts.
fn thread_composer(buf: &mut Buffer, inner: Rect, app: &App, s: &ThreadSheet, bottom: u16) -> u16 {
    let t = theme();
    let (lines, cursor) = composer_lines(&s.draft, usize::from(inner.width.saturating_sub(3)));
    let rows = lines.len().clamp(1, 3);
    let first = lines.len().saturating_sub(rows).min(cursor.1.saturating_sub(rows - 1));
    let top = bottom.saturating_sub(u(rows));
    put(buf, inner.x, top, 1, "›", if s.typing { t.bold } else { t.dim }.patch(t.panel));
    let x = inner.x + 2;
    if s.draft.text.is_empty() {
        let (says, key) = (tr("Message this thread"), l10n::keys("i type"));
        put(buf, x, top, inner.width.saturating_sub(2), &says, t.dim.patch(t.panel));
        if !s.typing && 2 + md::width(&says) + 2 + md::width(&key) <= usize::from(inner.width) {
            rput(buf, x, inner.right(), top, &key, t.dim.patch(t.panel));
        }
    } else {
        for (i, line) in lines.iter().skip(first).take(rows).enumerate() {
            put(buf, inner.x + 2, top + u(i), inner.width.saturating_sub(2), line, t.text.patch(t.panel));
        }
    }
    if s.typing {
        set_cursor(Position::new(inner.x + 2 + u(cursor.0), top + u(cursor.1.saturating_sub(first))));
    }
    // Files going with the next message: one row over the field, as in a chat.
    let top = if s.files.is_empty() && s.uploaded.is_empty() {
        top
    } else {
        let row = top.saturating_sub(1);
        let hint = if s.typing && s.draft.text.is_empty() { l10n::keys("⌫ remove") } else { String::new() };
        let end = rput(buf, x, inner.right(), row, &hint, t.dim.patch(t.panel)).saturating_sub(2);
        put(buf, x, row, end.saturating_sub(x), &file_names(&s.files, &s.uploaded), t.secondary.patch(t.panel));
        row
    };
    let keys = if s.typing { QueueKeys::AfterEsc } else { QueueKeys::Ready };
    let waiting = queued_rows(&app.thread_entries.queued(&s.thread), keys, app.recalls_queued().then_some("E edit"));
    draw_queued(buf, Rect { height: top.saturating_sub(inner.y), ..inner }, &waiting, t.panel)
}

/// A thread's transcript: its task's title, how it stands and where it works, then its entries as step rows
/// and a line for what it put in the chat, the picked one marked. The bot's own task has a composer under them; a
/// routine's run and another bot's request say why they have none.
pub(super) fn thread_details(buf: &mut Buffer, area: Rect, app: &App, s: &ThreadSheet) {
    let t = theme();
    let r = centered(area, 100, area.height.saturating_sub(4));
    let inner = frame_box(buf, r, t.text, t.panel, None);
    if inner.height < 6 {
        return;
    }
    // The heading's title and facts take the lines they need, as far as the transcript keeps most of the sheet.
    let mut top = inner.y;
    let task = s.task(app);
    let live = task.is_some_and(|task| task.status.live());
    let talks = task.is_some_and(|task| task.talk);
    if let Some(task) = task {
        let title = Rect { height: if inner.height < 12 { 1 } else { 2 }, ..inner };
        top = put_text(buf, title, &task.title, t.bold.patch(t.panel));
        let (glyph, style) = mark(task.status == WorkStatus::NeedsYou);
        let style = if live { style } else { t.dim };
        let x = put(buf, inner.x, top, 1, if live { glyph } else { "·" }, style.patch(t.panel)) + 1;
        let secondary = t.secondary.patch(t.panel);
        let mut line = vec![Span::styled(standing(task), secondary)];
        // On a fallback: what it runs on and why ("↪ Using Codex: Claude Code reached its usage limit, resets 15:00").
        if let Some(title) = super::fallbacks::thread_step_title(app, task) {
            line.push(Span::styled(format!(" · {title}"), t.amber.patch(t.panel)));
        }
        // How it is approved, its Fast mode and summarize setting (`m`, `v`, `c` change them): its bot's threads', or
        // its own, which says so. A plan thread's read-only line says its own.
        if let Some(p) = task.permissions.as_ref().filter(|_| !task.is_plan()) {
            let (thread, login, mode) = (task.thread.as_deref(), p.login_profile.as_deref(), p.mode.as_deref());
            let mode = app.turn_mode_shown(thread, &p.agent, login, mode, p.waits.as_ref());
            let shown = format!("{}: {mode}", tr("Permissions"));
            line.push(Span::styled(format!(" · {shown}"), secondary));
            if p.fast {
                line.push(Span::styled(format!(" · {}", tr("Fast mode")), secondary));
            }
            if let Some(at) = p.compaction.filter(|at| *at != Threshold::Off) {
                let shown = format!("{}: {}", tr("Summarize"), super::forms::compaction_label(at, None));
                line.push(Span::styled(format!(" · {shown}"), secondary));
            }
            if p.own {
                line.push(Span::styled(format!(" · {}", tr("Settings picked for this thread")), t.dim.patch(t.panel)));
            }
        }
        if let Some(app) = &task.started_by {
            line.push(Span::styled(
                format!(" · {}", fill(&tr("Started by {name} (MCP)"), &[("name", app)])),
                secondary,
            ));
        }
        if let Some((id, name)) = &task.from_group {
            let conversation = app.bots.get(id).is_some_and(|b| b.conversation);
            let from = tr(if conversation { "From conversation {name}" } else { "From group {name}" });
            line.push(Span::styled(format!(" · {}", fill(&from, &[("name", name)])), secondary));
        }
        // Its pull request's number in its state's color, then the state and checks.
        if let Some(pr) = s.pr(Some(task)) {
            let (number, state) = pull_words(pr);
            line.extend([
                Span::styled(" · ", secondary),
                Span::styled(number, pull_style(pr).patch(t.panel)),
                Span::styled(format!(" {state}"), secondary),
            ]);
        }
        // How much of its plan its account has used (the phones' header ring).
        if let Some(plan) = &task.plan {
            line.push(Span::styled(" · ", secondary));
            line.extend(plan_spans(plan));
        }
        // How full its conversation is: what the phones' Usage sheet adds under the plan, here after it.
        if let Some(percent) = task.context_percent() {
            let full = fill(&tr("{percent}% full"), &[("percent", &percent.to_string())]);
            line.extend([Span::styled(" · ", secondary), Span::styled(format!("{} {full}", tr("Context")), secondary)]);
        }
        let room = inner.right().saturating_sub(x);
        // Where it has no room after the rest, it starts the next line with its dot.
        if let Some(place) = place(app, task, usize::from(room).saturating_sub(2)) {
            line.push(Span::styled(format!(" ·\u{a0}{place}"), secondary));
        }
        let facts = Rect::new(x, top, room, (inner.height / 4).max(1));
        top = put_lines(buf, facts, &md::wrap(&line, usize::from(room), &[], &[]));
    } else {
        put(buf, inner.x, top, inner.width, &tr("Work"), t.bold.patch(t.panel));
        top += 2;
    }
    // A plan's read-only line, and the links between a plan and its working threads; at most a few, so the
    // transcript keeps its room.
    let links = app.thread_links(s);
    let mut extra = task.map(|task| plan_heading(task, &links, s.link, usize::from(inner.width))).unwrap_or_default();
    if let Some(site) = super::browser::site(&app.browser, &s.thread) {
        extra.push(Line::styled(site, t.secondary.patch(t.panel)));
    }
    let shown = extra.len().min(usize::from((inner.bottom() - top).saturating_sub(6)));
    for (y, line) in (top..).zip(extra.iter().take(shown)) {
        put_line(buf, inner.x, y, inner.width, line);
    }
    let top = top + u(shown);
    hline(buf, inner.x, top, inner.width, t.dim.patch(t.panel));
    let items = app.thread_items(&s.bot, &s.thread);
    let keys = if talks && s.typing {
        Keys::Typing
    } else if s.link.is_some_and(|at| at < links.len()) {
        Keys::Link
    } else {
        match items.iter().find(|item| item.is_picked(s.pick.as_deref())) {
            Some(ThreadItem::Shared(e, _)) => {
                let opens = e.artifact().is_some();
                Keys::Picked { opens, saves: opens || e.data["files"].as_array().is_some_and(|f| !f.is_empty()) }
            }
            Some(ThreadItem::Requests(..)) => Keys::Picked { opens: true, saves: false },
            Some(_) => Keys::Conversation,
            None => Keys::Reading { lines: items.iter().any(|item| item.pick().is_some()) },
        }
    };
    let keys = thread_keys(
        live,
        s.pr(task).is_some(),
        task.is_some_and(|t| app.renames(t)),
        keys,
        task.map(FallbackKeys::of).unwrap_or_default(),
        PlanKeys { plan: task.is_some_and(|t| t.is_plan() && t.plan_doc.is_some()), links: !links.is_empty() },
        task.map(|t| OptionKeys::of(app, t)).unwrap_or_default(),
    );
    let foot = draw_keys(buf, inner, &l10n::keys(&keys)).bottom();
    // Between the transcript and the keys: what waits in the thread over its composer.
    let mut bottom = foot;
    if talks {
        bottom = thread_composer(buf, inner, app, s, foot);
    }
    // Over them: what the thread's agent runs in the background, as a chat's capsule shows its tasks.
    if let Some((what, since)) = task.and_then(|task| task.background.as_ref()) {
        bottom = bottom.saturating_sub(1);
        let (glyph, style) = mark(false);
        put(buf, inner.x, bottom, 1, glyph, style.patch(t.panel));
        let x = inner.x + 2;
        let end = rput(buf, x, inner.right(), bottom, &elapsed(Some(*since)), t.dim.patch(t.panel)).saturating_sub(1);
        let line = format!("{} · {what}", tr("Background"));
        put(buf, x, bottom, end.saturating_sub(x), &line, t.secondary.patch(t.panel));
    }
    if bottom < foot {
        bottom = bottom.saturating_sub(1);
        hline(buf, inner.x, bottom, inner.width, t.dim.patch(t.panel));
    }

    let body = Rect::new(inner.x, top + 1, inner.width, bottom.saturating_sub(top + 1));
    let (lines, picked) = detail_lines(app, s, &items, usize::from(body.width));
    let h = usize::from(body.height);
    let max = lines.len().saturating_sub(h);
    s.max_scroll.set(max);
    s.page.set(h);
    let mut start = lines.len().saturating_sub(h + s.scroll.get().min(max));
    // The picked line on screen.
    if let Some(at) = picked.filter(|&at| at < start || at >= start + h) {
        start = at.saturating_sub(h / 2).min(lines.len().saturating_sub(h));
        s.scroll.set(lines.len().saturating_sub(h + start));
    }
    for (i, l) in lines.iter().skip(start).take(h).enumerate() {
        put_line(buf, body.x, body.y + u(i), body.width, l);
    }
    if let Some(at) = picked.filter(|&at| at >= start && at < start + h) {
        put(buf, body.x, body.y + u(at - start), 1, "▌", t.amber.patch(t.panel));
    }
}

/// The lines of the page's `items`, oldest first; with none, that it loads or has nothing yet. A load that failed says
/// so first, with the key that tries again. Also where the picked line is.
fn detail_lines(
    app: &App,
    s: &ThreadSheet,
    items: &[ThreadItem<'_>],
    width: usize,
) -> (Vec<Line<'static>>, Option<usize>) {
    let t = theme();
    let mut out: Vec<Line<'static>> = vec![];
    if let Fetched::Failed(error) = &s.fetched {
        let failed = Span::styled(format!("{} · {}", tr(error), l10n::keys("r try again")), t.red);
        out.extend(md::wrap(&[failed], width, &[Span::raw(" ")], &[Span::raw(" ")]));
    }
    let bot = app.bots.get(&s.bot);
    let sends_now = app.next_out_of(s);
    let mut picked = None;
    for item in items {
        // As the chat draws them: what it put there, its conversations, and a plan thread's own card.
        let lines = match item {
            ThreadItem::Shared(e, b) => shared_entry_lines(app, b, e, sends_now.as_deref(), width),
            ThreadItem::Requests(run, b) => thread_request_lines(app, b, run, width),
            ThreadItem::Conversation(e) => thread_capsule_lines(app, &s.bot, e, width),
            ThreadItem::Talks(talks) => thread_talks_lines(*talks, width),
            ThreadItem::Own(e, depth) => {
                let Some(b) = bot.filter(|_| e.kind == Kind::Decision) else {
                    own_lines(&mut out, app, s, e, *depth, width);
                    continue;
                };
                shared_entry_lines(app, b, e, sends_now.as_deref(), width)
            }
        };
        if !out.is_empty() {
            out.push(Line::default());
        }
        if item.is_picked(s.pick.as_deref()) {
            picked = Some(out.len());
        }
        out.extend(lines);
    }
    if out.is_empty() {
        let note = if matches!(s.fetched, Fetched::Loading) { tr("Loading…") } else { tr("Nothing yet.") };
        out.push(Line::from(Span::styled(format!(" {note}"), t.dim)));
    }
    (out, picked)
}

/// One entry of the thread's own: what it was told as a quote, the user's message, or a step `depth` calls deep.
fn own_lines(out: &mut Vec<Line<'static>>, app: &App, s: &ThreadSheet, e: &Entry, depth: usize, width: usize) {
    from_chat(out, e, width, s.full);
    match app.bots.get(&s.bot) {
        _ if e.told() => told(out, e, width, s.full),
        Some(b) if e.kind == Kind::User => out.push(thread_user_step(app, b, e, depth, width)),
        _ => push_nested(out, app, e, depth, width, s.full),
    }
}

/// What the thread was told (its task, a later one that follows it, the chat's, another thread's or an outside app's
/// words): quoted text, not a message of the user's, under a line saying whose it is.
fn told(out: &mut Vec<Line<'static>>, e: &Entry, width: usize, full: bool) {
    let from = told_line(&e.data);
    if !from.is_empty() {
        let dim = theme().dim;
        let text = format!("↪ {}", from.join(" · "));
        let (first, next) = (Span::styled(" ▏ ", dim), Span::styled(" ▏   ", dim));
        out.extend(md::wrap(&[Span::styled(text, dim)], width, &[first], &[next]));
    }
    quoted(out, e.text(), width, full);
}

/// The line over a quote: who wrote it, the level its turn was lowered to, and that the thread hasn't read it (the apps'
/// `toldLine`); empty for the host's own words, a new brief.
fn told_line(data: &serde_json::Value) -> Vec<String> {
    let Some(who) = told_by(data) else { return vec![] };
    let held = held_line("Held to {level} for this turn", &data["held"]);
    let unread = match data["status"].as_str() {
        Some("queued") => Some("Queued"),
        Some("failed") => Some("Failed to send"),
        Some("cancelled") => Some("Not sent — stopped"),
        _ => None,
    };
    [Some(who), held, unread.map(|word| tr(word).into_owned())].into_iter().flatten().collect()
}

/// Who told the thread. A title the host hides never shows.
pub(super) fn told_by(data: &serde_json::Value) -> Option<String> {
    let from = &data["fromThread"];
    let app = from["app"]["label"].as_str().or_else(|| data["mcp"]["label"].as_str());
    let title = from["title"].as_str().filter(|_| from["titleHidden"] != true);
    Some(match (app, title) {
        (Some(app), Some(title)) => fill(&tr("From {app}'s thread {name}"), &[("app", app), ("name", title)]),
        (Some(app), None) => fill(&tr("From {app}"), &[("app", app)]),
        (None, Some(title)) => fill(&tr("From thread {name}"), &[("name", title)]),
        (None, None) if from.is_object() => tr("From another thread").into_owned(),
        (None, None) if data["relay"] == true => tr("From the chat").into_owned(),
        (None, None) => return None,
    })
}

/// `phrase` with the level a turn was really lowered to (`held`, as the host says it) in the pickers' word; none when
/// it wasn't, or for a word this app doesn't know.
pub(super) fn held_line(phrase: &str, held: &serde_json::Value) -> Option<String> {
    let level = held_word(held.as_str()?)?;
    Some(fill(&tr(phrase), &[("level", &tr(level))]))
}

/// The chat's last messages a plan thread opened with (`planContext`, on its first message), folded as what a thread
/// is told, under **From the chat**.
fn from_chat(out: &mut Vec<Line<'static>>, e: &Entry, width: usize, full: bool) {
    let Some(context) = e.data["planContext"].as_str().filter(|c| !c.trim().is_empty()) else { return };
    let t = theme();
    out.push(Line::from(vec![Span::styled(" ▏ ", t.dim), Span::styled(tr("From the chat").into_owned(), t.bold)]));
    quoted(out, context, width, full);
}

/// `text` quoted, folded to `TOLD_LINES` unless `full`.
fn quoted(out: &mut Vec<Line<'static>>, text: &str, width: usize, full: bool) {
    let t = theme();
    let bar = [Span::styled(" ▏ ", t.dim)];
    let lines = md::wrap(&[Span::styled(text.trim().to_owned(), t.secondary)], width, &bar, &bar);
    let hidden = if full { 0 } else { lines.len().saturating_sub(TOLD_LINES) };
    let shown = lines.len() - hidden;
    out.extend(lines.into_iter().take(shown));
    if hidden > 0 {
        let more = fill(&tr("{count} more lines"), &[("count", &hidden.to_string())]);
        out.push(Line::from(Span::styled(format!(" ▏ … {more} · {}", l10n::keys("T full text")), t.dim)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{Msg, screen, test_app};
    use serde_json::json;

    fn text(lines: &[Line<'_>]) -> Vec<String> {
        lines.iter().map(ToString::to_string).collect()
    }

    /// The lines of `sheet`'s page, and where the picked one is.
    fn drawn(app: &App, sheet: &ThreadSheet, width: usize) -> (Vec<Line<'static>>, Option<usize>) {
        detail_lines(app, sheet, &app.thread_items(&sheet.bot, &sheet.thread), width)
    }

    #[test]
    fn a_threads_pull_request_reads_its_number_state_and_checks_and_p_opens_it() {
        let pull =
            |state: State, checks: Option<Checks>| Pull { number: 7, url: "u".into(), state, checks, review: None };
        let words = |state, checks| pull_words(&pull(state, checks));
        assert_eq!(words(State::Merged, Some(Checks::Passing)), ("#7".into(), "Merged ✓".into()));
        assert_eq!(words(State::Open, Some(Checks::Failing)), ("#7".into(), "In review ✗".into()));
        assert_eq!(words(State::Draft, None), ("#7".into(), "Draft".into()));
        assert!(
            thread_keys(
                false,
                true,
                false,
                Keys::Reading { lines: false },
                FallbackKeys::default(),
                PlanKeys::default(),
                OptionKeys::default()
            )
            .contains("p open pull request")
        );
        assert!(
            !thread_keys(
                false,
                false,
                false,
                Keys::Reading { lines: false },
                FallbackKeys::default(),
                PlanKeys::default(),
                OptionKeys::default()
            )
            .contains("PR")
        );
        assert!(
            thread_keys(
                false,
                false,
                true,
                Keys::Reading { lines: false },
                FallbackKeys::default(),
                PlanKeys::default(),
                OptionKeys::default()
            )
            .contains("R rename")
        );
    }

    #[test]
    fn a_thread_on_a_fallback_or_pinned_or_waiting_for_a_limit_hints_its_keys() {
        let reading = Keys::Reading { lines: false };
        let plain = thread_keys(
            true,
            false,
            false,
            reading,
            FallbackKeys::default(),
            PlanKeys::default(),
            OptionKeys::default(),
        );
        assert!(plain.starts_with("X stop") && !plain.contains("b switch") && !plain.contains("F follow"));
        let on = FallbackKeys { resend: false, back: true, follow: true };
        assert!(
            thread_keys(true, false, false, reading, on, PlanKeys::default(), OptionKeys::default())
                .starts_with("X stop · b switch back · F follow the bot")
        );
        let waits = FallbackKeys { resend: true, back: false, follow: false };
        let keys = thread_keys(true, false, false, reading, waits, PlanKeys::default(), OptionKeys::default());
        assert!(keys.starts_with("X cancel the resend") && !keys.contains("X stop"), "{keys}");
    }

    /// Bot `a` with this `work`.
    fn bot(app: &mut App, work: &serde_json::Value) {
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "a", "name": "A", "work": work}})));
    }

    #[tokio::test]
    async fn the_transcript_quotes_what_the_thread_was_told_and_shows_its_steps() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1"},
            {"id": "x", "title": "Old", "status": "done", "thread": "x", "startedAt": 1000, "endedAt": 66_000}]),
        );
        let sheet = ThreadSheet::new("a".into(), "i".into(), "thread-1".into());
        assert_eq!(text(&drawn(&app, &sheet, 60).0), [" Loading…"]);
        let entry = |seq: i64, kind: &str, data: serde_json::Value| {
            json!({"type": "threadEntry", "rev": seq, "thread": "thread-1", "entry": {"id": format!("t{seq}"),
                "botId": "thread-1", "seq": seq, "rev": seq, "kind": kind, "turn": 1, "data": data}})
        };
        app.on_msg(Msg::Event(entry(1, "user", json!({"from": "host", "text": "Fix the login redirect."}))));
        app.on_msg(Msg::Event(entry(2, "thought", json!({"text": "Where is the redirect?"}))));
        let lines = text(&drawn(&app, &sheet, 60).0);
        assert_eq!(lines[0], " ▏ Fix the login redirect.", "plain quoted text, not the user's message");
        assert!(lines[1].contains("Thinking") && lines[1].contains("Where is the redirect?"), "{lines:?}");

        let over = ThreadSheet::new("a".into(), "x".into(), "x".into());
        let failed = ThreadSheet { fetched: Fetched::Failed("offline".into()), ..over };
        assert_eq!(text(&drawn(&app, &failed, 60).0), [" offline · r try again"]);
        assert_eq!(failed.task(&app).map(standing).as_deref(), Some("Done · 1m05s"));
        let empty = ThreadSheet { fetched: Fetched::Loaded, ..failed };
        assert_eq!(text(&drawn(&app, &empty, 60).0), [" Nothing yet."]);
    }

    #[tokio::test]
    async fn the_thread_shows_what_its_thread_put_in_the_chat_where_it_came() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([{"id": "i", "title": "Fix login", "status": "needsYou", "thread": "thread-1", "talk": true}]),
        );
        app.on_msg(Msg::Event(json!({"type": "threadEntry", "rev": 1, "thread": "thread-1", "entry": {"id": "t1",
            "botId": "thread-1", "seq": 1, "rev": 1, "kind": "thought", "turn": 1, "createdAt": 10,
            "data": {"text": "Reading the logs"}}})));
        let thread = json!({"id": "thread-1", "title": "Fix login"});
        let chat = |id: &str, seq: i64, at: i64, kind: &str, data: serde_json::Value| {
            json!({"type": "entry", "entry": {"id": id, "botId": "a", "seq": seq, "kind": kind, "turn": 1,
                "createdAt": at, "data": data}})
        };
        let file = json!({"text": "log.txt (3 bytes)", "final": true, "thread": thread, "task": "i",
            "files": [{"id": "f1", "name": "log.txt", "size": 3}]});
        let card = json!({"status": "pending", "title": "Run tests", "thread": thread, "task": "i",
            "options": [{"optionId": "ok", "name": "Allow", "kind": "allow_once"}]});
        app.on_msg(Msg::Event(chat("file", 1, 5, "agent", file)));
        app.on_msg(Msg::Event(chat("card", 2, 20, "permission", card)));
        let choice = json!({"decision": true, "status": "pending", "question": "Squash?", "choices": ["Squash", "Merge"],
            "thread": thread, "task": "i"});
        let artifact = json!({"text": "Report", "final": true, "artifact": {"id": "art-1", "title": "Report"},
            "thread": thread, "task": "i"});
        app.on_msg(Msg::Event(chat("choice", 4, 22, "notice", choice)));
        app.on_msg(Msg::Event(chat("art", 5, 24, "agent", artifact)));
        app.on_msg(Msg::Event(chat("own", 3, 30, "agent", json!({"text": "The chat's own reply", "final": true}))));
        let mut sheet =
            ThreadSheet { fetched: Fetched::Loaded, ..ThreadSheet::new("a".into(), "i".into(), "thread-1".into()) };
        let (lines, picked) = drawn(&app, &sheet, 60);
        let lines = text(&lines);
        let at = |text: &str| lines.iter().position(|line| line.contains(text));
        let step = at("Reading the logs");
        assert!(at("▤ log.txt · 3 B") < step && step < at("◆ A wants to: Run tests"), "in time order: {lines:?}");
        // Each as the chat draws it: the file and the artifact messages under their author, the cards whole, with their
        // keys.
        let (file, card, art) = (at(" A "), at("╭─ ◆ A wants to: Run tests"), at("▤ Artifact: Report"));
        assert!(file == Some(0) && at("y Allow ") > card, "{lines:?}");
        assert!(card < at("Squash?") && at("F2 Merge") < art, "{lines:?}");
        let art = art.map(|at| at - 2);
        assert!(!lines.iter().any(|line| line.contains("The chat's own reply")), "only what this thread put there");
        assert_eq!(picked, None);

        // `tab` picks the newest first (at its first line, the author's), then the one before.
        sheet.step_pick(&app, true);
        assert_eq!((sheet.pick.as_deref(), drawn(&app, &sheet, 60).1), (Some("art"), art));
        sheet.step_pick(&app, true);
        sheet.step_pick(&app, true);
        assert_eq!((sheet.pick.as_deref(), drawn(&app, &sheet, 60).1), (Some("card"), card));
        sheet.step_pick(&app, true);
        sheet.step_pick(&app, true);
        assert_eq!((sheet.pick.as_deref(), drawn(&app, &sheet, 60).1), (Some("file"), file), "it stops at the first");
    }

    #[tokio::test]
    async fn the_transcript_heading_names_the_branch_of_its_worktree_and_the_app_that_started_it() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1",
                "worktree": {"branch": "codync/fix-login", "path": "/w/a/i"}},
            {"id": "j", "title": "Docs", "status": "working", "thread": "thread-2"},
            {"id": "m", "title": "Build", "status": "working", "thread": "thread-5",
                "startedBy": {"label": "Editor", "client": "c", "level": "ask"}},
            {"id": "g", "title": "Ship", "status": "working", "thread": "thread-6",
                "group": {"id": "grp", "name": "Crew"}},
            {"id": "k", "title": "Far", "status": "working", "thread": "thread-3",
                "folder": format!("/private/tmp/{}/gitrepo", "x".repeat(120))},
            {"id": "o", "title": "Alone", "status": "working", "thread": "thread-4",
                "folder": "/Users/me/.codync/threads/0b5c", "ownFolder": true}]),
        );
        let area = Rect::new(0, 0, 100, 20);
        let heading = |task: &str| {
            let sheet = ThreadSheet::new("a".into(), task.into(), "thread".into());
            let lines = screen(area, |buf| thread_details(buf, area, &app, &sheet));
            let bare = |line: &String| line.trim().trim_matches('│').trim().replace('\u{a0}', " ");
            let from = lines.iter().position(|line| line.contains("Working")).expect("how it stands");
            lines[from..].iter().map(bare).take_while(|line| !line.starts_with('─')).collect::<Vec<_>>().join("\n")
        };
        assert_eq!(heading("i"), "◷ Working · ⎇ codync/fix-login");
        assert_eq!(heading("j"), "◷ Working", "a host that names no folder");
        assert_eq!(heading("m"), "◷ Working · Started by Editor (MCP)", "the outside app that started it");
        assert_eq!(heading("g"), "◷ Working · From group Crew", "the group chat it was started from");
        assert_eq!(heading("o"), "◷ Working · Own folder", "the folder Codync made, not its path");
        let far = heading("k");
        assert!(
            far.starts_with("◷ Working\n· /private/tmp/x") && far.ends_with("x…/gitrepo"),
            "on a line of its own, its last name kept: {far}"
        );
    }

    #[tokio::test]
    async fn the_heading_colors_its_pull_requests_number_by_state_and_keeps_the_place_after_it() {
        let mut app = test_app();
        let task = |id: &str, state: &str| {
            json!({"id": id, "title": "Fix login", "status": "working", "thread": id,
                "worktree": {"branch": "codync/fix-login", "path": "/w/a/i"},
                "pr": {"number": 7, "url": "https://github.com/o/r/pull/7", "state": state, "checks": "passing"}})
        };
        bot(&mut app, &json!([task("o", "open"), task("d", "draft"), task("m", "merged"), task("c", "closed")]));
        let heading = |id: &str, width: u16| {
            let area = Rect::new(0, 0, width, 20);
            let sheet = ThreadSheet::new("a".into(), id.into(), id.into());
            let mut buf = Buffer::empty(area);
            thread_details(&mut buf, area, &app, &sheet);
            let y = (0..area.height)
                .find(|&y| (0..width).map(|x| buf[(x, y)].symbol()).collect::<String>().contains("Working"))
                .expect("how it stands");
            let row: String = (0..width).map(|x| buf[(x, y)].symbol()).collect();
            let at = (0..width).find(|&x| buf[(x, y)].symbol() == "#").expect("its number");
            (row.trim().trim_matches('│').trim().replace('\u{a0}', " "), buf[(at, y)].fg)
        };
        let t = theme();
        for (id, state, color) in
            [("o", "In review", t.green), ("d", "Draft", t.dim), ("m", "Merged", t.purple), ("c", "Closed", t.red)]
        {
            let (row, fg) = heading(id, 100);
            assert_eq!(row, format!("◷ Working · #7 {state} ✓ · ⎇ codync/fix-login"));
            assert_eq!(fg, color.patch(t.panel).fg.unwrap_or_default(), "{state}'s number in its color");
        }
        let (narrow, _) = heading("m", 34);
        assert!(narrow.starts_with("◷ Working · #7 Merged ✓"), "the pull request before the place: {narrow}");
    }

    #[tokio::test]
    async fn the_heading_says_how_much_of_its_plan_is_used_amber_near_the_limit_then_its_context() {
        let mut app = test_app();
        let task = |id: &str, percent: u8, level: &str| {
            json!({"id": id, "title": "Fix login", "status": "working", "thread": id,
                "plan": {"id": "seven_day", "label": "Weekly", "percent": percent, "level": level},
                "context": {"used": 176_000, "size": 200_000}})
        };
        let stale = json!({"id": "stale", "title": "Fix login", "status": "working", "thread": "stale",
            "plan": {"id": "five_hour", "label": "5-hour", "percent": 100, "level": "exhausted", "outOfDate": true}});
        let full = json!({"id": "full", "title": "Fix login", "status": "working", "thread": "full",
            "plan": {"id": "seven_day_opus", "label": "Weekly · Opus", "percent": 100, "level": "exhausted"}});
        bot(
            &mut app,
            &json!([task("low", 15, "low"), task("high", 88, "near"), stale, full,
                {"id": "none", "title": "Quiet", "status": "working", "thread": "none"}]),
        );
        let heading = |id: &str| {
            let area = Rect::new(0, 0, 100, 20);
            let sheet = ThreadSheet::new("a".into(), id.into(), id.into());
            let mut buf = Buffer::empty(area);
            thread_details(&mut buf, area, &app, &sheet);
            let y = (0..area.height)
                .find(|&y| (0..100).map(|x| buf[(x, y)].symbol()).collect::<String>().contains("Working"))
                .expect("how it stands");
            let row: String = (0..100).map(|x| buf[(x, y)].symbol()).collect();
            let at = ["Weekly", "Session", "Opus"].iter().find_map(|w| row.find(w)).map(|at| row[..at].chars().count());
            (row.trim().trim_matches('│').trim().to_owned(), at.map(|x| buf[(u16::try_from(x).expect("narrow"), y)].fg))
        };
        let t = theme();
        let (low, fg) = heading("low");
        assert_eq!(low, "◷ Working · Weekly 15% used · Context 88% full");
        assert_eq!(fg, t.secondary.patch(t.panel).fg);
        let (high, fg) = heading("high");
        assert_eq!(high, "◷ Working · Weekly 88% used · Context 88% full");
        assert_eq!(fg, t.amber.patch(t.panel).fg, "amber near the limit");
        let (stale, fg) = heading("stale");
        assert_eq!(stale, "◷ Working · Session 100% used (out of date)", "named as the apps name it");
        assert_eq!(fg, t.secondary.patch(t.panel).fg, "grey while out of date, as the apps' ring");
        let (full, fg) = heading("full");
        assert_eq!(full, "◷ Working · Opus 100% used");
        assert_eq!(fg, t.dot_failed.patch(t.panel).fg, "coral once used up");
        assert_eq!(heading("none").0, "◷ Working", "no reading shows nothing");
    }

    #[tokio::test]
    async fn the_heading_names_the_threads_permissions_as_its_agent_lists_them() {
        let mut app = test_app();
        let row = |id: &str, permissions: serde_json::Value| {
            json!({"id": id, "title": "Fix login", "status": "working", "thread": id, "runsOn": "codex",
                "permissions": permissions})
        };
        bot(
            &mut app,
            &json!([row("full", json!({"mode": "agent-full-access"})), row("default", json!({"mode": null})),
                row("own", json!({"mode": "read-only", "own": true})),
                {"id": "old", "title": "Fix login", "status": "working", "thread": "old"},
                {"id": "plan", "title": "Fix login", "status": "working", "thread": "plan", "kind": "plan",
                    "permissions": {"mode": "bypassPermissions"}}]),
        );
        let heading = |app: &App, id: &str| {
            let area = Rect::new(0, 0, 100, 20);
            let sheet = ThreadSheet::new("a".into(), id.into(), id.into());
            let mut buf = Buffer::empty(area);
            thread_details(&mut buf, area, app, &sheet);
            (0..area.height)
                .map(|y| (0..100).map(|x| buf[(x, y)].symbol()).collect::<String>())
                .find(|row| row.contains("Working"))
                .expect("how it stands")
                .trim()
                .trim_matches('│')
                .trim()
                .to_owned()
        };
        assert_eq!(heading(&app, "full"), "◷ Working · Permissions: agent-full-access", "its id while the list loads");
        assert_eq!(heading(&app, "default"), "◷ Working · Permissions: Ask me", "the agent's default");
        let codex = json!({"modes": [{"id": "read-only", "name": "Read-only"}, {"id": "auto", "name": "Auto review"},
            {"id": "agent-full-access", "name": "Full access"}]});
        app.modes.insert(("codex".into(), None), crate::tui::app::parse_modes(&codex));
        assert_eq!(heading(&app, "full"), "◷ Working · Permissions: Full access", "named as Codex lists it");
        assert_eq!(
            heading(&app, "own"),
            "◷ Working · Permissions: Read-only · Settings picked for this thread",
            "what it was started with says so"
        );
        assert_eq!(heading(&app, "old"), "◷ Working", "an older host says nothing");
        assert!(!heading(&app, "plan").contains("Permissions"), "a plan thread's read-only line says it");
    }

    #[tokio::test]
    async fn the_transcript_has_a_composer_for_the_bots_own_task_and_says_why_another_has_none() {
        let mut app = test_app();
        app.home = "/Users/me".into();
        bot(
            &mut app,
            &json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true,
                "folder": "/Users/me/code/app"},
            {"id": "r", "title": "Digest", "status": "working", "thread": "thread-2", "source": {"kind": "routine"},
                "talk": true}
            ]),
        );
        let entry = |seq: i64, data: serde_json::Value| {
            json!({"type": "threadEntry", "rev": seq, "thread": "thread-1", "entry": {"id": format!("t{seq}"),
                "botId": "thread-1", "seq": seq, "rev": seq, "kind": "user", "turn": seq, "data": data}})
        };
        app.on_msg(Msg::Event(entry(1, json!({"text": "use tabs", "status": "sent"}))));
        app.on_msg(Msg::Event(entry(2, json!({"text": "and the tests", "status": "queued"}))));
        let area = Rect::new(0, 0, 100, 24);
        let draw = |app: &App, sheet: &ThreadSheet| {
            let lines = screen(area, |buf| thread_details(buf, area, app, sheet));
            lines.iter().map(|line| line.trim().trim_matches('│').trim().replace('\u{a0}', " ")).collect::<Vec<_>>()
        };
        let mut own = ThreadSheet::new("a".into(), "i".into(), "thread-1".into());
        let at = |lines: &[String], text: &str| lines.iter().position(|line| line.contains(text));
        assert!(at(&draw(&app, &own), "R rename").is_none(), "a host before renameWork has no R");
        app.rename_threads = true;
        let lines = draw(&app, &own);
        assert!(at(&lines, "◷ Working · ~/code/app").is_some(), "where it works: {lines:?}");
        assert!(at(&lines, "You").is_some_and(|row| lines[row].contains("use tabs")), "what was sent is a step");
        let waits = at(&lines, "› and the tests").expect("what waits, over the composer");
        assert!(lines[waits].ends_with("queued · S send now · D remove · E edit"), "{lines:?}");
        assert!(
            lines[waits + 1].starts_with("› Message this thread") && lines[waits + 1].ends_with("i type"),
            "{lines:?}"
        );
        assert!(lines[waits + 2].contains("X stop · R rename · w details · T full text"), "{lines:?}");
        assert_eq!(lines.iter().filter(|line| line.contains("and the tests")).count(), 1, "not among the steps");

        own.typing = true;
        own.draft.insert("one more");
        let lines = draw(&app, &own);
        let composer = at(&lines, "› one more").expect("the draft");
        assert!(lines[composer - 1].ends_with("queued · esc · S send now · D remove · E edit"), "{lines:?}");
        assert_eq!(lines[composer + 1], "↵ send after this reply · esc back");

        // A routine's run takes messages as any thread does, and is renamed where the host renames one.
        let of_run = ThreadSheet::new("a".into(), "r".into(), "thread-2".into());
        let run = draw(&app, &of_run);
        assert!(at(&run, "Message this thread").is_some(), "{run:?}");
        assert!(at(&run, "R rename").is_none(), "a host before 2.63.0 refuses it: {run:?}");
        app.routine_runs_talk = true;
        assert!(at(&draw(&app, &of_run), "R rename").is_some());

        // What its agent runs in the background: one line over the composer, as a chat's capsule.
        bot(
            &mut app,
            &json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true,
                "background": [{"id": "w", "kind": "workflow", "name": "probe", "activity": "Count: two",
                    "startedAt": 0}]}]),
        );
        let lines = draw(&app, &ThreadSheet::new("a".into(), "i".into(), "thread-1".into()));
        let running = at(&lines, "Background · probe · Count: two").expect("the background line");
        assert!(lines[running + 1].starts_with("› and the tests"), "over what waits and the composer: {lines:?}");
        bot(
            &mut app,
            &json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true,
            "background": [{"id": "w", "name": "probe", "startedAt": 0}, {"id": "s", "name": "Sleep", "startedAt": 1}]}]),
        );
        let lines = draw(&app, &ThreadSheet::new("a".into(), "i".into(), "thread-1".into()));
        assert!(at(&lines, "Background · probe, Sleep").is_some(), "several, by name: {lines:?}");
    }

    /// The option pressed on a thread's card shows there until the thread reads it: no message waits, no step says so.
    #[tokio::test]
    async fn a_pressed_option_waits_on_its_card_on_the_threads_page() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "thread-1", "talk": true}]),
        );
        let card = |waits: serde_json::Value| {
            json!({"type": "entry", "entry": {"id": "card", "botId": "a", "seq": 1, "kind": "notice", "turn": 1, "data": {
                "decision": true, "question": "How?", "status": "answered", "selected": "Squash", "answerWaits": waits,
                "thread": {"id": "thread-1", "title": "Fix login"}}}})
        };
        let press = |rev: i64, status: &str| {
            json!({"type": "threadEntry", "rev": rev, "thread": "thread-1", "entry": {"id": "press", "botId": "thread-1",
                "seq": 1, "rev": rev, "kind": "user", "turn": 2, "createdAt": 1,
                "data": {"text": "Squash", "from": "decision", "status": status}}})
        };
        let sheet = ThreadSheet::new("a".into(), "i".into(), "thread-1".into());
        let area = Rect::new(0, 0, 100, 24);
        let said = |app: &App| {
            let lines = screen(area, |buf| thread_details(buf, area, app, &sheet));
            let said = lines.iter().map(|line| line.trim().trim_matches('│').trim().to_owned());
            said.filter(|line| line.contains("Squash") || line.contains("reads it")).collect::<Vec<_>>()
        };
        app.on_msg(Msg::Event(card(json!("agent"))));
        app.on_msg(Msg::Event(press(1, "queued")));
        let waiting = said(&app);
        assert_eq!(waiting.len(), 2, "{waiting:?}");
        assert!(waiting[0].starts_with("✓ Squash · How?"), "{waiting:?}");
        assert_eq!(waiting[1], "↳ The bot reads it once this turn ends · S send now");
        app.on_msg(Msg::Event(card(serde_json::Value::Null)));
        app.on_msg(Msg::Event(press(2, "sent")));
        let read = said(&app);
        assert!(read.len() == 2 && !read.concat().contains("reads it"), "the card, and what the thread read: {read:?}");
    }

    #[tokio::test]
    async fn the_card_a_thread_waits_on_in_the_chat_is_drawn_after_what_it_wrote_since() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([{"id": "i", "title": "Fix login", "status": "needsYou", "thread": "thread-1", "talk": true,
                "card": {"id": "c"}}]),
        );
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "c", "botId": "a", "seq": 1, "rev": 1,
            "kind": "notice", "turn": 1, "createdAt": 20, "data": {"decision": true, "status": "pending",
            "question": "Which login?", "choices": ["Password", "Passkey"],
            "thread": {"id": "thread-1", "title": "Fix login"}, "task": "i"}}})));
        app.on_msg(Msg::Event(json!({"type": "threadEntry", "rev": 2, "thread": "thread-1", "entry": {"id": "t2",
            "botId": "thread-1", "seq": 2, "rev": 2, "kind": "agent", "turn": 1, "createdAt": 30,
            "data": {"text": "Asked; going on with the tests", "final": true}}})));
        let area = Rect::new(0, 0, 160, 40);
        let sheet =
            ThreadSheet { fetched: Fetched::Loaded, ..ThreadSheet::new("a".into(), "i".into(), "thread-1".into()) };
        let lines = screen(area, |buf| thread_details(buf, area, &app, &sheet));
        let at = |text: &str| lines.iter().position(|line| line.contains(text));
        assert!(at("Which login?").is_some() && at("Asked; going on").is_some(), "{lines:?}");
        assert!(at("Asked; going on") < at("Which login?"), "the card last: {lines:?}");

        // Answered, it stays where it came, before what came after it.
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "c", "botId": "a", "seq": 1, "rev": 3,
            "kind": "notice", "turn": 1, "createdAt": 20, "data": {"decision": true, "status": "answered",
            "selected": "Passkey", "question": "Which login?", "choices": ["Password", "Passkey"],
            "thread": {"id": "thread-1", "title": "Fix login"}, "task": "i"}}})));
        let lines = screen(area, |buf| thread_details(buf, area, &app, &sheet));
        let at = |text: &str| lines.iter().position(|line| line.contains(text));
        assert!(at("Which login?") < at("Asked; going on"), "the answered card where it came: {lines:?}");
    }

    #[tokio::test]
    async fn a_plan_thread_says_it_only_reads_links_its_work_and_draws_its_start_card() {
        let mut app = test_app();
        bot(
            &mut app,
            &json!([{"id": "p", "title": "Plan login", "status": "needsYou", "thread": "thread-p", "talk": true,
                "kind": "plan", "hold": "sandbox", "started": ["w"], "startCard": true,
                "planDoc": {"version": 2, "title": "Login", "savedAt": 5}},
            {"id": "w", "title": "Fix login", "status": "working", "thread": "thread-w",
                "fromPlan": {"task": "p", "version": 2}}]),
        );
        let entry = |seq: i64, kind: &str, data: serde_json::Value| {
            json!({"type": "threadEntry", "rev": seq, "thread": "thread-p", "entry": {"id": format!("t{seq}"),
                "botId": "thread-p", "seq": seq, "rev": seq, "kind": kind, "turn": 1, "createdAt": seq, "data": data}})
        };
        app.on_msg(Msg::Event(entry(
            1,
            "user",
            json!({"text": "Plan the login fix", "status": "sent",
            "planContext": "User: login is broken\nBot: I see the redirect"}),
        )));
        app.on_msg(Msg::Event(entry(
            2,
            "notice",
            json!({"text": "Plan saved · v2 · Login",
            "planDoc": {"version": 2, "title": "Login"}}),
        )));
        app.on_msg(Msg::Event(entry(
            3,
            "notice",
            json!({"decision": true, "status": "pending",
            "question": "Start working on this plan?", "choices": ["Start working", "Not yet"],
            "planStart": {"version": 2}}),
        )));
        // The agent went on after the card: the card the user answers is still the last of the turn.
        app.on_msg(Msg::Event(entry(4, "agent", json!({"text": "Proposed it, waiting", "final": true}))));
        let area = Rect::new(0, 0, 160, 40);
        let draw = |app: &App, sheet: &ThreadSheet| {
            let lines = screen(area, |buf| thread_details(buf, area, app, sheet));
            lines.iter().map(|line| line.trim().trim_matches('│').trim().to_owned()).collect::<Vec<_>>()
        };
        let at = |lines: &[String], text: &str| lines.iter().position(|line| line.contains(text));
        let mut plan =
            ThreadSheet { fetched: Fetched::Loaded, ..ThreadSheet::new("a".into(), "p".into(), "thread-p".into()) };
        let lines = draw(&app, &plan);
        let read_only = at(&lines, "▤ Planning · read only · The OS sandbox keeps it from changing your files")
            .expect("the read-only line");
        assert_eq!(lines[read_only + 1], "in its usual mode.", "whole");
        assert_eq!(at(&lines, "↳ Working · Fix login"), Some(read_only + 2), "its working thread: {lines:?}");
        let keys = lines.iter().find(|line| line.contains("T full text")).cloned().unwrap_or_default();
        assert!(keys.contains("P plan · l links"), "{keys}");
        let context = at(&lines, "From the chat").expect("the chat it opened from, folded");
        assert!(at(&lines, "login is broken") > Some(context) && at(&lines, "Plan the login fix") > Some(context));
        assert!(at(&lines, "Plan saved · v2 · Login").is_some(), "{lines:?}");
        assert!(at(&lines, "Start working on this plan?").is_some() && at(&lines, "F2 Not yet").is_some(), "{lines:?}");
        assert!(at(&lines, "Proposed it, waiting") < at(&lines, "Start working on this plan?"), "card last: {lines:?}");
        plan.link = Some(0);
        let lines = draw(&app, &plan);
        assert!(at(&lines, "▌ Working · Fix login").is_some(), "the picked link: {lines:?}");
        assert!(lines.iter().any(|line| line.starts_with("↵ open · l next · esc")), "{lines:?}");

        // The working thread names the plan it came from.
        let lines = draw(&app, &ThreadSheet::new("a".into(), "w".into(), "thread-w".into()));
        assert!(at(&lines, "↳ From plan · Plan login · v2").is_some(), "{lines:?}");
        assert!(at(&lines, "Planning").is_none());
    }

    #[test]
    fn a_plan_says_the_os_sandbox_holds_it_only_where_its_host_does() {
        let heading = |hold: Option<serde_json::Value>| {
            let mut row = json!({"id": "p", "title": "Plan login", "status": "working", "kind": "plan"});
            if let Some(hold) = hold {
                row["hold"] = hold;
            }
            plan_heading(&WorkTask::parse(&row).expect("a plan"), &[], None, 200)
                .iter()
                .map(Line::to_string)
                .collect::<Vec<_>>()
        };
        let held = heading(Some(json!("sandbox")));
        assert!(held[0].contains("read only · The OS sandbox keeps it from changing your files"), "{held:?}");
        // Hosts before 2.64.0 also held plans by the agent's mode, Codync's checks or a copy, or named no hold.
        for hold in [json!("mode"), json!("gate"), json!("copy"), json!("vault"), json!(7), json!(null)] {
            assert_eq!(heading(Some(hold.clone())), ["▤ Planning · read only"], "{hold}");
        }
        assert_eq!(heading(None), ["▤ Planning · read only"]);
    }

    #[tokio::test]
    async fn a_threads_talks_show_as_capsules_never_their_words() {
        let mut app = test_app();
        bot(&mut app, &json!([{"id": "i", "title": "Fix login", "status": "working", "thread": "t", "talk": true}]));
        for id in ["x", "y"] {
            app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": id, "name": "A talk", "kind": "group",
                "members": ["a", "t"], "conversation": {"level": "allow"}}})));
        }
        let mut seq = 0;
        let mut talk = |kind: &str, text: &str, link: serde_json::Value| {
            seq += 1;
            let data = json!({"text": text, "from": "host", "conversation": link});
            app.on_msg(Msg::Event(
                json!({"type": "threadEntry", "rev": seq, "thread": "t", "entry": {"id": format!("e{seq}"),
                "botId": "t", "seq": seq, "rev": seq, "kind": kind, "turn": 1, "createdAt": seq, "data": data}}),
            ));
        };
        talk("notice", "", json!({"id": "x", "name": "Refactor", "bot": "a", "state": "answered"}));
        talk("notice", "", json!({"id": "x", "name": "Refactor", "bot": "a", "state": "passed"}));
        let brought =
            json!({"id": "y", "name": "A", "bot": "a", "topic": "The branch", "state": "answered", "brought": true});
        talk("user", "It answered: dev.", brought);
        talk("notice", "", json!({"id": "x", "name": "Refactor", "bot": "a", "state": "failed", "brought": true}));
        let area = Rect::new(0, 0, 100, 30);
        let mut sheet =
            ThreadSheet { fetched: Fetched::Loaded, ..ThreadSheet::new("a".into(), "i".into(), "t".into()) };
        let draw = |app: &App, sheet: &ThreadSheet| {
            let lines = screen(area, |buf| thread_details(buf, area, app, sheet));
            lines.iter().map(|line| line.trim().trim_matches('│').trim().to_owned()).collect::<Vec<_>>()
        };
        let lines = draw(&app, &sheet);
        let rows: Vec<&str> = lines.iter().map(String::as_str).filter(|line| line.contains('›')).collect();
        assert_eq!(rows[..3], ["2 more rounds ›", "· A A · The branch · Answered ›", "× Refactor · Failed ›"]);
        assert!(!lines.iter().any(|line| line.contains("It answered")), "never the words: {lines:?}");

        // Picked, `↵` opens it.
        for (pick, label) in [("e3", "· A A · The branch"), ("talks/e1", "2 more rounds")] {
            sheet.pick = Some(pick.into());
            let lines = draw(&app, &sheet);
            let picked = lines.iter().find(|line| line.starts_with('▌')).expect("picked row");
            assert!(picked.trim_start_matches('▌').trim_start().starts_with(label), "{lines:?}");
            assert!(picked.find(label).unwrap() > 20, "centered: {picked}");
            assert!(lines.iter().any(|line| line.starts_with("↵ open · tab/⇧tab next · esc")), "{lines:?}");
        }
    }

    #[test]
    fn another_threads_message_says_whose_it_is() {
        let data = json!({"text": "I split auth.rs.", "from": "host", "fromThread": {"taskId": "t7", "title": "Refactor auth"}});
        let row = json!({"id": "e1", "botId": "t", "seq": 1, "turn": 1, "kind": "user", "data": data});
        let (_, entry) = Entry::parse(&row).expect("an entry");
        let mut out = Vec::new();
        told(&mut out, &entry, 60, true);
        let drawn = text(&out);
        assert!(drawn[0].contains("↪ From thread Refactor auth"), "{drawn:?}");
        assert!(drawn[1].contains("I split auth.rs."), "{drawn:?}");
    }

    #[test]
    fn a_quote_says_whose_words_it_is_and_never_a_hidden_title() {
        let line = |data: serde_json::Value| told_line(&data).join(" · ");
        let thread = |more: serde_json::Value| {
            let mut from = json!({"taskId": "t7", "title": "Release note"});
            from.as_object_mut().expect("an object").extend(more.as_object().expect("an object").clone());
            from
        };
        let cursor = json!({"app": {"label": "Cursor"}});
        assert_eq!(
            line(json!({"from": "host", "held": "ask", "fromThread": thread(cursor)})),
            "From Cursor's thread Release note · Held to Ask for this turn"
        );
        let hidden = json!({"app": {"label": "Cursor"}, "titleHidden": true});
        assert_eq!(line(json!({"from": "host", "fromThread": thread(hidden)})), "From Cursor");
        assert_eq!(
            line(json!({"from": "host", "fromThread": thread(json!({"titleHidden": true}))})),
            "From another thread"
        );
        // The message's own level is no lowering, nor is a word this app doesn't know.
        assert_eq!(line(json!({"level": "ask", "held": "sometimes", "mcp": {"label": "Cursor"}})), "From Cursor");
        assert_eq!(line(json!({"mcp": {"label": "Cursor"}, "status": "queued"})), "From Cursor · Queued");
        assert_eq!(line(json!({"from": "host", "relay": true})), "From the chat");
        assert_eq!(line(json!({"from": "host"})), "");
    }
}
