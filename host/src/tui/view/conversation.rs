//! Conversations between bots: the capsule that leads to one from a chat or a thread, and on its page the card of what
//! each exchange came to (docs/design/ui-conventions.md#conversation-capsule).

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use serde_json::Value;

use super::super::app::{App, Bot, Click, Entry};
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

/// How a run of a conversation's notices stands, as its capsule says it.
struct Standing<'a> {
    /// The words before the name; none once it settled, which says what it was about after it.
    lead: Option<String>,
    topic: Option<&'a str>,
    state: Option<&'static str>,
    waiting: bool,
    failed: bool,
}

impl<'a> Standing<'a> {
    /// `links`: the messages of it the run tells of; `card`: whether a card in it waits for the user.
    fn of(links: &[&'a Value], conclusion: Option<&'a Value>, card: bool) -> Self {
        let says = |l: &Value, words: &[&str]| l["status"].as_str().is_some_and(|s| words.contains(&s));
        let is_failed = |l: &Value| says(l, &["failed"]);
        let is_stopped = |l: &Value| says(l, &["cancelled"]);
        let handed = links.iter().find(|l| l["lead"] == "handedOut");
        // A report that came home alone is of handed out work too.
        let work = handed.is_some() || conclusion.is_some_and(|c| c["conversation"] == "");
        let open = links.iter().any(|l| says(l, &["queued", "sent"]));
        let settled = conclusion.filter(|_| !open);
        let waiting = open && card;
        // Handed out work stands as its task does; else one message that failed is worth a look.
        let failed = handed.map_or_else(
            || links.iter().any(|l| is_failed(l)) || conclusion.is_some_and(|c| c["failed"] == true),
            |l| is_failed(l),
        );
        let stopped = handed
            .map_or_else(|| !failed && conclusion.is_none() && links.iter().any(|l| is_stopped(l)), |l| is_stopped(l));
        let one = links.last().filter(|_| links.len() == 1);
        let incoming = one.is_none_or(|l| l["incoming"] == true);
        let asked = one.filter(|l| l["lead"] == "asked");
        let lead = settled.is_none().then(|| match links.len() {
            _ if handed.is_some() => tr("Handed out").into_owned(),
            count if count > 1 => fill(&tr("{count} messages with"), &[("count", &count.to_string())]),
            _ => tr(match (asked.is_some(), incoming) {
                (true, true) => "Asked by",
                (true, false) => "Asked",
                (false, true) => "From",
                (false, false) => "Messaged",
            })
            .into_owned(),
        });
        let state = match () {
            () if waiting => Some("Waiting for you"),
            () if open => Some("Working"),
            () if failed => Some("Failed"),
            () if stopped => Some("Stopped"),
            () if conclusion.is_some() => Some(if work { "Done" } else { "Settled" }),
            () if asked.is_some_and(|l| !incoming && l["status"] == "completed") => Some("Answered"),
            () => None,
        };
        // Handed out work is named by its task already.
        let topic = settled.filter(|_| !work).and_then(|c| c["topic"].as_str());
        Self { lead, topic, state, waiting, failed }
    }
}

/// The side a capsule in `lane` (a chat, or a thread of the bot `owner`) names, whose mark it shows: a bot's or a
/// thread's id, none for one that isn't on this computer. A thread that isn't a side itself is there through its bot:
/// what it asked in that bot's conversation the bot answered, and what the bot wrote for it went to the other side.
fn other_side<'a>(talk: &'a Bot, links: &[&Value], lane: &'a str, owner: &'a str) -> Option<&'a str> {
    let side = if talk.members.iter().any(|m| m == lane) { lane } else { owner };
    if side != lane && talk.peer.is_none() && links.iter().any(|l| l["incoming"] == true || l["lead"] == "asked") {
        return Some(owner);
    }
    talk.members.iter().map(String::as_str).find(|m| *m != side)
}

/// A conversation's capsule in `lane`, a chat or a thread of the bot `owner`: `run`, never empty, the rows in a row
/// that lead to it ("· Messaged O Owen Ask ›", "· O Owen · Friday's release · Settled Ask ›"): who, how it stands and
/// what it is held to, then what it was about, never what was said. A click or `↵` opens it, or with no conversation to
/// open unfolds what it settled on.
pub(super) fn capsule(out: &mut Built, app: &App, lane: &str, owner: &str, run: &[&Entry], width: usize) {
    let (Some(first), Some(last)) = (run.first(), run.last()) else { return };
    let links: Vec<&Value> = run.iter().map(|e| &e.data["conversation"]).filter(|l| l.is_object()).collect();
    let conclusion = Some(&last.data["conclusion"]).filter(|c| c.is_object());
    let id = last.conversation();
    let talk = id.and_then(|id| app.bots.get(id));
    let in_place = conclusion.filter(|_| talk.is_none());
    let shown = app.open_cards.contains(&first.id);
    let Standing { lead, topic, state, waiting, failed } =
        Standing::of(&links, conclusion, talk.is_some_and(|c| c.waiting > 0));
    let t = theme();
    gap(out);
    let from = out.lines.len();
    let (mark, tone) = match () {
        () if waiting => (" ◆ ", t.amber),
        () if failed => (" × ", t.red),
        () => (" · ", t.secondary),
    };
    let name =
        links.last().and_then(|l| l["name"].as_str()).or_else(|| conclusion?["from"].as_str()).unwrap_or_default();
    let name = talk.and_then(|c| c.counterparts.get(lane)).map_or(name, String::as_str);
    let application = links.last().and_then(|l| l["app"]["label"].as_str()).map(|app| format!(" · {app}"));
    let level = conclusion.and_then(|c| c["level"].as_str()).or_else(|| talk?.level.as_deref());
    let level = level.and_then(held_word).map(|word| format!("  {}", tr(word)));
    let state = state.map(|word| format!(" · {}", tr(word)));
    let chevron = if in_place.is_some() { Some(if shown { " ▴" } else { " ▾" }) } else { id.map(|_| " ›") };
    let mut line = vec![];
    if let Some(lead) = lead {
        line.push(Span::styled(format!("{lead} "), if failed { t.red } else { t.secondary }));
    }
    let peer = talk.and_then(|c| other_side(c, &links, lane, owner)).and_then(|id| app.bots.get(talk?.side_bot(id)));
    if let Some(peer) = peer {
        line.extend([person(app, &peer.id), Span::raw(" ")]);
    }
    // What it was about gives way first, then the name; how it stands and the level never do.
    let after = [&application, &state, &level].into_iter().flatten().map(|s| w(s)).sum::<usize>();
    let before = w(mark) + line.iter().map(|s| w(&s.content)).sum::<usize>();
    let room = width.saturating_sub(before + after + chevron.map_or(0, w));
    let name = truncate(name, room);
    let left = room.saturating_sub(w(&name));
    let topic = topic.map(|topic| truncate(&format!(" · {topic}"), left)).filter(|cut| w(cut) > 4);
    let color = peer.map_or("gray", |p| p.color.as_str());
    line.push(Span::styled(name, if failed { t.red.add_modifier(Modifier::BOLD) } else { name_style(color) }));
    line.extend(application.map(|app| Span::styled(app, t.secondary)));
    line.extend(topic.map(|topic| Span::styled(topic, t.text)));
    line.extend(state.map(|state| Span::styled(state, tone)));
    line.extend(level.map(|level| Span::styled(level, t.secondary)));
    if let Some(chevron) = chevron {
        line.push(Span::styled(chevron, t.dim));
        let wide = u(line.iter().map(|s| w(&s.content)).sum());
        out.buttons.push((from, u(w(mark)), wide, Click::Capsule(first.id.clone())));
    }
    line.insert(0, Span::styled(mark, tone));
    out.lines.push(Line::from(line));
    if let Some(conclusion) = in_place.filter(|_| shown) {
        gap(out);
        let card = Card { failed, ..Card::of(vec![conclusion]) };
        out.lines.extend(card.lines("", true, None, width));
    }
    out.messages.push((first.id.clone(), from, out.lines.len()));
}

/// What each exchange came to stays on the message it ended with, which is picked with it.
pub(super) fn cards(out: &mut Built, app: &App, e: &Entry, width: usize) {
    let mut rounds: Vec<Vec<&Value>> = vec![];
    for report in e.data["reports"].as_array().into_iter().flatten().filter(|report| report["text"].is_string()) {
        match rounds.iter_mut().find(|round| round[0]["through"] == report["through"]) {
            Some(round) => round.push(report),
            None => rounds.push(vec![report]),
        }
    }
    let open = app.open_cards.contains(&e.id);
    let key = fold_key(app, e, open);
    for round in rounds {
        gap(out);
        out.lines.extend(Card::of(round).lines(e.text(), open, key.as_deref(), width));
    }
    if let Some((_, _, to)) = out.messages.last_mut().filter(|(id, ..)| *id == e.id) {
        *to = out.lines.len();
    }
}

/// What one exchange came to: both sides' conclusions of it on one card, the delivered one first.
struct Card<'a> {
    /// None: the card is called Conclusion.
    topic: Option<&'a str>,
    failed: bool,
    parts: Vec<&'a Value>,
}

impl<'a> Card<'a> {
    fn of(parts: Vec<&'a Value>) -> Self {
        Self {
            topic: parts.iter().find_map(|part| part["topic"].as_str()),
            failed: parts.iter().any(|part| part["failed"] == true),
            parts,
        }
    }

    /// What it was about, then for each side whose conclusion it is, what that is held to and its words. `above`: the message
    /// it is under; `open`: a long one shows whole; `key`: the line under a long one.
    fn lines(&self, above: &str, open: bool, key: Option<&str>, width: usize) -> Vec<Line<'static>> {
        let t = theme();
        let indent = [Span::raw("   ")];
        let mark = if self.failed { Span::styled(" × ", t.red) } else { Span::styled(" ✓ ", t.text) };
        let title = self.topic.map_or_else(|| tr("Conclusion").into_owned(), str::to_owned);
        // The fill reaches past the words on the right as on the left.
        let room = width.saturating_sub(1);
        let mut lines = md::wrap(&[Span::styled(title, t.bold)], room, &[mark], &indent);
        for (i, part) in self.parts.iter().enumerate() {
            let text = part["text"].as_str().unwrap_or_default();
            let same = text.trim() == above.trim();
            if i > 0 {
                lines.push(Line::default());
            }
            lines.extend(md::wrap(&self.whose(i, same), room, &indent, &indent));
            if same {
                continue;
            }
            lines.push(Line::default());
            let long = part["foldable"] == true;
            if long && !open {
                lines.extend(md::render(&start_of(text), room, 3));
            } else {
                lines.extend(md::render(text, room, 3));
            }
            if let Some(key) = key.filter(|_| long) {
                lines.push(Line::from(Span::styled(format!("   {key}"), t.dim)));
            }
        }
        with_bg(lines, width, t.band)
    }

    /// Whose conclusion part `i` is, and held below Allow whose words they are and at what level; a topic the title said
    /// already isn't said again.
    fn whose(&self, i: usize, same: bool) -> Vec<Span<'static>> {
        let t = theme();
        let part = self.parts[i];
        let whose = part["to"].as_str().map(|to| {
            if part["delivery"] == "history" {
                format!("{to} · {}", tr("History only"))
            } else if self.topic.is_some() {
                format!("{} → {to}", tr("Conclusion"))
            } else {
                format!("→ {to}")
            }
        });
        let topic = part["topic"].as_str().filter(|topic| Some(*topic) != self.topic).map(str::to_owned);
        let level = part["level"].as_str().and_then(held_word).map(|level| match part["from"].as_str() {
            Some(from) => fill(&tr("From {name}, at {level}"), &[("name", from), ("level", &tr(level))]),
            None => tr(level).into_owned(),
        });
        let same = same.then(|| format!("↑ {}", tr("Same as the message above")));
        let failed = (self.failed && i == 0).then(|| Span::styled(tr("Failed"), t.red));
        let said = [whose, topic, level, same].into_iter().flatten().map(|said| Span::styled(said, t.secondary));
        let mut line = vec![];
        for span in failed.into_iter().chain(said) {
            if !line.is_empty() {
                line.push(Span::styled(" · ", t.secondary));
            }
            line.push(span);
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::Msg;
    use super::super::transcript::build_chat;
    use super::super::transcript::tests::{app_with_bots, link_entry};
    use super::*;
    use serde_json::json;

    fn text(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.to_string().trim_end().to_owned()).collect()
    }

    /// The capsule of `run` in Egan's chat.
    fn drawn(app: &App, run: &[&Entry], width: usize) -> Vec<String> {
        let mut out = Built::default();
        capsule(&mut out, app, "a", "a", run, width);
        assert_eq!(out.messages.len(), 1, "it can be picked");
        text(&out.lines)
    }

    /// Egan's conversation with Owen, `c`, on this computer.
    fn with_conversation(app: &mut App) {
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "Egan ⇄ Owen", "kind": "group",
            "members": ["a", "b"], "conversation": {"level": "allow"}}})));
    }

    #[test]
    fn a_request_between_bots_links_to_their_conversation_and_says_how_it_stands() {
        let mut app = app_with_bots();
        let render = |app: &App, status: &str| {
            let mut out = Built::default();
            capsule(&mut out, app, "a", "a", &[&link_entry(status)], 80);
            out
        };
        let line = |out: &Built| out.lines[0].to_string().trim_end().to_owned();
        let open = render(&app, "sent");
        assert_eq!(open.lines.len(), 1, "who, never what");
        assert_eq!(line(&open), " · Messaged Owen · Working ›");
        assert!(matches!(open.buttons.as_slice(), [(0, 3, _, Click::Capsule(entry))] if entry == "n"));
        assert_eq!(open.messages.len(), 1);
        assert_eq!(line(&render(&app, "completed")), " · Messaged Owen ›");
        let failed = render(&app, "failed");
        assert_eq!(line(&failed), " × Messaged Owen · Failed ›");
        assert_eq!(failed.lines[0].spans[0].style, theme().red);
        let stopped = render(&app, "cancelled");
        assert_eq!(line(&stopped), " · Messaged Owen · Stopped ›");
        assert_eq!(stopped.lines[0].spans[0].style, theme().secondary);

        let mut asked = link_entry("completed");
        asked.data["conversation"]["incoming"] = true.into();
        assert_eq!(drawn(&app, &[&asked], 80), [" · From Owen ›"]);
        assert_eq!(drawn(&app, &[&link_entry("completed"), &asked], 80), [" · 2 messages with Owen ›"]);

        // The conversation itself: not in the roster, a card waiting in it shows on the line.
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c",
            "name": "Egan ⇄ Reviewer", "kind": "group", "members": ["a"], "waiting": 1,
            "conversation": {"level": "ask", "peer": {"id": "reviewer@desk", "name": "Reviewer on desk"}}}})));
        assert_eq!(line(&render(&app, "sent")), " ◆ Messaged Owen · Waiting for you  Ask ›");
        assert!(app.roster().iter().all(|b| b.id != "c"), "a conversation isn't listed");
        assert_eq!(app.author_name(Some("reviewer@desk")), "Reviewer on desk");

        app.show_chat("a", None);
        app.open_conversation("c");
        assert_eq!(app.selected.as_deref(), Some("c"));
        assert!(app.leave_conversation());
        assert_eq!(app.selected.as_deref(), Some("a"));
    }

    #[test]
    fn a_capsule_says_what_was_asked_and_handed_out() {
        let app = app_with_bots();
        let link = |more: Value| {
            let mut row = link_entry("completed");
            let to = row.data["conversation"].as_object_mut().expect("a link");
            to.extend(more.as_object().expect("fields").clone());
            row
        };
        let draw = |run: &[&Entry], width: usize| drawn(&app, run, width);
        let name = "Fix login";
        let asked = link(json!({"name": name, "lead": "asked", "incoming": true, "status": "sent",
            "app": {"label": "Cursor"}}));
        assert_eq!(draw(&[&asked], 80), [" · Asked by Fix login · Cursor · Working ›"]);
        let narrow = draw(&[&asked], 38);
        assert!(narrow[0].ends_with(" · Cursor · Working ›") && w(&narrow[0]) <= 38, "the name gives way: {narrow:?}");
        let mine = link(json!({"name": "Egan", "lead": "asked", "incoming": false}));
        assert_eq!(draw(&[&mine], 80), [" · Asked Egan · Answered ›"]);

        // Handed out work stands as its task does, whatever came of a question on the way.
        let handed = link(json!({"name": name, "lead": "handedOut", "incoming": false}));
        let lost = link(json!({"name": name, "lead": "asked", "incoming": true, "status": "failed"}));
        assert_eq!(draw(&[&handed, &lost], 80), [" · Handed out Fix login ›"]);
    }

    #[test]
    fn a_capsule_in_a_thread_shows_the_mark_of_the_side_it_names() {
        let mut app = app_with_bots();
        // In thread `t` of Egan, `a`: how each conversation leads to it, and whose mark the capsule has.
        let mut mark = |members: Value, peer: Value, link: &Value| {
            app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "c", "name": "A talk",
                "kind": "group", "members": members, "conversation": {"peer": peer}}})));
            other_side(&app.bots["c"], &[link], "t", "a").map(str::to_owned)
        };
        let (asked, answer, messaged) =
            (json!({"lead": "asked", "incoming": false}), json!({"incoming": true}), json!({"incoming": false}));
        let mark_of = |id: &str| Some(id.to_owned());
        assert_eq!(mark(json!(["a", "t"]), Value::Null, &asked), mark_of("a"), "its own bot's chat");
        assert_eq!(mark(json!(["t", "u"]), Value::Null, &answer), mark_of("u"), "another thread");
        assert_eq!(mark(json!(["b", "t"]), Value::Null, &messaged), mark_of("b"), "another bot");
        // Not a side itself: the conversation its task came from, where its own bot answers.
        assert_eq!(mark(json!(["b", "a"]), Value::Null, &asked), mark_of("a"));
        assert_eq!(mark(json!(["b", "a"]), Value::Null, &answer), mark_of("a"));
        assert_eq!(mark(json!(["a", "b"]), Value::Null, &messaged), mark_of("b"), "what its bot wrote for it");
        let app_side = json!({"id": "app:cursor", "name": "Cursor"});
        assert_eq!(mark(json!(["b"]), app_side, &answer), mark_of("b"), "an outside app's thread");
        let away = json!({"id": "b2@desk", "name": "Owen on desk"});
        assert_eq!(mark(json!(["a"]), away, &answer), None, "a bot on another computer has no mark here");
    }

    fn settled(conclusion: &Value) -> Entry {
        let mut row = link_entry("completed");
        row.data = json!({"text": "Settled with Owen: Done.", "conclusion": conclusion});
        row
    }

    #[test]
    fn a_settled_capsule_is_one_line_that_keeps_how_it_ended_and_the_level() {
        let mut app = app_with_bots();
        with_conversation(&mut app);
        let mut conclusion = json!({"conversation": "c", "from": "Owen", "to": "Egan", "topic": "Friday's release",
            "text": "Ship it at three.", "level": "ask"});
        let said = settled(&conclusion);
        assert_eq!(drawn(&app, &[&said], 80), [" · O Owen · Friday's release · Settled  Ask ›"], "never what was said");
        assert_eq!(drawn(&app, &[&link_entry("completed"), &said], 80).len(), 1);
        assert_eq!(drawn(&app, &[&said], 34), [" · O Owen · Frid… · Settled  Ask ›"]);
        assert_eq!(drawn(&app, &[&said], 28), [" · O Owen · Settled  Ask ›"], "too little of it left to say anything");
        assert_eq!(drawn(&app, &[&said], 24), [" · O O… · Settled  Ask ›"], "then the name gives way");
        conclusion["topic"] = json!(null);
        assert_eq!(drawn(&app, &[&settled(&conclusion)], 80), [" · O Owen · Settled  Ask ›"]);
        // A message still open: it hasn't settled yet, whatever an exchange before it came to.
        assert_eq!(drawn(&app, &[&link_entry("sent"), &said], 80), [" · Messaged O Owen · Working  Ask ›"]);

        // Handed out work is named by its task, and ends as its task does.
        let mut handed = link_entry("completed");
        handed.data["conversation"]["lead"] = "handedOut".into();
        assert_eq!(drawn(&app, &[&handed, &said], 80), [" · O Owen · Done  Ask ›"]);
        handed.data["conversation"]["status"] = "failed".into();
        assert_eq!(drawn(&app, &[&handed, &said], 80), [" × O Owen · Failed  Ask ›"]);
        handed.data["conversation"]["status"] = "cancelled".into();
        assert_eq!(drawn(&app, &[&handed, &said], 80), [" · O Owen · Stopped  Ask ›"]);
        conclusion["failed"] = json!(true);
        let failed = settled(&conclusion);
        assert_eq!(drawn(&app, &[&failed], 80), [" × O Owen · Failed  Ask ›"]);
    }

    #[test]
    fn a_conclusion_with_no_conversation_to_open_shows_under_its_capsule() {
        let mut app = app_with_bots();
        let home = |conversation: &str| {
            settled(&json!({"conversation": conversation, "from": "Export", "to": "Egan", "topic": null,
                "text": "Out of disk.", "level": "allow", "failed": true}))
        };
        let (alone, gone) = (home(""), home("c"));
        assert_eq!(drawn(&app, &[&alone], 80), [" × Export · Failed ▾"], "Allow is never written out");
        assert_eq!(drawn(&app, &[&gone], 80), [" × Export · Failed ▾"], "a conversation deleted since");
        app.open_cards.insert("n".into());
        let shown = [" × Export · Failed ▴", "", " × Conclusion", "   Failed · → Egan", "", "   Out of disk."];
        assert_eq!(drawn(&app, &[&alone], 80), shown);
        let mut out = Built::default();
        capsule(&mut out, &app, "a", "a", &[&alone], 80);
        assert!(matches!(out.buttons.as_slice(), [(0, 3, _, Click::Capsule(_))]), "a click folds it again");
        assert_eq!(out.messages, [("n".to_owned(), 0, shown.len())], "the card belongs to it");
    }

    /// Egan and Owen's page with one message that has `reports` on it.
    fn page(said: &str, foldable: bool, reports: &Value) -> App {
        let mut app = app_with_bots();
        with_conversation(&mut app);
        app.on_msg(Msg::Event(json!({"type": "entry", "entry": {"id": "m", "botId": "c", "seq": 1, "kind": "agent",
            "turn": 1, "data": {"text": said, "final": true, "author": "b", "foldable": foldable,
            "hasReports": true, "reports": reports}}})));
        app
    }

    /// The page's lines under the message's own `skip` first ones.
    fn under(app: &App, skip: usize) -> Vec<String> {
        text(&build_chat(app, &app.bots["c"], 80).lines).split_off(skip)
    }

    #[test]
    fn a_card_says_what_it_was_about_whose_conclusion_it_is_and_what_it_was_held_to() {
        let part = |to: &str, from: &str, more: Value| {
            let mut part = json!({"home": to, "to": to, "from": from, "delivery": "home", "topic": "Backups",
                "level": "allow", "text": "Keep **four** weeks.", "through": 3});
            part.as_object_mut().expect("fields").extend(more.as_object().expect("fields").clone());
            part
        };
        let one = part("Egan", "Owen", json!({}));
        let whole = [" ✓ Backups", "   Conclusion → Egan", "", "   Keep four weeks."];
        assert_eq!(under(&page("Fine.", false, &json!([one])), 3), whole);

        // Both sides on this computer: one card, each with a line of its own that says only what differs.
        let kept = part("Owen", "Egan", json!({"delivery": "history", "text": "Four weeks it is."}));
        let both = under(&page("Fine.", false, &json!([one, kept])), 3);
        assert_eq!(both[..4], whole);
        assert_eq!(both[4..], ["", "   Owen · History only", "", "   Four weeks it is."]);
        let other = json!({"delivery": "history", "topic": "Disk space", "level": "ask", "text": "Buy a disk."});
        let differs = under(&page("Fine.", false, &json!([one, part("Owen", "Egan", other)])), 3);
        assert_eq!(differs[5], "   Owen · History only · Disk space · From Egan, at Ask");
        // Held on both sides, each says so: a line that doesn't is at Allow.
        let held =
            ["Egan", "Owen"].map(|to| part(to, if to == "Egan" { "Owen" } else { "Egan" }, json!({"level": "ask"})));
        let held = under(&page("Fine.", false, &json!(held)), 3);
        assert_eq!(held[1], "   Conclusion → Egan · From Owen, at Ask");
        assert_eq!(held[5], "   Conclusion → Owen · From Egan, at Ask");
        // Another exchange that ended on the same message has a card of its own.
        let later = part("Egan", "Owen", json!({"through": 9, "topic": null}));
        let two = under(&page("Fine.", false, &json!([one, later])), 3);
        assert_eq!(two[4..], ["", " ✓ Conclusion", "   → Egan", "", "   Keep four weeks."]);

        let failed = part("Egan", "Export", json!({"failed": true, "text": "Fine."}));
        let app = page("Fine.", false, &json!([failed]));
        let same = "   Failed · Conclusion → Egan · ↑ Same as the message above";
        assert_eq!(under(&app, 3), [" × Backups", same]);
        let built = build_chat(&app, &app.bots["c"], 80);
        assert_eq!(built.lines[3].spans[0].style.fg, theme().red.fg);
        assert!(built.lines[3..].iter().all(|l| l.spans.iter().all(|s| s.style.bg == theme().band.bg)), "one block");
        assert_eq!(built.messages, [("m".to_owned(), 0, 5)], "picked with its message");
    }

    #[test]
    fn a_long_conclusion_folds_apart_from_the_message_above_it() {
        let long = |word: &str| (1..=8).map(|n| format!("{word} {n}")).collect::<Vec<_>>().join("\n");
        let report = json!({"home": "a", "to": "Egan", "from": "Owen", "delivery": "home", "topic": "Backups",
            "level": "allow", "text": long("kept"), "through": 3, "foldable": true});
        let mut app = page(&long("said"), true, &json!([report]));
        let shows = |app: &App| {
            let lines = under(app, 0);
            let has = |words: &str| lines.iter().any(|l| l.contains(words));
            assert!(has("said 6") && has("kept 6"), "the first six lines: {lines:?}");
            (has("said 7"), has("kept 7"), lines.iter().filter(|l| l.contains("o · Show")).cloned().collect::<Vec<_>>())
        };
        let more = [" · o · Show more".to_owned(), "   o · Show more".to_owned()];
        assert_eq!(shows(&app), (false, false, more.to_vec()));
        app.open_cards.insert("m".into());
        assert_eq!(shows(&app), (false, true, more[..1].to_vec()), "a capsule led here: the message stays folded");
        app.unfolded.insert("m".into());
        let less = [" · o · Show less".to_owned(), "   o · Show less".to_owned()];
        assert_eq!(shows(&app), (true, true, less.to_vec()));
    }

    #[test]
    fn a_folded_text_is_its_first_lines_or_characters() {
        assert_eq!(start_of("a\nb"), "a\nb");
        assert_eq!(start_of(&"x\n".repeat(9)), ["x"; 6].join("\n"));
        assert_eq!(start_of(&"字".repeat(700)), format!("{}…", "字".repeat(600)));
    }
}
