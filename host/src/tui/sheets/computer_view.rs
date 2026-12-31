//! A bot's Computer page: the computer's name and connection, Use the computer and what the computer can do for bots and
//! for people viewing it, and why not (shown only when it reports a screen), who uses it now, then Other computers
//! (`other_computers_view`).

use super::other_computers_view::{self, Shown};
use super::{
    App, Buffer, Rect, centered, failed, frame_box, keys_foot, name_of, page_tabs, put, row, rput, theme, window,
};
use crate::tui::l10n::{fill, tr};
use crate::tui::manage::{ComputerLine, ComputerPage, Page};
use crate::tui::view::{browser, computer_access};
use ratatui::style::Style;

pub fn draw(buf: &mut Buffer, area: Rect, app: &App, page: &ComputerPage) {
    let t = theme();
    let r = centered(area, 90, 32);
    let title = name_of(app, &page.bot);
    let inner = frame_box(buf, r, t.text, t.panel, Some((&title, t.text)));
    let inner = page_tabs(buf, inner, Page::Computer);
    let inner = keys_foot(buf, inner, failed(page.error.as_deref()), &keys(app, page));
    let mut rows = own_rows(app, &page.bot);
    rows.extend(other_computers_view::rows(app, page));
    let rows: Vec<Shown> = rows.into_iter().flat_map(|row| row.whole(inner.width)).collect();
    let lines = page.lines();
    let picked = rows.iter().position(|r| r.line.is_some_and(|l| lines.get(page.cursor) == Some(&l))).unwrap_or(0);
    let h = usize::from(inner.height);
    for (y, shown) in (inner.y..).zip(rows.iter().skip(window(picked, h)).take(h)) {
        let base = if shown.line.is_some() {
            row(buf, inner, y, shown.line == lines.get(page.cursor).copied())
        } else {
            t.panel
        };
        let right = if shown.right.is_empty() {
            inner.right()
        } else {
            rput(buf, inner.x + 14, inner.right(), y, &shown.right, shown.right_style.patch(base))
        };
        let room = if shown.right.is_empty() { inner.width } else { right.saturating_sub(inner.x + 2) };
        put(buf, inner.x, y, room, &shown.left, shown.style.patch(base));
    }
    if let Some(add) = &page.add {
        other_computers_view::add_folder(buf, area, app, add, app.cloud_warning(page).as_deref());
    }
}

/// The bot's own computer: its name and connection, Use the computer when it has a screen, then the bot's browser.
fn own_rows(app: &App, bot: &str) -> Vec<Shown> {
    let t = theme();
    let host = if app.host.is_empty() { "codync" } else { &app.host };
    let (state, style) = if !app.online {
        ("Offline", t.amber)
    } else if app.mismatch.is_some() {
        ("Needs update", t.red)
    } else {
        ("Connected", t.secondary)
    };
    let mut rows = vec![Shown::line(ComputerLine::Own, host.to_owned(), t.bold).right(tr(state).into_owned(), style)];
    if !app.screen.is_null() {
        screen_rows(app, bot, &mut rows);
    }
    if !app.browser.is_null() {
        let on = app.bots.get(bot).is_some_and(|b| b.browser);
        let (mark, mark_style) = switch(on);
        rows.push(Shown::text(format!("  {}", tr("Browser")), t.text).right(mark, mark_style));
        if on && app.browser["preferences"].is_object() {
            let prefs = &app.browser["preferences"];
            let (mark, style) = switch(browser::reminds(prefs, bot));
            rows.push(Shown::text(format!("    r {}", tr("Sign-in reminders")), t.text).right(mark, style));
            let (mark, style) = switch(prefs["idleMinutes"] == 30);
            rows.push(Shown::text(format!("    i {}", tr("Keep idle tabs for 30 minutes")), t.text).right(mark, style));
        }
        if let Some(state) = browser::state(&app.browser).filter(|_| on) {
            let style = if browser::failed(&app.browser) { t.red } else { t.secondary };
            rows.push(Shown::text(format!("    {state}"), style));
        } else if let Some(open) = browser::open(&app.browser, bot) {
            rows.push(Shown::text(format!("    {}", browser::place(open)), t.secondary));
            let unseen = tr("A terminal can't show the page. Open it in the Codync app.");
            rows.push(Shown::text(format!("    {unseen}"), t.secondary));
        }
    }
    rows
}

fn switch(on: bool) -> (String, Style) {
    let t = theme();
    if on { (format!("◉ {}", tr("On")), t.text) } else { (format!("○ {}", tr("Off")), t.secondary) }
}

/// Use the computer, what the computer can do for bots and who uses its screen now.
fn screen_rows(app: &App, bot: &str, rows: &mut Vec<Shown>) {
    let t = theme();
    let (mark, mark_style) = switch(app.bots.get(bot).is_some_and(|b| b.computer));
    rows.push(Shown::text(format!("  {}", tr("Use the computer")), t.text).right(mark, mark_style));
    for (feature, title) in [("computerUse", "Computer use"), ("remoteScreen", "Remote screen")] {
        let Some(line) = computer_access::line(&app.screen, feature) else { continue };
        rows.push(Shown::text(format!("  {}", tr(title)), t.text).right(line.value, t.secondary));
        if let Some(why) = line.why {
            rows.push(Shown::text(format!("    {why}"), t.secondary));
        }
    }
    if let Some(holder) = holder(app) {
        rows.push(Shown::text(
            format!("  {}", fill(&tr("{name} is using the computer"), &[("name", &holder)])),
            t.amber,
        ));
    }
}

/// Use the computer can be switched: a computer that can't do it at all only lets it be turned off.
fn switchable(app: &App, bot: &str) -> bool {
    app.bots.get(bot).is_some_and(|b| b.computer) || !computer_access::impossible(&app.screen)
}

/// Who holds this computer's screen now: a bot here by its name, another computer's by the name the host gives it.
fn holder(app: &App) -> Option<String> {
    let bot = app.screen["agentBot"].as_str()?;
    let name = app.bots.get(bot).map(|b| b.name.clone());
    name.or_else(|| app.screen["agentName"].as_str().map(str::to_owned)).or_else(|| Some(bot.to_owned()))
}

/// The keys the picked line takes.
fn keys(app: &App, page: &ComputerPage) -> String {
    if page.add.is_some() {
        return String::new();
    }
    let keys = match page.line() {
        ComputerLine::Own if app.screen.is_null() => "j/k move",
        ComputerLine::Own if switchable(app, &page.bot) => "space use the computer · j/k move",
        ComputerLine::Own => "j/k move",
        ComputerLine::Computer(_) => "space on/off · f files · s shell · b sandbox · u use the computer · a add folder",
        ComputerLine::Folder(..) => "x remove folder · a add folder · j/k move",
        ComputerLine::Job(..) => "x stop · j/k move",
    };
    let on = app.bots.get(&page.bot).is_some_and(|b| b.browser);
    let browser = match page.line() {
        ComputerLine::Own if on && browser::failed(&app.browser) => {
            "b browser · t try again · d delete browser data · "
        }
        ComputerLine::Own if browser::open(&app.browser, &page.bot).is_some() => "b browser · c close the browser · ",
        ComputerLine::Own if on && !app.browser.is_null() => "b browser · d delete browser data · ",
        ComputerLine::Own if browser::supported(&app.browser) => "b browser · ",
        _ => "",
    };
    let network = if page.others.as_ref().is_some_and(|o| !o.in_network) { " · n network" } else { "" };
    format!("{browser}{keys}{network} · esc close")
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::tui::app::{Bot, test_app};
    use serde_json::json;

    pub(in crate::tui::sheets) fn shown(app: &App, page: &ComputerPage) -> String {
        let area = Rect::new(0, 0, 100, 34);
        let mut buf = Buffer::empty(area);
        draw(&mut buf, area, app, page);
        buf.content().iter().map(ratatui::buffer::Cell::symbol).collect()
    }

    #[tokio::test]
    async fn the_browser_shows_its_download_and_why_it_failed_only_while_on() {
        let mut app = test_app();
        let page = ComputerPage::new("b".into());
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B"})).expect("a bot"));
        assert!(!shown(&app, &page).contains("Browser"), "an older host");
        let failed = json!({"state": "failed", "reason": "diskFull", "text": "This computer's disk is full."});
        app.browser = json!({"supported": true, "setup": failed});
        let off = shown(&app, &page);
        assert!(off.contains("Browser") && !off.contains("disk is full") && !off.contains("t try again"), "{off}");
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B", "browser": true})).expect("a bot"));
        let on = shown(&app, &page);
        assert!(on.contains("disk is full") && on.contains("t try again"), "{on}");
        app.browser = json!({"supported": true, "setup": {"state": "downloading", "percent": 43}});
        assert!(shown(&app, &page).contains("Downloading the browser: 43%"));
        let mut open = json!({"botId": "b", "site": "shop.test", "control": "bot", "asks": true});
        app.browser = json!({"supported": true, "setup": {"state": "ready"}, "open": [open]});
        let asks = shown(&app, &page);
        assert!(asks.contains("shop.test · Needs you") && !asks.contains("h hand back"), "{asks}");
        assert!(asks.contains("A terminal can't show the page. Open it in the Codync app."), "{asks}");
        open["control"] = "user".into();
        app.browser["open"] = json!([open]);
        let yours = shown(&app, &page);
        assert!(yours.contains("shop.test · Taken over") && !yours.contains("h hand back"), "{yours}");
    }

    #[tokio::test]
    async fn shows_the_computer_and_offers_its_use_only_with_a_screen() {
        let mut app = test_app();
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B", "computer": true})).expect("a bot"));
        (app.host, app.online) = ("studio".into(), true);
        let page = ComputerPage::new("b".into());
        let text = shown(&app, &page);
        assert!(text.contains("studio") && text.contains("Connected"), "{text}");
        assert!(!text.contains("Use the computer"), "no screen reported: {text}");

        app.screen = json!({"platform": "linux", "enabled": true, "capabilities": [
            {"feature": "computerUse", "level": "partial", "reason": "asksAfterRestart"},
            {"feature": "remoteScreen", "level": "full"},
        ]});
        let text = shown(&app, &page);
        assert!(text.contains("Use the computer") && text.contains("◉ On"), "{text}");
        assert!(text.contains("Partial") && text.contains("Asks for approval again after each restart"), "{text}");
        assert!(text.contains("Remote screen") && text.contains("Ready"), "{text}");

        app.online = false;
        assert!(shown(&app, &page).contains("Offline"));
    }

    #[tokio::test]
    async fn another_computers_bot_using_the_screen_is_named_as_its_host_says() {
        let mut app = test_app();
        app.bots.insert("b".into(), Bot::parse(&json!({"id": "b", "name": "B"})).expect("a bot"));
        app.screen =
            json!({"platform": "linux", "computerUse": true, "agentBot": "lead@laptop", "agentName": "lead on laptop"});
        let page = ComputerPage::new("b".into());
        assert!(shown(&app, &page).contains("lead on laptop is using the computer"));
        app.screen["agentBot"] = "b".into();
        assert!(shown(&app, &page).contains("B is using the computer"), "a bot here, by its own name");
    }
}
