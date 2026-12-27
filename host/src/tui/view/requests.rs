//! Answered requests in a chat or a thread: each one line that says what it did, the ones with nothing between them one
//! line for all, which open to what was asked and how it was answered.

use ratatui::style::Style;
use ratatui::text::{Line, Span};
use serde_json::Value;

use super::super::app::{App, Bot, Click, Entry};
use super::super::l10n::{fill, tr};
use super::super::md::{self, truncate, width as w};
use super::buffer::u;
use super::permission::{outcome_label, remote_computer, shown_tool_title, whole_request};
use super::style::theme;
use super::time::clock;
use super::transcript::{Built, gap};
use crate::agent::bot::NETWORK;

/// How an answered request stands out; none of these for the usual one, allowed once and done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Failed,
    Denied,
    Never,
    Always,
    Conversation,
    Answered,
    Cancelled,
    Expired,
    /// The last host's card, whose request the agent sent again to this one: its new card is below.
    Again,
}

impl State {
    fn of(e: &Entry) -> Option<Self> {
        match e.data["status"].as_str() {
            Some("cancelled") => return Some(Self::Cancelled),
            Some("answered") => {}
            _ if e.data["askedAgain"] == true => return Some(Self::Again),
            _ => return Some(Self::Expired),
        }
        if e.data["failed"] == true {
            return Some(Self::Failed);
        }
        match chosen(e).map(|(_, kind)| kind).as_deref() {
            Some("allow_once") => None,
            Some("allow_conversation") => Some(Self::Conversation),
            Some("allow_always") => Some(Self::Always),
            Some("reject_once") => Some(Self::Denied),
            Some("reject_always") => Some(Self::Never),
            _ => Some(Self::Answered),
        }
    }

    /// Whether the call went ahead with the user's yes.
    fn ran(state: Option<Self>) -> bool {
        !matches!(state, Some(Self::Denied | Self::Never | Self::Cancelled | Self::Expired | Self::Again))
    }

    fn words(self) -> &'static str {
        match self {
            Self::Failed => "Failed",
            Self::Denied => "Denied",
            Self::Never => "Never allowed",
            Self::Always => "Always allowed",
            Self::Conversation => "Allowed for this conversation",
            Self::Answered => "Answered",
            Self::Cancelled => "Cancelled",
            Self::Expired => "Expired",
            Self::Again => "Asked again below",
        }
    }

    fn style(self) -> Style {
        let t = theme();
        match self {
            Self::Failed => t.red,
            Self::Denied | Self::Never => t.text,
            _ => t.dim,
        }
    }
}

/// The name and kind of the option a request was answered with.
fn chosen(e: &Entry) -> Option<(String, String)> {
    let selected = e.data["selected"].as_str()?;
    e.options().into_iter().find(|(id, ..)| id == selected).map(|(_, name, kind)| (name, kind))
}

/// What a request did: the host's sentence for a tool's call, what its `summary` says, else its title.
pub(super) fn request_words(data: &Value) -> String {
    let summary = &data["summary"];
    match summary["text"].as_str().filter(|_| data["tool"].is_null() && data[NETWORK].is_null()) {
        Some(text) if summary["kind"] == "phrase" => sentence(text),
        Some(text) => text.to_owned(),
        None => shown_tool_title(data, "Use a tool").trim_matches('`').to_owned(),
    }
}

/// The host's sentence of what a request did, in the app's language. `tr` can't tell one with this few words of its own
/// from free text, so its phrase is named here.
fn sentence(text: &str) -> String {
    if let Some(file) = text.strip_prefix("Edit ") {
        return fill(&tr("Edit {file}"), &[("file", file)]);
    }
    if let Some(page) = text.strip_prefix("Read ") {
        return fill(&tr("Read {page}"), &[("page", page)]);
    }
    tr(text).into_owned()
}

/// What requests with nothing between them did: how many ran, then how many ended otherwise, the failed first.
fn run_words(run: &[&Entry]) -> (String, Vec<(String, Style)>) {
    let states: Vec<_> = run.iter().map(|e| State::of(e)).collect();
    let done: Vec<_> = run.iter().zip(&states).filter(|(_, state)| State::ran(**state)).map(|(e, _)| e).collect();
    let is_command =
        |e: &&&Entry| e.data["command"].as_str().is_some_and(|c| !c.is_empty()) && e.data["tool"].is_null();
    let commands = done.iter().all(is_command);
    let counted = |words: &str, count: usize| fill(&tr(words), &[("count", &count.to_string())]);
    let title = match (done.len(), commands) {
        (0, _) => counted("{count} tool requests", run.len()),
        (1, true) => tr("Ran 1 command").into_owned(),
        (1, false) => tr("Used 1 tool").into_owned(),
        (n, true) => counted("Ran {count} commands", n),
        (n, false) => counted("Used {count} tools", n),
    };
    let ends: [(&str, &[State]); 5] = [
        ("{count} failed", &[State::Failed]),
        ("{count} denied", &[State::Denied, State::Never]),
        ("{count} always allowed", &[State::Always]),
        ("{count} cancelled", &[State::Cancelled]),
        ("{count} expired", &[State::Expired, State::Again]),
    ];
    let ends = ends.into_iter().filter_map(|(words, same)| {
        let count = states.iter().flatten().filter(|state| same.contains(state)).count();
        (count > 0).then(|| (counted(words, count), same[0].style()))
    });
    (title, ends.collect())
}

/// A request's own words and how it stands out, if it does.
fn one_words(e: &Entry) -> (String, Vec<(String, Style)>) {
    let end = State::of(e).map(|state| (tr(state.words()).into_owned(), state.style()));
    (request_words(&e.data), end.into_iter().collect())
}

/// A request's own line.
fn one_line(e: &Entry, chevron: &'static str, width: usize) -> Line<'static> {
    let diffs = e.data["diffs"].as_array().map_or(&[][..], Vec::as_slice);
    request_line(one_words(e), diffs, e.created_at, chevron, width)
}

/// One line: what was done, the lines its change adds and removes, what stands out, when, and `chevron`. Its words give
/// way first; what stands out is never cut.
fn request_line(
    (words, ends): (String, Vec<(String, Style)>),
    diffs: &[Value],
    at: i64,
    chevron: &'static str,
    width: usize,
) -> Line<'static> {
    let t = theme();
    let changes = (!diffs.is_empty()).then(|| {
        let sum = |key: &str| diffs.iter().filter_map(|d| d[key].as_u64()).sum::<u64>();
        [
            Span::styled(format!("  +{}", sum("added")), t.added),
            Span::styled(format!(" −{}", sum("removed")), t.removed),
        ]
    });
    let mut after: Vec<Span<'static>> = changes.into_iter().flatten().collect();
    after.extend(ends.into_iter().map(|(words, style)| Span::styled(format!(" · {words}"), style)));
    after.push(Span::styled(format!(" · {}{chevron}", clock(at)), t.dim));
    let room = width.saturating_sub(w(MARK) + after.iter().map(|s| w(&s.content)).sum::<usize>());
    let mut line = vec![Span::styled(MARK, t.dim), Span::styled(truncate(&words, room), t.secondary)];
    line.extend(after);
    Line::from(line)
}

/// Before a line: the conversation capsules' own, so the words of both line up.
const MARK: &str = " · ";

/// The lines of answered requests with nothing between them, oldest first: one line, which a click or `o` opens to what
/// each asked.
pub(super) fn request_run(out: &mut Built, app: &App, b: &Bot, run: &[&Entry], width: usize) {
    let (Some(first), Some(last)) = (run.first(), run.last()) else { return };
    let open = app.unfolded.contains(&first.id);
    gap(out);
    let from = out.lines.len();
    let chevron = if open { " ▴" } else { " ▾" };
    let line = if run.len() == 1 {
        one_line(first, chevron, width)
    } else {
        request_line(run_words(run), &[], last.created_at, chevron, width)
    };
    out.buttons.push((from, u(w(MARK)), u(line.width().saturating_sub(w(MARK))), Click::Requests(first.id.clone())));
    out.lines.push(line);
    for e in run.iter().filter(|_| open) {
        if run.len() > 1 {
            let line = one_line(e, "", width.saturating_sub(2));
            out.lines.push(Line::from([vec![Span::raw("  ")], line.spans].concat()));
        }
        opened(out, app, b, e, width);
    }
    out.messages.push((first.id.clone(), from, out.lines.len()));
}

/// What a request asked, whole, why it failed when it did, then how it was answered and where.
fn opened(out: &mut Built, app: &App, b: &Bot, e: &Entry, width: usize) {
    let t = theme();
    let bar = || Span::styled("   │ ", t.dim);
    let inner = width.saturating_sub(w("   │ ")).max(20);
    let wrapped =
        |text: String, style| md::wrap(&[Span::styled(text, style)], inner, &[], &[]).into_iter().map(|l| l.spans);
    let mut lines = whole_request(app, e, b, inner);
    // interface-text-ok: what the command itself wrote
    for line in e.data["error"].as_str().unwrap_or_default().lines() {
        lines.extend(wrapped(line.replace('\t', "    "), t.secondary));
    }
    let place = remote_computer(&e.data).or_else(|| e.data["thread"]["title"].as_str()).map(str::to_owned);
    let caption = [Some(ending(e)), place].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    lines.extend(wrapped(caption, t.dim));
    out.lines.extend(lines.into_iter().map(|line| Line::from([vec![bar()], line].concat())));
}

/// How a request was answered: plain for a yes or a no given once, else the chosen option's own words, which alone say
/// how far it reaches.
fn ending(e: &Entry) -> String {
    let answered = chosen(e).filter(|_| e.data["status"] == "answered");
    match answered.as_ref().map(|(name, kind)| (name, kind.as_str())) {
        Some((_, "allow_once")) => tr("Allowed").into_owned(),
        Some((_, "reject_once")) => tr("Denied").into_owned(),
        Some((name, kind)) => outcome_label(name, kind),
        None => State::of(e).map(|state| tr(state.words()).into_owned()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::l10n::set_language;
    use super::*;
    use serde_json::json;

    fn entry(id: &str, more: &Value) -> Entry {
        let mut data = json!({"status": "answered", "selected": "y", "title": "`npm test`", "command": "npm test",
            "options": [{"optionId": "y", "name": "Yes", "kind": "allow_once"},
                {"optionId": "n", "name": "No", "kind": "reject_once"},
                {"optionId": "a", "name": "Always allow `npm test`", "kind": "allow_always"}]});
        data.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
        let entry = json!({"id": id, "botId": "a", "seq": 1, "kind": "permission", "data": data});
        Entry::parse(&entry).expect("an entry parses").1
    }

    /// The lines of requests with `each` in their data, and how many of them take a click.
    fn lines(open: bool, each: &[Value]) -> (Vec<String>, usize) {
        let mut app = crate::tui::app::test_app();
        let bot = Bot::parse(&json!({"id": "a", "name": "Ada"})).expect("a bot with an id parses");
        if open {
            app.unfolded.insert("e0".into());
        }
        let entries: Vec<Entry> = each.iter().enumerate().map(|(i, more)| entry(&format!("e{i}"), more)).collect();
        let mut out = Built::default();
        request_run(&mut out, &app, &bot, &entries.iter().collect::<Vec<_>>(), 80);
        (out.lines.iter().map(ToString::to_string).collect(), out.buttons.len())
    }

    #[tokio::test]
    async fn one_request_says_what_it_did_and_how_it_ended_only_when_it_stands_out() {
        let one = |more: Value| lines(false, &[more]).0.join("\n");
        let plain = one(json!({}));
        assert!(plain.starts_with(" · npm test · ") && plain.ends_with(" ▾"), "{plain}");
        assert!(!plain.contains("Yes") && !plain.contains("Allowed"), "{plain}");
        assert!(one(json!({"summary": {"kind": "note", "text": "Run the tests"}})).starts_with(" · Run the tests · "));
        for (more, end) in [
            (json!({"failed": true}), "Failed"),
            (json!({"selected": "n"}), "Denied"),
            (json!({"selected": "a"}), "Always allowed"),
            (json!({"status": "expired"}), "Expired"),
            (json!({"status": "expired", "askedAgain": true}), "Asked again below"),
            (json!({"status": "cancelled"}), "Cancelled"),
        ] {
            assert!(one(more).contains(&format!("npm test · {}", tr(end))), "{end}");
        }
        let long = one(json!({"selected": "n", "summary": {"kind": "note", "text": "word ".repeat(40)}}));
        assert!(long.contains('…') && long.contains(&*tr("Denied")), "its words give way: {long}");
    }

    #[test]
    fn the_hosts_sentences_read_in_the_apps_language_however_few_their_words() {
        let previous = set_language("zh");
        let words = |text: &str| request_words(&json!({"summary": {"kind": "phrase", "text": text}}));
        assert_eq!(
            ["Edit notes.md", "Read docs.example.com", "Delete notes.md", "Change 3 files"].map(words),
            ["编辑 notes.md", "读取 docs.example.com", "删除 notes.md", "改了 3 个文件"]
        );
        set_language(previous);
    }

    #[tokio::test]
    async fn neighbours_are_one_line_with_what_stands_out_and_open_to_each_one() {
        let run = [
            json!({}),
            json!({"failed": true, "error": "2 tests failed"}),
            json!({"selected": "n"}),
            json!({"selected": "a"}),
        ];
        let (folded, clicks) = lines(false, &run);
        assert_eq!((folded.len(), clicks), (1, 1), "{folded:?}");
        assert!(folded[0].starts_with(" · Ran 3 commands · 1 failed · 1 denied · 1 always allowed · "), "{folded:?}");
        let (open, clicks) = lines(true, &run);
        assert_eq!(clicks, 1);
        assert_eq!(open.iter().filter(|l| l.contains("$ npm test")).count(), 4, "{open:?}");
        for want in ["2 tests failed", "│ Allowed", "│ Denied", "│ Always allow `npm test`"] {
            assert!(open.iter().any(|l| l.contains(want)), "{want}: {open:?}");
        }
        let used = lines(false, &[json!({}), json!({"command": null})]).0;
        assert!(used[0].starts_with(" · Used 2 tools · "), "{used:?}");
        let none = lines(false, &[json!({"status": "expired"}), json!({"status": "cancelled"})]).0;
        assert!(none[0].starts_with(" · 2 tool requests · 1 cancelled · 1 expired · "), "{none:?}");
    }
}
