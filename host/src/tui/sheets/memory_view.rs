//! A bot's memory: about you, this bot's own, its dreams and Claude Code's own memory where it is kept on.

use super::{
    App, Buffer, Rect, centered, failed, frame_box, keys_foot, name_of, page_tabs, paged, put, put_text, row, s,
    text_lines, theme, u, under, w,
};
use crate::tui::app::OwnMemory;
use crate::tui::l10n::{fill, tr};
use crate::tui::manage::{MemoryMode, MemorySheet, Page, Scroll, Section};
use crate::tui::md::{truncate, wrap};
use crate::tui::view::{put_line, put_lines, scroll_lines, when};
use codync_mem::files::MAIN;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use serde_json::Value;
use std::ops::Range;

pub fn draw(buf: &mut Buffer, area: Rect, app: &App, memory: &MemorySheet) {
    let palette = theme();
    let rect = centered(area, 100, 32);
    let title = name_of(app, &memory.bot);
    let inner = frame_box(buf, rect, palette.text, palette.panel, Some((&title, palette.text)));
    let inner = page_tabs(buf, inner, Page::Memory);
    let left = keys_foot(buf, inner, failed(memory.error.as_deref()), &keys(app, memory));
    tabs(buf, inner, memory);
    let body = Rect::new(inner.x, inner.y + 2, inner.width, left.height.saturating_sub(2));
    match &memory.mode {
        MemoryMode::File { detail, history: None, .. } => note(buf, body, detail.as_ref(), &memory.scroll),
        MemoryMode::File { detail, history: Some(at), .. } => {
            history(buf, body, app, detail.as_ref(), *at, &memory.scroll);
        }
        MemoryMode::Import(import) => super::memory_import_view::draw(buf, body, import, &memory.scroll),
        MemoryMode::Browse => match memory.section {
            Section::Notes => paged(buf, body, &memory.scroll, |buf, all| notes(buf, all, memory)),
            Section::Yours | Section::Bot => main_memory(buf, body, app, memory),
            Section::Dreams => {
                let settings = dream_settings(app, memory);
                paged(buf, body, &memory.scroll, |buf, all| dreams(buf, all, settings.as_deref(), memory));
            }
            Section::Harness => harness(buf, body, memory),
        },
    }
}

/// The keys of what the page shows.
fn keys(app: &App, memory: &MemorySheet) -> String {
    let keys = match &memory.mode {
        MemoryMode::File { history: None, .. } if app.edits_memory() => {
            "↑↓ scroll · e edit · R rename · x delete · h history · esc back"
        }
        MemoryMode::File { history: None, .. } => "↑↓ scroll · esc back",
        MemoryMode::File { history: Some(_), .. } => "↑↓ move · ↵ bring back this version · esc back",
        MemoryMode::Import(_) => "↑↓ move · space select · ↵ import · esc back",
        MemoryMode::Browse => match memory.section {
            Section::Notes if !app.edits_memory() => "←→ switch · ↑↓ move · ↵ open · esc close",
            Section::Notes if memory.view.as_ref().is_some_and(|v| v["shared"] == true) => {
                "←→ ↑↓ · ↵ open · n new · N new shared note · e edit · R rename · x delete · h history · esc close"
            }
            Section::Notes => {
                "←→ switch · ↑↓ move · ↵ open · n new · e edit · R rename · x delete · h history · esc close"
            }
            Section::Yours | Section::Bot => return main_keys(app, memory),
            Section::Dreams if app.bots.get(&memory.bot).is_some_and(|b| b.codync_memory) => {
                "←→ switch · ↑↓ move · g agent · d model · e per agent · i idle time · b messages · r refresh · esc close"
            }
            Section::Dreams => "←→ switch · ↑↓ move · r refresh · esc close",
            Section::Harness => "Read only · ←→ switch · ↑↓ scroll · r refresh · m turn off · esc close",
        },
    };
    keys.to_owned()
}

fn tabs(buf: &mut Buffer, inner: Rect, memory: &MemorySheet) {
    let palette = theme();
    let sections = memory.sections();
    let labels: Vec<(String, Style)> = sections
        .iter()
        .map(|section| {
            let picked = *section == memory.section;
            let style = if picked { palette.text.patch(palette.sel) } else { palette.secondary.patch(palette.panel) };
            (format!(" {} ", tr(section.label())), style)
        })
        .collect();
    let at = sections.iter().position(|section| *section == memory.section).unwrap_or(0);
    let (_, x) = super::tabs(buf, inner, &labels, at);
    if memory.busy {
        put(buf, x, inner.y, inner.right().saturating_sub(x), &tr("Loading…"), palette.dim.patch(palette.panel));
    }
}

/// A layer's whole `MEMORY.md` under its switches and size, headings bold.
fn main_memory(buf: &mut Buffer, body: Rect, app: &App, memory: &MemorySheet) {
    let palette = theme();
    let (Some(view), Some(shared)) = (&memory.view, memory.section.layer()) else { return };
    let layer = &view[if shared { "yours" } else { "bot" }];
    let size =
        tr("{used} of {cap}").replace("{used}", &layer["used"].to_string()).replace("{cap}", &layer["cap"].to_string());
    let content = memory.main[usize::from(shared)].as_ref().map(|file| file["content"].as_str().unwrap_or_default());
    let text: Vec<Span<'static>> = match content {
        None => vec![Span::styled(tr("Loading…").into_owned(), palette.text)],
        Some(content) if content.trim().is_empty() => {
            let empty = tr(if shared {
                "Nothing shared yet."
            } else {
                "Nothing yet. What this bot learns about the work shows up here."
            });
            vec![Span::styled(empty.into_owned(), palette.secondary)]
        }
        Some(content) => content
            .split_inclusive('\n')
            .map(|line| {
                let style = if line.starts_with('#') { palette.bold } else { palette.text };
                Span::styled(line.to_owned(), style)
            })
            .collect(),
    };
    let about = caption_note(app, memory, view);
    read(buf, body, Some(&about), &format!("{MAIN} · {size}"), &text, &memory.scroll);
}

/// The line above a `MEMORY.md`. About you leads with remembering the person, this bot's switch, for whichever memory it
/// keeps; This bot says which memories it keeps.
fn caption_note(app: &App, memory: &MemorySheet, view: &Value) -> String {
    let bot = app.bots.get(&memory.bot);
    if memory.section == Section::Yours {
        let shared = tr(if view["shared"] == true {
            "Shared by your bots · s stops this bot using it"
        } else {
            "This bot doesn't use what your bots share · s turns it on"
        });
        match bot {
            Some(b) => {
                let about =
                    tr(if b.remembering_person { "remembers you: on" } else { "remembers you: off, work only" });
                format!("{about} · {shared}")
            }
            None => shared.into_owned(),
        }
    } else {
        let harness = app.harness_name(&memory.bot);
        let own = match bot.and_then(|b| b.harness_memory) {
            Some(OwnMemory::Switch(true)) => {
                tr("What this bot learned about the work · {harness}'s own memory on · m turns it off")
            }
            Some(OwnMemory::Switch(false)) => {
                tr("What this bot learned about the work · {harness}'s own memory off · m turns it on")
            }
            Some(OwnMemory::Shared) => {
                tr("What this bot learned about the work · {harness}'s own memory: shared by every {harness} bot")
            }
            None => tr("What this bot learned about the work"),
        }
        .replace("{harness}", &harness);
        let codync = match bot.map(|b| (b.harness_memory, b.codync_memory)) {
            Some((Some(OwnMemory::Switch(true)), true)) => {
                let both = tr("Both memories are on: things may be remembered twice, and edits here don't reach {name}'s own memory.")
                    .replace("{name}", &harness);
                format!(" · {} · {both}", tr("Codync's memory on"))
            }
            Some((Some(OwnMemory::Switch(true)), false)) => {
                format!(
                    " · {}",
                    tr("Codync's memory off: {harness}'s own is this bot's").replace("{harness}", &harness)
                )
            }
            _ => String::new(),
        };
        format!("{own}{codync}")
    }
}

/// Who made a note's version and how, as the iPhone and the desktop say it.
fn made(app: &App, version: &Value) -> String {
    let name = match s(version, "author") {
        // A note's versions name the app and the computer apart; the user wrote either.
        "user" | "app" | "computer" => tr("You").into_owned(),
        "bot" => app.bots.get(s(version, "authorBot")).map_or_else(|| tr("A bot").into_owned(), |b| b.name.clone()),
        "dream" => tr("Dreaming").into_owned(),
        _ => tr("Imported").into_owned(),
    };
    let what = match s(version, "cause") {
        "delete" => tr("{name} deleted it"),
        "restore" => tr("{name} brought back a version"),
        "undo" => tr("{name} undid a change"),
        _ => tr("{name} changed it"),
    };
    fill(&what, &[("name", &name)])
}

/// The keys under a `MEMORY.md`: About you adds `p`, the bot's own import and its switches, each only where it does
/// something.
fn main_keys(app: &App, memory: &MemorySheet) -> String {
    let edits = app.edits_memory();
    let mut keys =
        String::from(if edits { "←→ ↑↓ · e edit · s shared" } else { "←→ ↑↓ · s shared" });
    match (app.bots.get(&memory.bot), memory.section) {
        (Some(_), Section::Yours) => keys.push_str(" · p about you"),
        (Some(bot), Section::Bot) => {
            if edits {
                keys.push_str(" · I import");
            }
            if let Some(OwnMemory::Switch(on)) = bot.harness_memory {
                let own = fill(&tr("{name}'s own memory"), &[("name", &app.harness_name(&memory.bot))]);
                keys.extend([" · m ", &own]);
                if on {
                    keys.push_str(" · c Codync's memory");
                }
            }
        }
        _ => {}
    }
    keys + " · esc close"
}

/// The bot's dreaming settings, one line: the agent and model it runs on, quiet time and messages a run.
fn dream_settings(app: &App, memory: &MemorySheet) -> Option<String> {
    app.bots.get(&memory.bot).map(|b| {
        if !b.codync_memory {
            return tr("Dreaming is off while Codync's memory is off.").into_owned();
        }
        let (idle, batch) = (crate::chat::memory::DREAM_IDLE_MINUTES.into(), crate::chat::memory::DREAM_BATCH.into());
        let (agent, model) = dream_runs_on(app, b);
        tr("Agent {agent} · model {model} · after {idle} quiet minutes · up to {batch} messages a run")
            .replace("{agent}", &agent)
            .replace("{model}", &model)
            .replace("{idle}", &b.dream_idle_minutes.unwrap_or(idle).to_string())
            .replace("{batch}", &b.dream_batch.unwrap_or(batch).to_string())
    })
}

/// The agent and model dreaming runs on first, as `fallback::jobs::Jobs::dreaming` picks them, with the choice that
/// picked them.
fn dream_runs_on(app: &App, b: &crate::tui::app::Bot) -> (String, String) {
    use crate::store::DreamModelRule::{Cheapest, PerAgent, Same};
    let default = || tr("Default").into_owned();
    if let Some(step) = &b.dream_agent {
        return (app.agent_name(&step.backend), step.model.clone().unwrap_or_else(default));
    }
    let own = tr("Same as this bot · {name}").replace("{name}", &app.agent_name(&b.backend));
    let agent = codync_agent::backends::agent_id(&b.backend);
    let cheapest = || match codync_agent::models_chain::cheapest_model(agent) {
        Some(model) => tr("Cheapest · {name}").replace("{name}", model),
        None => tr("Cheapest · uses the bot's model").into_owned(),
    };
    let model = match b.dream_model_rule {
        Same => tr("Same as the bot · {name}").replace("{name}", &b.model.clone().unwrap_or_else(default)),
        PerAgent => b.dream_models.get(agent).map_or_else(cheapest, |m| tr("Per agent · {name}").replace("{name}", m)),
        Cheapest => cheapest(),
    };
    (own, model)
}

/// What dreaming did under what it does (the other apps' info sheet, short): the picked run's changes whole, the
/// others' on a line. Returns the picked run's rows and the row after the page's last one.
fn dreams(buf: &mut Buffer, body: Rect, settings: Option<&str>, memory: &MemorySheet) -> (Range<u16>, u16) {
    let palette = theme();
    let mut picked = body.y..body.y;
    let body = match settings {
        Some(line) => {
            let used = caption(buf, body, line);
            under(body, used)
        }
        None => body,
    };
    let about = format!(
        "{} {}",
        tr("Between chats the bot tidies its memory from your own words."),
        tr(
            "What it adds quotes something you typed yourself; pasted text, the bot's replies and other bots don't count. It never rewrites what you wrote. It may also put a passed date in the past tense, and before memory fills up it moves detail, word for word, into notes by topic, keeping one line per topic that points to its note."
        )
    );
    let mut top = caption(buf, body, &about);
    if let Some(failure) = memory.view.as_ref().map(|v| &v["dreamFailure"]).filter(|f| f.is_object()) {
        top += dream_failure(buf, under(body, top), failure);
    }
    let rows = memory.rows();
    let mut y = body.y + top;
    if rows.is_empty() {
        let end = put_text(buf, under(body, top), &tr("No dreams yet."), palette.secondary);
        return (picked, end);
    }
    for (index, d) in rows.iter().enumerate() {
        let start = y;
        let base = row(buf, body, y, index == memory.cursor);
        let count = |k: &str| d[k].as_array().map_or(0, Vec::len);
        let head = format!(
            "{} · +{} −{}{}",
            when(d["at"].as_i64().unwrap_or(0)),
            count("added"),
            count("archived"),
            if d["undone"] == true { tr(" · undone") } else { "".into() }
        );
        y = put_text(buf, under(body, y - body.y), &head, palette.text.patch(base));
        let mut changes = vec![];
        for (sign, key, style) in [("+", "added", palette.green), ("−", "archived", palette.red)] {
            let texts = d[key].as_array().into_iter().flatten();
            changes.extend(texts.map(|c| Span::styled(format!("{sign} {}", s(c, "text")), style.patch(palette.panel))));
        }
        let files = d["files"].as_array().into_iter().flatten();
        let noted = palette.secondary.patch(palette.panel);
        let note = |file: &Value| fill(&tr("Added to {name}"), &[("name", s(file, "name"))]);
        changes.extend(files.map(|f| Span::styled(note(f), noted)));
        if index == memory.cursor {
            for change in changes {
                y = put_lines(buf, under(body, y - body.y), &wrap(&[change], usize::from(body.width), &[], &[]));
            }
            picked = start..y;
        } else {
            let line: Vec<Span<'static>> = changes.into_iter().flat_map(|change| [change, Span::raw("  ")]).collect();
            put_line(buf, body.x, y, body.width, &Line::from(line));
            y += 1;
        }
    }
    (picked, y)
}

/// The most rows a dreaming failure's error takes.
const FAILURE_ERROR_ROWS: u16 = 4;

/// Dreaming keeps failing: since when, how often, and the error, wrapped, until a run goes through. Returns how far
/// down what goes under it starts.
fn dream_failure(buf: &mut Buffer, area: Rect, failure: &Value) -> u16 {
    let palette = theme();
    let head = format!("⚠ {} · {}", tr("Dreaming failed"), when(failure["at"].as_i64().unwrap_or(0)));
    let tries = tr("Tried {count} times in a row. It tries again later; until then nothing new is remembered.")
        .replace("{count}", &failure["failures"].as_u64().unwrap_or(0).to_string());
    let parts = [
        (head.into(), palette.amber, u16::MAX),
        (tries.into(), palette.secondary, u16::MAX),
        (tr(s(failure, "error")), palette.dim, FAILURE_ERROR_ROWS),
    ];
    let mut left = area;
    for (text, style, most) in parts {
        let end = put_text(buf, Rect { height: left.height.min(most), ..left }, &text, style);
        left = under(left, end - left.y);
    }
    left.y - area.y + 1
}

/// `text` wrapped whole at the top of `body`, muted; returns how far down what goes under it starts.
fn caption(buf: &mut Buffer, body: Rect, text: &str) -> u16 {
    put_text(buf, body, text, theme().secondary) - body.y + 1
}

/// Both layers' long-form notes as folder trees: each note's file name over its description, size and date, marked
/// past a cap. Returns the picked note's rows and the row after the page's last one.
fn notes(buf: &mut Buffer, body: Rect, memory: &MemorySheet) -> (Range<u16>, u16) {
    let palette = theme();
    let mut picked = body.y..body.y;
    let Some(view) = &memory.view else { return (picked, body.y) };
    let top = caption(buf, body, &tr("Longer notes, one topic each. The bot reads one when its topic comes up."));
    let body = under(body, top);
    let rows = memory.rows();
    if rows.is_empty() {
        let end = put_text(buf, body, &tr("Nothing yet."), palette.secondary);
        return (picked, end);
    }
    let cap = view["files"]["cap"].as_u64().unwrap_or(2_000);
    let lines = tree(&rows, cap, body.width, memory.cursor);
    for (y, line) in (body.y..body.bottom()).zip(&lines) {
        let style = match line.kind {
            TreeKind::Folder => palette.bold.patch(palette.panel),
            TreeKind::Name => palette.text.patch(row(buf, body, y, line.note == Some(memory.cursor))),
            TreeKind::Detail => palette.dim.patch(palette.panel),
        };
        put(buf, body.x, y, body.width, &line.text, style);
        if line.note == Some(memory.cursor) {
            picked = if line.kind == TreeKind::Name { y..y + 1 } else { picked.start..y + 1 };
        }
    }
    (picked, body.y + u(lines.len()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TreeKind {
    /// A layer's or a folder's heading.
    Folder,
    Name,
    Detail,
}

struct TreeLine {
    text: String,
    kind: TreeKind,
    /// The row of the note the line belongs to.
    note: Option<usize>,
}

/// The lines of the notes tree, `rows` in tree order: a heading per layer, then each folder once, indented by depth.
/// What the `picked` note says shows whole; another's gives way to its size and date.
fn tree(rows: &[Value], cap: u64, width: u16, picked: usize) -> Vec<TreeLine> {
    let mut lines = Vec::new();
    let heading = |text| TreeLine { text, kind: TreeKind::Folder, note: None };
    let mut layer = None;
    let mut open: Vec<&str> = Vec::new();
    for (index, f) in rows.iter().enumerate() {
        let shared = f["shared"] == true;
        if layer != Some(shared) {
            layer = Some(shared);
            open.clear();
            lines.push(heading(tr(if shared { "About you" } else { "This bot" }).into_owned()));
        }
        let mut folders: Vec<&str> = s(f, "name").split('/').collect();
        let file = folders.pop().unwrap_or_default();
        let same = open.iter().zip(&folders).take_while(|(a, b)| a == b).count();
        for (depth, folder) in folders.iter().enumerate().skip(same) {
            lines.push(heading(format!("{}{folder}/", "  ".repeat(depth + 1))));
        }
        let indent = "  ".repeat(folders.len() + 1);
        open = folders;
        let tokens = f["tokens"].as_u64().unwrap_or(0);
        let size = tr(if tokens > cap { "{tokens} tokens, over the recommended {cap}" } else { "{tokens} tokens" });
        let size = fill(&size, &[("tokens", &tokens.to_string()), ("cap", &cap.to_string())]);
        let facts = format!("{size} · {}", when(f["updatedAt"].as_i64().unwrap_or(0)));
        lines.push(TreeLine { text: format!("{indent}{file}"), kind: TreeKind::Name, note: Some(index) });
        let room = width.saturating_sub(u(indent.len()) + 2);
        let about = s(f, "description");
        // Facts too long to leave the words any room stand alone.
        let left = usize::from(room).saturating_sub(w(&facts) + 3);
        let details = if index == picked {
            text_lines(&format!("{about} · {facts}"), room, usize::MAX)
        } else if left < 8 {
            text_lines(&facts, room, usize::MAX)
        } else {
            vec![format!("{} · {facts}", truncate(about, left))]
        };
        lines.extend(details.into_iter().map(|detail| TreeLine {
            text: format!("{indent}  {detail}"),
            kind: TreeKind::Detail,
            note: Some(index),
        }));
    }
    lines
}

/// One note, to read.
fn note(buf: &mut Buffer, body: Rect, detail: Option<&Value>, scroll: &Scroll) {
    let Some(detail) = detail else {
        let palette = theme();
        put(buf, body.x, body.y, body.width, tr("Loading…").as_ref(), palette.dim.patch(palette.panel));
        return;
    };
    let content = detail["content"].as_str().map_or_else(|| tr("Deleted.").into_owned(), str::to_owned);
    read(buf, body, None, s(detail, "path"), &[Span::styled(content, theme().text)], scroll);
}

/// A note's versions, newest first, the picked one marked; one holding what the note holds now can't be brought
/// back.
fn history(buf: &mut Buffer, body: Rect, app: &App, detail: Option<&Value>, at: usize, scroll: &Scroll) {
    let palette = theme();
    let Some(detail) = detail else { return };
    let versions = detail["versions"].as_array().map_or(&[][..], Vec::as_slice);
    paged(buf, body, scroll, |buf, r| {
        put(buf, r.x, r.y, r.width, s(detail, "file"), palette.dim.patch(palette.panel));
        for (index, v) in versions.iter().enumerate() {
            let y = r.y + 2 + u(index * 2);
            let base = row(buf, r, y, index == at);
            let now = if v["content"] == detail["content"] { format!(" · {}", tr("In use")) } else { String::new() };
            let head = format!("{} · {}{now}", when(v["at"].as_i64().unwrap_or(0)), made(app, v));
            put(buf, r.x, y, r.width, &head, palette.text.patch(base));
            let first = v["content"]
                .as_str()
                .map_or_else(|| tr("Deleted."), |c| c.lines().find(|l| !l.trim().is_empty()).unwrap_or("").into());
            put(buf, r.x, y + 1, r.width, &first, palette.dim.patch(palette.panel));
        }
        let picked = r.y + 2 + u(at * 2);
        (picked..picked + 2, r.y + 2 + u(versions.len() * 2))
    });
}

fn harness(buf: &mut Buffer, body: Rect, memory: &MemorySheet) {
    let Some(project) = memory.view.as_ref().map(|v| &v["projectMemory"]) else { return };
    let text = match s(project, "text") {
        "" => {
            let empty = tr("Nothing yet. Claude Code's notes show up here once it saves some.");
            Span::styled(empty.into_owned(), theme().secondary)
        }
        text => Span::styled(text.to_owned(), theme().text),
    };
    read(buf, body, None, s(project, "path"), &[text], &memory.scroll);
}

/// A page that is only read, scrolled by wrapped row: what it is `about`, then `path` (or a heading) over its `text`.
fn read(buf: &mut Buffer, body: Rect, about: Option<&str>, path: &str, text: &[Span<'static>], scroll: &Scroll) {
    let palette = theme();
    let wrapped = |spans: &[Span<'static>]| wrap(spans, usize::from(body.width), &[], &[]);
    let mut lines = vec![];
    if let Some(about) = about {
        lines.extend(wrapped(&[Span::styled(about.to_owned(), palette.secondary)]));
        lines.push(Line::default());
    }
    lines.extend([Line::from(Span::styled(path.to_owned(), palette.dim)), Line::default()]);
    lines.extend(wrapped(text));
    scroll_lines(buf, body, &lines, scroll);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_scrolls_to_its_last_wrapped_row() {
        let area = Rect::new(0, 0, 20, 6);
        let detail = serde_json::json!({"path": "p", "content": format!("{}end", "word ".repeat(30))});
        let mut scroll = Scroll::default();
        note(&mut Buffer::empty(area), area, Some(&detail), &scroll);
        assert_eq!(scroll.max.get(), 4, "one line, 8 rows wrapped, 4 shown under the path");
        scroll.top = Some(scroll.max.get());
        let mut buf = Buffer::empty(area);
        note(&mut buf, area, Some(&detail), &scroll);
        let last = (0..area.width).map(|x| buf[(x, area.bottom() - 1)].symbol()).collect::<String>();
        assert!(last.trim_end().ends_with("end"), "{last}");
    }

    #[test]
    fn dreams_paragraph_wraps_whole_and_the_log_starts_under_it() {
        // 80 and 60 columns leave the sheet's body 74 and 54 wide.
        for (width, rows) in [(74, 6), (54, 8)] {
            let area = Rect::new(0, 0, width, 12);
            let mut buf = Buffer::empty(area);
            let memory = MemorySheet {
                bot: String::new(),
                view: None,
                section: Section::Dreams,
                main: [None, None],
                cursor: 0,
                scroll: Scroll::default(),
                mode: MemoryMode::Browse,
                error: None,
                busy: false,
            };
            dreams(&mut buf, area, None, &memory);
            let line = |y: u16| (0..width).map(|x| buf[(x, y)].symbol()).collect::<String>();
            assert!(line(rows - 1).trim_end().ends_with("points to its note."), "{width}: {}", line(rows - 1));
            assert_eq!(line(rows + 1).trim_end(), "No dreams yet.", "{width}");
        }
    }

    #[test]
    fn a_dreaming_failure_shows_above_the_log_with_its_error() {
        let area = Rect::new(0, 0, 74, 14);
        let mut buf = Buffer::empty(area);
        let error = "API Error: 401 Not logged in · Please run /login; the gateway at http://gw refused the token \
                     it was given";
        let failure = serde_json::json!({"at": 1, "error": error, "failures": 3});
        let memory = MemorySheet {
            bot: String::new(),
            view: Some(serde_json::json!({"dreams": [], "dreamFailure": failure})),
            section: Section::Dreams,
            main: [None, None],
            cursor: 0,
            scroll: Scroll::default(),
            mode: MemoryMode::Browse,
            error: None,
            busy: false,
        };
        dreams(&mut buf, area, None, &memory);
        let line = |y: u16| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>();
        assert!(line(7).starts_with("⚠ Dreaming failed · "), "{}", line(7));
        assert!(line(8).starts_with("Tried 3 times in a row."), "{}", line(8));
        assert_eq!(line(9).trim_end(), "remembered.", "the end of the sentence wraps, not cut");
        let shown = (10..12).map(line).map(|l| l.trim_end().to_owned()).collect::<Vec<_>>().join(" ");
        assert_eq!(shown, error);
        assert_eq!(line(13).trim_end(), "No dreams yet.");
    }

    #[test]
    fn a_shared_harness_note_wraps_whole_and_memory_md_starts_under_it() {
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new("http://127.0.0.1:1", None), tx, String::new());
        let bot = serde_json::json!({"id": "b", "name": "B", "backend": "hermes", "harnessMemoryShared": true});
        app.on_msg(crate::tui::app::Msg::Event(serde_json::json!({"type": "bot", "bot": bot})));
        // An 80-column terminal leaves the sheet's body 74 wide.
        let area = Rect::new(0, 0, 74, 12);
        let mut buf = Buffer::empty(area);
        let mut memory = MemorySheet {
            bot: "b".into(),
            view: Some(serde_json::json!({"bot": {"used": 12, "cap": 2000}})),
            section: Section::Bot,
            main: [Some(serde_json::json!({"content": null})), None],
            cursor: 0,
            scroll: Scroll::default(),
            mode: MemoryMode::Browse,
            error: None,
            busy: false,
        };
        main_memory(&mut buf, area, &app, &memory);
        let line = |buf: &Buffer, y: u16| (0..area.width).map(|x| buf[(x, y)].symbol()).collect::<String>();
        let note = format!("{} {}", line(&buf, 0).trim_end(), line(&buf, 1).trim_end());
        assert!(
            note.starts_with("What this bot learned about the work · ") && note.ends_with("every hermes bot"),
            "{note}"
        );
        assert_eq!(line(&buf, 3).trim_end(), "MEMORY.md · 12 of 2000");
        assert_eq!(line(&buf, 5).trim_end(), "Nothing yet. What this bot learns about the work shows up here.");

        memory.main[0] = Some(serde_json::json!({"content": "## codync\n- Uses dev\n"}));
        let mut buf = Buffer::empty(area);
        main_memory(&mut buf, area, &app, &memory);
        assert_eq!((line(&buf, 5).trim_end(), line(&buf, 6).trim_end()), ("## codync", "- Uses dev"));
        let bold = |y: u16| buf[(0, y)].modifier.contains(ratatui::style::Modifier::BOLD);
        assert!(bold(5) && !bold(6), "only the heading is bold");
    }

    #[test]
    fn a_low_window_reads_a_memory_from_what_it_is_to_its_end() {
        let area = Rect::new(0, 0, 30, 3);
        let mut memory = MemorySheet {
            bot: "b".into(),
            view: Some(serde_json::json!({"bot": {"used": 12, "cap": 2000}})),
            section: Section::Bot,
            main: [Some(serde_json::json!({"content": "## codync\n- Uses dev\n"})), None],
            cursor: 0,
            scroll: Scroll::default(),
            mode: MemoryMode::Browse,
            error: None,
            busy: false,
        };
        let app = crate::tui::app::test_app();
        let mut seen: Vec<String> = vec![];
        for _ in 0..9 {
            let lines = crate::tui::app::screen(area, |buf| main_memory(buf, area, &app, &memory));
            seen.extend(lines.iter().map(|line| line.trim_end().to_owned()));
            memory.scroll.key(crossterm::event::KeyCode::Down.into());
        }
        for line in ["What this bot learned about", "the work", "MEMORY.md · 12 of 2000", "- Uses dev"] {
            assert!(seen.iter().any(|shown| shown == line), "{line}: {seen:?}");
        }
    }

    #[tokio::test]
    async fn a_low_window_reads_a_notes_versions_from_its_name_on() {
        use crate::tui::app::Overlay;

        let mut app = crate::tui::app::test_app();
        let version = |id: i64| serde_json::json!({"id": id, "at": 1, "content": format!("version {id}")});
        let detail = serde_json::json!({"file": "a.md", "content": "now", "versions": [version(1), version(2)]});
        app.overlays.push(Overlay::Memory(MemorySheet {
            bot: "b".into(),
            view: Some(serde_json::json!({})),
            section: Section::Notes,
            main: [None, None],
            cursor: 0,
            scroll: Scroll::default(),
            mode: MemoryMode::File { name: "a.md".into(), shared: false, detail: Some(detail), history: Some(0) },
            error: None,
            busy: false,
        }));
        let shown = |app: &App| {
            let Some(Overlay::Memory(memory)) = app.overlays.last() else { panic!("the note stays open") };
            let area = Rect::new(0, 0, 40, 12);
            crate::tui::app::screen(area, |buf| {
                let MemoryMode::File { detail, history: Some(at), .. } = &memory.mode else { panic!("its versions") };
                history(buf, Rect::new(1, 0, 38, 3), app, detail.as_ref(), *at, &memory.scroll);
            })
            .concat()
        };
        let first = shown(&app);
        assert!(first.contains("version 1") && !first.contains("a.md"), "{first}");
        app.on_key(crossterm::event::KeyCode::Up.into());
        assert!(shown(&app).contains("a.md"), "{}", shown(&app));
        app.on_key(crossterm::event::KeyCode::PageDown.into());
        app.on_key(crossterm::event::KeyCode::Down.into());
        assert!(shown(&app).contains("version 2"), "{}", shown(&app));
    }

    #[test]
    fn notes_say_every_key_they_take_with_shared_memory_too() {
        let mut app = crate::tui::app::test_app();
        app.host_version = "2.65.0".into();
        let area = Rect::new(0, 0, 100, 32);
        for shared in [false, true] {
            let memory = MemorySheet {
                bot: "b".into(),
                view: Some(serde_json::json!({"shared": shared})),
                section: Section::Notes,
                main: [None, None],
                cursor: 0,
                scroll: Scroll::default(),
                mode: MemoryMode::Browse,
                error: None,
                busy: false,
            };
            let shown = crate::tui::app::screen(area, |buf| draw(buf, area, &app, &memory)).concat();
            for key in ["↵ open", "n new", "e edit", "R rename", "x delete", "h history", "esc close"] {
                assert!(shown.contains(key), "{shared}: {key}: {shown}");
            }
            assert_eq!(shown.contains("N new shared note"), shared);
        }
    }

    #[test]
    fn a_notes_versions_say_who_made_them_and_how() {
        let app = crate::tui::app::test_app();
        let version = |author: &str, cause: &str| made(&app, &serde_json::json!({"author": author, "cause": cause}));
        assert_eq!(version("computer", "edit"), "You changed it");
        assert_eq!(version("bot", "delete"), "A bot deleted it", "the bot is gone");
        assert_eq!(version("app", "restore"), "You brought back a version");
        assert_eq!(version("dream", "dream"), "Dreaming changed it");
        assert_eq!(version("imported", "undo"), "Imported undid a change");
    }

    #[test]
    fn notes_group_under_their_folders() {
        let rows = ["a/b/c.md", "a/d.md", "e.md"].map(|name| serde_json::json!({"name": name}));
        let shown: Vec<_> = tree(&rows, 2_000, 80, 0)
            .into_iter()
            .filter(|l| !matches!(l.kind, TreeKind::Detail))
            .map(|l| l.text)
            .collect();
        assert_eq!(shown, ["This bot", "  a/", "    b/", "      c.md", "    d.md", "  e.md"]);
    }

    #[test]
    fn remembering_you_leads_about_you_not_this_bot() {
        let mut app = crate::tui::app::test_app();
        let person = |app: &mut App, remembering: bool| {
            let bot = serde_json::json!({"id": "b", "name": "B", "backend": "claude", "rememberPerson": true,
                "rememberingPerson": remembering});
            app.on_msg(crate::tui::app::Msg::Event(serde_json::json!({"type": "bot", "bot": bot})));
        };
        person(&mut app, false);
        let note = |app: &App, section, shared: bool| {
            let memory = MemorySheet {
                bot: "b".into(),
                view: None,
                section,
                main: [None, None],
                cursor: 0,
                scroll: Scroll::default(),
                mode: MemoryMode::Browse,
                error: None,
                busy: false,
            };
            caption_note(app, &memory, &serde_json::json!({"shared": shared}))
        };
        let yours = note(&app, Section::Yours, true);
        assert!(yours.starts_with("remembers you: off, work only · Shared by your bots"), "{yours}");
        let bot = note(&app, Section::Bot, true);
        assert!(!bot.contains("remembers you"), "{bot}");
        person(&mut app, true);
        assert!(note(&app, Section::Yours, true).starts_with("remembers you: on · "));
        person(&mut app, false);
        let alone = note(&app, Section::Yours, false);
        assert!(alone.starts_with("remembers you: off, work only · "), "the host's word, switch on or not: {alone}");
    }
}
