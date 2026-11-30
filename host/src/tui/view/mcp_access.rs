//! The MCP access sheet: the access rules for cloud assistants and this computer's sessions, then the apps it lets in.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::super::l10n::{fill, tr};
use super::super::manage::{MCP_GROUPS, McpDraftField, McpSheet, McpStep, RuleDraft, mcp_days_left};
use super::buffer::{centered, frame_box, hline, put, restyle, rput};
use super::network::wrapped;
use super::overlay::field_line;
use super::style::theme;
use crate::access::Kind;
use serde_json::Value;

/// What each level reads as, as the desktop app's picker says it.
fn level_name(level: &str) -> String {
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
        ("*", _) => tr("Any session").into_owned(),
        _ => rule["label"].as_str().unwrap_or(who).to_owned(),
    };
    let to = match rule["to"].as_str().unwrap_or_default() {
        "*" => tr("any bot").into_owned(),
        to => rule["toLabel"].as_str().unwrap_or(to).to_owned(),
    };
    format!("{from} → {to}")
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
                &tr("It starts at Auto on any bot, for 30 days. You can change it after."),
                t.secondary,
            );
            field_line(buf, body, y + 1, name, &tr("Name"), true);
            tr("enter creates · esc back")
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
            tr("y copies · enter done")
        }
        McpStep::NewRule(d) => {
            rule_form(buf, body, y, d);
            tr("↵ add · tab next field · ←→ change · esc back")
        }
        McpStep::List | McpStep::Revoke(_) => {
            if s.data.is_none() {
                let text = s.error.clone().unwrap_or_else(|| tr("Loading").into_owned());
                put(buf, body.x, y, body.width, &text, t.secondary.patch(t.panel));
                return keys_line(buf, inner, &tr("esc closes"));
            }
            let rules = s.rule_rows();
            for (kind, label, detail) in MCP_GROUPS {
                put(buf, body.x, y, body.width, &tr(label), t.bold.patch(t.panel));
                put(buf, body.x + 2, y + 1, body.width - 2, &tr(detail), t.dim.patch(t.panel));
                y += 2;
                for (i, (_, rule)) in rules.iter().enumerate().filter(|(_, (k, _))| *k == kind) {
                    let level = level_name(rule["access"].as_str().unwrap_or_default());
                    row(buf, body, y, &rule_text(kind, rule), &level, s.cursor == i);
                    y += 1;
                }
                y += 1;
            }
            let apps = s.apps();
            if apps.is_empty() {
                put(buf, body.x, y, body.width, &tr("No apps yet. Press n to give one access."), t.dim.patch(t.panel));
            }
            // The rows left for apps: the selected one stays in view as the cursor moves past the last.
            let room = usize::from(body.bottom().saturating_sub(y + u16::from(s.error.is_some())));
            let first = first_shown(s.cursor.checked_sub(rules.len()), room);
            for (i, app) in apps.iter().enumerate().skip(first).take(room) {
                let sel = s.cursor == i + rules.len();
                let left = mcp_days_left(app["expiresAt"].as_i64().unwrap_or_default(), crate::store::now_ms());
                let until = left.map_or_else(
                    || tr("Expired").into_owned(),
                    |days| fill(&tr("Expires in {count} days"), &[("count", &days.to_string())]),
                );
                let mut name = format!("{} · {until}", app["label"].as_str().unwrap_or_default());
                if app["runs"] == true {
                    name = format!("{name} · {}", tr("routines and workflows"));
                }
                row(buf, body, y, &name, &level_name(app["access"].as_str().unwrap_or_default()), sel);
                y += 1;
            }
            if let Some(error) = &s.error {
                put(buf, body.x, body.bottom() - 1, body.width, error, t.red.patch(t.panel));
            }
            if matches!(s.step, McpStep::Revoke(_)) {
                tr("x again revokes it: its token stops working right away · any other key keeps it")
            } else {
                tr(
                    "←/→ level · a add rule · x delete rule or revoke app · s routines and workflows · n new app · r renew · esc closes",
                )
            }
        }
    };
    keys_line(buf, inner, &keys);
}

/// What a level lets its sender have a bot here do, as the desktop's picker says it.
fn level_detail(level: &str) -> String {
    tr(match level {
        "read" => "It lists and reads, and sends nothing.",
        "ask" => "Every change and command a bot makes for it waits for your approval.",
        "auto" => "A bot does by itself only what its agent judges safe, and asks you about the rest.",
        "allow" => "As the bot is set to work.",
        _ => "Refused.",
    })
    .into_owned()
}

/// The add-rule form: how far, who, which bot.
fn rule_form(buf: &mut Buffer, body: Rect, mut y: u16, d: &RuleDraft) {
    let t = theme();
    put(buf, body.x, y, body.width, &tr("Add rule"), t.bold.patch(t.panel));
    y += 2;
    let rows = [
        (McpDraftField::Access, "Access", level_name(d.access.word())),
        (McpDraftField::From, "From", d.senders.get(d.from).map(|s| s.label.clone()).unwrap_or_default()),
        (McpDraftField::To, "To bot", d.bots.get(d.to).map(|b| b.1.clone()).unwrap_or_default()),
    ];
    for (field, name, value) in rows {
        let style = if field == d.field { t.bold } else { t.secondary };
        put(buf, body.x, y, 18, &tr(name), style.patch(t.panel));
        put(buf, body.x + 18, y, body.width.saturating_sub(18), &format!("‹ {value} ›"), style.patch(t.panel));
        y += 1;
    }
    y += 1;
    wrapped(buf, body, &mut y, &level_detail(d.access.word()), t.secondary);
    y += 1;
    wrapped(
        buf,
        body,
        &mut y,
        &tr("The first rule that matches decides: a rule naming one sender or bot comes before the others."),
        t.secondary,
    );
}

/// The first of `rows` apps shown so that the `selected` one (none: a row above the apps) is in view.
fn first_shown(selected: Option<usize>, rows: usize) -> usize {
    selected.map_or(0, |i| (i + 1).saturating_sub(rows.max(1)))
}

fn keys_line(buf: &mut Buffer, inner: Rect, keys: &str) {
    let t = theme();
    put(buf, inner.x, inner.bottom() - 1, inner.width, keys, t.dim.patch(t.panel));
}

fn row(buf: &mut Buffer, body: Rect, y: u16, label: &str, level: &str, sel: bool) {
    let t = theme();
    let base = if sel { t.sel } else { t.panel };
    if sel {
        restyle(buf, Rect::new(body.x - 1, y, body.width + 2, 1), t.sel);
    }
    let x = rput(buf, body.right(), y, &format!("‹ {level} ›"), t.text.patch(base));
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
    fn the_list_scrolls_to_keep_the_selected_app_in_view() {
        assert_eq!(first_shown(None, 5), 0, "a computer level is selected: the list starts at its top");
        assert_eq!(first_shown(Some(4), 5), 0);
        assert_eq!(first_shown(Some(5), 5), 1, "one past the last row scrolls by one");
        assert_eq!(first_shown(Some(49), 5), 45);
        assert_eq!(first_shown(Some(3), 0), 3, "with no room it still shows the selected one");
    }
}
