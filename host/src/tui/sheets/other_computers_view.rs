//! Other computers on a bot's Computer page: one row per computer (its switch, name and state), and under one that is
//! on its three toggles, its folders and the jobs the bot runs there; the Add folder box over the page.

use ratatui::style::Style;

use super::{
    App, Buffer, Rect, centered, failed, frame_box, keys_foot, put, put_text, row, text_lines, theme, u, window,
};
use crate::remote_work::computers::SandboxSupport;
use crate::remote_work::grants::Sandbox;
use crate::tui::l10n::{fill, tr};
use crate::tui::manage::{AddFolder, ComputerLine, ComputerPage, ComputerState, Other};
use crate::tui::md::width as w;
use crate::tui::view::{input_line, spin};

/// One line of the page: what it says on the left and right, and the line the cursor stops on there, if any.
pub struct Shown {
    pub line: Option<ComputerLine>,
    pub left: String,
    pub style: Style,
    pub right: String,
    pub right_style: Style,
}

impl Shown {
    pub fn text(left: String, style: Style) -> Self {
        Self { line: None, left, style, right: String::new(), right_style: style }
    }

    pub fn line(line: ComputerLine, left: String, style: Style) -> Self {
        Self { line: Some(line), ..Self::text(left, style) }
    }

    pub fn right(self, right: String, right_style: Style) -> Self {
        Self { right, right_style, ..self }
    }

    /// The lines it takes at `width`: what a switch allows and why something can't be used show whole, a state under
    /// words that leave it no room, while a row the cursor stops on stays one line.
    pub fn whole(self, width: u16) -> Vec<Self> {
        if self.line.is_some() || !self.right.is_empty() && w(&self.left) + 2 + w(&self.right) <= usize::from(width) {
            return vec![self];
        }
        if !self.right.is_empty() {
            let state = Self::text(String::new(), self.style).right(self.right, self.right_style);
            return Self::text(self.left, self.style).whole(width).into_iter().chain([state]).collect();
        }
        let words = self.left.trim_start_matches(' ');
        let indent = " ".repeat(self.left.len() - words.len());
        text_lines(words, width.saturating_sub(u(indent.len())), usize::MAX)
            .into_iter()
            .map(|line| Self::text(format!("{indent}{line}"), self.style))
            .collect()
    }
}

/// The Other computers section, from its heading down.
pub fn rows(app: &App, page: &ComputerPage) -> Vec<Shown> {
    let t = theme();
    let mut rows = vec![Shown::text(String::new(), t.text), Shown::text(tr("Other computers").into_owned(), t.dim)];
    let Some(others) = &page.others else {
        if page.error.is_none() {
            rows.push(Shown::text(format!("{} {}", spin(app), tr("Loading…")), t.dim));
        }
        return rows;
    };
    if !others.in_network {
        let why = tr("Add this computer to a network to let its bots work on other computers.");
        rows.push(Shown::text(why.into_owned(), t.secondary));
        rows.push(Shown::text(format!("n · {}", tr("Network")), t.dim));
        return rows;
    }
    if others.computers.is_empty() {
        rows.push(Shown::text(tr("No other computers in this computer's networks yet.").into_owned(), t.secondary));
    }
    for (i, other) in others.computers.iter().enumerate() {
        computer_rows(&mut rows, i, other);
    }
    rows
}

fn computer_rows(rows: &mut Vec<Shown>, i: usize, other: &Other) {
    let t = theme();
    let name = other.name();
    let state = other.state();
    let (switch, name_style) = match (other.on(), state) {
        (_, ComputerState::TooOld) => ("–", t.dim),
        (true, _) => ("◉", t.bold),
        (false, _) => ("○", t.text),
    };
    let (status, status_style) = status(other);
    rows.push(
        Shown::line(ComputerLine::Computer(i), format!("{switch} {name}"), name_style).right(status, status_style),
    );
    if !other.on() || state == ComputerState::TooOld {
        return;
    }
    let wanted = other.wanted();
    let mark = |on: bool| if on { "✓" } else { "–" };
    let sandbox = if other.sandbox_switch() {
        format!("   {} {}", tr("Sandbox"), mark(wanted.sandbox == Sandbox::On))
    } else {
        String::new()
    };
    let toggles = format!(
        "    {} {}   {} {}{sandbox}   {} {}",
        tr("Files"),
        mark(wanted.files),
        tr("Shell"),
        mark(wanted.shell),
        tr("Use the computer"),
        mark(wanted.screen),
    );
    rows.push(Shown::text(toggles, if state == ComputerState::Away { t.dim } else { t.text }));
    if wanted.shell {
        rows.push(Shown::text(
            format!(
                "    {} · {}",
                tr("Shell"),
                fill(&tr("Runs commands on {computer} as its user."), &[("computer", name)])
            ),
            t.dim,
        ));
        sandbox_rows(rows, other);
    }
    if !other.row.computer_use {
        let how = fill(&tr("Set up Computer access on {computer} first."), &[("computer", name)]);
        let how = format!("{} · {how}", tr("Use the computer"));
        rows.push(Shown::text(format!("    {how}"), t.dim));
    } else if wanted.screen {
        let what = fill(&tr("Sees and controls {computer}'s screen, signed-in apps included."), &[("computer", name)]);
        rows.push(Shown::text(format!("    {} · {what}", tr("Use the computer")), t.dim));
    }
    if wanted.folders.is_empty() {
        rows.push(Shown::text(format!("    {}", tr("No folders on this computer yet.")), t.dim));
    }
    for (j, folder) in wanted.folders.iter().enumerate() {
        rows.push(Shown::line(ComputerLine::Folder(i, j), format!("    ▸ {folder}"), t.text));
    }
    for (j, job) in other.jobs.iter().enumerate() {
        let (when, style) = if job.running {
            (crate::tui::view::when(job.started), t.secondary)
        } else {
            (tr("Ended").into_owned(), t.dim)
        };
        let command = if job.command.is_empty() { job.job.as_str() } else { job.command.as_str() };
        rows.push(Shown::line(ComputerLine::Job(i, j), format!("    ▶ {command}"), t.text).right(when, style));
    }
}

/// Under Shell: what the sandbox keeps its commands to, what turning it off gives up, or that the computer can't run it.
fn sandbox_rows(rows: &mut Vec<Shown>, other: &Other) {
    let t = theme();
    let name = [("computer", other.name())];
    let mut say = |text: String, style: Style| rows.push(Shown::text(format!("    {} · {text}", tr("Sandbox")), style));
    match other.row.sandbox_support {
        None => {}
        Some(SandboxSupport::Unsupported) => {
            say(
                fill(&tr("{computer} can't run the sandbox: its commands run as its user, without one."), &name),
                t.amber,
            );
        }
        Some(_) if other.wanted().sandbox == Sandbox::Off => say(
            fill(
                &tr(
                    "Off: its commands reach everything {computer}'s user can, Codync's data included, so its folder limits no longer hold.",
                ),
                &name,
            ),
            t.amber,
        ),
        Some(support) => {
            let text = "Its commands can change only its folders on {computer}; your credentials and Codync's data stay hidden.";
            say(fill(&tr(text), &name), t.dim);
            if support == SandboxSupport::Partial && !other.row.sandbox_gaps.is_empty() {
                let gaps = [name[0], ("reason", other.row.sandbox_gaps.as_str())];
                say(tr(&fill("Not held on {computer}: {reason}", &gaps)).into_owned(), t.dim);
            }
        }
    }
}

/// What a computer's row says on its right: Online, waiting for Allow there, away since when, or too old.
fn status(other: &Other) -> (String, Style) {
    let t = theme();
    let name = other.name();
    match other.state() {
        ComputerState::Ready => (tr("Online").into_owned(), t.secondary),
        ComputerState::Waiting => (fill(&tr("Waiting for Allow on {computer}"), &[("computer", name)]), t.amber),
        ComputerState::Away if other.row.answered_at > 0 => {
            let since = crate::tui::view::when(other.row.answered_at);
            (fill(&tr("Away since {time}"), &[("time", &since)]), t.secondary)
        }
        ComputerState::Away => (tr("Away").into_owned(), t.secondary),
        ComputerState::TooOld => (fill(&tr("Codync on {computer} is too old for this"), &[("computer", name)]), t.dim),
    }
}

/// Add folder over the page: a path to type, what to know first (`cloud_note`: a cloud computer's), and under it the
/// folders listed there to pick and open.
pub fn add_folder(buf: &mut Buffer, area: Rect, app: &App, add: &AddFolder, cloud_note: Option<&str>) {
    let t = theme();
    let r = centered(area, 72, 16);
    let title = format!("{} · {}", tr("Add folder"), add.computer);
    let inner = frame_box(buf, r, t.text, t.panel, Some((&title, t.text)));
    let field = Rect::new(inner.x, inner.y, inner.width, 1);
    input_line(buf, field, inner.y, &add.path, "Folder path", add.cursor.is_none(), false);
    let keys = "↵ add · ↓ select · → open · esc back";
    let body = keys_foot(buf, inner, failed(add.error.as_deref()), keys);
    let mut top = inner.y + 2;
    if let Some(note) = cloud_note {
        let room = Rect::new(inner.x, top, inner.width, body.bottom().saturating_sub(top));
        top = put_text(buf, room, note, t.amber.patch(t.panel)) + 1;
    }
    let h = usize::from(body.bottom().saturating_sub(top));
    match add.folders.as_deref() {
        None => {
            put(buf, inner.x, top, inner.width, &format!("{} {}", spin(app), tr("Loading…")), t.dim.patch(t.panel));
        }
        Some([]) => {}
        Some(folders) => {
            let at = add.cursor.unwrap_or(0);
            for (y, (j, folder)) in (top..).zip(folders.iter().enumerate().skip(window(at, h)).take(h)) {
                let base = row(buf, inner, y, add.cursor == Some(j));
                put(buf, inner.x, y, inner.width, &format!("▸ {folder}"), t.text.patch(base));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::computer_view::tests::shown;
    use crate::tui::app::{Bot, Editor, test_app};
    use crate::tui::manage::{AddFolder, ComputerPage, computer_row as row};
    use serde_json::{Value, json};

    fn app() -> crate::tui::app::App {
        let mut app = test_app();
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B"})).expect("a bot"));
        app
    }

    #[tokio::test]
    async fn the_section_shows_loading_no_network_and_each_computers_state() {
        let app = app();
        let mut page = ComputerPage::new("b".into());
        assert!(shown(&app, &page).contains("Loading…"));
        page.show(&json!({"inNetwork": false, "computers": []}));
        assert!(shown(&app, &page).contains("Add this computer to a network"));

        let granted = json!({"files": true, "shell": true, "screen": false, "folders": ["/srv/app"]});
        let mut vps = row("vps", granted, Value::Null);
        vps["jobs"] = json!([{"job": "j1", "command": "npm run dev", "running": true, "started": 1}]);
        let waiting =
            row("mini", Value::Null, json!({"files": true, "shell": false, "screen": false, "folders": ["/w"]}));
        let mut away = row("studio", Value::Null, Value::Null);
        away["online"] = false.into();
        let mut old = row("desk", Value::Null, Value::Null);
        old["reach"] = "tooOld".into();
        page.show(&json!({"inNetwork": true, "computers": [vps, waiting, away, old]}));
        let text = shown(&app, &page);
        for want in [
            "◉ vps",
            "Online",
            "Files ✓",
            "Shell ✓",
            "Use the computer –",
            "Shell · Runs commands on vps as its user.",
            "Use the computer · Set up Computer access on vps first.",
            "▸ /srv/app",
            "▶ npm run dev",
            "Waiting for Allow on mini",
            "○ studio",
            "Away since",
            "Codync on desk is too old for this",
        ] {
            assert!(text.contains(want), "{want}: {text}");
        }
        page.error = Some("vps refused: not allowed".into());
        assert!(shown(&app, &page).contains("vps refused: not allowed"), "the host's words");
    }

    #[tokio::test]
    async fn shell_shows_the_sandbox_its_switch_and_what_turning_it_off_gives_up() {
        let app = app();
        let mut page = ComputerPage::new("b".into());
        let shell = json!({"files": true, "shell": true, "screen": false, "folders": ["/srv/app"]});
        let mut on = row("vps", shell.clone(), Value::Null);
        on["sandboxSupport"] = "partial".into();
        on["sandboxGaps"] = "Unix sockets aren't limited".into();
        let mut off = row(
            "mini",
            json!({"files": true, "shell": true, "screen": false, "sandbox": "off", "folders": ["/w"]}),
            Value::Null,
        );
        off["sandboxSupport"] = "full".into();
        let mut none = row("win", shell, Value::Null);
        none["sandboxSupport"] = "unsupported".into();
        page.show(&json!({"inNetwork": true, "computers": [on, off, none]}));
        let text = shown(&app, &page);
        for want in [
            "Shell ✓   Sandbox ✓",
            "Its commands can change only its folders on vps",
            "Not held on vps: Unix sockets aren't limited",
            "Sandbox –",
            "Off: its commands reach everything mini's user can",
            "win can't run the sandbox",
        ] {
            assert!(text.contains(want), "{want}: {text}");
        }
    }

    #[tokio::test]
    async fn add_folder_shows_its_path_and_the_listed_folders() {
        let app = app();
        let mut page = ComputerPage::new("b".into());
        page.show(&json!({"inNetwork": true, "computers": [row("vps", Value::Null, Value::Null)]}));
        page.add = Some(AddFolder {
            computer: "vps".into(),
            path: Editor::with("/srv"),
            folders: Some(vec!["/srv/app".into()]),
            cursor: Some(0),
            error: None,
        });
        let text = shown(&app, &page);
        assert!(text.contains("Add folder · vps") && text.contains("/srv") && text.contains("▸ /srv/app"), "{text}");
        assert!(!text.contains("cloud computer"), "{text}");
        if let Some(others) = &mut page.others {
            others.cloud = true;
        }
        let text = shown(&app, &page);
        assert!(text.contains("is a cloud computer") && text.contains("▸ /srv/app"), "{text}");
    }
}
