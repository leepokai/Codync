//! The usage sheet.

use std::borrow::Cow;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use serde_json::Value;

use super::super::app::App;
use super::super::l10n::{fill, reset_line, tr};
use super::super::manage::Scroll;
use super::super::md::{self, truncate, width as w};
use super::buffer::{centered, frame_box, put_line, scroll_lines, u, window};
use super::filled;
use super::foot::{keys_foot, keys_height};
use super::style::theme;
use super::time::{clock, date, local, now_ms, weekday};

/// The cells of a window's bar.
const BAR: usize = 16;

/// The cells a window's label, its reading and its reset take, the widest of each.
struct Columns {
    label: usize,
    reading: usize,
    reset: usize,
}

impl Columns {
    fn of(providers: &[Value]) -> Self {
        let all: Vec<&Value> = providers.iter().flat_map(logins).flat_map(windows).collect();
        let widest = |text: fn(&Value) -> String| all.iter().map(|win| w(&text(win))).max().unwrap_or_default();
        Self { label: widest(label).max(18), reading: widest(reading), reset: widest(reset) }
    }

    /// All of a window on one line, its bar before its reading.
    fn one_line(&self) -> usize {
        2 + self.label + 1 + BAR + 1 + self.reading + 2 + self.reset
    }
}

fn label(win: &Value) -> String {
    let label = win["label"].as_str().unwrap_or_default();
    truncate(&label.split(" · ").map(tr).collect::<Vec<_>>().join(" · "), 30)
}

fn percent(win: &Value) -> f64 {
    win["percent"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0)
}

/// Said as used: a bare percent reads as what's left.
fn reading(win: &Value) -> String {
    fill(&tr("{percent}% used"), &[("percent", &format!("{:.0}", percent(win)))])
}

fn reset(win: &Value) -> String {
    let at = win["resetsAt"].as_i64().map(|ms| fill(&tr("Resets {time}"), &[("time", &when_future(ms))]));
    // "Sep 26 at 11:59am (Asia/Taipei)": the zone is this computer's own.
    let said = || win["resetsText"].as_str().map(|s| reset_line(&truncate(s.split(" (").next().unwrap_or(s), 24)));
    at.or_else(said).unwrap_or_default()
}

/// The sheet's lines in `width` cells: each provider's name, its windows and a gap. One with login profiles lists each
/// login's windows under its name, the default login first (it may have no name).
fn lines(providers: &[Value], columns: &Columns, width: usize) -> Vec<Line<'static>> {
    let t = theme();
    let mut lines = Vec::new();
    for p in providers {
        lines.push(Line::from(Span::styled(p["name"].as_str().unwrap_or_default().to_owned(), t.bold)));
        match p["loginProfiles"].as_array().filter(|profiles| !profiles.is_empty()) {
            None => login(&mut lines, p, columns, width),
            Some(profiles) => {
                let named = profiles.iter().map(|l| (l["name"].as_str(), l));
                for (name, l) in std::iter::once((p["defaultLoginProfile"].as_str(), p)).chain(named) {
                    let name = name.map_or_else(|| tr("Default login profile"), Cow::Borrowed);
                    lines.push(Line::from(Span::styled(format!(" {name}"), t.secondary)));
                    login(&mut lines, l, columns, width);
                    if windows(l).is_empty() {
                        lines.push(note("No reading yet"));
                    }
                }
            }
        }
        lines.push(Line::default());
    }
    lines
}

/// A login's windows, marked **Out of date** when its last check failed (`failedAt`).
fn login(lines: &mut Vec<Line<'static>>, login: &Value, columns: &Columns, width: usize) {
    let windows = windows(login);
    lines.extend(windows.iter().flat_map(|win| window_lines(win, columns, width)));
    if !windows.is_empty() && login["failedAt"].is_i64() {
        lines.push(note("Out of date"));
    }
}

/// A quiet line under a login.
fn note(text: &str) -> Line<'static> {
    Line::from(Span::styled(format!("  {}", tr(text)), theme().dim))
}

/// One limit: its label, a bar with the percent and when it resets, or what its agent says instead. Without room for
/// all of it on one line, the bar goes and the reset has a line of its own.
fn window_lines(win: &Value, columns: &Columns, width: usize) -> Vec<Line<'static>> {
    let t = theme();
    let label = label(win);
    let padded =
        Span::styled(format!("  {label}{} ", " ".repeat(columns.label - w(&label).min(columns.label))), t.secondary);
    if let Some(text) = win["text"].as_str().filter(|text| !text.is_empty()) {
        let said = [Span::styled(tr(text).into_owned(), t.text)];
        // Beside its label, or under it where that leaves it too little.
        if columns.label + 3 + 20 <= width {
            let under = Span::raw(" ".repeat(columns.label + 3));
            return md::wrap(&said, width, &[padded], &[under]);
        }
        let under = md::wrap(&said, width, &[Span::raw("    ")], &[Span::raw("    ")]);
        return std::iter::once(Line::from(padded)).chain(under).collect();
    }
    let (reading, reset, pct) = (reading(win), reset(win), percent(win));
    let gap = |used: usize| Span::raw(" ".repeat(width.saturating_sub(used)));
    if columns.one_line() <= width {
        let on = filled(pct, 16).min(BAR);
        let used = 2 + columns.label + 1 + BAR + 1 + w(&reading) + w(&reset);
        return vec![Line::from(vec![
            padded,
            Span::styled("▰".repeat(on), if pct >= 80.0 { t.amber } else { t.text }),
            Span::styled("▱".repeat(BAR - on), t.line),
            Span::styled(format!(" {reading}"), t.text),
            gap(used),
            Span::styled(reset, t.dim),
        ])];
    }
    let label = truncate(&label, width.saturating_sub(w(&reading) + 3));
    let used = 2 + w(&label) + w(&reading);
    let shown = if pct >= 80.0 { t.amber } else { t.text };
    let first = vec![Span::styled(format!("  {label}"), t.secondary), gap(used), Span::styled(reading, shown)];
    let resets = Span::styled(reset, t.dim);
    let under = md::wrap(&[resets], width, &[Span::raw("    ")], &[Span::raw("    ")]);
    std::iter::once(Line::from(first)).chain(under.into_iter().filter(|l| !l.to_string().trim().is_empty())).collect()
}

fn windows(of: &Value) -> &[Value] {
    of["windows"].as_array().map_or(&[], Vec::as_slice)
}

/// An agent's own login, then its login profiles.
fn logins(provider: &Value) -> impl Iterator<Item = &Value> {
    std::iter::once(provider).chain(provider["loginProfiles"].as_array().into_iter().flatten())
}

/// One of the agent's logins has windows: listed only for its login profiles, it has none yet.
fn has_reading(provider: &Value) -> bool {
    logins(provider).any(|login| !windows(login).is_empty())
}

/// The agents this computer's chooser lists. A host older than the chooser sends none.
pub(in crate::tui) fn usage_services(app: &App) -> &[Value] {
    app.usage["services"].as_array().map_or(&[], Vec::as_slice)
}

/// Each agent's limits. More than fit scroll with ↑↓: sets `scroll`'s bounds.
pub(super) fn usage(buf: &mut Buffer, area: Rect, app: &App, scroll: &Scroll) {
    let t = theme();
    let providers = app.usage["providers"].as_array().map_or(&[][..], Vec::as_slice);
    let columns = Columns::of(providers);
    let width = centered(area, u(columns.one_line() + 4).max(78), 0).width;
    let inner = width.saturating_sub(4);
    let lines = if providers.is_empty() {
        vec![Line::from(Span::styled(tr("No usage yet."), t.secondary)), Line::default()]
    } else {
        lines(providers, &columns, usize::from(inner))
    };
    let from = Some((tr("Read from the agents on this computer."), t.dim));
    let choose = (!usage_services(app).is_empty()).then_some("s choose");
    let line = |scroll| [choose, scroll, Some("esc close")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    // The frame, a blank line on top and the foot.
    let height = |keys: &str| u(lines.len()) + 3 + keys_height(inner, from.clone(), keys);
    let mut keys = line(None);
    if height(&keys) > centered(area, width, u16::MAX).height {
        keys = line(Some("↑↓ scroll"));
    }
    let r = centered(area, width, height(&keys));
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Usage").as_ref(), t.text)));
    let body = keys_foot(buf, inner, from, &keys);
    let top = u16::from(body.height > 3);
    let body = Rect { y: body.y + top, height: body.height - top, ..body };
    scroll_lines(buf, body, &lines, scroll);
}

/// Which agents' limits show on this computer, and in what order.
pub(super) fn usage_chooser(buf: &mut Buffer, area: Rect, app: &App, row: usize) {
    let t = theme();
    let services = usage_services(app);
    let providers: &[Value] = app.usage["providers"].as_array().map_or(&[], Vec::as_slice);
    let width = centered(area, 60, 0).width.saturating_sub(4);
    let mut lines: Vec<Line> = vec![];
    let mut picked = 0;
    for (i, service) in services.iter().enumerate() {
        let shown = service["shown"].as_bool() == Some(true);
        let cursor = i == row;
        let unread = shown && !providers.iter().any(|p| p["id"] == service["id"] && has_reading(p));
        let name = service["name"].as_str().unwrap_or_default();
        let line = format!("{} [{}] {name}", if cursor { "›" } else { " " }, if shown { "x" } else { " " });
        let used = w(&line);
        let mut line = Line::from(Span::styled(line, if cursor { t.bold } else { t.text }));
        // Beside the name, or under it where it has no room.
        let unread = unread.then(|| Span::styled(format!("  {}", tr("No reading yet")), t.dim));
        let beside = unread.as_ref().is_some_and(|unread| used + unread.width() <= usize::from(width));
        let (beside, under) = if beside { (unread, None) } else { (None, unread) };
        line.spans.extend(beside);
        lines.push(line);
        lines.extend(under.map(|unread| Line::from(vec![Span::raw("    "), unread])));
        if cursor {
            picked = lines.len() - 1;
        }
    }
    let note = Some((tr("On by default for the agents your bots run."), t.dim));
    let keys = "↑↓ select · J/K reorder · space on/off · esc close";
    let r = centered(area, 60, u(lines.len()) + 4 + keys_height(width, note.clone(), keys));
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Show usage for").as_ref(), t.text)));
    let body = keys_foot(buf, inner, note, keys);
    let top = u16::from(body.height > 3);
    let body = Rect { y: body.y + top, height: body.height - top, ..body };
    let skip = window(picked, usize::from(body.height));
    for (y, line) in (body.top()..body.bottom()).zip(lines.iter().skip(skip)) {
        put_line(buf, body.x, y, body.width, line);
    }
}

pub(in crate::tui) fn when_future(ms: i64) -> String {
    let (day, _) = local(ms);
    let (today, _) = local(now_ms());
    if day == today {
        clock(ms)
    } else if day - today < 7 {
        format!("{} {}", weekday(day), clock(ms))
    } else {
        date(day)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::App;
    use super::super::super::manage::Scroll;
    use super::super::super::net::Client;
    use serde_json::json;

    /// The usage sheet of `app` in a window of this size, line by line.
    fn drawn(app: &App, width: u16, height: u16, scroll: &Scroll) -> Vec<String> {
        let area = ratatui::layout::Rect::new(0, 0, width, height);
        super::super::super::app::screen(area, |buf| super::usage(buf, area, app, scroll))
    }

    #[tokio::test]
    async fn the_chooser_marks_what_shows_and_what_has_no_reading() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.usage = json!({
            "providers": [{"id": "claude", "name": "Claude", "windows": []}],
            "services": [
                {"id": "claude", "name": "Claude", "shown": true},
                {"id": "antigravity", "name": "Google Antigravity", "shown": true},
                {"id": "cursor", "name": "Cursor", "shown": false},
            ],
        });
        let area = ratatui::layout::Rect::new(0, 0, 80, 24);
        let mut buf = ratatui::buffer::Buffer::empty(area);
        super::usage_chooser(&mut buf, area, &app, 2);
        let text: String = buf.content().iter().map(ratatui::buffer::Cell::symbol).collect();
        assert!(text.contains("  [x] Claude"), "{text}");
        assert!(text.contains("[x] Google Antigravity  No reading yet"), "{text}");
        assert!(text.contains("› [ ] Cursor"), "{text}");
    }

    #[tokio::test]
    async fn an_agent_with_login_profiles_lists_each_login_with_its_own_limits() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.usage = json!({"providers": [{
            "id": "claude", "name": "Claude", "windows": [{"label": "Weekly", "percent": 10}],
            "loginProfiles": [
                {"id": "a", "name": "Work", "windows": [{"label": "Weekly", "percent": 90}]},
                {"id": "b", "name": "Side", "windows": []},
            ],
        }]});
        let text = drawn(&app, 80, 24, &Scroll::default()).concat();
        let at = |what: &str| text.find(what).unwrap_or_else(|| panic!("{what} in {text}"));
        assert!(at("Default login profile") < at("10% used") && at("10% used") < at("Work"), "{text}");
        assert!(at("Work") < at("90% used") && at("90% used") < at("Side") && at("Side") < at("No reading yet"));
        assert!(!text.contains("Out of date"), "{text}");
    }

    #[tokio::test]
    async fn a_login_whose_check_failed_is_marked_out_of_date() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.usage = json!({"providers": [
            {"id": "claude", "name": "Claude", "windows": [{"label": "Weekly", "percent": 10}], "failedAt": 2},
            {"id": "codex", "name": "Codex", "windows": [{"label": "Weekly", "percent": 20}],
             "loginProfiles": [{"id": "a", "name": "Work", "windows": [{"label": "Weekly", "percent": 90}], "failedAt": 2}]},
        ]});
        let text = drawn(&app, 80, 24, &Scroll::default()).concat();
        let first = text.find("Out of date").unwrap_or_else(|| panic!("{text}"));
        let last = text.rfind("Out of date").unwrap_or_default();
        assert!(text.find("10% used") < Some(first) && Some(first) < text.find("Codex"), "{text}");
        assert!(text.find("20% used") < text.find("Work") && text.find("90% used") < Some(last), "{text}");
        assert_ne!(first, last, "{text}");
    }

    #[tokio::test]
    async fn five_providers_scroll_on_a_small_terminal() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        let windows = json!([{"label": "5h", "percent": 10}, {"label": "Weekly", "percent": 20}, {"label": "Opus", "percent": 30}]);
        let providers: Vec<_> = (0..5).map(|i| json!({"name": format!("P{i}"), "windows": windows})).collect();
        app.usage = json!({ "providers": providers });
        // 25 lines (each name, three windows, a gap); a 24-row screen shows 17 of them over the two of its foot.
        let scroll = Scroll::default();
        drawn(&app, 80, 24, &scroll);
        assert_eq!(scroll.max.get(), 8);
        drawn(&app, 80, 60, &scroll);
        assert_eq!(scroll.max.get(), 0);
    }

    #[tokio::test]
    async fn a_narrow_sheet_gives_each_limits_reset_a_line_and_leaves_the_bar_out() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        let window = json!({"label": "Weekly", "percent": 42, "resetsText": "Sep 26 at 11:59am (Asia/Taipei)"});
        app.usage = json!({"providers": [{"name": "Claude", "windows": [window]}]});
        let shown = |width| drawn(&app, width, 24, &Scroll::default()).join("\n");
        let (wide, narrow) = (shown(80), shown(44));
        let on_one_line = |text: &str| text.lines().any(|l| l.contains("Weekly") && l.contains("Sep 26 at 11:59am"));
        assert!(on_one_line(&wide) && wide.contains("▱ 42% used"), "{wide}");
        assert!(!on_one_line(&narrow) && !narrow.contains('▱') && !narrow.contains('…'), "{narrow}");
        for part in ["Weekly", "42% used", "Sep 26 at 11:59am", "Read from the agents on this computer.", "esc close"] {
            assert!(narrow.contains(part), "{part}: {narrow}");
        }
    }

    #[tokio::test]
    async fn a_models_week_and_what_is_left_of_a_balance_are_in_the_terminals_language() {
        crate::tui::l10n::set_language("zh-Hant");
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.usage = json!({"providers": [{"id": "claude", "name": "Claude", "windows": [
            {"label": "Weekly · Opus", "percent": 10},
            {"label": "Individual credits", "percent": 0, "text": "$4.20 remaining"},
        ]}]});
        // A wide letter takes two cells, the second a space.
        let text = drawn(&app, 80, 24, &Scroll::default()).concat().replace(' ', "");
        for said in ["每週·Opus", "個人額度", "剩餘$4.20"] {
            assert!(text.contains(said), "{said} in {text}");
        }
    }
}
