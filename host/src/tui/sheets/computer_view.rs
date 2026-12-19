//! A bot's Computer page: the computer's name and connection, then Use the computer and what the
//! computer can do for bots and for people viewing it, and why not (shown only when it reports a screen).

use super::{App, Buffer, Rect, centered, footer, frame_box, name_of, page_tabs, put, rput, theme};
use crate::tui::l10n::tr;
use crate::tui::manage::Page;
use crate::tui::md::truncate;
use crate::tui::view::computer_access;

pub fn draw(buf: &mut Buffer, area: Rect, app: &App, bot: &str) {
    let t = theme();
    let r = centered(area, 90, 28);
    let title = name_of(app, bot);
    let inner = frame_box(buf, r, t.text, t.panel, Some((&title, t.text)));
    let inner = page_tabs(buf, inner, Page::Computer);
    let host = if app.host.is_empty() { "codync" } else { &app.host };
    put(buf, inner.x, inner.y, inner.width, host, t.bold.patch(t.panel));
    let (state, style) = if !app.online {
        ("Offline", t.amber)
    } else if app.mismatch.is_some() {
        ("Needs update", t.red)
    } else {
        ("Connected", t.secondary)
    };
    rput(buf, inner.right(), inner.y, &tr(state), style.patch(t.panel));
    if !app.screen.is_null() {
        let y = inner.y + 2;
        let on = app.bots.get(bot).is_some_and(|b| b.computer);
        put(buf, inner.x, y, inner.width, &tr("Use the computer"), t.text.patch(t.panel));
        let hint = if on || !computer_access::impossible(&app.screen) { "  u switches" } else { "" };
        let x = rput(buf, inner.right(), y, hint, t.dim.patch(t.panel));
        rput(buf, x, y, if on { "◉ On" } else { "○ Off" }, if on { t.text } else { t.secondary }.patch(t.panel));
        let mut y = y + 2;
        for (feature, title) in [("computerUse", "Computer use"), ("remoteScreen", "Remote screen")] {
            let Some(line) = computer_access::line(&app.screen, feature) else { continue };
            put(buf, inner.x, y, inner.width, &tr(title), t.text.patch(t.panel));
            rput(buf, inner.right(), y, &line.value, t.secondary.patch(t.panel));
            y += 1;
            if let Some(why) = line.why {
                let why = truncate(&why, usize::from(inner.width));
                put(buf, inner.x, y, inner.width, &why, t.secondary.patch(t.panel));
                y += 1;
            }
        }
    }
    footer(buf, inner, None, "esc close");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{Bot, test_app};
    use serde_json::json;

    fn shown(app: &App) -> String {
        let area = Rect::new(0, 0, 100, 30);
        let mut buf = Buffer::empty(area);
        draw(&mut buf, area, app, "b");
        buf.content().iter().map(ratatui::buffer::Cell::symbol).collect()
    }

    #[tokio::test]
    async fn shows_the_computer_and_offers_its_use_only_with_a_screen() {
        let mut app = test_app();
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B", "computer": true})).expect("a bot"));
        (app.host, app.online) = ("studio".into(), true);
        let text = shown(&app);
        assert!(text.contains("studio") && text.contains("Connected"), "{text}");
        assert!(!text.contains("Use the computer"), "no screen reported: {text}");

        app.screen = json!({"platform": "linux", "enabled": true, "capabilities": [
            {"feature": "computerUse", "level": "partial", "reason": "asksAfterRestart"},
            {"feature": "remoteScreen", "level": "full"},
        ]});
        let text = shown(&app);
        assert!(text.contains("Use the computer") && text.contains("◉ On"), "{text}");
        assert!(text.contains("Partial") && text.contains("Asks for approval again after each restart"), "{text}");
        assert!(text.contains("Remote screen") && text.contains("Ready"), "{text}");

        app.online = false;
        assert!(shown(&app).contains("Offline"));
    }
}
