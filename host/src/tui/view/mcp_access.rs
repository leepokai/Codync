//! The MCP access sheet: the access rules for cloud assistants and this computer's sessions, then the apps it lets in.

use std::ops::Range;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::super::app::Editor;
use super::super::l10n::{fill, tr};
use super::super::manage::{MCP_GROUPS, McpDraftField, McpSheet, McpStep, RuleDraft, mcp_days_left};
use super::super::md::width as w;
use super::buffer::{centered, entries, frame_box, paged, put, put_text, restyle, rput, text_lines};
use super::foot::ruled_foot;
use super::form_rows::{FormRows, only_field};
use super::network::wrapped;
use super::style::theme;
use crate::access::Kind;
use serde_json::Value;

/// What each level reads as, as the desktop app's picker says it.
pub(super) fn level_name(level: &str) -> String {
    tr(match level {
        "read" => "Read only",
        "ask" => "Ask for every request",
        "auto" => "Auto",
        "allow" => "Allow",
        // A level this build doesn't know reads as the least, never wider than it is.
        _ => "Deny",
    })
    .into_owned()
}

/// How a rule reads: "chatgpt@cloud → Reviewer", "Any assistant → any bot".
fn rule_text(kind: Kind, rule: &Value) -> String {
    let from = rule["from"].as_str().unwrap_or_default();
    let who = from.split_once(':').map_or(from, |(_, who)| who);
    let from = match (who, kind) {
        ("*", Kind::Cloud) => tr("Any assistant").into_owned(),
        ("*", Kind::App) => tr("Any app").into_owned(),
        ("*", _) => tr("Any session").into_owned(),
        _ => rule["label"].as_str().unwrap_or(who).to_owned(),
    };
    let to = match rule["to"].as_str().unwrap_or_default() {
        "*" => tr("any bot").into_owned(),
        "app:*" => return format!("{from} → {}", tr("Any app")),
        to => rule["toLabel"].as_str().unwrap_or(to).to_owned(),
    };
    // Told apart from a bot of the same name.
    let app = if rule["toKind"] == "app" { format!(" {}", tr("App")) } else { String::new() };
    format!("{from} → {to}{app}")
}

pub(super) fn mcp_access(buf: &mut Buffer, area: Rect, s: &McpSheet) {
    let t = theme();
    let r = centered(area, 94, area.height.saturating_sub(4).min(26));
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("MCP access").as_ref(), t.text)));
    let lines = s.data.as_ref().map(|_| list_lines(s, inner.width)).unwrap_or_default();
    let body = match &s.step {
        McpStep::List | McpStep::Revoke(_) if s.data.is_none() => {
            let text = tr(s.error.as_deref().unwrap_or("Loading…"));
            let body = ruled_foot(buf, inner, None, "esc close");
            put_text(buf, body, &text, t.secondary.patch(t.panel));
            return;
        }
        step => {
            let note = match step {
                // What went wrong with the list.
                McpStep::List => s.error.as_deref().map(|e| (tr(e), t.red)),
                McpStep::Revoke(_) => Some((tr("Its token stops working right away."), t.amber)),
                _ => None,
            };
            ruled_foot(buf, inner, note, step_keys(step))
        }
    };
    paged(buf, body, &s.scroll, |buf, all| {
        let mut y = all.y;
        // The rows the keys are on: none on a step that only says something.
        let mut on = y..y;
        match &s.step {
            McpStep::Name(name) => on = name_step(buf, all, &mut y, s, name),
            McpStep::Token(command) => token_step(buf, all, &mut y, command),
            McpStep::NewRule(d) => on = rule_form(buf, all, &mut y, s, d),
            // The rules and apps are one list.
            McpStep::List | McpStep::Revoke(_) => {
                for line in &lines {
                    if let Some(level) = &line.level {
                        let picked = line.row == Some(s.cursor);
                        let rows = row(buf, all, &mut y, &line.text, &line.default, level, picked);
                        if picked {
                            on = rows;
                        }
                    } else {
                        let (x, width) = (all.x + line.indent, all.width - line.indent);
                        put(buf, x, y, width, &line.text, line.style.patch(t.panel));
                        y += 1;
                    }
                }
            }
        }
        (on, y)
    });
}

/// Naming a new app, and what it starts at. Returns the row of the name.
fn name_step(buf: &mut Buffer, body: Rect, y: &mut u16, s: &McpSheet, name: &Editor) -> Range<u16> {
    let t = theme();
    wrapped(buf, body, y, &tr("Give an app access"), t.bold);
    let note = tr("It starts at {level} on any bot, for 30 days. You can change it after.");
    wrapped(buf, body, y, &fill(&note, &[("level", &level_name(s.new_app_level()))]), t.secondary);
    *y += 1;
    only_field(buf, body, y, name, "Name")
}

/// A new app's token in the command that uses it, shown this once.
fn token_step(buf: &mut Buffer, body: Rect, y: &mut u16, command: &str) {
    let t = theme();
    wrapped(buf, body, y, &tr("Copy its token now"), t.bold);
    let note = tr("It isn't shown again. Anyone with it can act as this app: keep it out of chats and repositories.");
    wrapped(buf, body, y, &note, t.secondary);
    *y += 1;
    wrapped(buf, body, y, command, t.text);
}

/// The keys of a step of the sheet.
fn step_keys(step: &McpStep) -> &'static str {
    match step {
        McpStep::Name(_) => "↵ create · esc back",
        McpStep::Token(_) => "↑↓ scroll · y copy · ↵ done",
        McpStep::NewRule(_) => "↵ add · tab next · ←→ change · esc back",
        McpStep::Revoke(_) => "x revoke · esc cancel",
        McpStep::List => "←→ change · d default · a add · x delete · s routines · n new app · r renew · esc close",
    }
}

/// What a level lets its sender have a bot here do, as the desktop's picker says it.
fn level_detail(kind: Kind, level: &str) -> String {
    if kind == Kind::App {
        return app_level_detail(level);
    }
    tr(match level {
        "read" => "It lists and reads, and sends nothing.",
        "ask" => "Every change and command a bot makes for it waits for your approval.",
        "auto" => "A bot does by itself only what its agent judges safe, and asks you about the rest.",
        "allow" => "As the bot is set to work.",
        _ => "Refused.",
    })
    .into_owned()
}

/// What a level means for a rule from one app to another: it only ever makes that direction stricter.
fn app_level_detail(level: &str) -> String {
    tr(match level {
        "read" => "It lists and reads that app's threads, and sends nothing, answers included.",
        "ask" => "Every change and command that app's thread makes for it waits for your approval.",
        "auto" => "That app's thread does by itself only what its agent judges safe, and asks you about the rest.",
        "allow" => "The same as no limit.",
        _ => "Nothing gets through, answers included.",
    })
    .into_owned()
}

/// A level's name on a row of `kind`, to an app where `to_app`: there `allow` is no freer than the app that sends.
fn row_level(to_app: bool, level: &str) -> String {
    if to_app && level == "allow" { tr("As the sending app").into_owned() } else { level_name(level) }
}

/// The add-rule form: how far, who, which bot (an app's: which other app), and what decides without it. Returns the rows
/// of the field in use.
fn rule_form(buf: &mut Buffer, body: Rect, y: &mut u16, s: &McpSheet, d: &RuleDraft) -> Range<u16> {
    let t = theme();
    wrapped(buf, body, y, &tr("Add rule"), t.bold);
    *y += 1;
    let mut on = *y..*y;
    let rows = [
        (McpDraftField::Access, "Access", row_level(d.kind() == Kind::App, d.access.word())),
        (McpDraftField::From, "From", d.senders.get(d.from).map(|s| s.label.clone()).unwrap_or_default()),
        (
            McpDraftField::To,
            if d.kind() == Kind::App { "To app" } else { "To bot" },
            d.targets().get(d.to).map(|b| b.1.clone()).unwrap_or_default(),
        ),
    ];
    let labels = rows.each_ref().map(|(_, name, _)| tr(name));
    let places = FormRows::of(labels.iter().map(AsRef::as_ref), body.width);
    for ((field, _, value), label) in rows.iter().zip(&labels) {
        let (top, active) = (*y, *field == d.field);
        let r = places.label(buf, body, y, label, active);
        let style = if active { t.bold } else { t.secondary };
        put(buf, r.x, r.y, r.width, &format!("‹ {value} ›"), style.patch(t.panel));
        if active {
            on = top..*y;
        }
    }
    *y += 1;
    wrapped(buf, body, y, &level_detail(d.kind(), d.access.word()), t.secondary);
    *y += 1;
    let order = tr("The first rule that matches decides: a rule naming one sender or bot comes before the others.");
    wrapped(buf, body, y, &order, t.secondary);
    // A rule for any sender and any bot is the default itself.
    if let Some(level) = s.default_for(d.kind()).filter(|_| !d.is_default()) {
        let level = row_level(d.kind() == Kind::App, level);
        let text = fill(&tr("Without this rule, the default: {level}."), &[("level", &level)]);
        wrapped(buf, body, y, &text, t.secondary);
    }
    on
}

/// One line of the sheet's list: a heading, a note, or a row the cursor selects (`row`, with its level).
struct Line {
    text: String,
    level: Option<String>,
    /// Beside a default's level: "Default", or the level it comes with once changed.
    default: String,
    row: Option<usize>,
    indent: u16,
    style: ratatui::style::Style,
}

/// The rows of `rules` (`McpSheet::rule_rows`) from a sender of `kind`.
fn rule_lines(rules: &[(Kind, &Value)], kind: Kind) -> Vec<Line> {
    let ours = rules.iter().enumerate().filter(|(_, (k, _))| *k == kind);
    ours.map(|(i, (_, rule))| Line {
        text: rule_text(kind, rule),
        level: Some(row_level(rule["toKind"] == "app", rule["access"].as_str().unwrap_or_default())),
        default: default_note(rule, "access"),
        row: Some(i),
        indent: 0,
        style: theme().text,
    })
    .collect()
}

/// What a default's row says beside its level: "Default", or "Default: Auto" once changed; nothing on another row.
pub(super) fn default_note(rule: &Value, access: &str) -> String {
    match rule["defaultLevel"].as_str() {
        Some(level) if rule[access] != level => {
            fill(&tr("Default: {level}"), &[("level", &row_level(rule["toKind"] == "app", level))])
        }
        Some(_) => tr("Default").into_owned(),
        None => String::new(),
    }
}

/// The cloud and session rules under their headings, the rules between apps and the apps' defaults, this computer's own
/// row, then the apps, as the list shows them.
fn list_lines(s: &McpSheet, width: u16) -> Vec<Line> {
    let t = theme();
    let note =
        |text: String, indent, style| Line { text, level: None, default: String::new(), row: None, indent, style };
    let mut lines = Vec::new();
    let rules = s.rule_rows();
    // A note's words whole, over as many lines as they take.
    let notes = |text: &str, indent: u16| -> Vec<Line> {
        let lines = text_lines(&tr(text), width.saturating_sub(indent), usize::MAX);
        lines.into_iter().map(|line| note(line, indent, t.dim)).collect()
    };
    for (kind, label, detail) in MCP_GROUPS {
        lines.push(note(tr(label).into_owned(), 0, t.bold));
        lines.extend(notes(detail, 2));
        lines.extend(rule_lines(&rules, kind));
        lines.push(note(String::new(), 0, t.dim));
    }
    let between = rule_lines(&rules, Kind::App);
    if !between.is_empty() {
        lines.push(note(tr("Apps").into_owned(), 0, t.bold));
        lines.extend(between);
        lines.push(note(String::new(), 0, t.dim));
    }
    if let Some(local) = s.local() {
        lines.push(note(tr("This computer").into_owned(), 0, t.bold));
        lines.push(Line {
            text: tr("Between your threads and bots").into_owned(),
            level: Some(level_name(local["access"].as_str().unwrap_or_default())),
            default: default_note(local, "access"),
            row: Some(rules.len()),
            indent: 0,
            style: t.text,
        });
        lines.extend(notes(local["detail"].as_str().unwrap_or_default(), 2));
        lines.push(note(String::new(), 0, t.dim));
    }
    let apps = s.apps();
    if apps.is_empty() {
        lines.extend(notes("No apps yet. Press n to give one access.", 0));
    }
    for (i, app) in apps.iter().enumerate() {
        let left = mcp_days_left(app["expiresAt"].as_i64().unwrap_or_default(), crate::store::now_ms());
        let until = left.map_or_else(
            || tr("Expired").into_owned(),
            |days| fill(&tr("Expires in {count} days"), &[("count", &days.to_string())]),
        );
        let mut name = format!("{} · {until}", app["label"].as_str().unwrap_or_default());
        if app["runs"] == true {
            name = format!("{name} · {}", tr("routines and workflows"));
        }
        lines.push(Line {
            text: name,
            level: Some(level_name(s.app_level(app))),
            default: if s.follows_default(&app["id"]) { tr("Default").into_owned() } else { String::new() },
            row: Some(i + s.rows_before_apps()),
            indent: 0,
            style: t.text,
        });
    }
    lines
}

/// A rule from row `y` on: whom it is for, then its default and its level at the right end. Where they don't all fit on
/// a line they stand after each other, over as many as they take. Returns its rows.
pub(super) fn row(
    buf: &mut Buffer,
    body: Rect,
    y: &mut u16,
    label: &str,
    default: &str,
    level: &str,
    sel: bool,
) -> Range<u16> {
    let (t, top) = (theme(), *y);
    let level = format!("‹ {level} ›");
    let words: Vec<&str> = [label, default, &level].into_iter().filter(|part| !part.is_empty()).collect();
    if words.iter().map(|part| w(part) + 1).sum::<usize>() > usize::from(body.width) {
        // The marks around its level stay beside the words in them.
        let words = words.join(" · ").replace("‹ ", "‹\u{a0}").replace(" ›", "\u{a0}›");
        entries(buf, body, y, std::iter::once((String::new(), words)), usize::from(!sel));
        return top..*y;
    }
    let base = if sel { t.sel } else { t.panel };
    if sel {
        restyle(buf, Rect::new(body.x - 1, top, body.width + 2, 1), base);
    }
    put(buf, body.x, top, body.width, label, t.text.patch(base));
    let x = rput(buf, body.x, body.right(), top, &level, t.text.patch(base));
    rput(buf, body.x, x - 1, top, default, t.dim.patch(base));
    *y += 1;
    top..*y
}

#[cfg(test)]
mod tests {
    use super::super::super::app::screen;
    use super::*;

    #[test]
    fn a_rule_reads_as_whom_it_names() {
        let any = serde_json::json!({"from": "cloud:*", "to": "*"});
        assert_eq!(rule_text(Kind::Cloud, &any), "Any assistant → any bot");
        let one =
            serde_json::json!({"from": "cloud:https://x", "label": "chatgpt@cloud", "to": "b1", "toLabel": "Reviewer"});
        assert_eq!(rule_text(Kind::Cloud, &one), "chatgpt@cloud → Reviewer");
        assert_eq!(rule_text(Kind::Session, &serde_json::json!({"from": "session:api", "to": "*"})), "api → any bot");
        assert_eq!(level_name("full"), "Deny", "an unknown level reads as the least");
    }

    #[test]
    fn a_default_says_so_and_the_level_it_comes_with_once_changed() {
        let row = |access: &str| serde_json::json!({"access": access, "defaultLevel": "allow", "toKind": "app"});
        assert_eq!(default_note(&row("allow"), "access"), "Default");
        assert_eq!(default_note(&row("deny"), "access"), "Default: As the sending app");
        assert_eq!(default_note(&serde_json::json!({"access": "deny"}), "access"), "");
        let apps = serde_json::json!({"from": "app:*", "to": "app:*", "toKind": "app"});
        assert_eq!(rule_text(Kind::App, &apps), "Any app → Any app");
    }

    #[test]
    fn a_row_with_no_room_for_its_level_goes_on_under_itself() {
        let mut s = McpSheet::default();
        s.data = Some(serde_json::json!({"clients": []}));
        s.rules = serde_json::json!([
            {"kind": "app", "rows": [{"from": "app:*", "to": "*", "access": "auto", "defaultLevel": "auto"}]},
            {"kind": "local", "access": "ask", "defaultLevel": "allow", "detail": ""},
        ]);
        let row = |width: u16, starts: &str| {
            let area = Rect::new(0, 0, width, 40);
            let lines = screen(area, |buf| mcp_access(buf, area, &s));
            let lines = lines.iter().map(|line| line.trim_matches([' ', '│']).replace('\u{a0}', " "));
            let lines = lines.skip_while(|line| !line.starts_with(starts)).take_while(|line| !line.is_empty());
            lines.collect::<Vec<_>>()
        };
        assert_eq!(
            row(40, "Between"),
            ["Between your threads and bots ·", "Default: Allow · ‹ Ask for every", "request ›"]
        );
        assert_eq!(row(40, "Any app"), ["Any app → any bot · Default ·", "‹ Auto ›"], "a mark never stands alone");
        let [wide] = &row(100, "Between")[..] else { panic!("one line in a wide window") };
        assert!(wide.ends_with("Default: Allow ‹ Ask for every request ›"), "{wide}");
    }

    #[test]
    fn the_rules_and_apps_scroll_as_one_list() {
        let rows: Vec<Value> = (0..16)
            .map(|i| serde_json::json!({"from": format!("session:s{i}"), "to": "*", "access": "auto"}))
            .collect();
        let mut s = McpSheet::default();
        s.data = Some(serde_json::json!({"clients": [{"id": "a", "label": "Laptop agent", "revokedAt": null}]}));
        s.rules = serde_json::json!([{"kind": "session", "rows": rows}]);
        s.cursor = 16;
        let lines = list_lines(&s, 90);
        let at = lines.iter().position(|l| l.row == Some(16)).unwrap();
        assert!(lines[at].text.starts_with("Laptop agent"), "the app after every rule");
        let area = Rect::new(0, 0, 100, 30);
        let mut buf = Buffer::empty(area);
        mcp_access(&mut buf, area, &s);
        let shown: String =
            (0..30).flat_map(|y| (0..100).map(move |x| (x, y))).map(|(x, y)| buf[(x, y)].symbol().to_owned()).collect();
        assert!(shown.contains("Laptop agent"), "the selected app is in view past sixteen rules");
    }
}
