//! Drawing the `manage` sheets: a bot's pages, the routine form, marketplace, agent sign-in, fields.

use crate::tui::app::setups::setup_status;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use crate::tui::l10n::{fill, tr};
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
use super::manage::{AgentSetup, DetailRow, Fields, Page, RoutineField, RoutineForm, SetupRow, Submit};
use super::md::{truncate, wrap};
use super::view::{
    centered, composer_lines, frame_box, hline, input_line, put, restyle, rput, set_cursor, theme, u, window,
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

fn footer(buf: &mut Buffer, inner: Rect, error: Option<&str>, keys: &str) {
    let t = theme();
    let by = inner.bottom() - 1;
    if let Some(e) = error {
        let shown = tr(e);
        put(
            buf,
            inner.x,
            by - 1,
            inner.width,
            &truncate(shown.as_ref(), usize::from(inner.width)),
            t.red.patch(t.panel),
        );
    }
    let keys = tr(keys);
    put(buf, inner.x, by, inner.width, keys.as_ref(), t.dim.patch(t.panel));
}

/// What a row outside the thread limit is, in the apps' words.
const OUTSIDE: &str =
    "It doesn't take one of the bot's seats under Threads at once: it runs beside the threads that do.";

/// Over the keys, what the ⓘ of a picked row outside the thread limit means, on up to two lines. Returns where the
/// page's rows end: the note's top, or the free line over the keys.
fn outside_note(buf: &mut Buffer, inner: Rect, picked: Option<&DetailRow<'_>>) -> u16 {
    let keys = inner.bottom() - 1;
    if !picked.is_some_and(DetailRow::outside) {
        return keys - 1;
    }
    let t = theme();
    let width = usize::from(inner.width);
    let note = format!("ⓘ {}: {}", tr("Outside the limit"), tr(OUTSIDE));
    let mut lines: Vec<String> = wrap(&[Span::raw(note)], width, &[], &[])
        .iter()
        .map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect())
        .collect();
    if lines.len() > 2 {
        let rest = lines.split_off(1).join(" ");
        lines.push(truncate(&rest, width));
    }
    let top = keys - u(lines.len());
    for (y, line) in (top..).zip(&lines) {
        put(buf, inner.x, y, inner.width, line, t.secondary.patch(t.panel));
    }
    top
}

fn name_of(app: &App, bot: &str) -> String {
    app.bots.get(bot).map_or_else(String::new, |b| b.name.clone())
}

/// A bot's pages on the top line (Details, Computer, Library, Memory, Settings) with this one marked.
/// Returns the area under it.
pub fn page_tabs(buf: &mut Buffer, inner: Rect, current: Page) -> Rect {
    let t = theme();
    let mut x = inner.x;
    for page in Page::ALL {
        let style = if page == current { t.text.patch(t.sel) } else { t.secondary.patch(t.panel) };
        let tab = tr(page.label());
        x = put(buf, x, inner.y, inner.right().saturating_sub(x), &format!(" {tab} "), style) + 1;
    }
    rput(buf, inner.right(), inner.y, "⇧←→ page", t.dim.patch(t.panel));
    Rect::new(inner.x, inner.y + 2, inner.width, inner.height.saturating_sub(2))
}

pub fn routine(buf: &mut Buffer, area: Rect, f: &RoutineForm) {
    let t = theme();
    // The folder row and its hint push the schedule down.
    let d = if f.folder.is_some() { 3 } else { 0 };
    let r = centered(area, 84, 15 + d);
    let title = if f.id.is_some() { "Edit routine" } else { "New routine" };
    let inner = frame_box(buf, r, t.text, t.panel, Some((title, t.text)));
    let label = |on: bool| if on { t.bold } else { t.secondary }.patch(t.panel);
    let vx = inner.x + 9;
    let vw = inner.width.saturating_sub(9);
    let at = |y: u16| Rect::new(vx, y, vw, 1);
    put(buf, inner.x, inner.y, 9, tr("Name").as_ref(), label(f.field == RoutineField::Name));
    input_line(buf, at(inner.y), inner.y, &f.name, "Morning summary", f.field == RoutineField::Name, false);
    put(buf, inner.x, inner.y + 2, 9, "Do", label(f.field == RoutineField::Instruction));
    multiline(
        buf,
        Rect::new(vx, inner.y + 2, vw, 4),
        &f.instruction,
        "What the bot does each time",
        f.field == RoutineField::Instruction,
    );
    if let Some(folder) = &f.folder {
        let on = f.field == RoutineField::Folder;
        put(buf, inner.x, inner.y + 7, 9, tr("Folder").as_ref(), label(on));
        input_line(buf, at(inner.y + 7), inner.y + 7, folder, "Bot's folder", on, false);
        let hint = tr("Each run works here in a thread of its own.");
        put(buf, vx, inner.y + 8, vw, hint.as_ref(), t.dim.patch(t.panel));
    }
    put(buf, inner.x, inner.y + 7 + d, 9, "When", label(f.field == RoutineField::When));
    let placeholder = if f.original_text.is_empty() {
        "daily 09:00 · weekdays 09:00 · every 2h · 0 9 * * 1-5 · webhook"
    } else {
        &f.original_text
    };
    input_line(buf, at(inner.y + 7 + d), inner.y + 7 + d, &f.when, placeholder, f.field == RoutineField::When, false);
    put(
        buf,
        vx,
        inner.y + 8 + d,
        vw,
        "or hourly :30 · weekly mon 09:00 · 2026-10-01 09:00 (once)",
        t.dim.patch(t.panel),
    );
    put(buf, vx, inner.y + 9 + d, vw, "every = from now on · webhook = when called", t.dim.patch(t.panel));
    let (zone_hint, zone_style) = match super::manage::complete_zone(&f.when.text, crate::store::now_ms()) {
        Some(done) => (format!("tab → {done}"), t.secondary),
        None => (format!("times in {}; end with a zone to change it", crate::routines::local_zone()), t.dim),
    };
    put(buf, vx, inner.y + 10 + d, vw, &zone_hint, zone_style.patch(t.panel));
    let by = inner.bottom() - 1;
    if let Some(e) = &f.error {
        put(buf, inner.x, by - 1, inner.width, e, t.red.patch(t.panel));
    }
    let x = put(buf, inner.x, by, 14, if f.saving { " … Saving " } else { " ↵ Save " }, t.btn_primary) + 1;
    put(buf, x, by, 12, " esc Cancel ", t.text.patch(t.btn).add_modifier(Modifier::BOLD));
    rput(buf, inner.right(), by, "tab next field · ⇧↵ new line", t.dim.patch(t.panel));
}

/// A text field over several lines, following its cursor.
fn multiline(buf: &mut Buffer, r: Rect, e: &Editor, placeholder: &str, active: bool) {
    let t = theme();
    if e.text.is_empty() {
        put(buf, r.x, r.y, r.width, placeholder, t.dim.patch(t.panel));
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
    let login_profiles = usize::from(rows.iter().any(|r| matches!(r, SetupRow::DefaultLoginProfile))) * 2;
    let r = centered(area, 90, u(rows.len() * 2 + login_profiles + 11).max(14));
    let inner = frame_box(buf, r, t.text, t.panel, Some((name, t.text)));
    let mut y = inner.y;
    let mut headed = false;
    if let Some(d) = b.map(|b| s(b, "description")).filter(|d| !d.is_empty()) {
        let shown = tr(d);
        put(
            buf,
            inner.x,
            y,
            inner.width,
            &truncate(shown.as_ref(), usize::from(inner.width)),
            t.secondary.patch(t.panel),
        );
        y += 2;
    }
    let signed_in =
        a.auth.as_ref().map_or_else(|| b.and_then(|b| b["signedIn"].as_bool()), |v| v["signedIn"].as_bool());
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
    let style = if signed_in == Some(true) { t.green } else { t.text };
    let status = tr(&status);
    put(buf, inner.x, y, inner.width, status.as_ref(), style.patch(t.panel).add_modifier(Modifier::BOLD));
    y += 1;
    if signed_in != Some(true)
        && let Some(d) = a.auth.as_ref().and_then(|v| v["detail"].as_str()).filter(|d| !d.is_empty())
    {
        let shown = tr(d);
        put(buf, inner.x, y, inner.width, &truncate(shown.as_ref(), usize::from(inner.width)), t.dim.patch(t.panel));
        y += 1;
    }
    y += 1;
    let default = tr("Default");
    let in_browser = b.is_some_and(|b| b["loginProfileSignIn"] == "browser");
    for (i, rw) in rows.iter().enumerate() {
        let heading = !headed && matches!(rw, SetupRow::DefaultLoginProfile);
        if y + 1 + u16::from(heading) * 2 >= inner.bottom().saturating_sub(2) {
            break;
        }
        if heading {
            headed = true;
            put(buf, inner.x, y + 1, inner.width, &tr("Login profiles"), t.secondary.patch(t.panel));
            y += 2;
        }
        let base = row(buf, inner, y, i == a.cursor);
        let (icon, title, detail) = match rw {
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
            SetupRow::Check if !set_up && !curated => (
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
                let state = format!("{keys} · ↵ {}", tr("Edit keys"));
                let detail = login_profile_detail(Some(&tr("API key")), login_profile, Some(&state));
                ("⚿", login_profile["name"].as_str().unwrap_or("New login profile").to_owned(), detail)
            }
            SetupRow::LoginProfile(login_profile) => {
                let state = if login_profile["signedIn"] == true {
                    tr("Signed in").into_owned()
                } else if a.signing_in.as_deref() == login_profile["id"].as_str() {
                    tr("Finish signing in in the browser on {name}…").replace("{name}", &app.host)
                } else {
                    format!("{} · ↵ {}", tr("Not signed in"), tr("Sign in"))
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
            SetupRow::Enabled => {
                let on = b.is_some_and(|b| b["enabled"] != false);
                (
                    if on { "✓" } else { "○" },
                    "Enabled".to_owned(),
                    "When off, it's hidden from the agent pickers. Bots already set to it keep running it.".to_owned(),
                )
            }
            SetupRow::Pin => {
                let pinned = app.pinned_agents.iter().any(|p| p == &a.backend);
                (
                    if pinned { "★" } else { "☆" },
                    if pinned { "Unpin agent".to_owned() } else { "Pin agent".to_owned() },
                    "Shown first in Extensions on this device.".to_owned(),
                )
            }
            SetupRow::Uninstall => (
                "✕",
                "Uninstall".to_owned(),
                format!("Removes what Codync installed for it on {}. Sign-ins stay.", app.host),
            ),
        };
        let title = tr(&title);
        let detail = tr(&detail);
        put(buf, inner.x, y, 3, icon, t.secondary.patch(base));
        let nx = put(buf, inner.x + 3, y, 30, title.as_ref(), t.bold.patch(base)) + 2;
        put(
            buf,
            nx,
            y,
            inner.right().saturating_sub(nx),
            &truncate(detail.as_ref(), usize::from(inner.right().saturating_sub(nx))),
            t.secondary.patch(base),
        );
        y += 1;
    }
    let keys = tr("↑↓ move · ↵ run · esc back");
    let keys = match rows.get(a.cursor) {
        Some(SetupRow::DefaultLoginProfile) => format!("{keys} · r {}", tr("Rename login profile")),
        Some(SetupRow::LoginProfile(_)) => {
            format!("{keys} · r {} · x {}", tr("Rename login profile"), tr("Remove login profile"))
        }
        Some(SetupRow::Enabled) => {
            let on = b.is_some_and(|b| b["enabled"] != false);
            format!("{keys} · ↵ {}", tr(if on { "Disable" } else { "Enable" }))
        }
        Some(SetupRow::Pin) => {
            let pinned = app.pinned_agents.iter().any(|p| p == &a.backend);
            format!("{keys} · ↵ {}", tr(if pinned { "Unpin agent" } else { "Pin agent" }))
        }
        Some(SetupRow::Uninstall) => format!("{keys} · ↵ {}", tr("Uninstall")),
        row if app.failed_setup(&a.backend, row).is_some() => format!("{keys} · t {}", tr("Try again")),
        _ => keys.into_owned(),
    };
    footer(buf, inner, a.error.as_deref(), &keys);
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
    let h = if tall { 20 } else { u(f.inputs.len() * 2 + usize::from(f.choices.len() > 1) * 2 + 8) };
    let r = centered(area, 84, h);
    let title = tr(&f.title);
    let note = tr(&f.note);
    let inner = frame_box(buf, r, t.text, t.panel, Some((title.as_ref(), t.text)));
    let mut y = inner.y;
    put(buf, inner.x, y, inner.width, &truncate(note.as_ref(), usize::from(inner.width)), t.dim.patch(t.panel));
    y += 2;
    let label_w = 18u16;
    let vx = inner.x + label_w;
    let vw = inner.width.saturating_sub(label_w);
    let mut row_i = 0;
    if f.choices.len() > 1 {
        let on = f.cursor == 0;
        let runs = tr("Runs");
        put(buf, inner.x, y, label_w, runs.as_ref(), if on { t.bold } else { t.secondary }.patch(t.panel));
        let base = if on { t.sel } else { t.panel };
        put(buf, vx, y, vw, &format!("‹ {} ›", f.choices[f.choice]), t.text.patch(base));
        y += 2;
        row_i = 1;
    }
    for (i, input) in f.inputs.iter().enumerate() {
        let on = f.cursor == row_i + i;
        let star = if input.required { " *" } else { "" };
        let label = tr(&input.label);
        put(
            buf,
            inner.x,
            y,
            label_w - 1,
            &truncate(&format!("{label}{star}"), usize::from(label_w - 1)),
            if on { t.bold } else { t.secondary }.patch(t.panel),
        );
        if input.multiline {
            multiline(
                buf,
                Rect::new(vx, y, vw, inner.bottom().saturating_sub(y + 3)),
                &input.ed,
                &input.placeholder,
                on,
            );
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
    let by = inner.bottom() - 1;
    if let Some(e) = &f.error {
        put(buf, inner.x, by - 1, inner.width, e, t.red.patch(t.panel));
    }
    hline(buf, inner.x, by - 2, inner.width, t.line.patch(t.panel));
    let x = put(
        buf,
        inner.x,
        by,
        14,
        match (&f.submit, f.saving) {
            (Submit::Connector(_), true) => " … Connecting ",
            (_, true) => " … Saving ",
            (Submit::Connection(_), false) => " ↵ Continue ",
            (Submit::Connector(_), false) => " ↵ Connect ",
            (_, false) => " ↵ Save ",
        },
        t.btn_primary,
    ) + 1;
    put(buf, x, by, 12, " esc Cancel ", t.text.patch(t.btn).add_modifier(Modifier::BOLD));
    let hint = if matches!(f.submit, Submit::Connection(_)) {
        "tab next · esc close"
    } else if tall {
        "⇧↵ new line · paste works"
    } else if matches!(f.submit, Submit::LoginProfileKeys { .. }) {
        "tab next field · ^x remove · ^l import"
    } else {
        "tab next field"
    };
    rput(buf, inner.right(), by, &tr(hint), t.dim.patch(t.panel));
}
