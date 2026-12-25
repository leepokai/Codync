//! Conversations between bots: the capsule that leads to one from a chat or a thread, and on its page the divider each
//! round begins with and the card of what a side handed on (docs/design/ui-conventions.md#conversation-capsule).

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use serde_json::Value;

use crate::analytics::reported::Unfolded;

use super::super::app::{App, Asked, Bot, Click, Entry, Party, Steps, Talks, nested};
use super::super::l10n::{fill, tr};
use super::super::md::{self, truncate, width as w};
use super::avatar::person;
use super::buffer::u;
use super::chat::with_bg;
use super::step::push_nested;
use super::style::theme;
use super::transcript::{Built, fold_key, gap, name_style, start_of};

/// What a conversation or a turn is held to, as the apps name it; none at Allow, the normal level, which is never
/// written out, and for a word this app doesn't know.
pub(super) fn held_word(level: &str) -> Option<&'static str> {
    match level {
        "auto" => Some("Auto"),
        "ask" => Some("Ask"),
        _ => None,
    }
}

/// Between the sides in a conversation's name.
const BETWEEN: &str = " ⇄ ";

/// A chat's name in `room` columns; a conversation's sides get as much each, and what a short one leaves goes to the
/// others.
pub(super) fn title(chat: &Bot, room: usize) -> String {
    if chat.sides.len() < 2 {
        return truncate(&chat.name, room);
    }
    let mut left = room.saturating_sub(w(BETWEEN) * (chat.sides.len() - 1));
    let mut names: Vec<(usize, &str)> = chat.sides.iter().map(|side| side.name.as_str()).enumerate().collect();
    // The shortest first: what it leaves is shared by those after it.
    names.sort_by_key(|(_, name)| w(name));
    let mut shown = vec![String::new(); names.len()];
    for (done, (at, name)) in names.iter().enumerate() {
        shown[*at] = truncate(name, left / (names.len() - done));
        left = left.saturating_sub(w(&shown[*at]));
    }
    shown.join(BETWEEN)
}

/// Where a round stands, in words.
fn state_word(link: &Value) -> Option<&'static str> {
    match link["state"].as_str()? {
        "waiting" => Some("Waiting"),
        "answered" => Some("Answered"),
        "passed" => Some("Nothing to add"),
        "failed" => Some("Failed"),
        "done" => Some("Done"),
        "stopped" => Some("Stopped"),
        _ => None,
    }
}

/// The most names a capsule shows; from one more on, how many have answered stands beside them.
const NAMES: usize = 3;

/// How the answer of one of several stands, beside its name: nothing for one that wasn't asked.
fn stands(state: Option<&str>) -> Option<Span<'static>> {
    let t = theme();
    Some(match state? {
        "waiting" => Span::styled(" …", t.secondary),
        "answered" => Span::styled(" ✓", t.secondary),
        "passed" => Span::styled(" –", t.secondary),
        "failed" => Span::styled(" ×", t.red),
        _ => return None,
    })
}

/// `side` by its mark and its name in `room` columns: a thread's without a mark, which is its bot's.
fn party(app: &App, side: &Party, room: usize) -> Vec<Span<'static>> {
    let bot = side.bot.as_deref().and_then(|bot| app.bots.get(bot));
    let own = bot.filter(|bot| bot.id == side.id);
    let mut line: Vec<Span<'static>> =
        own.map(|bot| [person(app, &bot.id), Span::raw(" ")]).into_iter().flatten().collect();
    let name = truncate(&side.name, room.saturating_sub(line.iter().map(|s| w(&s.content)).sum()));
    line.push(Span::styled(name, name_style(bot.map_or("gray", |bot| bot.color.as_str()))));
    line
}

/// Whom a message asks, after its author's name in `room` columns: " → B Bo …  C Cy". An answer that came shows for
/// itself; any other says how it stands. On a page of two it is the other one: nothing to say.
pub(super) fn asks(app: &App, page: &Bot, e: &Entry, room: usize) -> Vec<Span<'static>> {
    let asked = Asked::all(&e.data["request"]["to"]);
    if asked.is_empty() || (page.conversation && page.sides.len() < 3) {
        return vec![];
    }
    let each = (room.saturating_sub(1) / asked.len()).saturating_sub(4);
    let mut line = vec![Span::styled(" →", theme().dim)];
    for (at, one) in asked.iter().enumerate() {
        line.push(Span::raw(if at == 0 { " " } else { "  " }));
        line.extend(party(app, &one.party, each));
        line.extend(stands(one.state.as_deref().filter(|state| *state != "answered")));
    }
    line
}

/// Those a capsule of several leads to, each with how it stands, in `room` columns.
fn several(app: &App, with: &[Asked], room: usize) -> Vec<Span<'static>> {
    let t = theme();
    let shown = with.len().min(NAMES);
    let more = with.len() - shown;
    let answered = with.iter().filter(|one| one.state.as_deref().is_some_and(|state| state != "waiting")).count();
    let rest = (more > 0).then(|| format!(" +{more} · {answered}/{}", with.len()));
    let each = (room.saturating_sub(rest.as_deref().map_or(0, w)) / shown.max(1)).saturating_sub(4);
    let mut line = vec![];
    for (at, one) in with.iter().take(shown).enumerate() {
        if at > 0 {
            line.push(Span::raw("  "));
        }
        line.extend(party(app, &one.party, each));
        line.extend(stands(one.state.as_deref()));
    }
    line.extend(rest.map(|rest| Span::styled(rest, t.secondary)));
    line
}

/// The bot whose mark a capsule in a chat or thread of `owner` shows: none for handed out work and for a thread of that
/// bot, whose mark is all over the chat already, nor for a side that isn't on this computer.
fn mark_of<'a>(app: &'a App, link: &Value, owner: &str) -> Option<&'a Bot> {
    let side = app.bots.get(link["bot"].as_str()?)?;
    (link["work"] != true && (side.id != owner || link["name"] == side.name.as_str())).then_some(side)
}

/// The capsule `e` in a chat or thread of the bot `owner` ("· O Owen · Friday's release · Answered  Ask ›"): who it is
/// with, what it is about, how it stands and what it is held to, never what was said. A click or `↵` opens its page at
/// that round, or with no page to open unfolds what came of it.
pub(super) fn capsule(out: &mut Built, app: &App, owner: &str, e: &Entry, width: usize) {
    let link = &e.data["conversation"];
    let page = e.conversation().and_then(|id| app.bots.get(id));
    let words = link["words"].as_str().filter(|_| page.is_none());
    let shown = app.opened.contains(&e.id);
    let waiting = link["state"] == "waiting" && page.is_some_and(|page| page.waiting > 0);
    let failed = link["state"] == "failed";
    let t = theme();
    gap(out);
    let from = out.lines.len();
    let (mark, tone) = match () {
        () if waiting => (" ◆ ", t.amber),
        () if failed => (" × ", t.red),
        () => (" · ", t.secondary),
    };
    let with = Asked::all(&link["with"]);
    // Each of several says how it stands; only what none of them says is said of all.
    let state = match () {
        () if waiting => Some("Waiting for you"),
        () if with.is_empty() || link["state"] == "stopped" => state_word(link),
        () => None,
    };
    let state = state.map(|word| format!(" · {}", tr(word)));
    let application = link["app"]["label"].as_str().map(|app| format!(" · {app}"));
    let level = link["level"].as_str().and_then(held_word).map(|word| format!("  {}", tr(word)));
    let chevron = match words {
        Some(_) => Some(if shown { " ▴" } else { " ▾" }),
        None => page.map(|_| " ›"),
    };
    let mut line = vec![];
    let side = mark_of(app, link, owner);
    if let Some(side) = side {
        line.extend([person(app, &side.id), Span::raw(" ")]);
    }
    // What it is about gives way first, then the name; how it stands and the level never do.
    let after = [&application, &state, &level].into_iter().flatten().map(|s| w(s)).sum::<usize>();
    let before = w(mark) + line.iter().map(|s| w(&s.content)).sum::<usize>();
    let room = width.saturating_sub(before + after + chevron.map_or(0, w));
    let names = if with.is_empty() {
        let name = truncate(link["name"].as_str().unwrap_or_default(), room);
        let color = side.map_or("gray", |side| side.color.as_str());
        vec![Span::styled(name, if failed { t.red.add_modifier(Modifier::BOLD) } else { name_style(color) })]
    } else {
        several(app, &with, room)
    };
    let named = names.iter().map(|s| w(&s.content)).sum();
    let topic = link["topic"].as_str().and_then(|topic| about(topic, room.saturating_sub(named)));
    line.extend(names);
    line.extend(application.map(|app| Span::styled(app, t.secondary)));
    line.extend(topic.map(|topic| Span::styled(topic, t.text)));
    line.extend(state.map(|state| Span::styled(state, tone)));
    line.extend(level.map(|level| Span::styled(level, t.secondary)));
    if let Some(chevron) = chevron {
        line.push(Span::styled(chevron, t.dim));
        let wide = u(line.iter().map(|s| w(&s.content)).sum());
        out.buttons.push((from, u(w(mark)), wide, Click::Capsule(e.id.clone())));
    }
    line.insert(0, Span::styled(mark, tone));
    out.lines.push(Line::from(line));
    if let Some(words) = words.filter(|_| shown) {
        gap(out);
        // The fill reaches past the words on the right as on the left.
        out.lines.extend(with_bg(md::render(words, width.saturating_sub(1), 3), width, t.band));
    }
    out.messages.push((e.id.clone(), from, out.lines.len()));
}

/// " · Friday's release" in `room` columns; none where too little of it would be left to say anything.
fn about(topic: &str, room: usize) -> Option<String> {
    Some(truncate(&format!(" · {topic}"), room)).filter(|cut| w(cut) > 4)
}

/// The quiet line `label`, which stands for rows it opens in place.
fn fold_line(out: &mut Built, label: &str, open: bool, click: Click, width: usize) {
    let t = theme();
    let label = truncate(label, width.saturating_sub(5));
    let wide = u(w(&label) + 2);
    out.buttons.push((out.lines.len(), 3, wide, click));
    let chevron = if open { " ▾" } else { " ›" };
    out.lines.push(Line::from(vec![Span::raw("   "), Span::styled(label, t.secondary), Span::styled(chevron, t.dim)]));
}

/// Talks in a row that are over and brought nothing here: "3 more talks ›". Open, their capsules come after it.
pub(super) fn more_talks(out: &mut Built, talks: Talks<'_>, width: usize) {
    gap(out);
    let from = out.lines.len();
    let Talks { count, open, .. } = talks;
    let label = match count {
        1 => tr("1 more talk").into_owned(),
        _ => fill(&tr("{count} more talks"), &[("count", &count.to_string())]),
    };
    let click = Click::Fold { id: talks.id(), what: Unfolded::Talks, count };
    fold_line(out, &label, open, click, width);
    out.messages.push((talks.id(), from, out.lines.len()));
}

/// What led to the answer above it: "3 steps ›". Open, the steps come under it.
pub(super) fn led_to_it(out: &mut Built, app: &App, line: &Steps<'_>, width: usize) {
    let from = out.lines.len();
    let count = line.rows.len();
    let label = match count {
        1 => tr("1 step").into_owned(),
        _ => fill(&tr("{count} steps"), &[("count", &count.to_string())]),
    };
    let click = Click::Fold { id: line.id(), what: Unfolded::Steps, count };
    fold_line(out, &label, line.open, click, width);
    if line.open {
        for (e, depth) in nested(&line.rows, |e| e) {
            push_nested(&mut out.lines, app, e, depth + 1, width, false);
        }
    }
    out.messages.push((line.id(), from, out.lines.len()));
}

/// The divider a round of a page begins with ("── Friday's release · Answered  Ask ──"), and under it the line that
/// opens to the records of earlier rounds it began with.
pub(super) fn round_divider(out: &mut Built, app: &App, e: &Entry, width: usize) {
    let t = theme();
    let round = &e.data["round"];
    gap(out);
    let from = out.lines.len();
    let state = state_word(round).map(|word| tr(word).into_owned());
    let level = round["level"].as_str().and_then(held_word).map(tr);
    let topic = round["topic"].as_str();
    let ends = [state.as_deref(), level.as_deref()].into_iter().flatten().map(|word| w(word) + 3).sum::<usize>();
    // At least two columns of rule on each side.
    let topic = topic.map(|topic| truncate(topic, width.saturating_sub(ends + 6))).filter(|topic| !topic.is_empty());
    let tone = if round["state"] == "failed" { t.red } else { t.secondary };
    let said = [(topic, t.bold), (state, tone), (level.map(Into::into), t.secondary)];
    let mut line: Vec<Span<'static>> = vec![];
    for (word, style) in said.into_iter().filter_map(|(word, style)| Some((word?, style))) {
        if !line.is_empty() {
            line.push(Span::styled(" · ", t.secondary));
        }
        line.push(Span::styled(word, style));
    }
    if !line.is_empty() {
        line.insert(0, Span::raw(" "));
        line.push(Span::raw(" "));
    }
    let rule = width.saturating_sub(line.iter().map(|s| w(&s.content)).sum());
    line.insert(0, Span::styled("─".repeat(rule / 2), t.dim));
    line.push(Span::styled("─".repeat(rule - rule / 2), t.dim));
    out.lines.push(Line::from(line));
    let count = e.carries();
    if count > 0 {
        let open = app.opened.contains(&e.id);
        let label = match count {
            1 => tr("Carries the last round's record").into_owned(),
            _ => fill(&tr("Carries the last {count} rounds' records"), &[("count", &count.to_string())]),
        };
        let click = Click::Fold { id: e.id.clone(), what: Unfolded::Records, count };
        fold_line(out, &label, open, click, width);
        let records = round["carries"].as_array().into_iter().flatten().filter(|_| open);
        out.lines.extend(records.map(|record| record_line(record, width)));
    }
    out.messages.push((e.id.clone(), from, out.lines.len()));
}

/// What an earlier round was about and how it ended.
fn record_line(record: &Value, width: usize) -> Line<'static> {
    let t = theme();
    let state = state_word(record).map(|word| tr(word).into_owned()).unwrap_or_default();
    let topic = truncate(record["topic"].as_str().unwrap_or_default(), width.saturating_sub(w(&state) + 8));
    let between = if topic.is_empty() || state.is_empty() { "" } else { " · " };
    let tone = if record["state"] == "failed" { t.red } else { t.secondary };
    Line::from(vec![
        Span::raw("     "),
        Span::styled(topic, t.text),
        Span::styled(between, t.secondary),
        Span::styled(state, tone),
    ])
}

/// What a side of a page handed on, where it did: whose chat or thread it went to, the level it is held to, then its
/// words. A long one folds (`o`).
pub(super) fn conclusion_card(out: &mut Built, app: &App, e: &Entry, width: usize) {
    gap(out);
    let from = out.lines.len();
    conclusion_lines(out, &e.data["conclusion"], app.unfolded.contains(&e.id), width);
    out.messages.push((e.id.clone(), from, out.lines.len()));
}

/// The conclusions a host before 2.66.0 keeps on the message its exchange ended with, which unfold with it.
pub(super) fn conclusions_on(out: &mut Built, app: &App, e: &Entry, width: usize) {
    for said in e.conclusions_on() {
        gap(out);
        conclusion_lines(out, said, app.unfolded.contains(&e.id), width);
    }
}

fn conclusion_lines(out: &mut Built, said: &Value, unfolded: bool, width: usize) {
    let t = theme();
    let room = width.saturating_sub(1);
    let indent = [Span::raw("   ")];
    let mut lines =
        vec![Line::from(vec![Span::styled(" ✓ ", t.text), Span::styled(tr("Conclusion").into_owned(), t.bold)])];
    let to = said["to"].as_str().map(|to| format!("→ {to}"));
    let level = said["level"].as_str().and_then(held_word).map(|word| tr(word).into_owned());
    let whose = [to, level].into_iter().flatten().collect::<Vec<_>>().join("  ");
    if !whose.is_empty() {
        lines.extend(md::wrap(&[Span::styled(whose, t.secondary)], room, &indent, &indent));
    }
    lines.push(Line::default());
    let text = said["text"].as_str().unwrap_or_default();
    let folds = said["foldable"] == true;
    let open = !folds || unfolded;
    lines.extend(if open { md::render(text, room, 3) } else { md::render(&start_of(text), room, 3) });
    if folds {
        lines.push(Line::from(Span::styled(format!("   {}", fold_key(open)), t.dim)));
    }
    out.lines.extend(with_bg(lines, width, t.band));
}

#[cfg(test)]
mod tests {
    use super::super::super::app::Msg;
    use super::super::transcript::build_chat;
    use super::super::transcript::tests::{app_with_bots, link_entry};
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::json;

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.to_string().trim_end().to_owned()).collect()
    }

    /// The capsule `e` in Egan's chat.
    fn drawn(app: &App, e: &Entry, width: usize) -> Vec<String> {
        let mut out = Built::default();
        capsule(&mut out, app, "a", e, width);
        assert_eq!(out.messages, [("n".to_owned(), 0, out.lines.len())], "it can be picked");
        text(&out.lines)
    }

    /// Egan's conversation with Owen, `c`, on this computer, with `waiting` cards for the user.
    fn with_conversation(app: &mut App, waiting: u32) {
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "Egan ⇄ Owen", "kind": "group",
            "members": ["a", "b"], "waiting": waiting, "conversation": {"level": "allow"}}})));
    }

    #[test]
    fn a_capsule_says_who_what_about_how_it_stands_and_what_it_is_held_to() {
        let mut app = app_with_bots();
        with_conversation(&mut app, 0);
        let drawn = |more: Value| drawn(&app, &link_entry(&more), 80);
        assert_eq!(drawn(json!({"state": "waiting"})), [" · O Owen · Waiting ›"]);
        let release = |state: &str| json!({"state": state, "topic": "Friday's release", "level": "ask"});
        assert_eq!(drawn(release("answered")), [" · O Owen · Friday's release · Answered  Ask ›"]);
        assert_eq!(drawn(release("passed")), [" · O Owen · Friday's release · Nothing to add  Ask ›"]);
        assert_eq!(drawn(release("failed")), [" × O Owen · Friday's release · Failed  Ask ›"]);
        assert_eq!(drawn(json!({"state": "stopped", "level": "allow"})), [" · O Owen · Stopped ›"], "never Allow");
        let of_app = json!({"name": "Fix login", "bot": null, "state": "answered", "app": {"label": "Cursor"}});
        assert_eq!(drawn(of_app), [" · Fix login · Cursor · Answered ›"]);
    }

    #[test]
    fn a_narrow_capsule_cuts_the_topic_then_the_name_and_nothing_else() {
        let mut app = app_with_bots();
        with_conversation(&mut app, 0);
        let e = link_entry(&json!({"state": "answered", "topic": "Friday's release", "level": "ask"}));
        assert_eq!(drawn(&app, &e, 35), [" · O Owen · Frid… · Answered  Ask ›"]);
        assert_eq!(drawn(&app, &e, 30), [" · O Owen · Answered  Ask ›"], "too little of it left to say anything");
        assert_eq!(drawn(&app, &e, 25), [" · O O… · Answered  Ask ›"]);
    }

    #[test]
    fn a_capsule_waits_for_the_user_while_a_card_on_its_page_does() {
        let mut app = app_with_bots();
        with_conversation(&mut app, 1);
        assert_eq!(drawn(&app, &link_entry(&json!({"state": "waiting"})), 80), [" ◆ O Owen · Waiting for you ›"]);
        assert_eq!(drawn(&app, &link_entry(&json!({"state": "answered"})), 80), [" · O Owen · Answered ›"]);
        assert!(app.roster().iter().all(|b| b.id != "c"), "a conversation isn't listed");

        app.show_chat("a", None);
        app.open_conversation("c");
        assert_eq!(app.selected.as_deref(), Some("c"));
        assert!(app.leave_conversation());
        assert_eq!(app.selected.as_deref(), Some("a"));
    }

    #[test]
    fn work_and_a_thread_of_the_readers_own_bot_show_no_bots_mark() {
        let mut app = app_with_bots();
        with_conversation(&mut app, 0);
        let drawn = |more: Value| drawn(&app, &link_entry(&more), 80);
        let own = json!({"name": "Fix login", "bot": "a", "state": "answered"});
        assert_eq!(drawn(own), [" · Fix login · Answered ›"]);
        assert_eq!(drawn(json!({"name": "Egan", "bot": "a", "state": "answered"})), [" · E Egan · Answered ›"]);
        assert_eq!(drawn(json!({"name": "Fix login", "work": true, "state": "done"})), [" · Fix login · Done ›"]);
    }

    #[test]
    fn with_no_page_to_open_what_came_of_it_shows_under_its_capsule() {
        let mut app = app_with_bots();
        let e =
            link_entry(&json!({"id": null, "bot": null, "name": "Export", "state": "failed", "words": "Out of disk."}));
        assert_eq!(drawn(&app, &e, 80), [" × Export · Failed ▾"]);
        app.opened.insert("n".into());
        assert_eq!(drawn(&app, &e, 80), [" × Export · Failed ▴", "", "   Out of disk."]);
        let gone = link_entry(&json!({"id": "gone", "state": "answered"}));
        assert_eq!(drawn(&app, &gone, 80), [" · O Owen · Answered"], "nothing to open, and it says so");
    }

    #[test]
    fn a_capsule_of_several_names_three_each_with_how_it_stands() {
        let mut app = app_with_bots();
        with_conversation(&mut app, 0);
        let one = |id: &str, name: &str, state: &str| json!({"id": id, "bot": id, "name": name, "state": state});
        let with = |all: &[Value]| {
            link_entry(&json!({"bot": null, "name": "x", "state": "waiting", "topic": "Friday", "with": all}))
        };
        let three = [one("b", "Owen", "answered"), one("x", "Fix login", "waiting"), one("y", "Docs", "failed")];
        assert_eq!(drawn(&app, &with(&three), 80), [" · O Owen ✓  Fix login …  Docs × · Friday ›"]);
        let five = [&three[..], &[one("z", "Export", "passed"), one("w", "Web", "waiting")]].concat();
        assert_eq!(drawn(&app, &with(&five), 80), [" · O Owen ✓  Fix login …  Docs × +2 · 3/5 · Friday ›"]);
    }

    #[test]
    fn a_message_says_whom_it_asks_where_more_than_two_talk() {
        let mut app = app_with_bots();
        let sides = |n: usize| {
            let all = [("a", "Egan"), ("b", "Owen"), ("d", "Docs")];
            all[..n].iter().map(|(id, name)| json!({"id": id, "name": name})).collect::<Value>()
        };
        for n in [2, 3] {
            app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": format!("c{n}"), "name": "x", "kind": "group",
                "members": ["a", "b"], "conversation": {"sides": sides(n)}}})));
        }
        app.on_msg(Msg::Event(
            json!({"type": "bot", "bot": {"id": "g", "name": "Room", "kind": "group", "members": ["a", "b"]}}),
        ));
        let asked = json!({"text": "When?", "final": true, "author": "a", "fromChat": true, "request": {"to": [
            {"id": "b", "name": "Owen", "bot": "b", "state": "waiting"},
            {"id": "d", "name": "Docs", "state": "answered"}]}});
        for page in ["c2", "c3", "g"] {
            app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": page, "botId": page, "seq": 1,
                "kind": "agent", "turn": 1, "data": asked}})));
        }
        let head = |page: &str| text(&build_chat(&app, &app.bots[page], 80).lines)[0].clone();
        assert!(head("c2").starts_with(" Egan · From main chat"), "the other one, plainly: {}", head("c2"));
        for page in ["c3", "g"] {
            assert!(head(page).starts_with(" Egan → O Owen …  Docs · From main chat "), "{}", head(page));
        }
    }

    /// Egan and Owen's page with the notice `data`.
    fn page(data: &Value) -> App {
        page_of("notice", data)
    }

    /// Their page with one entry of `kind`.
    fn page_of(kind: &str, data: &Value) -> App {
        let mut app = app_with_bots();
        with_conversation(&mut app, 0);
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "m", "botId": "c", "seq": 1, "kind": kind,
            "turn": 1, "data": data}})));
        app
    }

    fn lines(app: &App, width: usize) -> Vec<String> {
        text(&build_chat(app, &app.bots["c"], width).lines)
    }

    #[tokio::test]
    async fn a_round_begins_with_what_it_is_about_and_opens_the_records_it_began_with() {
        let round = |carries: Value| {
            json!({"text": "", "style": "round", "round": {"n": 3, "topic": "Friday's release", "state": "answered",
                "level": "ask", "carries": carries}})
        };
        let app = page(&round(json!([])));
        assert_eq!(lines(&app, 45), ["───── Friday's release · Answered · Ask ─────"]);
        assert_eq!(lines(&app, 30), ["── Friday… · Answered · Ask ──"]);
        let mut app =
            page(&round(json!([{"n": 1, "topic": "Backups", "state": "failed"}, {"n": 2, "state": "passed"}])));
        let folded = "   Carries the last 2 rounds' records ›";
        assert_eq!(lines(&app, 45)[1..], [folded]);
        app.show_chat("c", Some("m".into()));
        app.on_key(KeyEvent::from(KeyCode::Enter));
        let open = "   Carries the last 2 rounds' records ▾";
        assert_eq!(lines(&app, 45)[1..], [open, "     Backups · Failed", "     Nothing to add"]);
        app.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(lines(&app, 45)[1..], [folded]);
    }

    #[test]
    fn a_conclusion_says_where_it_went_and_folds_when_long() {
        let handed = |more: Value| {
            let mut said = json!({"home": "a", "to": "Egan", "level": "allow", "text": "Keep **four** weeks."});
            said.as_object_mut().expect("fields").extend(more.as_object().expect("fields").clone());
            json!({"text": "", "style": "info", "conclusion": said})
        };
        let app = page(&handed(json!({})));
        assert_eq!(lines(&app, 80), [" ✓ Conclusion", "   → Egan", "", "   Keep four weeks."]);
        let built = build_chat(&app, &app.bots["c"], 80);
        assert!(built.lines.iter().all(|l| l.spans.iter().all(|s| s.style.bg == theme().band.bg)), "one block");
        assert_eq!(lines(&page(&handed(json!({"level": "ask"}))), 80)[1], "   → Egan  Ask");

        let long = (1..=8).map(|n| format!("kept {n}")).collect::<Vec<_>>().join("\n");
        let mut app = page(&handed(json!({"text": long, "foldable": true})));
        let shows = |app: &App| {
            let lines = lines(app, 80);
            assert!(lines.iter().any(|l| l.contains("kept 6")), "the first six lines: {lines:?}");
            (lines.iter().any(|l| l.contains("kept 7")), lines.last().cloned().unwrap_or_default())
        };
        assert_eq!(shows(&app), (false, "   o · Show more".to_owned()));
        app.show_chat("c", Some("m".into()));
        app.on_key(KeyEvent::from(KeyCode::Char('o')));
        assert_eq!(shows(&app), (true, "   o · Show less".to_owned()));
    }

    #[test]
    fn what_an_exchange_came_to_on_a_host_before_2_66_shows_under_the_message_it_ended_with() {
        let long = (1..=8).map(|n| format!("kept {n}")).collect::<Vec<_>>().join("\n");
        let mut v = json!({"entry": {"data": {"text": "Agreed.", "final": true, "author": "b", "reports": [
            {"home": "a", "to": "Mira", "delivery": "home", "level": "ask", "text": long, "foldable": true},
            {"home": "b", "to": "Owen", "delivery": "history", "level": "allow", "text": "Ask again in May."},
            {"home": "a", "to": null, "level": null, "text": " Agreed. "},
        ]}}});
        crate::tui::net::old_host::incoming(&mut v);
        let mut app = page_of("agent", &v["entry"]["data"]);
        let said = lines(&app, 80);
        assert_eq!(said.iter().filter(|l| l.contains("Agreed.")).count(), 1, "said once: {said:?}");
        assert!(said.contains(&"   → Mira  Ask".to_owned()), "{said:?}");
        assert_eq!(said[said.len() - 3..], [" ✓ Conclusion", "", "   Ask again in May."], "it went to nobody");
        assert!(!said.iter().any(|l| l.contains("kept 7")), "a long one folds: {said:?}");
        app.show_chat("c", Some("m".into()));
        app.on_key(KeyEvent::from(KeyCode::Char('o')));
        assert!(lines(&app, 80).iter().any(|l| l.contains("kept 8")));
    }

    #[test]
    fn a_folded_text_is_its_first_lines_or_characters() {
        assert_eq!(start_of("a\nb"), "a\nb");
        assert_eq!(start_of(&"x\n".repeat(9)), ["x"; 6].join("\n"));
        assert_eq!(start_of(&"字".repeat(700)), format!("{}…", "字".repeat(600)));
    }
}
