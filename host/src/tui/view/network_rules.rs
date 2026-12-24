//! A network's rules in the network sheet: the list, and the form for a new one.

use std::ops::Range;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::super::l10n::{fill, tr};
use super::super::manage::{NetworkSheet, RuleField, RuleForm, label, level_detail, level_name};
use super::super::md::width as w;
use super::buffer::{entries, put};
use super::form_rows::FormRows;
use super::mcp_access::{default_note, level_name as level_name_of, row as access_row};
use super::network::wrapped;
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

/// The keys of the rules' list, the row `at` picked.
pub(super) fn keys(n: &NetworkSheet, at: usize) -> &'static str {
    match n.rules().len() {
        rules if at >= rules && n.network_default().is_some() => "←→ change · d default · n add rule · esc back",
        0 => "n add rule · esc back",
        _ => "n add rule · x delete · K/J reorder · esc back",
    }
}

/// The rules, then the row for a computer none matches, then what decides. Returns the rows of the one `at` and the row
/// after the page's last one.
pub(super) fn rules(buf: &mut Buffer, body: Rect, n: &NetworkSheet, at: usize) -> (Range<u16>, u16) {
    let t = theme();
    let mut y = body.y;
    // Rules belong to one network: say which.
    wrapped(buf, body, &mut y, &format!("{} · {}", tr("Who may message bots here"), n.name()), t.bold);
    y += 1;
    let default = n.network_default();
    if n.rules().is_empty() && default.is_none() {
        let none = tr("No rules: every computer in the network may message every bot here.");
        wrapped(buf, body, &mut y, &none, t.secondary);
    }
    let items = n.rules().iter().enumerate().map(|(i, rule)| (format!("{:>2}  ", i + 1), n.rule_text(rule)));
    let mut picked = entries(buf, body, &mut y, items, at);
    if let Some(default) = default {
        let any = format!("{} → {}", tr("Any computer"), tr("any bot"));
        let level = level_name_of(default["defaultAccess"].as_str().unwrap_or_default());
        let note = default_note(default, "defaultAccess");
        let (start, sel) = (y, at >= n.rules().len());
        if w(&any) + w(&level) + 5 <= usize::from(body.width) {
            access_row(buf, body, y, &any, &note, &level, sel);
            y += 1;
        } else {
            // Its level stands after it where both don't fit on a line.
            let words = [any, note, format!("‹ {level} ›")];
            let words = words.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
            entries(buf, body, &mut y, std::iter::once((String::new(), words)), usize::from(!sel));
        }
        if sel {
            picked = start..y;
        }
    }
    y += 1;
    wrapped(buf, body, &mut y, &footer(n), t.secondary);
    (picked, y)
}

/// The fields of a new rule, then what its level means and what decides without it. Returns the row of the field in use.
pub(super) fn rule_form(buf: &mut Buffer, body: Rect, y: &mut u16, n: &NetworkSheet, form: &RuleForm) -> Range<u16> {
    let t = theme();
    let choices = n.rule_choices(form);
    wrapped(buf, body, y, &tr("Add rule"), t.bold);
    *y += 1;
    let mut on = *y..*y;
    let rows = [
        (RuleField::Access, "Access", tr(level_name(form.access)).into_owned()),
        (RuleField::FromComputer, "From computer", label(&choices.computers, &form.from_computer)),
        (RuleField::FromAgent, "From bot", label(&choices.agents, &form.from_agent)),
        (RuleField::ToAgent, "To bot", label(&choices.mine, &form.to_agent)),
        (RuleField::First, "Put it first", tr(if form.first { "On" } else { "Off" }).into_owned()),
    ];
    let labels = rows.each_ref().map(|(_, name, _)| tr(name));
    let places = FormRows::of(labels.iter().map(AsRef::as_ref), body.width);
    for ((field, _, value), label) in rows.iter().zip(&labels) {
        let (top, active) = (*y, *field == form.field);
        let r = places.label(buf, body, y, label, active);
        let style = if active { t.bold } else { t.secondary };
        put(buf, r.x, r.y, r.width, &format!("‹ {value} ›"), style.patch(t.panel));
        if active {
            on = top..*y;
        }
    }
    *y += 1;
    wrapped(buf, body, y, &tr(level_detail(form.access)), t.secondary);
    *y += 1;
    wrapped(buf, body, y, &footer(n), t.secondary);
    on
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
