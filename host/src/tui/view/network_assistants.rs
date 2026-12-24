//! The account's cloud assistant apps in the network sheet: the list, renaming one and forgetting one.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::Value;

use super::super::app::Editor;
use super::super::l10n::{fill, keys, tr};
use super::super::manage::NetworkSheet;
use super::buffer::{put, restyle};
use super::network::{line, wrapped};
use super::overlay::input_line;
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

pub(super) fn assistants(buf: &mut Buffer, body: Rect, n: &NetworkSheet, at: usize) -> &'static str {
    let t = theme();
    let mut y = body.y;
    line(buf, body, &mut y, &tr("Cloud assistants"), t.bold);
    y += 1;
    let room = usize::from(body.height).saturating_sub(6).max(1);
    let off = at.saturating_sub(room - 1);
    for (i, a) in n.cloud_assistants().iter().enumerate().skip(off).take(room) {
        let sel = i == at;
        if sel {
            restyle(buf, Rect::new(body.x - 1, y, body.width + 2, 1), t.sel);
        }
        put(buf, body.x, y, body.width, &assistant_text(a), t.text.patch(if sel { t.sel } else { t.panel }));
        y += 1;
    }
    y += 1;
    let note = tr("Assistant apps you connected to your Codync account, each with its own address on every computer.");
    wrapped(buf, body, &mut y, &note, t.secondary);
    "n rename · x forget · esc back"
}

pub(super) fn rename(buf: &mut Buffer, body: Rect, name: &Editor) -> &'static str {
    let t = theme();
    let mut y = body.y;
    line(buf, body, &mut y, &tr("Rename assistant"), t.bold);
    wrapped(
        buf,
        body,
        &mut y,
        &tr("Its new address is used on every computer. What it may do doesn't change."),
        t.secondary,
    );
    y += 1;
    input_line(buf, Rect::new(body.x, y, body.width, 1), y, name, "Name", true, false);
    "↵ save · esc back"
}

pub(super) fn forget(buf: &mut Buffer, body: Rect, n: &NetworkSheet, client: &str) -> &'static str {
    let t = theme();
    let mut y = body.y;
    let label = n.assistant(client).and_then(|a| a["label"].as_str()).unwrap_or_default();
    line(buf, body, &mut y, &fill(&tr("Forget {name}?"), &[("name", label)]), t.red);
    let note = tr(
        "It leaves your account on every computer, and its address is never used again. If it calls Codync again, it comes back with a new address.",
    );
    wrapped(buf, body, &mut y, &note, t.text);
    "↵ forget · esc cancel"
}

/// One line on the sheet's list: the apps' addresses, and the key that opens them.
pub(super) fn summary(buf: &mut Buffer, body: Rect, y: u16, n: &NetworkSheet) {
    let t = theme();
    if y >= body.bottom() {
        return;
    }
    let names: Vec<String> =
        n.cloud_assistants().iter().map(|a| format!("{}@cloud", a["address"].as_str().unwrap_or_default())).collect();
    let text = format!("{}: {}  ({})", tr("Cloud assistants"), names.join(", "), keys("g show"));
    put(buf, body.x, y, body.width, &text, t.secondary.patch(t.panel));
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
