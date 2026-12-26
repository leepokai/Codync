//! Permission cards and their decided lines.

use ratatui::style::Modifier;
use ratatui::text::{Line, Span};

use super::super::app::{App, Bot, Click, Entry, tilde};
use super::super::l10n::{self, fill, tr};
use super::super::md::{self, truncate, width as w};
use super::buffer::u;
use super::style::{spin, theme};
use super::time::clock;
use super::transcript::Built;
use crate::agent::bot::NETWORK;
use crate::chat::decision::{Answers, Status};

/// An answer's label: the agent's own name for it, since only its words say the real scope ("Always allow
/// `create_issue`"); Codync's standard label for its kind, in the app's language, only when the name is blank or the
/// kind is Codync's own (a network card's, named for apps that don't know it).
fn option_label(name: &str, kind: &str) -> String {
    if kind == "allow_conversation" {
        return tr("Allow for this conversation").into_owned();
    }
    native_or(name, || match kind {
        "allow_once" => Some("Allow once"),
        "allow_always" => Some("Always allow"),
        "reject_once" => Some("Deny"),
        "reject_always" => Some("Never"),
        _ => None,
    })
}

/// What a decided card says was answered: the chosen option's own name, or Codync's outcome words when it has none.
fn outcome_label(name: &str, kind: &str) -> String {
    if kind == "allow_conversation" {
        return tr("Allowed for this conversation").into_owned();
    }
    native_or(name, || match kind {
        "allow_once" => Some("Allowed once"),
        "allow_always" => Some("Always allowed"),
        "reject_once" => Some("Denied"),
        "reject_always" => Some("Never allowed"),
        _ => Some("Answered"),
    })
}

fn native_or(name: &str, standard: impl FnOnce() -> Option<&'static str>) -> String {
    let name = name.trim();
    if !name.is_empty() {
        return name.to_owned();
    }
    standard().map(|label| tr(label).into_owned()).unwrap_or_default()
}

/// Keys printed on approval buttons: y / a / n for the usual kinds, digits otherwise.
fn option_keys(opts: &[(String, String, String)]) -> Vec<String> {
    let mut used = vec![];
    opts.iter()
        .enumerate()
        .map(|(i, (_, _, kind))| {
            let k = match kind.as_str() {
                "allow_once" => "y",
                "allow_always" => "a",
                "reject_once" | "reject_always" => "n",
                _ => "",
            };
            let k = if k.is_empty() || used.contains(&k) { (i + 1).to_string() } else { k.to_owned() };
            if k.len() == 1 && k.chars().all(char::is_alphabetic) {
                used.push(match k.as_str() {
                    "y" => "y",
                    "a" => "a",
                    _ => "n",
                });
            }
            k
        })
        .collect()
}

/// A bot's choice card (`request_decision`): the bot's name heads it, its question in bold, then a button per option
/// (the suggested one marked) and a pointer to the message box for the user's own words. A thread's card says where it
/// comes from and has no such pointer: a typed message is for the bot in the chat, and only a pick answers the thread.
pub(super) fn decision_card(out: &mut Built, app: &App, e: &Entry, b: &Bot, width: usize) {
    let t = theme();
    let answering = app.answering.get(&e.id);
    let bw = width.saturating_sub(1).max(20);
    let inner = bw.saturating_sub(4);
    card_head(out, &format!(" ◆ {} ", truncate(&b.name, inner.saturating_sub(4))), bw);
    let from = background_line(e);
    if let Some(from) = &from {
        card_row(out, vec![Span::styled(truncate(from, inner), t.dim)], inner);
    }
    for l in md::wrap(&[Span::styled(e.question(), t.text.add_modifier(Modifier::BOLD))], inner, &[], &[]) {
        card_row(out, l.spans, inner);
    }
    card_row(out, vec![], inner);
    let recommended = e.data["recommended"].as_u64().and_then(|i| usize::try_from(i).ok());
    for (i, option) in e.choices().iter().enumerate() {
        let number = format!("F{}", i + 1);
        let key = format!(" {} ", if answering == Some(option) { spin(app) } else { number.as_str() });
        let suggested = recommended == Some(i);
        let mut label = e.choice_label(option);
        if suggested {
            label = format!("{label} · {}", tr("Suggested"));
        }
        label.push(' ');
        let style = if answering.is_some_and(|a| a != option) {
            t.dim.patch(t.btn)
        } else if suggested || i == 0 {
            t.btn_primary
        } else {
            t.text.patch(t.btn)
        };
        let content = [Span::styled(key, style.add_modifier(Modifier::BOLD)), Span::styled(label, style)];
        for line in md::wrap(&content, inner, &[], &[]) {
            let li = out.lines.len();
            card_row(out, line.spans, inner);
            out.buttons.push((li, 3, u(inner), Click::Option { entry: e.id.clone(), option: option.clone() }));
        }
    }
    // The message box below takes the user's own words, unless only an option answers the card.
    if from.is_none() && Answers::of(&e.data) == Answers::OptionsOrOwnWords {
        card_row(out, vec![Span::styled(format!(" ↓ {}", tr("Something else")), t.dim)], inner);
    }
    card_foot(out, bw);
}

/// The head line of a card, in the approval card's amber box.
fn card_head(out: &mut Built, head: &str, bw: usize) {
    let t = theme();
    let side = bw.saturating_sub(w(head) + 3);
    out.lines.push(Line::from(vec![
        Span::raw(" "),
        Span::styled("╭─", t.amber),
        Span::styled(head.to_owned(), t.amber.add_modifier(Modifier::BOLD)),
        Span::styled(format!("{}╮", "─".repeat(side)), t.amber),
    ]));
}

/// One line inside a card.
fn card_row(out: &mut Built, content: Vec<Span<'static>>, inner: usize) {
    let t = theme();
    let used: usize = content.iter().map(|s| w(&s.content)).sum();
    let mut spans = vec![Span::raw(" "), Span::styled("│ ", t.amber)];
    spans.extend(content);
    spans.push(Span::raw(" ".repeat(inner.saturating_sub(used))));
    spans.push(Span::styled(" │", t.amber));
    out.lines.push(Line::from(spans));
}

/// The card's last line.
fn card_foot(out: &mut Built, bw: usize) {
    let t = theme();
    out.lines.push(Line::from(vec![
        Span::raw(" "),
        Span::styled(format!("╰{}╯", "─".repeat(bw.saturating_sub(2))), t.amber),
    ]));
}

/// A choice card's line once it is decided: what the user picked, or that it went before they did. Under it, while the
/// agent hasn't read the answer, that it will, with the key that hands it over now when `S` does (`Built::sends_now`).
pub(super) fn chosen_line(out: &mut Built, e: &Entry) {
    let t = theme();
    let (g, gs, what) = match (Status::of(&e.data), e.data["selected"].as_str()) {
        (Some(Status::Answered), Some(chosen)) if e.data["forUser"].is_object() => {
            ("✓", t.green, format!("{} · {}", e.choice_label(chosen), tr("Answered for you")))
        }
        (Some(Status::Answered), Some(chosen)) => ("✓", t.green, e.choice_label(chosen)),
        _ if e.data["askedAgain"] == true => ("·", t.dim, tr("Asked again below").into_owned()),
        _ => ("·", t.dim, tr("No answer — the bot moved on").into_owned()),
    };
    out.lines.push(Line::from(vec![
        Span::styled(format!(" {g} "), gs),
        Span::styled(what, t.secondary),
        Span::styled(format!(" · {}", truncate(&e.question(), 60)), t.dim),
        Span::styled(format!(" · {}", clock(e.created_at)), t.dim),
    ]));
    if e.answer_waits() {
        let sends = out.sends_now.as_ref() == Some(&e.id);
        let key = if sends { format!(" · {}", l10n::keys("S send now")) } else { String::new() };
        let waits = format!("   ↳ {}{key}", tr("The bot reads it once this turn ends"));
        out.lines.push(Line::from(Span::styled(waits, t.dim)));
    }
}

/// Where what came to the chat from elsewhere is from: `Work · <its task's title>` for what a thread posts there (a card, a
/// file, an artifact), `Conversation · <whom it is with>` for a choice card from one; none for the chat's own.
pub(super) fn background_line(e: &Entry) -> Option<String> {
    if let Some(thread) = e.data["thread"]["title"].as_str() {
        return Some(format!("{} · {thread}", tr("Work")));
    }
    let with = e.data["page"]["name"].as_str()?;
    Some(format!("{} · {with}", tr("Conversation")))
}

/// What a tool call or approval is shown as: its label's sentence, else the agent's own title.
pub(super) fn tool_title(data: &serde_json::Value) -> Option<&str> {
    data["tool"]["title"].as_str().or_else(|| data["title"].as_str())
}

/// A call's title as every row shows it: in the app's language (`fallback` when it has none), and for one of the
/// `remote` tools, the computer it worked on beside it (`Read a file · vps`).
pub(super) fn shown_tool_title(data: &serde_json::Value, fallback: &str) -> String {
    if let Some(host) = data[NETWORK]["host"].as_str() {
        return fill(&tr("Connect to {host}"), &[("host", host)]);
    }
    let title = tr(tool_title(data).unwrap_or(fallback)).into_owned();
    match remote_computer(data) {
        Some(computer) => format!("{title} · {computer}"),
        None => title,
    }
}

/// The computer a call of the `remote` server names (`input.computer`).
fn remote_computer(data: &serde_json::Value) -> Option<&str> {
    let remote = data["tool"]["server"] == "remote";
    remote.then(|| data["input"]["computer"].as_str()).flatten().filter(|c| !c.trim().is_empty())
}

/// The lines of a request a small terminal still shows together with its answers; a longer one says above them that
/// it goes on.
const MOST_AT_A_GLANCE: usize = 10;

/// The whole request a card asks about, wrapped, never cut: its command, each file's change, its arguments and its own
/// text. It is what the answer is about.
fn whole_request(out: &mut Built, app: &App, e: &Entry, b: &Bot, inner: usize) {
    let t = theme();
    let home = app.home.as_str();
    let wrapped = |out: &mut Built, text: &str, style, first: &'static str| {
        let rest = " ".repeat(w(first));
        let marks = [vec![Span::styled(first, t.dim)], vec![Span::raw(rest)]];
        for line in md::wrap(&[Span::styled(text.replace('\t', "    "), style)], inner, &marks[0], &marks[1]) {
            card_row(out, line.spans, inner);
        }
    };
    if let Some(cmd) = e.data["command"].as_str().filter(|c| !c.is_empty()) {
        wrapped(out, cmd, t.bold, "$ ");
        let cwd = tilde(e.data["cwd"].as_str().unwrap_or(&b.cwd), home);
        wrapped(out, &fill(&tr("in {path}"), &[("path", &cwd)]), t.dim, "  ");
    }
    for d in e.data["diffs"].as_array().into_iter().flatten() {
        wrapped(out, &tilde(d["path"].as_str().unwrap_or_default(), home), t.bold, "");
        let stat = format!("+{} −{}", d["added"].as_u64().unwrap_or(0), d["removed"].as_u64().unwrap_or(0));
        card_row(out, vec![Span::styled(stat, t.secondary)], inner);
        for l in d["patch"].as_str().unwrap_or_default().lines() {
            let style = match l.chars().next() {
                Some('+') => t.added,
                Some('-') => t.removed,
                _ => t.secondary,
            };
            wrapped(out, l, style, "");
        }
    }
    if e.data[NETWORK].is_object() {
        wrapped(out, &tr("Not on its allowlist"), t.secondary, "");
        return;
    }
    // A card from before 2.65.0 has only `input`.
    let arguments = e.data["arguments"].as_object().or_else(|| e.data["input"].as_object());
    for (name, value) in arguments.into_iter().flatten() {
        let value = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
        wrapped(out, &format!("{name}: {value}"), t.secondary, "");
    }
    if let Some(detail) = e.data["detail"].as_str().filter(|d| !d.trim().is_empty()) {
        // One of Codync's own cards says it in the terminal's language, an agent's request as it came.
        let detail = if e.data["actionKind"].is_string() { tr(detail) } else { detail.into() };
        wrapped(out, &detail, t.secondary, "");
    }
    // What the host says about it: that the agent didn't say which action of its script asks.
    for line in e.data["note"].as_str().unwrap_or_default().lines() {
        wrapped(out, &tr(line), t.text, "");
    }
}

pub(super) fn permission_card(out: &mut Built, app: &App, e: &Entry, b: &Bot, width: usize) {
    let t = theme();
    if e.is_grant_request() {
        return grant_card(out, app, e, width);
    }
    // The option whose answer is on its way: it spins, the others dim.
    let answering = app.answering.get(&e.id);
    let bw = width.saturating_sub(1).max(20);
    let inner = bw.saturating_sub(4);
    let title = shown_tool_title(&e.data, "Use a tool");
    let template = tr("{name} wants to: {title}");
    let name = truncate(&b.name, inner / 2);
    let room = inner.saturating_sub(w(&fill(&template, &[("name", &name), ("title", "")])) + 4);
    let head = format!(" ◆ {} ", fill(&template, &[("name", &name), ("title", &truncate(&title, room))]));
    card_head(out, &head, bw);
    if let Some(from) = background_line(e) {
        card_row(out, vec![Span::styled(truncate(&from, inner), t.dim)], inner);
    }
    let asked = out.lines.len();
    // What the head has no room for: an answer is never about half a sentence. A command follows whole anyway.
    if w(&title) > room && e.data["command"] != title.as_str() {
        for line in md::wrap(&[Span::styled(title, t.bold)], inner, &[], &[]) {
            card_row(out, line.spans, inner);
        }
    }
    whole_request(out, app, e, b, inner);
    let shown = out.lines.len() - asked;
    if shown > MOST_AT_A_GLANCE {
        let above = fill(&tr("{count} lines above: scroll up to see all of it"), &[("count", &shown.to_string())]);
        card_row(out, vec![], inner);
        for line in md::wrap(&[Span::styled(format!("↑ {above}"), t.amber)], inner, &[], &[]) {
            card_row(out, line.spans, inner);
        }
    }
    card_row(out, vec![], inner);
    // The answers as the choice card's rows, one tone, each with its key.
    let opts = e.options();
    let keys = option_keys(&opts);
    for (i, (id, name, kind)) in opts.iter().enumerate() {
        let key = format!(" {} ", if answering == Some(id) { spin(app) } else { keys[i].as_str() });
        let style = if answering.is_some_and(|a| a != id) { t.dim.patch(t.btn) } else { t.text.patch(t.btn) };
        let content = [
            Span::styled(key, style.add_modifier(Modifier::BOLD)),
            Span::styled(format!("{} ", option_label(name, kind)), style),
        ];
        for line in md::wrap(&content, inner, &[], &[]) {
            let li = out.lines.len();
            card_row(out, line.spans, inner);
            out.buttons.push((li, 3, u(inner), Click::Option { entry: e.id.clone(), option: id.clone() }));
        }
    }
    card_row(out, vec![Span::styled(l10n::keys("N reject and say why"), t.dim)], inner);
    card_foot(out, bw);
}

/// Another computer's bot asking to use this computer: who asks for what, a line for what each grant gives, then
/// `a` Allow and `d` Decline. Nothing is granted until someone answers here.
fn grant_card(out: &mut Built, app: &App, e: &Entry, width: usize) {
    let t = theme();
    let answering = app.answering.get(&e.id);
    let bw = width.saturating_sub(1).max(20);
    let inner = bw.saturating_sub(4);
    card_head(out, &format!(" ◆ {} ", tr("Other computers")), bw);
    let words = |key: &str| tr(e.data[key].as_str().unwrap_or_default()).into_owned();
    for l in md::wrap(&[Span::styled(words("title"), t.bold)], inner, &[], &[]) {
        card_row(out, l.spans, inner);
    }
    for l in md::wrap(&[Span::styled(words("detail"), t.secondary)], inner, &[], &[]) {
        card_row(out, l.spans, inner);
    }
    card_row(out, vec![], inner);
    for (id, _, kind) in e.options() {
        let (key, label) = if kind.starts_with("allow") { ("a", "Allow") } else { ("d", "Decline") };
        let key = format!(" {} ", if answering == Some(&id) { spin(app) } else { key });
        let style = if answering.is_some_and(|a| *a != id) { t.dim.patch(t.btn) } else { t.text.patch(t.btn) };
        let content =
            vec![Span::styled(key, style.add_modifier(Modifier::BOLD)), Span::styled(format!("{} ", tr(label)), style)];
        let li = out.lines.len();
        card_row(out, content, inner);
        out.buttons.push((li, 3, u(inner), Click::Option { entry: e.id.clone(), option: id }));
    }
    card_foot(out, bw);
}

pub(super) fn decided_line(out: &mut Built, e: &Entry) {
    let t = theme();
    let title = shown_tool_title(&e.data, "Use a tool");
    let sel = e.data["selected"].as_str();
    let chosen = sel.and_then(|s| e.options().into_iter().find(|o| o.0 == s));
    let (g, gs, what) = match (e.data["status"].as_str(), chosen) {
        (Some("answered"), Some((_, name, kind))) if kind.starts_with("allow") => {
            ("✓", t.green, outcome_label(&name, &kind))
        }
        (Some("answered"), Some((_, name, kind))) => ("×", t.red, outcome_label(&name, &kind)),
        // The last host's card, whose request the agent sent again to this one: its new card is below.
        (Some("expired"), _) if e.data["askedAgain"] == true => ("·", t.dim, tr("Asked again below").into_owned()),
        (Some("expired"), _) => ("·", t.dim, tr("Expired — the agent moved on").into_owned()),
        _ => ("·", t.dim, tr("Cancelled").into_owned()),
    };
    out.lines.push(Line::from(vec![
        Span::styled(format!(" {g} "), gs),
        Span::styled(what, t.secondary),
        Span::styled(format!(" · {title}"), t.dim),
        Span::styled(format!(" · {}", clock(e.created_at)), t.dim),
    ]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_tool_names_the_computer_it_worked_on() {
        use serde_json::json;
        let remote = json!({"tool": {"server": "remote", "title": "Run a command"}, "input": {"computer": "vps"}});
        assert_eq!(shown_tool_title(&remote, "Tool"), "Run a command · vps");
        let local = json!({"tool": {"server": "chat", "title": "Add a task"}, "input": {"computer": "vps"}});
        assert_eq!(shown_tool_title(&local, "Tool"), "Add a task", "only the remote tools name a computer");
        assert_eq!(shown_tool_title(&json!({}), "Tool"), "Tool");
    }

    /// Another computer's bot asking for a grant here (`actionKind: remoteGrant`): its own card, with what it asks,
    /// what each grant gives, and `a` Allow / `d` Decline.
    #[tokio::test]
    async fn a_grant_request_card_shows_what_it_asks_and_allow_or_decline() {
        use serde_json::json;
        let app = crate::tui::app::test_app();
        let bot = Bot::parse(&json!({"id": "lead", "name": "Lead"})).expect("a bot with an id parses");
        let card = |action_kind: &str| {
            let data = json!({"title": "lead on laptop asks to use this computer: Files, Shell", "toolKind": "other",
                "command": null, "diffs": [], "action": "a1", "actionKind": action_kind, "status": "pending",
                "detail": "Files: reads and changes files in /srv/app.\nShell: runs commands on this computer as you.",
                "options": [{"optionId": "allow", "name": "", "kind": "allow_once"},
                            {"optionId": "deny", "name": "", "kind": "reject_once"}]});
            let entry = json!({"id": "p", "botId": "lead", "seq": 1, "kind": "permission", "data": data});
            let (_, e) = Entry::parse(&entry).expect("an entry parses");
            let mut out = Built::default();
            permission_card(&mut out, &app, &e, &bot, 60);
            (out.lines.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"), out.buttons.len())
        };
        let (text, buttons) = card("remoteGrant");
        for want in
            ["Other computers", "asks to use this computer", "/srv/app", "runs commands", " a Allow", " d Decline"]
        {
            assert!(text.contains(want), "{want}: {text}");
        }
        assert!(!text.contains("wants to") && !text.contains("say why"), "{text}");
        assert_eq!(buttons, 2);
        let (other, _) = card("devServer");
        assert!(other.contains("Lead wants to"), "another action's card stays an approval: {other}");
    }

    #[tokio::test]
    async fn a_waiting_card_shows_the_whole_request_and_says_when_it_goes_on_above() {
        use serde_json::json;
        let app = crate::tui::app::test_app();
        let bot = Bot::parse(&json!({"id": "a", "name": "Ada"})).expect("a bot with an id parses");
        let card = |data: serde_json::Value| {
            let entry = json!({"id": "p", "botId": "a", "seq": 1, "kind": "permission", "data": data});
            let (_, e) = Entry::parse(&entry).expect("an entry parses");
            let mut out = Built::default();
            permission_card(&mut out, &app, &e, &bot, 60);
            out.lines.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
        };
        let command = (1..=30).map(|n| format!("echo step-{n}")).collect::<Vec<_>>().join("\n");
        let long = card(json!({"status": "pending", "title": command, "command": command, "options": []}));
        assert!((1..=30).all(|n| long.contains(&format!("echo step-{n}"))), "{long}");
        let above = |count: &str| fill(&tr("{count} lines above: scroll up to see all of it"), &[("count", count)]);
        assert!(long.contains(&above("31")), "its command and its folder: {long}");

        let wide = format!("+{}END", "x".repeat(200));
        let patch = (1..=20).map(|n| format!("+line-{n}")).chain([wide]).collect::<Vec<_>>().join("\n");
        let diffs: Vec<_> = (1..=4)
            .map(|n| json!({"path": format!("/srv/app/file-{n}.txt"), "added": 21, "removed": 0, "patch": patch}))
            .collect();
        let change = card(json!({"status": "pending", "title": "Edit", "diffs": diffs, "options": []}));
        assert!((1..=4).all(|n| change.contains(&format!("file-{n}.txt"))), "every file: {change}");
        assert_eq!(change.matches("line-20").count(), 4, "every line: {change}");
        assert_eq!(change.matches("END").count(), 4, "to the end of each line: {change}");

        let short = card(json!({"status": "pending", "title": "Create issue", "options": [],
            "tool": {"title": "Tracker · Create issue"}, "input": {"title": "Relay test times out"}}));
        assert!(short.contains("title: Relay test times out"), "{short}");
        assert!(!short.contains("↑"), "a short one shows whole at a glance: {short}");

        let script = card(json!({"status": "pending", "title": "execute", "arguments": {"code": "await run()"},
            "options": [], "note": "First line.\nAnother."}));
        assert!(["code: await run()", "First line.", "Another."].iter().all(|line| script.contains(line)), "{script}");
    }

    #[test]
    fn option_keys_use_letters_then_digits() {
        let o = |k: &str| (String::new(), String::new(), k.to_owned());
        let keys = option_keys(&[o("allow_once"), o("allow_always"), o("reject_once"), o("reject_always")]);
        assert_eq!(keys, ["y", "a", "n", "4"]);
    }

    #[test]
    fn a_card_answered_for_the_user_says_so() {
        use serde_json::json;
        let line = |more: serde_json::Value| {
            let mut data = json!({"decision": true, "status": "answered", "question": "Pick one", "selected": "B"});
            data.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            let entry = json!({"id": "d", "botId": "a", "seq": 1, "kind": "notice", "data": data});
            let (_, e) = Entry::parse(&entry).expect("an entry parses");
            let mut out = Built::default();
            chosen_line(&mut out, &e);
            out.lines[0].to_string()
        };
        assert!(line(json!({"forUser": {"message": "m1"}})).contains("B · Answered for you"));
        assert!(!line(json!({})).contains("Answered for you"));
    }

    #[test]
    fn a_card_whose_answer_waits_says_so_and_names_the_key_that_sends_it() {
        use serde_json::json;
        let lines = |more: serde_json::Value, sends_now: Option<&str>| {
            let mut data = json!({"decision": true, "status": "answered", "question": "Pick one", "selected": "B"});
            data.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            let entry = json!({"id": "d", "botId": "a", "seq": 1, "kind": "notice", "data": data});
            let (_, e) = Entry::parse(&entry).expect("an entry parses");
            let mut out = Built { sends_now: sends_now.map(str::to_owned), ..Built::default() };
            chosen_line(&mut out, &e);
            out.lines.iter().map(ToString::to_string).collect::<Vec<_>>()
        };
        assert_eq!(lines(json!({}), Some("d")).len(), 1, "the agent has it");
        let waits = lines(json!({"answerWaits": "agent"}), Some("d"));
        assert_eq!(waits[1], "   ↳ The bot reads it once this turn ends · S send now");
        let behind = lines(json!({"answerWaits": "agent"}), Some("a queued message"));
        assert_eq!(behind[1], "   ↳ The bot reads it once this turn ends", "S sends that message first");
    }

    /// The last host's card, whose request the agent sent again after a restart, points to its new card.
    #[test]
    fn a_card_asked_again_after_a_restart_says_so() {
        use serde_json::json;
        let line = |kind: &str, data: serde_json::Value| {
            let entry = json!({"id": "p", "botId": "a", "seq": 1, "kind": kind, "data": data});
            let (_, e) = Entry::parse(&entry).expect("an entry parses");
            let mut out = Built::default();
            if kind == "permission" {
                decided_line(&mut out, &e);
            } else {
                chosen_line(&mut out, &e);
            }
            out.lines[0].to_string()
        };
        let again = tr("Asked again below");
        let permission =
            |more: bool| json!({"status": "expired", "title": "Run it", "options": [], "askedAgain": more});
        assert!(line("permission", permission(true)).contains(&*again));
        assert!(!line("permission", permission(false)).contains(&*again));
        let question = json!({"decision": true, "status": "expired", "question": "Which?", "askedAgain": true});
        assert!(line("notice", question).contains(&*again));
    }

    #[tokio::test]
    async fn a_threads_card_says_it_comes_from_the_background() {
        use serde_json::json;
        let app = crate::tui::app::test_app();
        let bot = Bot::parse(&json!({"id": "a", "name": "Ada"})).expect("a bot with an id parses");
        let card = |data: serde_json::Value| {
            let entry = json!({"id": "p", "botId": "a", "seq": 1, "kind": "permission", "data": data});
            let (_, e) = Entry::parse(&entry).expect("an entry parses");
            let mut out = Built::default();
            permission_card(&mut out, &app, &e, &bot, 60);
            out.lines.iter().map(ToString::to_string).collect::<Vec<_>>()
        };
        let own = card(json!({"status": "pending", "title": "Run tests", "options": []}));
        let thread = card(json!({"status": "pending", "title": "Run tests", "options": [],
            "thread": {"id": "thread-1", "title": "Fix login"}}));
        assert_eq!(thread.len(), own.len() + 1);
        assert!(thread[1].contains("Work · Fix login"), "{thread:?}");
        assert!(!own.iter().any(|l| l.contains("Work")));
        let labeled = card(json!({"status": "pending", "title": "github-create_pull_request: create_pull_request",
            "options": [], "tool": {"title": "GitHub · Create pull request"}}));
        assert!(labeled[0].contains("GitHub · Create pull request"), "{labeled:?}");
    }

    #[tokio::test]
    async fn a_choice_card_from_elsewhere_says_where_it_comes_from_and_takes_no_typed_answer() {
        use serde_json::json;
        let app = crate::tui::app::test_app();
        let bot = Bot::parse(&json!({"id": "a", "name": "Ada"})).expect("a bot with an id parses");
        let card = |more: serde_json::Value| {
            let mut data = json!({"decision": true, "status": "pending", "question": "Squash or merge?",
                "choices": ["Squash", "Merge"]});
            data.as_object_mut().expect("an object").extend(more.as_object().cloned().unwrap_or_default());
            let entry = json!({"id": "d", "botId": "a", "seq": 1, "kind": "notice", "data": data});
            let (_, e) = Entry::parse(&entry).expect("an entry parses");
            let mut out = Built::default();
            decision_card(&mut out, &app, &e, &bot, 60);
            (out.lines.iter().map(ToString::to_string).collect::<Vec<_>>(), out.buttons.len())
        };
        let (own, own_buttons) = card(json!({}));
        let (thread, thread_buttons) = card(json!({"thread": {"id": "thread-1", "title": "Fix login"}, "task": "i"}));
        assert!(own.iter().any(|l| l.contains("↓ Something else")), "{own:?}");
        let (options_only, _) = card(json!({"ownWords": false}));
        assert!(!options_only.iter().any(|l| l.contains("Something else")), "only an option answers it");
        assert!(!own.iter().any(|l| l.contains("Work")));
        assert!(thread[1].contains("Work · Fix login"), "{thread:?}");
        assert!(thread[2].contains("Squash or merge?"), "{thread:?}");
        assert!(!thread.iter().any(|l| l.contains("Something else")), "only a pick answers a thread's card");
        let (page, _) = card(json!({"page": {"id": "c", "side": "a", "name": "Bo", "card": "d0"}, "ownWords": false}));
        assert!(page[1].contains("Conversation · Bo"), "{page:?}");
        assert_eq!((own_buttons, thread_buttons), (2, 2), "the options are pressed as on any card");
    }

    #[test]
    fn labels_are_the_agents_own_option_names() {
        assert_eq!(option_label("Custom", "other"), "Custom");
        assert_eq!(outcome_label("Custom", "other"), "Custom");
        assert_eq!(option_label(" No ", "reject_once"), "No");
        assert_eq!(outcome_label("No", "reject_once"), "No");
        assert_eq!(option_label("   ", "allow_always"), tr("Always allow"));
        assert_eq!(outcome_label("", "reject_always"), tr("Never allowed"));
        assert_eq!(outcome_label("", "other"), tr("Answered"));
    }

    #[tokio::test]
    async fn cards_and_decided_lines_show_the_agents_option_names() {
        use serde_json::json;
        let app = crate::tui::app::test_app();
        let bot = Bot::parse(&json!({"id": "a", "name": "Ada"})).expect("a bot with an id parses");
        let options = json!([
            {"optionId": "once", "name": "Yes", "kind": "allow_once"},
            {"optionId": "session", "name": "Always allow `create_issue`", "kind": "allow_always"},
            {"optionId": "always", "name": "Always allow for all sessions", "kind": "allow_always"},
            {"optionId": "deny", "name": "", "kind": "reject_once"}
        ]);
        let pending = json!({"id": "p", "botId": "a", "seq": 1, "kind": "permission",
            "data": {"status": "pending", "title": "chat.send_message", "options": options}});
        let (_, e) = Entry::parse(&pending).expect("an entry parses");
        let mut out = Built::default();
        permission_card(&mut out, &app, &e, &bot, 80);
        let text = out.lines.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        for label in ["Yes", "Always allow `create_issue`", "Always allow for all sessions", &tr("Deny")] {
            assert!(text.contains(label), "{label} in {text}");
        }
        assert!(!text.contains(&*tr("Allow once")), "{text}");

        let answered = json!({"id": "p", "botId": "a", "seq": 1, "kind": "permission",
            "data": {"status": "answered", "selected": "session", "title": "chat.send_message", "options": options}});
        let (_, decided_entry) = Entry::parse(&answered).expect("an entry parses");
        let mut decided = Built::default();
        decided_line(&mut decided, &decided_entry);
        let decided_text = decided.lines.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        assert!(decided_text.contains("Always allow `create_issue`"), "{decided_text}");
    }
}
