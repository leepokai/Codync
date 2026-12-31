//! The browser this computer's bots can get, as the host's `browser` says it: whether there is one for it, how its
//! download goes, and where a bot's is while it is open. The apps' live picture of it isn't here: a terminal can't
//! draw it.
use super::buffer::{put, rput};
use super::style::theme;
use super::work::mark;
use crate::tui::app::Bot;
use crate::tui::l10n::{fill, keys, tr};
use crate::tui::md::truncate;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::Value;

/// A bot's browser can be turned on here. An older host has none (null).
pub(in crate::tui) fn supported(browser: &Value) -> bool {
    browser["supported"] == true
}

pub(in crate::tui) fn reminds(prefs: &Value, bot: &str) -> bool {
    !prefs["mutedBots"].as_array().is_some_and(|ids| ids.iter().any(|id| id == bot))
}

/// Its download failed, and can be tried again.
pub(in crate::tui) fn failed(browser: &Value) -> bool {
    browser["setup"]["state"] == "failed"
}

/// The tabs chat `id` has open in its bot's browser, while it does.
pub(in crate::tui) fn open<'a>(browser: &'a Value, id: &str) -> Option<&'a Value> {
    browser["open"].as_array()?.iter().find(|open| open["botId"] == id)
}

/// The site an open one is on, and whether the user has it or is asked for.
pub(in crate::tui) fn place(open: &Value) -> String {
    let site = open["site"].as_str().map_or_else(|| tr("Blank page").into_owned(), str::to_owned);
    if open["control"] == "user" {
        format!("{site} · {}", tr("Taken over"))
    } else if open["asks"] == true {
        format!("{site} · {}", tr("Needs you"))
    } else {
        site
    }
}

/// Draws where `bot`'s browser is on the line over `bottom`, while its chat has it open; where that line starts.
pub(super) fn browser_band(buf: &mut Buffer, r: Rect, browser: &Value, bot: &Bot, bottom: u16, typing: bool) -> u16 {
    let Some(open) = open(browser, &bot.id) else { return bottom };
    let y = bottom.saturating_sub(1);
    let hint_x = rput(
        buf,
        r.x + 3,
        r.right() - 1,
        y,
        &keys(if typing { "esc · O computer" } else { "O computer" }),
        theme().dim,
    );
    let (glyph, style) = mark(open["asks"] == true && open["control"] == "bot");
    put(buf, r.x + 1, y, 1, glyph, style);
    let room = hint_x.saturating_sub(r.x + 5);
    let text = truncate(&format!("{} · {}", tr("Browser"), place(open)), usize::from(room));
    put(buf, r.x + 3, y, room, &text, theme().secondary);
    y
}

/// How it is while a bot's is on, translated; none once it is ready.
pub(in crate::tui) fn state(browser: &Value) -> Option<String> {
    let setup = &browser["setup"];
    match setup["state"].as_str()? {
        "downloading" => {
            let percent = setup["percent"].as_u64().unwrap_or_default().to_string();
            Some(fill(&tr("Downloading the browser: {percent}%"), &[("percent", &percent)]))
        }
        "failed" => Some(tr(setup["text"].as_str().unwrap_or("The browser didn't start.")).into_owned()),
        _ => None,
    }
}

/// What the switch gives, or why it can't be turned on, translated.
pub(in crate::tui) fn note(browser: &Value) -> String {
    if !supported(browser) {
        return tr("There's no browser for this kind of computer.").into_owned();
    }
    let gives = tr("A browser of its own for this bot, with its own sign-ins. Yours is never touched.");
    if browser["setup"]["state"] == "missing" {
        return format!("{gives} {}", tr("The first time, this computer downloads it (about 230 MB)."));
    }
    gives.into_owned()
}

pub(in crate::tui) fn conversation(app: &crate::tui::app::App, id: &str) -> String {
    app.bots
        .get(id)
        .map(|b| b.name.clone())
        .or_else(|| {
            app.bots.values().find_map(|b| {
                let task = b.work.iter().find(|w| w.thread.as_deref() == Some(id))?;
                Some(format!("{} · {}", b.name, task.title))
            })
        })
        .unwrap_or_else(|| tr("Thread").into_owned())
}

/// The terminal follows the connected host. A row never requests a frame.
pub(super) fn sessions(
    buf: &mut Buffer,
    area: Rect,
    app: &crate::tui::app::App,
    row: usize,
    details: Option<&(String, Value)>,
) {
    use super::buffer::{centered, frame_box, window};
    let t = theme();
    let mut title = format!("{} · {}", tr("Browser"), app.host);
    if app.online && supported(&app.browser) {
        let status = state(&app.browser).unwrap_or_else(|| {
            tr(if app.browser["setup"]["state"] == "missing" { "Not installed" } else { "Ready" }).into_owned()
        });
        title.push_str(" · ");
        title.push_str(&status);
    }
    let inner = frame_box(buf, centered(area, 80, 22), t.text, t.panel, Some((&title, t.text)));
    if inner.height < 3 || inner.width == 0 {
        return;
    }
    let note = if app.online && failed(&app.browser) {
        Some((format!("t {}", tr("Try again")).into(), t.dim))
    } else {
        Some((tr("Watch on a phone or desktop"), t.dim))
    };
    let inner = super::foot::keys_foot(buf, inner, note, "↵ open · x close tab · c close the browser · esc close");
    if inner.height == 0 {
        return;
    }
    let rows = app.browser["open"].as_array();
    let empty = if !app.online {
        tr("Offline")
    } else if !supported(&app.browser) || rows.is_none() {
        tr("Unavailable")
    } else {
        tr("No open browsers")
    };
    let Some(rows) = rows.filter(|rows| app.online && !rows.is_empty()) else {
        put(buf, inner.x, inner.y, inner.width, &empty, t.dim);
        return;
    };
    let row = row.min(rows.len() - 1);
    let mut y = inner.y;
    let height = usize::from(inner.height);
    let detail = details.filter(|(id, _)| rows[row]["botId"] == *id);
    let count = if detail.is_some() { 1 } else { height };
    for (i, session) in rows.iter().enumerate().skip(window(row, count)).take(count) {
        let id = session["botId"].as_str().unwrap_or_default();
        let name = conversation(app, id);
        put(
            buf,
            inner.x,
            y,
            inner.width,
            &format!("{name} · {}", place(session)),
            if i == row { t.sel } else { t.text },
        );
        y += 1;
    }
    if let Some((_, data)) = detail.filter(|_| height > 1) {
        let note = if data.is_null() {
            tr("Loading").into_owned()
        } else if data["open"] != true {
            tr("Unavailable").into_owned()
        } else {
            format!("{} · {}s", tr("Idle"), data["inactiveSeconds"])
        };
        put(buf, inner.x, y, inner.width, &note, t.dim);
        for (i, tab) in data["tabs"].as_array().into_iter().flatten().take(height.saturating_sub(2)).enumerate() {
            y += 1;
            let site = tab["site"].as_str().map_or_else(|| tr("Blank page"), Into::into);
            put(buf, inner.x, y, inner.width, &format!("{} {site}", i + 1), t.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::screen;
    use serde_json::json;

    #[test]
    fn the_band_says_where_the_browser_is_only_in_the_chat_that_has_it_open() {
        let bot = |id: &str| Bot::parse(&json!({"id": id, "name": "B"})).expect("a bot");
        let open = json!({"botId": "b", "site": null, "control": "bot", "asks": true});
        let browser = json!({"supported": true, "open": [open]});
        let area = Rect::new(0, 0, 60, 3);
        let mut top = 0;
        let rows = screen(area, |buf| top = browser_band(buf, area, &browser, &bot("b"), 3, false));
        assert_eq!(top, 2);
        assert!(rows[2].starts_with(" ◆ Browser · Blank page · Needs you"), "{rows:?}");
        screen(area, |buf| assert_eq!(browser_band(buf, area, &browser, &bot("a"), 3, false), 3));
    }
}
