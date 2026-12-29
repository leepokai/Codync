//! The chat pane: header, transcript viewport and composer.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::super::app::{App, Bot, Click, Editor, Entry, Mark, SlashAction, Status, match_ranges};
use super::super::l10n::{self, tr};
use super::super::md::{truncate, width as w};
use super::avatar::avatar;
use super::buffer::{fill, hline, put, put_line, put_text, restyle, rput, text_lines, u};
use super::conversation::{held_word, title};
use super::foot::key_lines;
use super::queue::queue_band;
use super::set_cursor;
use super::style::{rgb, spin, theme};
use super::time::elapsed;
use super::transcript::{Built, build_chat};

pub(super) fn chat(buf: &mut Buffer, r: Rect, app: &mut App, narrow: bool) {
    let t = theme();
    app.hits.chat = r;
    let Some(b) = app.bot().cloned() else {
        let msg = match &app.error {
            Some(e) if app.bots.is_empty() => tr(e),
            _ if app.bots.is_empty() && !app.online => tr("Connecting…"),
            _ if app.bots.is_empty() => l10n::keys("n create your first bot").into(),
            _ => tr("Choose a bot"),
        };
        let at = Rect::new(r.x + 2, r.y + 1, r.width.saturating_sub(3), r.height.saturating_sub(1));
        put_text(buf, at, &msg, t.dim);
        return;
    };
    // Header.
    let mut x = r.x + 1;
    if narrow {
        fill(buf, Rect::new(r.x, r.y, r.width, 1), t.panel);
        x = put(buf, x, r.y, 2, "‹", t.bold) + 1;
    }
    put_line(buf, x, r.y, 2, &avatar(app, &b));
    let (status, ss) = match b.mark() {
        Mark::Need => (format!("◆ {}", tr("Needs you")), t.amber),
        Mark::Work => (format!("{} {} {}", spin(app), tr("Working"), elapsed(b.started_at)), t.secondary),
        Mark::Error => (format!("× {}", tr("Error")), t.red),
        _ => (String::new(), t.dim),
    };
    let mut sx = rput(buf, x + 4, r.right() - 1, r.y, &status, ss.add_modifier(Modifier::BOLD));
    // What a conversation is held to; no other chat has a level.
    let held = b.level.as_deref().and_then(held_word);
    // It is named by its two sides already: only that level follows, so they get the rest.
    let held_label = held.map(|level| format!(" {} ", tr(level)));
    let held_width = held_label.as_deref().map_or(0, |label| u(w(label)) + 2);
    let name_room = if b.conversation {
        sx.saturating_sub(x + 5 + held_width)
    } else {
        (r.width / 3).min(sx.saturating_sub(x + 4))
    };
    x = put(buf, x + 3, r.y, name_room, &title(&b, usize::from(name_room)), t.bold) + 2;
    // A server's name gets what the bot's leaves of the header (a conversation, which takes all of it, has no servers).
    sx = super::dev_servers::in_header(buf, r, x, sx, app, &b);
    let room = sx.saturating_sub(x + 2);
    if b.conversation {
        if let Some(label) = held_label.filter(|label| w(label) <= usize::from(room)) {
            put(buf, x, r.y, room, &label, t.chip());
        }
    } else if b.group {
        let names: Vec<String> = b.members.iter().map(|m| app.author_name(Some(m))).collect();
        put(buf, x, r.y, room, &format!("{} · {}", tr("Group chat"), names.join(", ")), t.secondary);
    } else if !narrow {
        let (agent_id, profile) = b
            .agent_step
            .as_deref()
            .map_or((b.backend.as_str(), b.login_profile.as_deref()), |agent| (agent, b.step_login_profile.as_deref()));
        let mode = b.running_mode.as_deref().or(b.mode.as_deref());
        let mode = app.turn_mode_shown(Some(&b.id), agent_id, profile, mode, b.mode_waits.as_ref());
        let fast = match (b.fast_mode, b.fast_refusal().is_some()) {
            (true, true) => format!(" · ⚡ {}", tr("Provider refused")),
            (true, false) => format!(" · ⚡ {}", tr("Fast")),
            _ => String::new(),
        };
        // On a fallback, the agent it runs on and why ("↪ Using Codex: Claude Code reached its usage limit, resets 15:00").
        let agent = super::fallbacks::chat_step_title(app, &b).unwrap_or_else(|| app.agent_name(&b.backend));
        let cwd = truncate(&b.folder(&app.home), usize::from(room).saturating_sub(w(&agent) + w(&mode) + w(&fast) + 6));
        put(buf, x, r.y, room, &format!("{agent} · {cwd} · {mode}{fast}"), t.secondary);
    } else if let Some(title) = super::fallbacks::chat_step_title(app, &b) {
        put(buf, x, r.y, room, &title, t.secondary);
    }
    let mut top = r.y + 1;
    if !narrow {
        hline(buf, r.x, top, r.width, t.line);
        top += 1;
    }
    if top + 6 < r.bottom()
        && let Some(site) = super::browser::site(&app.browser, &b.id)
    {
        put(buf, r.x + 1, top, r.width.saturating_sub(2), &site, t.secondary);
        top += 1;
    }
    if !app.online {
        let bar = Rect::new(r.x, top, r.width, 1);
        let s = if t.color { Style::default().fg(t.on_color).bg(rgb(0xF0A030)) } else { t.sel };
        fill(buf, bar, s);
        let line = format!("{} {}", spin(app), tr("Reconnecting…"));
        put(buf, r.x + 1, top, r.width - 2, &line, s.add_modifier(Modifier::BOLD));
        top += 1;
    }

    // Composer at the bottom.
    let draft = app.draft();
    let inner = usize::from(r.width.saturating_sub(4)).max(1);
    let (clines, cursor) = composer_lines(&draft, inner);
    let prompt = if draft.text.is_empty() { prompt(app, &b, u(inner)) } else { vec![] };
    let ch = u(clines.len().max(prompt.len()).clamp(1, 8));
    // The message it replies to, then attached files: a row each above the text.
    let quote = app.replying_to().map(Entry::quoted);
    let qh = u16::from(quote.is_some());
    let (files, uploaded) = (app.draft_files(), app.draft_uploaded());
    let fh = u16::from(!files.is_empty() || !uploaded.is_empty());
    let box_top = r.bottom().saturating_sub(ch + qh + fh + 2);
    let typing = app.typing && app.overlays.is_empty();
    let rule = if typing { t.text } else { t.line };
    hline(buf, r.x, box_top, r.width, rule);
    // Held below Allow, what the user types in a conversation is held too; the bot's own chat never is.
    if let Some(level) = held {
        let held = l10n::fill(&tr("You type at {level} here too"), &[("level", &tr(level))]);
        let room = r.width.saturating_sub(4);
        // The key to the private chat where it fits beside that.
        let whole = format!(" {held} · {} ", l10n::keys("p private chat"));
        let shown = if w(&whole) <= usize::from(room) { whole } else { format!(" {held} ") };
        put(buf, r.x + 2, box_top, room, &shown, t.dim);
    }
    hline(buf, r.x, box_top + qh + fh + ch + 1, r.width, rule);
    if let Some(quote) = quote {
        let quote = super::roster::plain(&quote);
        let hint = if typing { String::new() } else { l10n::keys("esc cancel") };
        let end = rput(buf, r.x + 3, r.right() - 1, box_top + 1, &hint, t.dim).saturating_sub(2);
        let room = end.saturating_sub(r.x + 3);
        let quote = truncate(&quote, usize::from(room).saturating_sub(4));
        put(buf, r.x + 3, box_top + 1, room, &format!("↳ “{quote}”"), t.secondary);
    }
    if fh > 0 {
        let hint = if draft.text.is_empty() { l10n::keys("⌫ remove") } else { String::new() };
        let row = box_top + qh + 1;
        let end = rput(buf, r.x + 3, r.right() - 1, row, &hint, t.dim).saturating_sub(2);
        put(buf, r.x + 3, row, end.saturating_sub(r.x + 3), &file_names(files, uploaded), t.secondary);
    }
    let comp_top = box_top + qh + fh;
    put(buf, r.x + 1, comp_top + 1, 1, "›", if typing { t.bold } else { t.dim });
    let comp_rect = Rect::new(r.x, box_top, r.width, ch + qh + fh + 2);
    app.hits.clicks.push((comp_rect, Click::Composer));
    let first = clines.len().saturating_sub(usize::from(ch)).min(cursor.1.saturating_sub(usize::from(ch) - 1));
    // Where the first composer line's text ends, so the chip on its right never covers it.
    let mut used = clines.get(first).map_or(0, |l| w(l));
    if draft.text.is_empty() {
        for (y, line) in (comp_top + 1..).zip(prompt.iter().take(usize::from(ch))) {
            put(buf, r.x + 3, y, u(inner), line, t.dim);
        }
        used = prompt.first().map_or(0, |line| w(line));
    } else {
        // The commands the draft names stand out (the apps' capsules). Its lines hold its characters in order, new
        // lines left out, so each one's place in the draft gives its style.
        let capsule: Vec<bool> = app
            .capsule_pieces(&draft.text, crate::market::Words::User)
            .into_iter()
            .flat_map(|(capsule, s)| s.chars().filter(|c| *c != '\n').map(move |_| capsule))
            .collect();
        let mut at: usize = clines.iter().take(first).map(|l| l.chars().count()).sum();
        for (i, l) in clines.iter().skip(first).take(usize::from(ch)).enumerate() {
            let mut spans: Vec<Span> = Vec::new();
            for (k, c) in l.chars().enumerate() {
                let style = if capsule.get(at + k).copied().unwrap_or(false) { t.chip() } else { t.text };
                match spans.last_mut() {
                    Some(last) if last.style == style => last.content.to_mut().push(c),
                    _ => spans.push(Span::styled(c.to_string(), style)),
                }
            }
            at += l.chars().count();
            put_line(buf, r.x + 3, comp_top + 1 + u(i), r.width.saturating_sub(4), &Line::from(spans));
        }
    }
    // Only a turn in this chat holds a message back; in a group a new one ends the round instead.
    let chip = chip(app, &b, typing, draft.text.is_empty());
    if (draft.text.is_empty() || !typing) && used + w(&chip) + 6 <= usize::from(r.width) {
        rput(buf, r.x + 3 + u(used) + 2, r.right() - 1, comp_top + 1, &chip, t.dim);
    }
    if typing {
        let cy = comp_top + 1 + u(cursor.1.saturating_sub(first));
        set_cursor(Position::new(r.x + 3 + u(cursor.0), cy.min(comp_top + ch)));
    }

    let strip_top = super::work::work_band(buf, r, &b, box_top, typing);
    let strip_top = queue_band(buf, r, app, &b, strip_top, typing);

    // Transcript.
    let body = Rect::new(r.x, top + 1, r.width, strip_top.saturating_sub(top + 1));
    app.chat_height = usize::from(body.height);
    let (width, h) = (usize::from(body.width.saturating_sub(1)), usize::from(body.height));
    let mut built = build_chat(app, &b, width);
    // Only where the reader can scroll: they load at once in a shorter chat, which would move as the line left.
    if built.lines.len() > h && !app.history_complete(&b.id) {
        built.say_older_load(width);
    }
    let total = built.lines.len();
    let max = total.saturating_sub(h);
    // Keep the picked message on screen; one taller than the chat comes on it from its start, then scrolls freely.
    let picked = app.pick.as_ref().and_then(|p| built.messages.iter().find(|m| &m.0 == p)).map(|m| (m.1, m.2));
    let fresh = app.pick != app.pick_drawn;
    if let Some((from, to)) = picked {
        let start = total.saturating_sub(h + app.chat_scroll);
        let tall = to - from > h;
        let from_start = if tall { fresh } else { from < start };
        if from_start {
            app.chat_scroll = total.saturating_sub(h + from);
        } else if !tall && to > start + h {
            app.chat_scroll = total.saturating_sub(to.max(h));
        }
    }
    app.pick_drawn.clone_from(&app.pick);
    let hits = find_hits(app, &built);
    if let Some(f) = app.find.as_mut().filter(|f| f.reveal) {
        f.reveal = false;
        // The shown match to the middle of the chat.
        if let Some(&(line, _, _)) = hits.get(f.active) {
            app.chat_scroll = total.saturating_sub(h + line.saturating_sub(h / 2));
        }
    }
    app.chat_scroll = app.chat_scroll.min(max);
    app.chat_top = total > 0 && app.chat_scroll == max;
    let start = total.saturating_sub(h + app.chat_scroll);
    for (i, l) in built.lines.iter().skip(start).take(h).enumerate() {
        put_line(buf, body.x, body.y + u(i), body.width, l);
    }
    if let Some((from, to)) = picked {
        for li in from.max(start)..to.min(start + h) {
            put(buf, body.x, body.y + u(li - start), 1, "▌", t.amber);
        }
    }
    let active = app.find.as_ref().map_or(0, |f| f.active);
    for (i, &(line, col, width)) in hits.iter().enumerate() {
        if line >= start && line < start + h && col < usize::from(body.width) {
            let width = u(width).min(body.width - u(col));
            let style = if i == active { Modifier::REVERSED } else { Modifier::UNDERLINED | Modifier::BOLD };
            restyle(
                buf,
                Rect::new(body.x + u(col), body.y + u(line - start), width, 1),
                Style::default().add_modifier(style),
            );
        }
    }
    for (li, bx, bw, click) in built.buttons {
        if li >= start && li < start + h {
            let y = body.y + u(li - start);
            app.hits.clicks.push((Rect::new(body.x + bx, y, bw, 1), click));
        }
    }
    if app.chat_scroll > 0 {
        // It floats over the end of the last line in sight.
        let count = app.chat_scroll.to_string();
        let more = format!(" ↓ {} ", l10n::fill(&tr("{count} more lines"), &[("count", &count)]));
        let width = u(w(&more)).min(r.width - 1);
        let chip = Rect::new(r.right() - 1 - width, strip_top.saturating_sub(1), width, 1);
        fill(buf, chip, t.btn);
        put(buf, chip.x, chip.y, chip.width, &more, t.btn);
    }
    if typing {
        // The keys are on it: in a low window it covers what waits over the composer.
        let room = if body.height < MENU { Rect { height: box_top.saturating_sub(body.y), ..body } } else { body };
        command_menu(buf, room, app);
    }
    find_bar(buf, body, app);
}

/// What an empty composer says, in the apps' words, or the picked message's keys, over lines of `width` cells.
fn prompt(app: &App, b: &Bot, width: u16) -> Vec<String> {
    let Some(pick) = &app.pick else {
        let asks = if app.reply.is_some() {
            tr("Reply…").into_owned()
        } else if b.group {
            tr("Message · @ to pick, @all to ask everyone").into_owned()
        } else {
            l10n::fill(&tr("Message {name}…"), &[("name", &b.name)])
        };
        return vec![truncate(&asks, usize::from(width))];
    };
    let picked = app.lane(&b.id).into_iter().find(|e| &e.id == pick);
    let own = if picked.as_ref().is_some_and(|e| e.pending()) {
        "its keys answer it"
    } else if picked.as_ref().is_some_and(|e| e.artifact().is_some()) {
        "j/k select · o open in browser · f save as HTML · ↵ reply · 1–6 react · c copy"
    } else if picked.as_ref().is_some_and(|e| e.settled_request()) {
        "j/k select · o details"
    } else {
        "j/k select · ↵ reply · 1–6 react · f download · c copy"
    };
    let quoted = picked.is_some_and(|e| e.quotes().is_some()).then_some("q show the quoted message");
    let line = [Some(own), quoted, Some("esc back")].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    key_lines(&l10n::keys(&line), width)
}

/// The keys on the composer's right: what a message does while a turn runs, else what the chat's keys do; `b` only
/// while it runs on a fallback, `V` while a picked mode waits for the next turn, `s` on a turn waiting for a limit to
/// reset.
fn chip(app: &App, b: &Bot, typing: bool, empty: bool) -> String {
    // Only a turn in this chat holds a message back; in a group a new one ends the round instead.
    let here = b.works_here();
    let keys = if typing {
        match b.status {
            Status::Working if here => "↵ send after this reply",
            Status::NeedsYou if here => "↵ send after the approval",
            _ => "",
        }
    } else if app.pick.is_some() {
        if empty { "" } else { "↵ reply · esc cancel" }
    } else if b.busy() {
        "s stop"
    } else if app.pending_resend(&b.id).is_some() {
        "i type · s cancel the resend"
    } else {
        "i type · r reply"
    };
    if typing || app.pick.is_some() {
        return l10n::keys(keys);
    }
    let more = [b.mode_waits.is_some().then_some("V stop and apply now"), b.on_fallback().then_some("b switch back")];
    l10n::keys(&[Some(keys)].into_iter().chain(more).flatten().collect::<Vec<_>>().join(" · "))
}

/// Each match of the find in the message text drawn: (line, column, width). Also keeps the count and the shown match
/// in step with them.
// ponytail: matches within one drawn line; a match a wrap splits isn't found.
fn find_hits(app: &mut App, built: &Built) -> Vec<(usize, usize, usize)> {
    let Some(f) = app.find.as_mut() else { return vec![] };
    let mut hits = vec![];
    // Spaces alone find nothing, as on the other clients.
    if f.query.text.trim().is_empty() {
        f.matches = 0;
        f.active = 0;
        return hits;
    }
    for &(from, to) in &built.texts {
        for (li, line) in built.lines.iter().enumerate().take(to).skip(from) {
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            let cols: Vec<usize> =
                text.chars().map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)).collect();
            for (a, z) in match_ranges(&text, &f.query.text) {
                hits.push((li, cols[..a].iter().sum(), cols[a..z].iter().sum()));
            }
        }
    }
    f.matches = hits.len();
    f.active = f.active.min(hits.len().saturating_sub(1));
    hits
}

/// The find bar's keys, and the fewest cells its text gets before they go under it, on as many lines as they take.
const FIND_KEYS: &str = "↵/↓ next · ↑ previous · esc close";
const FIND_TEXT: usize = 16;

/// The find bar over the top of the chat: the text, where the shown match stands, the keys.
fn find_bar(buf: &mut Buffer, body: Rect, app: &App) {
    let Some(f) = app.find.as_ref() else { return };
    let t = theme();
    let count = match (f.query.text.trim().is_empty(), f.matches) {
        (true, _) => String::new(),
        (false, 0) => tr("No results").into_owned(),
        (false, n) => format!("{}/{n}", f.active + 1),
    };
    let keys = l10n::keys(FIND_KEYS);
    let beside = 2 + FIND_TEXT + 2 + w(&count) + 2 + w(&keys) <= usize::from(body.width);
    let under = if beside { vec![] } else { key_lines(&keys, body.width.saturating_sub(2)) };
    let row = Rect { height: (1 + u(under.len())).min(body.height), ..body };
    fill(buf, row, t.panel);
    let x = row.x + 1;
    let hint = if beside { format!("{count}  {keys}") } else { count };
    let rx = rput(buf, x + 4, row.right() - 1, row.y, &hint, t.dim.patch(t.panel));
    for (y, line) in (row.y + 1..row.bottom()).zip(&under) {
        put(buf, x, y, row.width - 2, line, t.dim.patch(t.panel));
    }
    let room = rx.saturating_sub(x + 2);
    let text = &f.query.text;
    if text.is_empty() {
        put(buf, x, row.y, room, &tr("Find in conversation"), t.dim.patch(t.panel));
    }
    // A text longer than the room shows its end, where the typing is.
    let mut shown = text.as_str();
    while w(shown) > usize::from(room) {
        shown = &shown[shown.chars().next().map_or(0, char::len_utf8)..];
    }
    let end = put(buf, x, row.y, room, shown, t.text.patch(t.panel));
    let cursor = if shown.len() == text.len() { x + u(w(&text[..f.query.cursor])) } else { end };
    if app.overlays.is_empty() {
        set_cursor(Position::new(cursor, row.y));
    }
}

/// The commands the `/` list shows at once.
const MENU: u16 = 5;

/// The `/` list at the bottom of `body`: the commands matching what's typed, the highlighted one kept in view, with
/// all of what it does: beside its name, or under it where that has no room.
fn command_menu(buf: &mut Buffer, body: Rect, app: &App) {
    let t = theme();
    let commands = app.slash_commands();
    let sel = app.slash_selected(commands.len());
    let Some(picked) = commands.get(sel) else { return };
    let hint = l10n::keys(match picked.action {
        _ if app.unavailable(picked) => "↵ why",
        SlashAction::Skill | SlashAction::Agent { .. } => "tab fill in",
        _ => "↵ run",
    });
    let (x, right) = (body.x + 3, body.right() - 1);
    let about = picked.about();
    let beside = 1 + w(&picked.name) + 2 + w(&about) + 2 + w(&hint) <= usize::from(right - x);
    // A skill can say more of itself than the chat has room for; the picked command itself always shows.
    let rows = usize::from(body.height.saturating_sub(1)).min(4);
    let under = if beside || rows == 0 { vec![] } else { text_lines(&about, right - x, rows) };
    let n = u(commands.len()).min(MENU).min(body.height - u(under.len()));
    let start = sel.saturating_sub(usize::from(n).saturating_sub(1));
    let mut y = body.bottom() - n - u(under.len());
    for (i, c) in commands.iter().enumerate().skip(start).take(usize::from(n)) {
        let on = i == sel;
        let bg = if on { t.sel } else { t.panel };
        let rows = if on { 1 + u(under.len()) } else { 1 };
        fill(buf, Rect::new(body.x, y, body.width, rows), bg);
        // One listed but unavailable here (Plan without plan mode) is dimmed; picking it says why.
        let (name, about) = match (app.unavailable(c), on) {
            (true, _) => (t.dim, t.dim),
            (false, true) => (t.bold, t.secondary),
            (false, false) => (t.text, t.secondary),
        };
        let end = if on { rput(buf, x + 8, right, y, &hint, t.dim.patch(bg)) - 1 } else { right };
        // The picked one's whole name comes before what it does.
        let room = end.saturating_sub(x);
        let names = if on { room } else { room.min((body.width / 3).max(26)) };
        let after = put(buf, x, y, names, &format!("/{}", c.name), name.patch(bg)) + 2;
        if !on || beside {
            put(buf, after, y, end.saturating_sub(after), &c.about(), about.patch(bg));
        } else {
            for (y, line) in (y + 1..).zip(&under) {
                put(buf, x, y, right - x, line, about.patch(bg));
            }
        }
        y += rows;
    }
}

/// Wraps the draft; returns display lines and the cursor's (column, line).
pub(in crate::tui) fn composer_lines(e: &Editor, width: usize) -> (Vec<String>, (usize, usize)) {
    let mut lines = vec![String::new()];
    let mut col = 0;
    let mut cur = (0, 0);
    for (i, c) in e.text.char_indices() {
        if i == e.cursor {
            cur = (col, lines.len() - 1);
        }
        if c == '\n' {
            lines.push(String::new());
            col = 0;
            continue;
        }
        let cw = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if col + cw > width {
            lines.push(String::new());
            col = 0;
            if i == e.cursor {
                cur = (0, lines.len() - 1);
            }
        }
        if let Some(l) = lines.last_mut() {
            l.push(c);
        }
        col += cw;
    }
    if e.cursor >= e.text.len() {
        cur = (col, lines.len() - 1);
        if col >= width {
            lines.push(String::new());
            cur = (0, lines.len() - 1);
        }
    }
    (lines, cur)
}

pub(super) fn with_bg(lines: Vec<Line<'static>>, width: usize, bg: Style) -> Vec<Line<'static>> {
    lines
        .into_iter()
        .map(|l| {
            let used: usize = l.spans.iter().map(|s| w(&s.content)).sum();
            let mut spans: Vec<Span<'static>> =
                l.spans.into_iter().map(|s| Span::styled(s.content, s.style.patch(bg))).collect();
            spans.push(Span::styled(" ".repeat(width.saturating_sub(used)), bg));
            Line::from(spans)
        })
        .collect()
}

/// The files going with the next message, as the row over a composer shows them.
/// The draft's files: those already on the computer (a recalled message's `uploaded`), then those dropped on it.
pub(super) fn file_names(files: &[std::path::PathBuf], uploaded: &[serde_json::Value]) -> String {
    let on_computer = uploaded.iter().map(|f| f["name"].as_str().unwrap_or_default().to_owned());
    let dropped = files.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
    on_computer.chain(dropped).map(|name| format!("▤ {name}")).collect::<Vec<_>>().join("  ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_short_chat_stands_still_when_there_is_nothing_older() {
        use crate::tui::app::{After, Msg, test_app};
        use ratatui::{Terminal, backend::TestBackend};
        use serde_json::json;
        let open = |seqs: std::ops::Range<i64>| {
            let mut app = test_app();
            app.on_msg(Msg::Event(json!({"type":"bot","bot":{"id":"a","name":"Ada"}})));
            for seq in seqs {
                app.on_msg(Msg::Event(
                    json!({"type":"entry", "entry":{"id": format!("e{seq}"), "botId":"a", "seq":seq,
                    "kind":"user", "turn":seq, "data":{"text": format!("Message {seq}.")}}}),
                ));
            }
            app.selected = Some("a".into());
            app.chat_page = true;
            app
        };
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
        let mut row_of = |app: &mut App, text: &str| {
            terminal.draw(|frame| crate::tui::view::draw(frame, app)).expect("draw the chat");
            let buffer = terminal.backend().buffer();
            (0..30).find(|y| (0..100).map(|x| buffer[(x, *y)].symbol()).collect::<String>().contains(text))
        };
        let mut app = open(7..8);
        let before = row_of(&mut app, "Message 7.");
        assert!(before.is_some() && app.chat_top, "at its top, where it asks for older ones");
        app.on_msg(Msg::Reply(After::History("a".into()), Ok(json!({"entries": []}))));
        assert_eq!(row_of(&mut app, "Message 7."), before);

        // One the reader can scroll says that they load.
        let mut app = open(7..60);
        assert_eq!(row_of(&mut app, "Loading earlier messages"), None, "at its end");
        app.chat_scroll = usize::MAX;
        assert!(row_of(&mut app, "Loading earlier messages").is_some());
    }

    #[tokio::test]
    async fn find_counts_only_what_messages_say() {
        use crate::tui::app::Msg;
        use serde_json::json;
        let (tx, _) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.on_msg(Msg::Event(json!({"type":"bot","bot":{"id":"a","name":"Needle"}})));
        for (seq, kind, text) in [(1, "user", "find the needle"), (2, "agent", "A NEEDLE, and a needle")] {
            app.on_msg(Msg::Event(json!({"type":"entry", "entry":{"id": format!("e{seq}"), "botId":"a", "seq":seq,
                "kind":kind, "turn":1, "data":{"author":"a", "text":text, "final":true}}})));
        }
        app.selected = Some("a".into());
        app.open_find();
        let built = build_chat(&app, &app.bots["a"].clone(), 80);
        if let Some(f) = app.find.as_mut() {
            f.query = Editor::with("needle");
            f.active = 9;
        }
        let hits = find_hits(&mut app, &built);
        assert_eq!(hits.len(), 3, "the bot's name over its reply isn't searched");
        let (line, col, width) = hits[0];
        let text = built.lines[line].to_string();
        assert_eq!(text.chars().skip(col).take(width).collect::<String>(), "needle");
        assert_eq!(app.find.as_ref().map(|f| (f.matches, f.active)), Some((3, 2)), "the shown match stays in range");
        if let Some(f) = app.find.as_mut() {
            f.query = Editor::with("  ");
        }
        assert!(find_hits(&mut app, &built).is_empty(), "spaces alone find nothing");
    }

    #[tokio::test]
    async fn the_composer_hints_b_on_a_fallback_and_s_on_a_waiting_resend() {
        use crate::tui::app::{Msg, test_app};
        use serde_json::json;
        let mut app = test_app();
        let bot = |app: &mut App, more: serde_json::Value| {
            let mut v = json!({"id": "a", "name": "A", "backend": "claude"});
            v.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            app.on_msg(Msg::Event(json!({"type": "bot", "bot": v})));
            app.bots["a"].clone()
        };
        let own = bot(&mut app, json!({}));
        assert_eq!(chip(&app, &own, false, true), "i type · r reply");
        let on = bot(&mut app, json!({"agentStep": {"step": 1, "agent": "codex"}}));
        assert_eq!(chip(&app, &on, false, true), "i type · r reply · b switch back");
        let busy = bot(&mut app, json!({"agentStep": {"step": 1, "agent": "codex"}, "status": "working"}));
        assert_eq!(chip(&app, &busy, false, true), "s stop · b switch back");
        assert_eq!(chip(&app, &busy, true, true), "↵ send after this reply", "typing: what the message does");
        let waiting = bot(&mut app, json!({"status": "working", "modeWaits": {"name": "Manual", "next": "auto"}}));
        assert_eq!(chip(&app, &waiting, false, true), "s stop · V stop and apply now");
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "n", "botId": "a", "seq": 1, "kind": "notice",
            "turn": 1, "data": {"text": "No agent could answer", "resend": {"at": 1, "state": "pending"}}}})));
        let waits = bot(&mut app, json!({}));
        assert_eq!(chip(&app, &waits, false, true), "i type · s cancel the resend");
    }

    #[tokio::test]
    async fn a_conversations_title_has_both_names_whole_and_what_it_is_held_to() {
        use crate::tui::app::{Msg, test_app};
        use serde_json::json;
        let title = |width: u16, level: &str, status: &str| {
            let mut app = test_app();
            app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "Release manager ⇄ Reviewer",
                "kind": "group", "members": [], "status": status, "conversation": {"level": level}}})));
            app.selected = Some("c".into());
            let area = Rect::new(0, 0, width, 12);
            let mut buf = Buffer::empty(area);
            chat(&mut buf, area, &mut app, false);
            (0..width).map(|x| buf[(x, 0)].symbol()).collect::<String>().trim_end().to_owned()
        };
        let whole = title(50, "allow", "idle");
        assert!(whole.ends_with("Release manager ⇄ Reviewer"), "Allow isn't written out: {whole}");
        let held = title(50, "ask", "idle");
        assert!(held.contains("Release manager ⇄ Reviewer ") && held.ends_with(" Ask"), "{held}");
        let cut = title(30, "ask", "idle");
        assert!(cut.contains("Release") && cut.contains('…') && cut.ends_with(" Ask"), "the names give way: {cut}");
        for width in 18..60 {
            let waits = title(width, "ask", "needsYou");
            assert!(waits.ends_with("◆ Needs you"), "nothing covers how it stands, at {width}: {waits}");
        }
    }

    #[tokio::test]
    async fn the_header_says_the_agent_and_its_permissions_in_words() {
        use crate::tui::app::{Msg, screen, test_app};
        use serde_json::json;
        l10n::set_language("zh-Hant");
        let header = |backend: &str| {
            let mut app = test_app();
            app.backends = vec![json!({"id": "claude", "name": "Claude Code"})];
            app.on_msg(Msg::Event(
                json!({"type": "bot", "bot": {"id": "b", "name": "Ada", "backend": backend, "mode": "auto", "cwd": "/w"}}),
            ));
            app.selected = Some("b".into());
            screen(Rect::new(0, 0, 100, 12), |buf| chat(buf, Rect::new(0, 0, 100, 12), &mut app, false)).remove(0)
        };
        // Neither by its id, also before the agent's own list of modes came.
        let shown = |line: String| line.replace(' ', "");
        assert!(shown(header("custom")).contains("自定義命令·/w·自動"), "{}", header("custom"));
        assert!(shown(header("claude")).contains("ClaudeCode·/w·自動"), "{}", header("claude"));
    }

    #[tokio::test]
    async fn a_dev_servers_name_gives_way_to_the_bots_name_and_how_it_stands() {
        use crate::tui::app::{Msg, test_app};
        use serde_json::json;
        let server = "phone-agent-settings sandbox";
        let header = |width: u16, ports: serde_json::Value| {
            let mut app = test_app();
            app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "Codync MacBook", "status": "needsYou",
                "devServers": [{"id": "s", "name": server, "command": "x", "status": "running", "managed": true, "ports": ports}]}})));
            app.selected = Some("b".into());
            let area = Rect::new(0, 0, width, 12);
            let mut buf = Buffer::empty(area);
            chat(&mut buf, area, &mut app, width < 60);
            (0..width).map(|x| buf[(x, 0)].symbol()).collect::<String>().trim_end().to_owned()
        };
        let whole = header(120, json!([]));
        assert!(whole.ends_with(&format!("  {server}  ◆ Needs you")), "{whole}");
        for width in 42..120 {
            let shown = header(width, json!([]));
            let (names, _) =
                shown.rsplit_once("  ◆ Needs you").unwrap_or_else(|| panic!("how it stands, at {width}: {shown}"));
            let (_, after) = names
                .split_once(&format!("{}  ", truncate("Codync MacBook", usize::from(width / 3))))
                .unwrap_or_else(|| panic!("the bot's name, then a gap, at {width}: {shown}"));
            let cut = after.rsplit("  ").next().unwrap_or_default().trim_start();
            assert!(
                cut == server || cut.strip_suffix('…').is_some_and(|c| server.starts_with(c)),
                "at {width}: {shown}"
            );
        }
        let port = header(48, json!([{"port": 5173, "local": "http://localhost:5173", "remote": []}]));
        assert!(port.ends_with("  :5173  ◆ Needs you"), "a port is whole: {port}");
    }

    #[tokio::test]
    async fn a_conversations_sides_get_as_much_room_each() {
        use crate::tui::app::{Msg, test_app};
        use serde_json::json;
        let mut app = test_app();
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "An old name", "kind": "group",
            "members": ["t1", "t2"], "conversation": {"sides": [
                {"id": "t1", "name": "Remove the full conversation"}, {"id": "t2", "name": "Docs"}]}}})));
        let named = |room| title(&app.bots["c"], room);
        assert_eq!(named(60), "Remove the full conversation ⇄ Docs");
        assert_eq!(named(20), "Remove the f… ⇄ Docs", "a short name leaves the rest to the other");
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "An old name", "kind": "group",
            "members": ["a", "b", "d"], "conversation": {"sides": [{"id": "a", "name": "Release planning"},
                {"id": "b", "name": "Bo"}, {"id": "d", "name": "Documentation"}]}}})));
        let named = |room| title(&app.bots["c"], room);
        assert_eq!(named(60), "Release planning ⇄ Bo ⇄ Documentation");
        assert_eq!(named(26), "Release … ⇄ Bo ⇄ Document…");
    }

    #[test]
    fn composer_cursor_tracks_wraps_and_newlines() {
        let (l, c) = composer_lines(&Editor::with("ab\ncd"), 10);
        assert_eq!(l, ["ab", "cd"]);
        assert_eq!(c, (2, 1));
        let (l, c) = composer_lines(&Editor::with("abcdef"), 3);
        assert_eq!(l, ["abc", "def", ""]);
        assert_eq!(c, (0, 2));
    }
}
