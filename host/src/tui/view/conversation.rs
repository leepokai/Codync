//! Conversations between bots: the capsule that leads to one from a chat or a thread, and on its page the divider each
//! round begins with and the card of what a side handed on (docs/design/ui-conventions.md#conversation-capsule).

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use serde_json::Value;

use crate::analytics::reported::Unfolded;

use super::super::app::{App, Bot, Click, Entry, Talks};
use super::super::l10n::{fill, tr};
use super::super::md::{self, truncate, width as w};
use super::avatar::person;
use super::buffer::u;
use super::chat::with_bg;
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

/// A chat's name in `room` columns; a conversation's two sides get as much each, and what a short one leaves goes to the
/// other.
pub(super) fn title(app: &App, chat: &Bot, room: usize) -> String {
    let Some([left, right]) = chat.sides(|id| Some(app.bots.get(id)?.name.clone())) else {
        return truncate(&chat.name, room);
    };
    let names = room.saturating_sub(3);
    let left = truncate(&left, (names / 2).max(names.saturating_sub(w(&right))));
    let right = truncate(&right, names.saturating_sub(w(&left)));
    format!("{left} ⇄ {right}")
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
    let state = if waiting { Some("Waiting for you") } else { state_word(link) };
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
    let name = truncate(link["name"].as_str().unwrap_or_default(), room);
    let topic = link["topic"].as_str().and_then(|topic| about(topic, room.saturating_sub(w(&name))));
    let color = side.map_or("gray", |side| side.color.as_str());
    line.push(Span::styled(name, if failed { t.red.add_modifier(Modifier::BOLD) } else { name_style(color) }));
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
    let t = theme();
    let said = &e.data["conclusion"];
    gap(out);
    let from = out.lines.len();
    let room = width.saturating_sub(1);
    let indent = [Span::raw("   ")];
    let mut lines =
        vec![Line::from(vec![Span::styled(" ✓ ", t.text), Span::styled(tr("Conclusion").into_owned(), t.bold)])];
    let level = said["level"].as_str().and_then(held_word).map(|word| format!("  {}", tr(word))).unwrap_or_default();
    let to = format!("→ {}{level}", said["to"].as_str().unwrap_or_default());
    lines.extend(md::wrap(&[Span::styled(to, t.secondary)], room, &indent, &indent));
    lines.push(Line::default());
    let text = said["text"].as_str().unwrap_or_default();
    let folds = said["foldable"] == true;
    let open = !folds || app.unfolded.contains(&e.id);
    lines.extend(if open { md::render(text, room, 3) } else { md::render(&start_of(text), room, 3) });
    if folds {
        lines.push(Line::from(Span::styled(format!("   {}", fold_key(open)), t.dim)));
    }
    out.lines.extend(with_bg(lines, width, t.band));
    out.messages.push((e.id.clone(), from, out.lines.len()));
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

    /// Egan and Owen's page with the notice `data`.
    fn page(data: &Value) -> App {
        let mut app = app_with_bots();
        with_conversation(&mut app, 0);
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "m", "botId": "c", "seq": 1, "kind": "notice",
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
    fn a_folded_text_is_its_first_lines_or_characters() {
        assert_eq!(start_of("a\nb"), "a\nb");
        assert_eq!(start_of(&"x\n".repeat(9)), ["x"; 6].join("\n"));
        assert_eq!(start_of(&"字".repeat(700)), format!("{}…", "字".repeat(600)));
    }
}
