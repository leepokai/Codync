//! The pair-a-phone sheet.

use std::borrow::Cow;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use serde_json::Value;

use super::super::app::{App, PairCode};
use super::super::l10n::{fill, tr};
use super::super::md::{width as w, wrap};
use super::buffer::{centered, frame_box, put, put_lines, u};
use super::foot::{keys_foot, keys_height};
use super::style::theme;

/// The sheet's title, the desktop's word for the same QR code.
const TITLE: &str = "Pair phone";

pub(super) fn pair(buf: &mut Buffer, area: Rect, app: &App, code: &PairCode) {
    if let Some(request) = app.pairing_requests.first() {
        return ask(buf, area, request);
    }
    let t = theme();
    let (text, style) = match code {
        PairCode::Ready { url, short_code } => {
            return qr(buf, area, url, short_code.as_deref(), app.outside_account());
        }
        // Only for a moment: the sheet closes with the last question.
        PairCode::QuestionOnly => return,
        PairCode::Loading => (tr("Loading…"), t.secondary),
        PairCode::Failed(e) => (tr(e), t.red),
    };
    let keys = if matches!(code, PairCode::Failed(_)) { "r try again · esc close" } else { "esc close" };
    said(buf, area, |width| note(text.into_owned(), width, style.patch(t.panel)), keys);
}

/// The sheet with `text`'s lines and `keys`, as tall as both take.
fn said(buf: &mut Buffer, area: Rect, text: impl FnOnce(usize) -> Vec<Line<'static>>, keys: &str) {
    let t = theme();
    let width = centered(area, 56, 0).width.saturating_sub(4);
    let lines = text(usize::from(width));
    let r = centered(area, 56, u(lines.len()) + 3 + keys_height(width, None, keys));
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr(TITLE).as_ref(), t.text)));
    let body = keys_foot(buf, inner, None, keys);
    let top = body.height.saturating_sub(u(lines.len())).min(1);
    put_lines(buf, Rect { y: body.y + top, height: body.height - top, ..body }, &lines);
}

/// A phone waits for this computer: `y` lets it in and joins its account when it can, `w` keeps the computer out of one.
fn ask(buf: &mut Buffer, area: Rect, request: &Value) {
    let t = theme();
    let name = request["deviceName"].as_str().map_or_else(|| tr("A phone"), Cow::Borrowed);
    let email =
        request["email"].as_str().filter(|e| !e.is_empty()).map_or_else(|| tr("A Codync account"), Cow::Borrowed);
    let code = request["code"].as_str().unwrap_or_default();
    // A no-break space: the code never wraps apart.
    let code = match code.split_at_checked(3) {
        Some((a, b)) if code.len() == 6 => format!("{a}\u{a0}{b}"),
        _ => code.to_owned(),
    };
    let (can_join, phone_only) = (request["canJoin"] == true, request["phoneOnly"] == true);
    let (question, keys) = match (can_join, phone_only) {
        (true, true) => (
            "{name} wants to use this computer. Add it to {email}'s account? Without it, this phone can connect only over Wi-Fi or Tailscale. Check the phone shows {code}.",
            "y add · w Wi-Fi/Tailscale only · n don't allow",
        ),
        (true, false) => (
            "{name} wants to add this computer to {email}'s account. Check the phone shows {code}.",
            "y add to account · n don't allow",
        ),
        (false, _) => (
            "{name} wants to use this computer. It can connect only over Wi-Fi or Tailscale. Check the phone shows {code}.",
            "y let in · n don't allow",
        ),
    };
    let text = fill(&tr(question), &[("email", &email), ("code", &code), ("name", &name)]);
    let removes: Vec<&str> = request["removes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let lost = fill(&tr("These phones lose access and must pair again: {names}."), &[("names", &removes.join(", "))]);
    let lines = |width: usize| {
        let mut lines = note(text, width, t.text.patch(t.panel));
        if !removes.is_empty() {
            lines.extend(note(lost, width, t.amber.patch(t.panel)));
        }
        lines
    };
    said(buf, area, lines, keys);
}

fn note(text: String, width: usize, style: Style) -> Vec<Line<'static>> {
    wrap(&[Span::styled(text, style)], width, &[], &[])
}

fn qr(buf: &mut Buffer, area: Rect, url: &str, short_code: Option<&str>, outside_account: bool) {
    let t = theme();
    let qr = qrcode::QrCode::new(url.as_bytes())
        .map(|c| c.render::<qrcode::render::unicode::Dense1x2>().quiet_zone(true).build())
        .unwrap_or_default();
    let lines: Vec<&str> = qr.lines().collect();
    let qw = lines.first().map_or(0, |l| w(l));
    // Under the QR, each in full: how to scan and the link, the code to type, and that the computer is in no account.
    let below = |width: usize| {
        let scan = if url.starts_with("codync-dev:") {
            tr("Scan with Codync Dev on your phone:")
        } else {
            tr("Scan with the Codync app, or open on the phone:")
        };
        let mut link = note(scan.into_owned(), width, t.secondary.patch(t.panel));
        link.extend(note(url.to_owned(), width, t.dim.patch(t.panel)));
        let code = short_code.map(|code| {
            let text = tr("Or type this code in the app's pairing screen: {code}").replace("{code}", code);
            note(text, width, t.text.patch(t.panel))
        });
        let account = outside_account.then(|| {
            let text = tr(
                "Not in an account: phones connect only over Wi-Fi or Tailscale until a signed-in phone adds it to its account.",
            );
            note(text.into_owned(), width, t.amber.patch(t.panel))
        });
        [link, code.unwrap_or_default(), account.unwrap_or_default()]
    };
    let keys = "r new code · esc close";
    // The box around `width` cells, and how tall what is under the QR code makes it.
    let sized = |width: usize| {
        let width = centered(area, u(width + 4), 0).width.saturating_sub(4);
        let below = below(usize::from(width));
        let lines: usize = below.iter().map(Vec::len).sum();
        (width + 4, 2 + u(lines) + keys_height(width, None, keys), below)
    };
    let (width, height, wide) = sized(qw.max(50));
    let fits = height + u(lines.len()) <= area.height.saturating_sub(2) && u(qw + 4) <= width;
    let bigger = "Make the window bigger to show the QR code.";
    let (width, height, below) = if fits { (width, height + u(lines.len()), wide) } else { sized(66) };
    let bigger =
        if fits { vec![] } else { note(tr(bigger).into_owned(), usize::from(width - 4), t.secondary.patch(t.panel)) };
    let r = centered(area, width, height + u(bigger.len()));
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr(TITLE).as_ref(), t.text)));
    let body = keys_foot(buf, inner, None, keys);
    let mut y = body.y;
    if fits {
        // The QR needs light modules on dark ones regardless of the terminal theme.
        let qs = Style::default().fg(Color::White).bg(Color::Black);
        let x = inner.x + inner.width.saturating_sub(u(qw)) / 2;
        for l in &lines {
            put(buf, x, y, u(qw), l, qs);
            y += 1;
        }
    }
    // Without the QR the code to type comes first. What a short window has no room for whole isn't there.
    let [link, code, account] = below;
    let parts = if fits { [bigger, link, code, account] } else { [bigger, code, account, link] };
    for part in parts {
        let rest = Rect { y, height: body.bottom().saturating_sub(y), ..body };
        if part.len() <= usize::from(rest.height) {
            y = put_lines(buf, rest, &part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shown(buf: &Buffer) -> String {
        let a = buf.area;
        (a.top()..a.bottom())
            .map(|y| (a.left()..a.right()).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn a_waiting_phone_shows_its_account_the_code_and_the_keys() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 20));
        let request = json!({"requestId": "a", "deviceName": "Pixel", "email": "k@example.com", "code": "123456",
                             "canJoin": true, "phoneOnly": true, "removes": ["Oldphone"]});
        let area = buf.area;
        ask(&mut buf, area, &request);
        let text = shown(&buf);
        for part in ["Pixel", "k@example.com", "123\u{a0}456", "Oldphone", "w Wi-Fi/Tailscale only"] {
            assert!(text.contains(part), "{part} in\n{text}");
        }
    }

    #[test]
    fn a_signed_out_phone_is_only_let_in_or_turned_away() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 20));
        let request =
            json!({"requestId": "a", "deviceName": "Pixel", "code": "123456", "canJoin": false, "phoneOnly": true});
        let area = buf.area;
        ask(&mut buf, area, &request);
        let text = shown(&buf);
        assert!(text.contains("y let in · n don't allow"), "{text}");
        assert!(!text.contains("account"), "{text}");
    }

    #[test]
    fn a_computer_in_no_account_says_so_under_the_code() {
        let note = tr(
            "Not in an account: phones connect only over Wi-Fi or Tailscale until a signed-in phone adds it to its account.",
        );
        // Its start, which fits on the first line in any language.
        let first: String = note.chars().take(6).collect();
        for (outside, says) in [(true, true), (false, false)] {
            let mut buf = Buffer::empty(Rect::new(0, 0, 100, 60));
            let area = buf.area;
            qr(&mut buf, area, "codync://pair?id=x&code=y", None, outside);
            assert_eq!(shown(&buf).contains(&first), says);
        }
    }

    #[test]
    fn the_whole_link_and_the_short_code_show() {
        let url = format!("codync://pair?v=4&id={}&code=end", "x".repeat(120));
        for height in [60, 12] {
            let mut buf = Buffer::empty(Rect::new(0, 0, 100, height));
            let area = buf.area;
            qr(&mut buf, area, &url, Some("QRTX-4821"), false);
            let text = shown(&buf);
            assert!(text.contains("code=end") && !text.contains('…'), "the link isn't cut short\n{text}");
            assert!(text.contains("QRTX-4821"), "{text}");
        }
    }
}
