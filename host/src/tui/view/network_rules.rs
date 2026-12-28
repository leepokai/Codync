//! A network's rules in the network sheet: the list, and the form for a new one.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::super::l10n::{fill, tr};
use super::super::manage::{NetworkSheet, RuleField, RuleForm, label, level_detail, level_name};
use super::buffer::{put, restyle};
use super::mcp_access::{default_note, level_name as level_name_of, row as access_row};
use super::network::{line, wrapped};
use super::style::theme;

const FOOTER: &str = "The first rule that matches decides. A computer no rule matches gets {level}. Answers to this computer's own messages always get in.";
/// The footer where a computer no rule matches gets in as before (`defaultAccess` allow, or a host older than it).
const FOOTER_ALLOW: &str = "The first rule that matches decides. Without rules, every computer in the network may message every bot here. Answers to this computer's own messages always get in.";

/// The footer where the default has a row of its own.
const FOOTER_LISTED: &str =
    "The first rule that matches decides. Answers to this computer's own messages always get in.";

/// The rules' footer: what decides, and what a computer no rule matches gets unless its own row says it.
fn footer(n: &NetworkSheet) -> String {
    if n.network_default().is_some() {
        return tr(FOOTER_LISTED).into_owned();
    }
    let default = n.current().and_then(|net| net["defaultAccess"].as_str()).unwrap_or("allow");
    if default == "allow" {
        return tr(FOOTER_ALLOW).into_owned();
    }
    fill(&tr(FOOTER), &[("level", &level_name_of(default))])
}

pub(super) fn rules(buf: &mut Buffer, body: Rect, n: &NetworkSheet, at: usize) -> &'static str {
    let t = theme();
    let mut y = body.y;
    // Rules belong to one network: say which.
    line(buf, body, &mut y, &format!("{} · {}", tr("Who may message bots here"), n.name()), t.bold);
    y += 1;
    let default = n.network_default();
    if n.rules().is_empty() && default.is_none() {
        line(
            buf,
            body,
            &mut y,
            &tr("No rules: every computer in the network may message every bot here."),
            t.secondary,
        );
    }
    // The rows between the title and the footer, scrolled so the selected rule shows.
    let room = usize::from(body.height).saturating_sub(6).max(1);
    let off = at.saturating_sub(room - 1);
    for (i, rule) in n.rules().iter().enumerate().skip(off).take(room) {
        let sel = i == at;
        if sel {
            restyle(buf, Rect::new(body.x - 1, y, body.width + 2, 1), t.sel);
        }
        let base = if sel { t.sel } else { t.panel };
        put(buf, body.x, y, body.width, &format!("{:>2}  {}", i + 1, n.rule_text(rule)), t.text.patch(base));
        y += 1;
    }
    // Scrolled off while a rule far above it is selected.
    if let Some(default) = default.filter(|_| n.rules().len() < off + room) {
        let sel = at >= n.rules().len();
        let text = format!("{} → {}", tr("Any computer"), tr("any bot"));
        let level = level_name_of(default["defaultAccess"].as_str().unwrap_or_default());
        access_row(buf, body, y, &text, &default_note(default, "defaultAccess"), &level, sel);
        y += 1;
        if sel {
            y += 1;
            wrapped(buf, body, &mut y, &footer(n), t.secondary);
            return "←/→ level · d default · n add rule · esc back";
        }
    }
    y += 1;
    wrapped(buf, body, &mut y, &footer(n), t.secondary);
    if n.rules().is_empty() { "n add rule · esc back" } else { "n add rule · x delete · K J move · esc back" }
}

pub(super) fn rule_form(buf: &mut Buffer, body: Rect, n: &NetworkSheet, form: &RuleForm) -> &'static str {
    let t = theme();
    let choices = n.rule_choices(form);
    let mut y = body.y;
    line(buf, body, &mut y, &tr("Add rule"), t.bold);
    y += 1;
    let rows = [
        (RuleField::Access, "Access", tr(level_name(form.access)).into_owned()),
        (RuleField::FromComputer, "From computer", label(&choices.computers, &form.from_computer)),
        (RuleField::FromAgent, "From bot", label(&choices.agents, &form.from_agent)),
        (RuleField::ToAgent, "To bot", label(&choices.mine, &form.to_agent)),
        (RuleField::First, "Put it first", tr(if form.first { "On" } else { "Off" }).into_owned()),
    ];
    for (field, name, value) in rows {
        let active = field == form.field;
        let style = if active { t.bold } else { t.secondary };
        put(buf, body.x, y, 18, &tr(name), style.patch(t.panel));
        put(buf, body.x + 18, y, body.width.saturating_sub(18), &format!("‹ {value} ›"), style.patch(t.panel));
        y += 1;
    }
    y += 1;
    wrapped(buf, body, &mut y, &tr(level_detail(form.access)), t.secondary);
    y += 1;
    wrapped(buf, body, &mut y, &footer(n), t.secondary);
    "↵ add · tab next field · ←→ change · esc back"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn the_footer_says_what_a_computer_no_rule_matches_gets() {
        let sheet = |net: Value| NetworkSheet { view: Some(json!({"networks": [net]})), ..NetworkSheet::default() };
        assert_eq!(footer(&sheet(json!({"id": "n"}))), FOOTER_ALLOW, "a host before the default lets it in");
        assert_eq!(footer(&sheet(json!({"id": "n", "defaultAccess": "allow"}))), FOOTER_ALLOW);
        assert_eq!(footer(&sheet(json!({"id": "n", "defaultAccess": "auto"}))), FOOTER.replace("{level}", "Auto"));
        assert!(footer(&sheet(json!({"id": "n", "defaultAccess": "deny"}))).contains("gets Deny"));
    }
}
