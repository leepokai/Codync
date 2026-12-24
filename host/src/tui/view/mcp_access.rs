//! The MCP access sheet: the access rules for cloud assistants and this computer's sessions, then the apps it lets in.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::super::l10n::{fill, tr};
use super::super::manage::{MCP_GROUPS, McpDraftField, McpSheet, McpStep, RuleDraft, mcp_days_left};
use super::super::md;
use super::buffer::{centered, frame_box, hline, put, put_keys, restyle, rput};
use super::network::wrapped;
use super::overlay::field_line;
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
    if inner.height < 8 {
        return;
    }
    hline(buf, inner.x, inner.bottom() - 2, inner.width, t.dim.patch(t.panel));
    let body = Rect::new(inner.x, inner.y, inner.width, inner.height - 2);
    let mut y = body.y;
    let keys = match &s.step {
        McpStep::Name(name) => {
            put(buf, body.x, y, body.width, &tr("Give an app access"), t.bold.patch(t.panel));
            y += 1;
            wrapped(
                buf,
                body,
                &mut y,
                &fill(
                    &tr("It starts at {level} on any bot, for 30 days. You can change it after."),
                    &[("level", &level_name(s.new_app_level()))],
                ),
                t.secondary,
            );
            field_line(buf, body, y + 1, name, &tr("Name"), true);
            "↵ create · esc back"
        }
        McpStep::Token(command) => {
            put(buf, body.x, y, body.width, &tr("Copy its token now"), t.bold.patch(t.panel));
            y += 1;
            wrapped(
                buf,
                body,
                &mut y,
                &tr("It isn't shown again. Anyone with it can act as this app: keep it out of chats and repositories."),
                t.secondary,
            );
            y += 1;
            wrapped(buf, body, &mut y, command, t.text);
            "y copy · ↵ done"
        }
        McpStep::NewRule(d) => {
            rule_form(buf, body, y, s, d);
            "↵ add · tab next · ←→ change · esc back"
        }
        McpStep::List | McpStep::Revoke(_) => {
            if s.data.is_none() {
                let text = tr(s.error.as_deref().unwrap_or("Loading…"));
                put(buf, body.x, y, body.width, &text, t.secondary.patch(t.panel));
                put_keys(buf, inner.x, inner.bottom() - 1, inner.width, "esc close", t.dim.patch(t.panel));
                return;
            }
            let lines = list_lines(s, body.width);
            // The rules and apps scroll as one list, the selected row in view, within the sheet.
            let room = usize::from(body.bottom().saturating_sub(y + u16::from(s.error.is_some())));
            let at = lines.iter().position(|l| l.row == Some(s.cursor));
            for line in lines.iter().skip(first_shown(at, room)).take(room) {
                match &line.level {
                    Some(level) => row(buf, body, y, &line.text, &line.default, level, line.row == Some(s.cursor)),
                    None => {
                        put(
                            buf,
                            body.x + line.indent,
                            y,
                            body.width - line.indent,
                            &line.text,
                            line.style.patch(t.panel),
                        );
                    }
                }
                y += 1;
            }
            if let Some(error) = &s.error {
                put(buf, body.x, body.bottom() - 1, body.width, &tr(error), t.red.patch(t.panel));
            }
            if matches!(s.step, McpStep::Revoke(_)) {
                // A question more than a line of keys: it stays whole.
                let asks = tr("x again revokes it: its token stops working right away · any other key keeps it");
                put(buf, inner.x, inner.bottom() - 1, inner.width, &asks, t.dim.patch(t.panel));
                return;
            }
            "←→ change · d default · a add · x delete · s routines · n new app · r renew · esc close"
        }
    };
    put_keys(buf, inner.x, inner.bottom() - 1, inner.width, keys, t.dim.patch(t.panel));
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

/// The add-rule form: how far, who, which bot (an app's: which other app), and what decides without it.
fn rule_form(buf: &mut Buffer, body: Rect, mut y: u16, s: &McpSheet, d: &RuleDraft) {
    let t = theme();
    put(buf, body.x, y, body.width, &tr("Add rule"), t.bold.patch(t.panel));
    y += 2;
    let rows = [
        (McpDraftField::Access, "Access", row_level(d.kind() == Kind::App, d.access.word())),
        (McpDraftField::From, "From", d.senders.get(d.from).map(|s| s.label.clone()).unwrap_or_default()),
        (
            McpDraftField::To,
            if d.kind() == Kind::App { "To app" } else { "To bot" },
            d.targets().get(d.to).map(|b| b.1.clone()).unwrap_or_default(),
        ),
    ];
    for (field, name, value) in rows {
        let style = if field == d.field { t.bold } else { t.secondary };
        put(buf, body.x, y, 18, &tr(name), style.patch(t.panel));
        put(buf, body.x + 18, y, body.width.saturating_sub(18), &format!("‹ {value} ›"), style.patch(t.panel));
        y += 1;
    }
    y += 1;
    wrapped(buf, body, &mut y, &level_detail(d.kind(), d.access.word()), t.secondary);
    y += 1;
    wrapped(
        buf,
        body,
        &mut y,
        &tr("The first rule that matches decides: a rule naming one sender or bot comes before the others."),
        t.secondary,
    );
    // A rule for any sender and any bot is the default itself.
    if let Some(level) = s.default_for(d.kind()).filter(|_| !d.is_default()) {
        let level = row_level(d.kind() == Kind::App, level);
        let text = fill(&tr("Without this rule, the default: {level}."), &[("level", &level)]);
        wrapped(buf, body, &mut y, &text, t.secondary);
    }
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
    for (kind, label, detail) in MCP_GROUPS {
        lines.push(note(tr(label).into_owned(), 0, t.bold));
        lines.push(note(tr(detail).into_owned(), 2, t.dim));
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
        let detail = tr(local["detail"].as_str().unwrap_or_default()).into_owned();
        for line in md::wrap(&[detail.into()], usize::from(width.saturating_sub(2)), &[], &[]) {
            lines.push(note(line.to_string(), 2, t.dim));
        }
        lines.push(note(String::new(), 0, t.dim));
    }
    let apps = s.apps();
    if apps.is_empty() {
        lines.push(note(tr("No apps yet. Press n to give one access.").into_owned(), 0, t.dim));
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

/// The first of `rows` lines shown so that the `selected` one (none: a row above the apps) is in view.
fn first_shown(selected: Option<usize>, rows: usize) -> usize {
    selected.map_or(0, |i| (i + 1).saturating_sub(rows.max(1)))
}

pub(super) fn row(buf: &mut Buffer, body: Rect, y: u16, label: &str, default: &str, level: &str, sel: bool) {
    let t = theme();
    let base = if sel { t.sel } else { t.panel };
    if sel {
        restyle(buf, Rect::new(body.x - 1, y, body.width + 2, 1), t.sel);
    }
    let mut x = rput(buf, body.right(), y, &format!("‹ {level} ›"), t.text.patch(base));
    if !default.is_empty() {
        x = rput(buf, x.saturating_sub(1), y, default, t.dim.patch(base));
    }
    put(buf, body.x, y, x.saturating_sub(body.x + 1), label, t.text.patch(base));
}

#[cfg(test)]
mod tests {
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
        let first = first_shown(Some(at), 10);
        assert!(first <= at && at < first + 10, "the selected app is in view past sixteen rules");
        let area = Rect::new(0, 0, 100, 30);
        let mut buf = Buffer::empty(area);
        mcp_access(&mut buf, area, &s);
        let shown: String =
            (0..30).flat_map(|y| (0..100).map(move |x| (x, y))).map(|(x, y)| buf[(x, y)].symbol().to_owned()).collect();
        assert!(shown.contains("Laptop agent"), "drawn within the sheet");
    }

    #[test]
    fn the_list_scrolls_to_keep_the_selected_app_in_view() {
        assert_eq!(first_shown(None, 5), 0, "a computer level is selected: the list starts at its top");
        assert_eq!(first_shown(Some(4), 5), 0);
        assert_eq!(first_shown(Some(5), 5), 1, "one past the last row scrolls by one");
        assert_eq!(first_shown(Some(49), 5), 45);
        assert_eq!(first_shown(Some(3), 0), 3, "with no room it still shows the selected one");
    }
}
