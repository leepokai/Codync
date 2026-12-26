//! The account's cloud assistant apps in the network sheet: the list, renaming one and forgetting one.

use std::ops::Range;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::Value;

use super::super::app::Editor;
use super::super::l10n::{fill, keys, tr};
use super::super::manage::NetworkSheet;
use super::super::md::width as w;
use super::buffer::{entries, put, u};
use super::form_rows::only_field;
use super::network::{line, wrapped};
use super::style::theme;

/// Its name, then its address and the domain it comes from (its label is its own claim, the domain isn't), and how
/// many letters wait for it on this computer, while some do (never their text).
pub(super) fn assistant_text(a: &Value) -> String {
    let text = |key: &str| a[key].as_str().unwrap_or_default();
    let mut parts = vec![text("label").to_owned(), format!("{}@cloud", text("address"))];
    if let Some(domain) = a["domain"].as_str() {
        parts.push(domain.to_owned());
    }
    if let Some(unread) = a["unread"].as_u64().filter(|n| *n > 0) {
        let waiting = if unread == 1 { "{count} letter waiting" } else { "{count} letters waiting" };
        parts.push(fill(&tr(waiting), &[("count", &unread.to_string())]));
    }
    parts.join(" · ")
}

/// The apps, then what they are. Returns the rows of the one `at` and the row after the page's last one.
pub(super) fn assistants(buf: &mut Buffer, body: Rect, n: &NetworkSheet, at: usize) -> (Range<u16>, u16) {
    let t = theme();
    let mut y = body.y;
    line(buf, body, &mut y, &tr("Cloud assistants"), t.bold);
    y += 1;
    let items = n.cloud_assistants().iter().map(|a| (String::new(), assistant_text(a)));
    let picked = entries(buf, body, &mut y, items, at);
    y += 1;
    let note = tr("Assistant apps you connected to your Codync account, each with its own address on every computer.");
    wrapped(buf, body, &mut y, &note, t.secondary);
    (picked, y)
}

pub(super) fn rename(buf: &mut Buffer, body: Rect, y: &mut u16, name: &Editor) -> Range<u16> {
    let t = theme();
    wrapped(buf, body, y, &tr("Rename assistant"), t.bold);
    let note = tr("Its new address is used on every computer. What it may do doesn't change.");
    wrapped(buf, body, y, &note, t.secondary);
    *y += 1;
    only_field(buf, body, y, name, "Name")
}

pub(super) fn forget(buf: &mut Buffer, body: Rect, y: &mut u16, n: &NetworkSheet, client: &str) {
    let t = theme();
    let label = n.assistant(client).and_then(|a| a["label"].as_str()).unwrap_or_default();
    wrapped(buf, body, y, &fill(&tr("Forget {name}?"), &[("name", label)]), t.red);
    let note = tr(
        "It leaves your account on every computer, and its address is never used again. If it calls Codync again, it comes back with a new address.",
    );
    wrapped(buf, body, y, &note, t.text);
}

/// One line on the sheet's list: the apps' addresses, and the key that opens them.
pub(super) fn summary(buf: &mut Buffer, body: Rect, y: u16, n: &NetworkSheet) {
    let t = theme();
    if y >= body.bottom() {
        return;
    }
    let names: Vec<String> =
        n.cloud_assistants().iter().map(|a| format!("{}@cloud", a["address"].as_str().unwrap_or_default())).collect();
    // The key that opens them stays whole beside as many of them as fit.
    let keys = format!("({})", keys("g show"));
    let text = format!("{}: {}", tr("Cloud assistants"), names.join(", "));
    let room = body.width.saturating_sub(u(w(&keys)) + 2);
    let x = put(buf, body.x, y, room, &text, t.secondary.patch(t.panel)) + 2;
    put(buf, x, y, body.right().saturating_sub(x), &keys, t.secondary.patch(t.panel));
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn an_assistant_shows_its_address_and_domain_beside_its_label() {
        let a = json!({"clientId": "https://chatgpt.com/c.json", "address": "chatgpt", "label": "ChatGPT", "domain": "chatgpt.com"});
        assert_eq!(super::assistant_text(&a), "ChatGPT · chatgpt@cloud · chatgpt.com");
        assert_eq!(
            super::assistant_text(&json!({"address": "assistant", "label": "Cloud assistant", "unread": 0})),
            "Cloud assistant · assistant@cloud"
        );
        let waiting = json!({"address": "chatgpt", "label": "ChatGPT", "domain": "chatgpt.com", "unread": 3});
        assert_eq!(super::assistant_text(&waiting), "ChatGPT · chatgpt@cloud · chatgpt.com · 3 letters waiting");
        let one = json!({"address": "chatgpt", "label": "ChatGPT", "unread": 1});
        assert_eq!(super::assistant_text(&one), "ChatGPT · chatgpt@cloud · 1 letter waiting");
    }
}
