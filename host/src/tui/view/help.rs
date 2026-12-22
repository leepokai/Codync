//! The keys sheet.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;

use super::super::app::Editor;
use super::super::l10n::tr;
use super::buffer::{centered, frame_box, put, u};
use super::overlay::field_line;
use super::style::theme;

/// The key of the page of every bot's work: listed only while some bot has a live or waiting task or an open plan.
const WORK_KEY: &str = "E";

const HELP: [(&str, &str, &str); 96] = [
    ("MOVE", "j k  ↑ ↓", "next / previous bot"),
    ("MOVE", "[ ]", "previous / next bot"),
    ("MOVE", "1…9", "jump to bot 1–9"),
    ("MOVE", "!", "next bot that needs you"),
    ("MOVE", "u", "next unread bot"),
    ("MOVE", "^k", "go to…"),
    ("MOVE", "tab  h l", "roster ⇄ chat ⇄ trace"),
    ("MOVE", "^d ^u", "half page down / up"),
    ("MOVE", "g G", "top / bottom"),
    ("CHAT", "i  ↵", "type a message"),
    ("CHAT", "y", "allow once"),
    ("CHAT", "a", "always allow"),
    ("CHAT", "n", "reject"),
    ("CHAT", "N", "reject and say why"),
    ("CHAT", "1…9", "pick an approval option"),
    ("CHAT", "p  n", "use the project's agent settings / not now (while offered)"),
    ("CHAT", "s", "stop the bot, or cancel a resend that waits for a limit"),
    ("CHAT", "esc esc", "stop the running turn"),
    ("CHAT", "S", "send the next queued message now"),
    (
        "CHAT",
        "D  Y",
        "take back / edit the last queued message (↑ in an empty box too, or after a stop the stopped one)",
    ),
    ("CHAT", "B", "details: what the bot does in the background"),
    ("CHAT", "X", "stop the one task in the background"),
    ("CHAT", ">", "show / hide the working turn's steps (thinking details on)"),
    ("CHAT", "o", "last turn's steps"),
    ("CHAT", "c", "copy the last reply"),
    ("CHAT", "C", "open connection / login request"),
    ("CHAT", "F", "try a failed routine run again, or continue a stopped bot chain"),
    ("CHAT", "r", "reply to a message"),
    ("CHAT", "v", "pick a message"),
    ("CHAT", "j k  ↵", "picking: move / reply"),
    ("CHAT", "1…6", "picking: react"),
    ("CHAT", "f", "picking: save its files or artifact"),
    ("CHAT", "o", "picking an artifact: open it in the browser"),
    ("CHAT", "o", "picking: show a long message, conclusion, summary or handoff"),
    ("CHAT", "o O", "picking a thread's message: open the thread (O where o unfolds it)"),
    ("CHAT", "q", "picking a quote: show the quoted message"),
    ("CHAT", "z", "picking your message: rewind the chat to it"),
    ("CHAT", "e K", "picking a handoff: edit / keep the chat"),
    ("CHAT", "A", "picking a failure: add a fallback agent"),
    ("CHAT", "↵", "picking a bot message: open its conversation, or its conclusion here"),
    ("CHAT", "p", "in a conversation: the bot's private chat"),
    ("CHAT", "↵", "picking a plan's notice: open the plan thread"),
    ("CHAT", "/  ^f", "find in the chat: ↵ ↓ next · ↑ previous · esc closes"),
    ("CHAT", "esc", "cancel the reply"),
    ("TYPE", "↵", "send"),
    ("TYPE", "⇧↵ alt↵ ^j", "new line"),
    ("TYPE", "esc", "back to NAV"),
    ("TYPE", "^c", "clear the message"),
    ("TYPE", "^a ^e", "line start / end"),
    ("TYPE", "alt b / f", "word left / right"),
    ("TYPE", "^w ^u", "delete word / line"),
    ("TYPE", "@name", "group: ask just that bot"),
    ("TYPE", "/", "commands: /servers, /side, /plan, skills"),
    ("BOTS", "n", "new bot"),
    ("BOTS", "m", "new group chat"),
    ("BOTS", "e", "settings, or edit a group"),
    ("BOTS", "I", "About the lead agent"),
    ("BOTS", "*", "Make lead agent"),
    ("BOTS", "p", "pin / unpin"),
    ("BOTS", "alt ↑ ↓", "move section up / down"),
    ("BOTS", "J K", "move bot down / up"),
    ("BOTS", "w", "move to section"),
    ("BOTS", "W", "rename / remove section"),
    ("BOTS", WORK_KEY, "work: every bot's tasks"),
    ("BOTS", "z", "fold / unfold section"),
    ("BOTS", "H", "unhide, in the Hidden section"),
    ("BOTS", "M", "memory"),
    ("BOTS", "^k session", "new session: fresh agent context; the chat stays"),
    ("BOTS", "R", "details: threads, event box, routines, recent"),
    ("BOTS", "f", "workflows"),
    ("BOTS", "↵ X", "details, on a task: its thread / stop"),
    ("BOTS", "F C D A", "details, on a task: first / cut in / drop / try again"),
    ("BOTS", "i S D", "a task's thread: write to it / send now / take back"),
    ("BOTS", "tab ↵", "a task's thread: pick what it put in the chat / show it there"),
    ("BOTS", "b F", "on a fallback: switch back; a pinned thread: follow the bot"),
    ("BOTS", "P ← →", "a plan thread: its plan / older and newer versions"),
    ("BOTS", "l ↵", "a thread's links (plan, working threads): pick one / open it"),
    ("BOTS", "O", "computer: where it runs, use the computer, other computers"),
    ("BOTS", "L", "library: artifacts and files; open, save, rename"),
    ("BOTS", "⇧← ⇧→", "between details, computer, library, memory and settings"),
    ("BOTS", "A", "extensions, sign-in"),
    ("BOTS", "x", "delete bot or group"),
    ("VIEW", "t", "trace pane"),
    ("VIEW", "T", "trace full screen"),
    ("VIEW", "{ }", "previous / next turn"),
    ("VIEW", "b", "compact roster"),
    ("VIEW", "U", "usage"),
    ("VIEW", "P", "pair a phone"),
    ("VIEW", "N", "network: your other computers"),
    ("VIEW", "^k share", "share usage analytics on / off"),
    ("VIEW", "^k about", "what usage analytics include"),
    ("VIEW", "language", "app language: follow system or choose a language"),
    ("VIEW", "esc", "close / go back"),
    ("VIEW", "q", "quit; bots keep going"),
    ("MOUSE", "click", "open, press a button"),
    ("MOUSE", "wheel", "scroll under pointer"),
];

/// The keys; `work`: some bot has a live or waiting task or an open plan, so `E` has a page to open.
pub(super) fn help(buf: &mut Buffer, area: Rect, filter: &Editor, work: bool) {
    let t = theme();
    // Two columns fit everything from 43 rows up; shorter windows get a third.
    let r = centered(area, if area.height >= 43 { 80 } else { 120 }, 41);
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Keys").as_ref(), t.text)));
    field_line(buf, inner, inner.y, filter, "filter actions and keys", true);
    let q = filter.text.to_lowercase();
    let items: Vec<&(&str, &str, &str)> = HELP
        .iter()
        .filter(|(_, k, _)| work || *k != WORK_KEY)
        .filter(|(_, k, d)| q.is_empty() || d.to_lowercase().contains(&q) || k.to_lowercase().contains(&q))
        .collect();
    // As many 38-wide columns as fit; what doesn't fit is counted in the footer.
    let cols = (inner.width / 38).max(1);
    let col_w = inner.width / cols;
    let rows = usize::from(inner.height.saturating_sub(3));
    let total = items.len();
    let (mut col, mut y, mut section, mut shown) = (0u16, inner.y + 2, "", 0usize);
    for (sec, k, d) in items {
        let need = if *sec == section { 1 } else { 2 + u16::from(!section.is_empty()) };
        if y + need > inner.y + 2 + u(rows) {
            if col + 1 == cols {
                break;
            }
            col += 1;
            y = inner.y + 2;
            section = "";
        }
        let x = inner.x + col * col_w;
        if *sec != section {
            if !section.is_empty() {
                y += 1;
            }
            put(buf, x, y, col_w, sec, t.dim.patch(t.panel).add_modifier(Modifier::BOLD));
            y += 1;
            section = sec;
        }
        put(buf, x, y, 11, k, t.bold.patch(t.panel));
        let label = tr(d);
        put(buf, x + 12, y, col_w.saturating_sub(13), label.as_ref(), t.secondary.patch(t.panel));
        y += 1;
        shown += 1;
    }
    let foot =
        if shown < total { format!("{} more: type to filter · esc close", total - shown) } else { "esc close".into() };
    put(buf, inner.x, inner.bottom() - 1, inner.width, &foot, t.dim.patch(t.panel));
}
