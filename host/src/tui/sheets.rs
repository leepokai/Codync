//! Drawing the `manage` sheets: a bot's pages, the routine form, marketplace, agent sign-in, fields.

use crate::tui::app::setups::setup_status;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};

use crate::tui::l10n::{self, fill, tr};
use serde_json::Value;

mod all_work_view;
mod computer_view;
mod details_view;
mod gear_view;
mod library_view;
mod login_keys_view;
mod market_view;
mod memory_import_view;
mod memory_view;
mod other_computers_view;
pub use all_work_view::draw as all_work;
pub use computer_view::draw as computer;
pub use details_view::draw as details;
pub use gear_view::draw as gear;
pub use library_view::draw as library;
pub use login_keys_view::draw as key_import;
pub use market_view::draw as market;
pub use memory_view::draw as memory;

use super::app::{App, Editor};
use super::manage::{AgentSetup, DetailRow, Fields, Input, Page, RoutineField, RoutineForm, SetupRow, Submit};
use super::md::width as w;
use super::view::{
    Note, buttons_foot, centered, composer_lines, frame_box, hline, input_line, keys_foot, paged, put, put_text,
    restyle, rput, scrolled, set_cursor, tabs, text_lines, theme, u, window,
};

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

/// A selectable row's background, highlighted when `sel`.
fn row(buf: &mut Buffer, inner: Rect, y: u16, sel: bool) -> Style {
    let t = theme();
    if sel {
        restyle(buf, Rect::new(inner.x - 1, y, inner.width + 2, 1), t.sel);
        t.sel
    } else {
        t.panel
    }
}

/// What is left of `body` under its first `rows`.
fn under(body: Rect, rows: u16) -> Rect {
    let rows = rows.min(body.height);
    Rect { y: body.y + rows, height: body.height - rows, ..body }
}

/// An error as what a sheet says over its keys.
fn failed(error: Option<&str>) -> Note<'_> {
    error.map(|e| (tr(e), theme().red))
}

/// What a row outside the thread limit is, in the apps' words.
const OUTSIDE: &str =
    "It doesn't take one of the bot's seats under Threads at once: it runs beside the threads that do.";

/// Over the keys, what the ⓘ of a picked row outside the thread limit means.
fn outside_note(picked: Option<&DetailRow<'_>>) -> Option<String> {
    let outside = picked.is_some_and(DetailRow::outside);
    outside.then(|| format!("ⓘ {}: {}", tr("Outside the limit"), tr(OUTSIDE)))
}

fn name_of(app: &App, bot: &str) -> String {
    app.bots.get(bot).map_or_else(String::new, |b| b.name.clone())
}

/// A bot's pages on the top line (Details, Computer, Library, Memory, Settings) with this one marked.
/// Returns the area under it.
pub fn page_tabs(buf: &mut Buffer, inner: Rect, current: Page) -> Rect {
    let t = theme();
    let keys = rput(buf, inner.x, inner.right(), inner.y, &l10n::keys("⇧←→ switch"), t.dim.patch(t.panel));
    let labels = Page::ALL.map(|page| {
        let style = if page == current { t.text.patch(t.sel) } else { t.secondary.patch(t.panel) };
        (format!(" {} ", tr(page.label())), style)
    });
    let at = Page::ALL.iter().position(|page| *page == current).unwrap_or(0);
    tabs(buf, Rect::new(inner.x, inner.y, keys.saturating_sub(inner.x + 1), 1), &labels, at);
    // A short window has no line to leave free under them.
    let rows = if inner.height < 12 { 1 } else { 2 };
    Rect::new(inner.x, inner.y + rows, inner.width, inner.height.saturating_sub(rows))
}

/// Ways to write when a routine runs.
// interface-text-ok: the words this field takes, the same in every language
const TIMES: &str = "daily 09:00 · weekdays 09:00 · every 2h · 0 9 * * 1-5 · webhook";
// interface-text-ok: the words this field takes, the same in every language
const MORE_TIMES: &str = "hourly :30 · weekly mon 09:00 · 2026-10-01 09:00";

pub fn routine(buf: &mut Buffer, area: Rect, f: &RoutineForm) {
    let t = theme();
    let names = [tr("Name"), tr("Instruction"), tr("Folder"), tr("Schedule")];
    let label_w = u(names.iter().map(|name| w(name)).max().unwrap_or(0) + 2);
    let [name, instruction, place, schedule] = &names;
    // The folder row and its hint push the schedule down.
    let hint = tr("Each run works here in a thread of its own.");
    let width = centered(area, 84, 0).width.saturating_sub(4);
    let vw = width.saturating_sub(label_w);
    let hint_h = u(text_lines(&hint, vw, usize::MAX).len());
    let d = if f.folder.is_some() { 2 + hint_h } else { 0 };
    let done = super::manage::complete_zone(&f.when.text, crate::store::now_ms());
    let (zone, zone_style) = if let Some(done) = done {
        (format!("tab → {done}"), t.secondary)
    } else {
        let zone = crate::routines::local_zone();
        (fill(&tr("Times are in {zone}; end with a zone to change it"), &[("zone", &zone)]), t.dim)
    };
    // The ways to write it stand in the empty field, or under it where they don't fit there.
    let inside = w(TIMES) <= usize::from(vw);
    let meanings = tr("every = from now on · webhook = when called");
    let hints: Vec<(String, Style)> =
        [(TIMES, t.dim), (MORE_TIMES, t.dim), (meanings.as_ref(), t.dim), (zone.as_str(), zone_style)]
            .into_iter()
            .skip(usize::from(inside))
            .flat_map(|(hint, style)| text_lines(hint, vw, usize::MAX).into_iter().map(move |line| (line, style)))
            .collect();
    let rows = 8 + d + u(hints.len());
    let r = centered(area, 84, rows + 4);
    let title = tr(if f.id.is_some() { "Edit routine" } else { "Set up a routine" });
    let inner = frame_box(buf, r, t.text, t.panel, Some((title.as_ref(), t.text)));
    let action = if f.saving { "Saving…" } else { "↵ Save" };
    let body = buttons_foot(buf, inner, action, "tab next · ⇧↵ new line", failed(f.error.as_deref()));
    // Each field has the text cursor while it is the focused one: that part of the form shows.
    scrolled(buf, body, rows, 0, |buf, inner| {
        let label = |on: bool| if on { t.bold } else { t.secondary }.patch(t.panel);
        let vx = inner.x + label_w;
        let at = |y: u16| Rect::new(vx, y, vw, 1);
        put(buf, inner.x, inner.y, label_w, name, label(f.field == RoutineField::Name));
        input_line(buf, at(inner.y), inner.y, &f.name, "e.g. Morning summary", f.field == RoutineField::Name, false);
        put(buf, inner.x, inner.y + 2, label_w, instruction, label(f.field == RoutineField::Instruction));
        multiline(
            buf,
            Rect::new(vx, inner.y + 2, vw, 4),
            &f.instruction,
            "Describe what this bot should do each time it runs.",
            f.field == RoutineField::Instruction,
        );
        if let Some(folder) = &f.folder {
            let on = f.field == RoutineField::Folder;
            put(buf, inner.x, inner.y + 7, label_w, place, label(on));
            input_line(buf, at(inner.y + 7), inner.y + 7, folder, "Bot's folder", on, false);
            put_text(buf, Rect::new(vx, inner.y + 8, vw, hint_h), &hint, t.dim.patch(t.panel));
        }
        let y = inner.y + 7 + d;
        put(buf, inner.x, y, label_w, schedule, label(f.field == RoutineField::When));
        let placeholder = match f.original_text.as_str() {
            "" if inside => TIMES,
            // interface-text-ok: the words this field takes, the same in every language
            "" => "daily 09:00",
            text => text,
        };
        input_line(buf, at(y), y, &f.when, placeholder, f.field == RoutineField::When, false);
        for (y, (hint, style)) in (y + 1..).zip(&hints) {
            put(buf, vx, y, vw, hint, style.patch(t.panel));
        }
    });
}

/// A text field over several lines, following its cursor.
fn multiline(buf: &mut Buffer, r: Rect, e: &Editor, placeholder: &str, active: bool) {
    let t = theme();
    if e.text.is_empty() {
        put_text(buf, r, &tr(placeholder), t.dim.patch(t.panel));
        if active {
            set_cursor(Position::new(r.x, r.y));
        }
        return;
    }
    let (lines, cur) = composer_lines(e, usize::from(r.width.saturating_sub(1)).max(1));
    let first = cur.1.saturating_sub(usize::from(r.height).saturating_sub(1));
    for (j, l) in lines.iter().skip(first).take(usize::from(r.height)).enumerate() {
        put(buf, r.x, r.y + u(j), r.width, l, t.text.patch(t.panel));
    }
    if active {
        set_cursor(Position::new(r.x + u(cur.0), r.y + u(cur.1 - first)));
    }
}

pub fn agent(buf: &mut Buffer, area: Rect, app: &App, a: &AgentSetup) {
    let t = theme();
    let b = app.backends.iter().find(|b| b["id"] == a.backend.as_str());
    let name = b.map_or(a.backend.as_str(), |b| s(b, "name"));
    let rows = app.agent_rows(a);
    let words: Vec<(&str, String, String)> = rows.iter().map(|row| setup_row(app, a, b, name, row)).collect();
    let signed_in = agent_signed_in(a, b);
    let set_up = app.agent_set_up(a);
    let curated = b.is_some_and(|b| b["curated"] == true);
    let status = if a.busy && a.signing_in.is_none() {
        if a.auth.is_none() {
            format!("Checking with {name}… The first check can download it.")
        } else {
            tr("Working…").into_owned()
        }
    } else if signed_in != Some(true) && b.is_some_and(|b| b["node"] == "missing") {
        "Add Node.js first.".into()
    } else if !set_up {
        if curated { "Install it first.".into() } else { format!("Not set up on {} yet.", app.host) }
    } else {
        match signed_in {
            Some(true) => "Signed in.".into(),
            Some(false) => "Not signed in yet.".into(),
            None => format!("Couldn't tell. Skip this if you've already signed in on {}.", app.host),
        }
    };
    let signed_in_style = if signed_in == Some(true) { t.green } else { t.text }.add_modifier(Modifier::BOLD);
    // What the agent is and how its sign-in stands, then the rows.
    let mut head = vec![];
    if let Some(about) = b.map(|b| s(b, "description")).filter(|d| !d.is_empty()) {
        head.extend([(tr(about).into_owned(), t.secondary), (String::new(), t.text)]);
    }
    head.push((tr(&status).into_owned(), signed_in_style));
    if signed_in != Some(true)
        && let Some(d) = a.auth.as_ref().and_then(|v| v["detail"].as_str()).filter(|d| !d.is_empty())
    {
        head.push((tr(d).into_owned(), t.dim));
    }
    head.push((String::new(), t.text));
    let width = centered(area, 90, 0).width.saturating_sub(4);
    let head: Vec<(String, Style)> = head
        .into_iter()
        .flat_map(|(text, style)| text_lines(&text, width, usize::MAX).into_iter().map(move |line| (line, style)))
        .collect();
    // The login profiles' heading stands over the first of them, a free line over it.
    let headed = rows.iter().position(|row| matches!(row, SetupRow::DefaultLoginProfile));
    // What a row does stands beside its title, or under it, whole, where it has no room there.
    let room = width.saturating_sub(3);
    let beside = |title: &str, detail: &str| w(title) + 2 + w(detail) <= usize::from(room);
    let titled = |title: &str| text_lines(title, room, usize::MAX);
    let under = |title: &str, detail: &str| {
        if detail.is_empty() || beside(title, detail) { vec![] } else { text_lines(detail, room, usize::MAX) }
    };
    let mut lines = vec![u(head.len())];
    for (i, (_, title, detail)) in words.iter().enumerate() {
        let start = lines[i] + if headed == Some(i) { 2 } else { 0 };
        lines[i] = start;
        lines.push(start + u(titled(title).len() + under(title, detail).len()));
    }
    let height = lines[words.len()];
    let r = centered(area, 90, (height + u(rows.len()) + 7).max(14));
    let inner = frame_box(buf, r, t.text, t.panel, Some((name, t.text)));
    let body = keys_foot(buf, inner, failed(a.error.as_deref()), &agent_keys(app, a, rows.get(a.cursor)));
    // The picked row's last line shows.
    let focus = lines.get(a.cursor + 1).map_or(0, |next| next - 1);
    scrolled(buf, body, height, focus, |buf, inner| {
        for (y, (line, style)) in (inner.y..).zip(&head) {
            put(buf, inner.x, y, inner.width, line, style.patch(t.panel));
        }
        if let Some(at) = headed {
            let y = inner.y + lines[at] - 1;
            put(buf, inner.x, y, inner.width, &tr("Login profiles"), t.secondary.patch(t.panel));
        }
        for (i, (icon, title, detail)) in words.iter().enumerate() {
            let y = inner.y + lines[i];
            let words = titled(title).into_iter().map(|line| (line, t.bold));
            let words = words.chain(under(title, detail).into_iter().map(|line| (line, t.secondary)));
            for (y, (line, style)) in (y..).zip(words) {
                let base = row(buf, inner, y, i == a.cursor);
                put(buf, inner.x + 3, y, room, &line, style.patch(base));
            }
            let base = if i == a.cursor { t.sel } else { t.panel };
            put(buf, inner.x, y, 3, icon, t.secondary.patch(base));
            if beside(title, detail) {
                let x = inner.x + 3 + u(w(title)) + 2;
                put(buf, x, y, inner.right().saturating_sub(x), detail, t.secondary.patch(base));
            }
        }
    });
}

/// A setup row's mark, name and what it does.
fn setup_row<'a>(
    app: &App,
    a: &AgentSetup,
    b: Option<&Value>,
    name: &str,
    row: &'a SetupRow,
) -> (&'a str, String, String) {
    let curated = b.is_some_and(|b| b["curated"] == true);
    let signed_in = agent_signed_in(a, b);
    let default = tr("Default");
    let in_browser = b.is_some_and(|b| b["loginProfileSignIn"] == "browser");
    let (icon, title, detail) = match row {
        SetupRow::Install => match setup_status(app.setup_of(&a.backend, "install")) {
            Some(status) => ("↓", "Install".to_owned(), status.to_owned()),
            None => ("↓", "Install".to_owned(), format!("Runs the official installer on {}.", app.host)),
        },
        SetupRow::Node => match setup_status(app.setup_of(&a.backend, "node")) {
            Some(status) => ("↓", "Add Node.js".to_owned(), status.to_owned()),
            None => ("↓", "Add Node.js".to_owned(), format!("{name} runs on Node.js. Codync adds its own copy.")),
        },
        SetupRow::Login => ("›_", "Sign in".to_owned(), format!("In a terminal on {}.", app.host)),
        SetupRow::Method(m) => {
            let (icon, fallback) = match s(m, "kind") {
                "terminal" => ("›_", format!("In a terminal on {}.", app.host)),
                "envVar" => ("⚿", format!("Saved on {} only.", app.host)),
                _ => ("◎", format!("Opens a browser on {}.", app.host)),
            };
            let d = m["description"].as_str().map_or(fallback, str::to_owned);
            (icon, s(m, "name").to_owned(), d)
        }
        // A registry agent downloads on its first start; an app's own CLI comes from Install.
        SetupRow::Check if !app.agent_set_up(a) && !curated => (
            "↓",
            "Set up".to_owned(),
            format!("Downloads {name} on {} if it needs to, then checks its sign-in.", app.host),
        ),
        SetupRow::Check => ("↻", "Check again".to_owned(), String::new()),
        SetupRow::Brings => ("≡", "What the agent brings".to_owned(), String::new()),
        SetupRow::DefaultLoginProfile => {
            let own = b.map_or(&Value::Null, |b| &b["defaultLoginProfile"]);
            let state = signed_in.map(|on| tr(if on { "Signed in" } else { "Not signed in" }));
            let name = own["name"].as_str().unwrap_or("Default login profile");
            ("◎", name.to_owned(), login_profile_detail(Some(&default), own, state.as_deref()))
        }
        SetupRow::LoginProfile(login_profile) if login_profile["kind"] == "apiKey" => {
            let vars: Vec<&str> =
                login_profile["vars"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            let keys = if vars.is_empty() { tr("No key yet").into_owned() } else { vars.join(", ") };
            let state = format!("{keys} · {}", l10n::keys("↵ edit keys"));
            let detail = login_profile_detail(Some(&tr("API key")), login_profile, Some(&state));
            ("⚿", login_profile["name"].as_str().unwrap_or("New login profile").to_owned(), detail)
        }
        SetupRow::LoginProfile(login_profile) => {
            let state = if login_profile["signedIn"] == true {
                tr("Signed in").into_owned()
            } else if a.signing_in.as_deref() == login_profile["id"].as_str() {
                tr("Finish signing in in the browser on {name}…").replace("{name}", &app.host)
            } else {
                format!("{} · {}", tr("Not signed in"), l10n::keys("↵ sign in"))
            };
            let detail = login_profile_detail(None, login_profile, Some(&state));
            ("◎", login_profile["name"].as_str().unwrap_or("New login profile").to_owned(), detail)
        }
        SetupRow::AddAccount => {
            let how = if in_browser {
                "Signs in another {name} account in a browser on {other}."
            } else {
                "Signs in another {name} account in a terminal on {other}."
            };
            ("+", "Add account".to_owned(), fill(&tr(how), &[("name", name), ("other", &app.host)]))
        }
        SetupRow::AddApiKey => {
            let what = tr("Runs {name} on keys you type or import from your login shell.");
            ("+", "Add API key".to_owned(), fill(&what, &[("name", name)]))
        }
    };
    (icon, tr(&title).into_owned(), tr(&detail).into_owned())
}

/// The keys under an agent's setup: what the picked row adds to moving and running it.
fn agent_keys(app: &App, a: &AgentSetup, picked: Option<&SetupRow>) -> String {
    let more = match picked {
        Some(SetupRow::DefaultLoginProfile) => " · r rename login profile",
        Some(SetupRow::LoginProfile(_)) => " · r rename login profile · x remove login profile",
        row if app.failed_setup(&a.backend, row).is_some() => " · t try again",
        _ => "",
    };
    format!("↑↓ move · ↵ run{more} · esc back")
}

/// Whether the agent is signed in, by the last check, else by what the host said; none when nobody knows.
fn agent_signed_in(a: &AgentSetup, b: Option<&Value>) -> Option<bool> {
    a.auth.as_ref().map_or_else(|| b.and_then(|b| b["signedIn"].as_bool()), |v| v["signedIn"].as_bool())
}

/// A login profile row's detail: `lead`, who it signs in (under a name the user gave it; otherwise that is its title),
/// then its state.
fn login_profile_detail(lead: Option<&str>, login_profile: &Value, state: Option<&str>) -> String {
    let email = login_profile["email"].as_str().filter(|_| login_profile["label"].is_string());
    [lead, email, state].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

pub fn fields(buf: &mut Buffer, area: Rect, f: &Fields) {
    let t = theme();
    let tall = f.inputs.iter().any(|i| i.multiline);
    let width = centered(area, 84, 0).width.saturating_sub(4);
    let note = text_lines(&tr(&f.note), width, usize::MAX);
    let choices = u(usize::from(f.choices.len() > 1) * 2);
    // Labels get the room of the longest one, up to half of it, and a second line where that is too little.
    let named = |input: &Input| format!("{}{}", tr(&input.label), if input.required { " *" } else { "" });
    let label_w =
        u(f.inputs.iter().map(|i| w(&named(i)) + 1).max().unwrap_or(0)).clamp(18.min(width / 2), width / 2 + 1);
    let labels: Vec<Vec<String>> = f.inputs.iter().map(|i| text_lines(&named(i), label_w - 1, 2)).collect();
    let last = u(labels.last().map_or(1, Vec::len));
    let rows = u(note.len() + 1 + f.inputs.len() * 2) + choices + if tall { 3 } else { last - 1 };
    // Under the rows a rule, the line for what went wrong and the buttons, in a frame.
    let r = centered(area, 84, if tall { 20 } else { rows + 5 });
    let title = tr(&f.title);
    let inner = frame_box(buf, r, t.text, t.panel, Some((title.as_ref(), t.text)));
    let action = match (&f.submit, f.saving) {
        (Submit::Connector(_), true) => "Connecting…",
        (_, true) => "Saving…",
        (Submit::Connection(_), false) => "↵ Continue",
        (Submit::Connector(_), false) => "↵ Connect",
        (_, false) => "↵ Save",
    };
    let keys = if matches!(f.submit, Submit::Connection(_)) {
        "tab next"
    } else if tall {
        "⇧↵ new line"
    } else if matches!(f.submit, Submit::LoginProfileKeys { .. }) {
        "tab next · ^x remove · ^l import"
    } else {
        "tab next"
    };
    let foot = buttons_foot(buf, inner, action, keys, failed(f.error.as_deref()));
    let body = Rect { height: foot.height.saturating_sub(1), ..foot };
    hline(buf, inner.x, body.bottom(), inner.width, t.line.patch(t.panel));
    let choices_at = u(note.len()) + 1;
    scrolled(buf, body, if tall { rows.max(body.height) } else { rows - 1 }, choices_at, |buf, inner| {
        for (y, line) in (inner.y..).zip(&note) {
            put(buf, inner.x, y, inner.width, line, t.dim.patch(t.panel));
        }
        let mut y = inner.y + choices_at;
        let (vx, vw) = (inner.x + label_w, inner.width.saturating_sub(label_w));
        if choices > 0 {
            let on = f.cursor == 0;
            put(buf, inner.x, y, label_w - 1, &tr("Runs"), if on { t.bold } else { t.secondary }.patch(t.panel));
            let base = if on { t.sel } else { t.panel };
            put(buf, vx, y, vw, &format!("‹ {} ›", tr(&f.choices[f.choice])), t.text.patch(base));
            y += 2;
        }
        for (i, input) in f.inputs.iter().enumerate() {
            let on = f.cursor == i + usize::from(choices > 0);
            let label = if on { t.bold } else { t.secondary }.patch(t.panel);
            for (y, line) in (y..).zip(&labels[i]) {
                put(buf, inner.x, y, label_w - 1, line, label);
            }
            if input.multiline {
                let field = Rect::new(vx, y, vw, inner.bottom().saturating_sub(y));
                multiline(buf, field, &input.ed, &input.placeholder, on);
                break;
            }
            let shown = if input.secret {
                Editor {
                    text: "•".repeat(input.ed.text.chars().count()),
                    cursor: "•".len() * input.ed.text[..input.ed.cursor].chars().count(),
                }
            } else {
                input.ed.clone()
            };
            input_line(buf, Rect::new(vx, y, vw, 1), y, &shown, &input.placeholder, on, false);
            y += 2;
        }
    });
}
