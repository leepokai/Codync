//! The Extensions sheet: three tabs, a search field, and the open tab's list.

use super::{
    App, Buffer, Rect, centered, failed, frame_box, keys_foot, put, put_text, row, rput, s, tabs, theme, u, w, window,
};
use crate::tui::app::setups::{setup_live, setup_status};
use crate::tui::l10n::tr;
use crate::tui::manage::{Market, Row, TABS, Tab};
use crate::tui::view::field_line;

pub fn draw(buf: &mut Buffer, area: Rect, app: &App, m: &Market) {
    let t = theme();
    let r = centered(area, 96, 30);
    let title = format!("{} · {}", tr("Extensions"), app.host);
    let inner = frame_box(buf, r, t.text, t.panel, Some((&title, t.text)));
    let labels = TABS.map(|(tab, label)| {
        (format!(" {} ", tr(label)), if tab == m.tab { t.btn_primary } else { t.secondary.patch(t.btn) })
    });
    let at = TABS.iter().position(|(tab, _)| *tab == m.tab).unwrap_or(0);
    let (_, x) = tabs(buf, inner, &labels, at);
    let placeholder = match m.tab {
        Tab::Connectors => tr("search the MCP registry"),
        _ => tr("filter"),
    };
    // The search stands beside the tabs, or on the line under them where they leave it no room.
    let beside = Rect::new(x + 2, inner.y, inner.right().saturating_sub(x + 2), 1);
    let search = if usize::from(beside.width) >= (w(&placeholder) + 3).max(20) {
        beside
    } else {
        Rect::new(inner.x, inner.y + 1, inner.width, 1)
    };
    field_line(buf, search, search.y, &m.query, &placeholder, true);
    let source = match m.tab {
        Tab::Agents => tr("Agents come from the ACP registry and install on {name}."),
        Tab::Connectors => tr("Connectors come from the official MCP Registry and install on {name}."),
        Tab::Skills => tr("Skills come from Anthropic and install on {name}."),
    };
    let source = source.replace("{name}", &app.host);
    let rows = app.market_rows(m);
    let keys = match m.tab {
        Tab::Agents => tr("tab switch · ↵ install / sign in · ^r refresh · esc close"),
        Tab::Connectors if app.has_connector_page() => {
            tr("tab switch · ↵ open / add · ^e reconnect · ^x remove · ^r refresh · esc")
        }
        Tab::Connectors => tr("tab switch · ↵ add / sign in · ^x remove · ^r refresh · esc"),
        Tab::Skills => tr("tab switch · ↵ details · ^x remove · esc close"),
    };
    let loading = m.loading && m.tab == Tab::Connectors && !rows.is_empty();
    let note = failed(m.error.as_deref().or(loading.then_some("Loading the registry…")));
    // The picked row's words, over the keys where its row cuts them.
    let picked = || {
        let (_, name, detail, right) = words(app, rows.get(m.cursor)?);
        let whole = [name, detail.replace('\n', " "), right].into_iter().filter(|words| !words.is_empty());
        let whole = whole.collect::<Vec<_>>().join(" · ");
        (w(&whole) + 4 > usize::from(inner.width)).then(|| (whole.into(), t.secondary))
    };
    let body = keys_foot(buf, inner, note.or_else(picked), &keys);
    // Tabs, where these come from (with room for a list under it), then the list.
    let mut y = search.y + 1;
    if body.height >= 12 {
        y = put_text(buf, Rect::new(inner.x, y, inner.width, body.height / 2), &source, t.dim.patch(t.panel));
    }
    if App::market_stale(m) {
        put(buf, inner.x, y, inner.width, &tr("↵ searches the registry"), t.secondary.patch(t.panel));
        y += 1;
    }
    let list_h = usize::from(body.bottom().saturating_sub(y));
    for (i, item) in rows.iter().enumerate().skip(window(m.cursor, list_h)).take(list_h) {
        let base = row(buf, inner, y, i == m.cursor);
        let (mark, name, detail, right) = words(app, item);
        let mark_style = match mark {
            "✓" => t.green,
            "!" if matches!(item, Row::Installed(_)) => t.red,
            _ => t.dim,
        };
        put(buf, inner.x, y, 2, mark, mark_style.patch(base));
        // How it stands is whole here, or only over the keys.
        let right = if w(&right) + 14 <= usize::from(inner.width) { right.as_str() } else { "" };
        let end = rput(buf, inner.x + 14, inner.right(), y, right, t.dim.patch(base)).saturating_sub(2);
        let nx = put(buf, inner.x + 2, y, end.saturating_sub(inner.x + 2).min(26), &name, t.bold.patch(base)) + 2;
        let room = usize::from(end.saturating_sub(nx));
        // Room for a word at least, and for all of the app's own words: a letter and "…" say nothing.
        let own = matches!(item, Row::Node | Row::Custom) || mark == "!";
        if room >= if own { w(&detail) } else { 8 } {
            put(buf, nx, y, u(room), &detail.replace('\n', " "), t.secondary.patch(base));
        }
        y += 1;
    }
    if rows.is_empty() {
        let msg = if m.loading { tr("Loading…") } else { tr("Nothing matches") };
        put(buf, inner.x, y, inner.width, &msg, t.dim.patch(t.panel));
    }
}

/// A row's mark, its name, what it is and, on the right, how it stands.
fn words(app: &App, item: &Row) -> (&'static str, String, String, String) {
    match item {
        Row::Node => (
            "+",
            tr("Add Node.js").into_owned(),
            tr("Some agents need it to run. Codync adds a copy just for them.").into_owned(),
            String::new(),
        ),
        Row::Agent(b) => {
            let install = app.setup_of(s(b, "id"), "install");
            // A failed run says so until the agent is there after all; a finished one says nothing more.
            let setup = setup_status(install).filter(|_| setup_live(install) || b["installed"] != true);
            let status = match (b["installed"] == true, b["signedIn"].as_bool()) {
                _ if let Some(status) = setup => status,
                (false, _) if b["curated"] == true => "not installed",
                _ if b["node"] == "missing" => "needs Node.js",
                (_, Some(true)) => "signed in",
                (true, Some(false)) => "not signed in",
                (true, None) => "installed",
                (false, _) => "sets up on first use",
            };
            let status = tr(status);
            let mark = if install.is_some_and(|i| i["state"] == "needsInput") {
                "!"
            } else if setup_live(install) {
                "…"
            } else if b["signedIn"] == true || b["installed"] == true {
                "✓"
            } else {
                "↓"
            };
            (mark, s(b, "name").into(), s(b, "description").into(), status.into_owned())
        }
        // An older host's connectors keep their ↵ sign-in: it has no page to open.
        Row::Installed(c) if !app.has_connector_page() => {
            let right = match s(c, "auth") {
                "signedOut" => tr("↵ sign in"),
                _ if c["canSignIn"] == true => tr("↵ sign in instead of the token"),
                _ if c["kind"] == "composio" => std::borrow::Cow::Borrowed("Composio"),
                _ => tr("installed"),
            };
            let detail = c["command"].as_str().or(c["url"].as_str()).unwrap_or(s(c, "description"));
            ("✓", s(c, "name").into(), detail.into(), right.into_owned())
        }
        Row::Installed(c) => {
            let detail = c["command"].as_str().or(c["url"].as_str()).unwrap_or(s(c, "description"));
            if c["needsReconnect"] == true {
                let right = format!("^e {}", tr("Reconnect"));
                ("!", s(c, "name").into(), tr("Reconnect so bots can use it").into_owned(), right)
            } else {
                let right = if c["canSignIn"] == true {
                    format!("^e {}", tr("Sign in"))
                } else if c["kind"] == "composio" {
                    "Composio".to_owned()
                } else {
                    tr("installed").into_owned()
                };
                ("✓", s(c, "name").into(), detail.into(), right)
            }
        }
        Row::Custom => {
            ("+", tr("Custom connector").into_owned(), tr("Paste any MCP server's config").into_owned(), String::new())
        }
        Row::Registry(c) => ("↓", s(c, "title").into(), s(c, "description").into(), String::new()),
        Row::OwnSkill(v) => ("✓", s(v, "name").into(), s(v, "description").into(), tr("installed").into_owned()),
        Row::Skill(v) => ("↓", s(v, "name").into(), s(v, "description").into(), String::new()),
    }
}
