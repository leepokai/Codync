//! A chat's lines: messages, the messages replies quote, turns and reactions.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use std::borrow::Cow;
use std::collections::BTreeMap;

use super::super::app::{App, Bot, Click, Entry, Item, Kind, OwnedBy, Status, Talks};
use super::super::l10n::{fill, keys, tr};
use super::super::md::{self, truncate, width as w};
use super::avatar::{Mood, large};
use super::buffer::u;
use super::chat::with_bg;
use super::conversation::{asks, capsule, led_to_it, more_rounds};
use super::permission::{background_line, chosen_line, decision_card, permission_card};
use super::requests::request_run;
use super::roster::plain;
use super::style::{bot_color, spin, theme};
use super::time::clock;
use super::usage::when_future;
use crate::chat::team::conclusion::timeline::{FOLD_CHARS, FOLD_LINES};

#[derive(Default)]
pub(super) struct Built {
    pub(super) lines: Vec<Line<'static>>,
    /// (line index, x offset, width, click)
    pub(super) buttons: Vec<(usize, u16, u16, Click)>,
    /// Each message's (entry id, first line, end line), for picking one to reply to; an answered card's too, which an
    /// task's thread picks to show it here.
    pub(super) messages: Vec<(String, usize, usize)>,
    /// The lines (first, end) that hold what a message says, the text find in the conversation searches.
    pub(super) texts: Vec<(usize, usize)>,
    /// What `S` sends now on this page (`App::next_out`): a card whose answer waits names the key when it is that one.
    pub(super) sends_now: Option<String>,
}

impl Built {
    /// Says over the rest that older messages load.
    pub(super) fn say_older_load(&mut self, width: usize) {
        let says = Span::styled(format!("↑ {}", tr("Loading earlier messages")), theme().dim);
        let mut says = md::wrap(&[says], width, &[Span::raw(" ")], &[Span::raw("   ")]);
        says.push(Line::default());
        let by = says.len();
        self.lines.splice(0..0, says);
        let buttons = self.buttons.iter_mut().map(|(line, ..)| line);
        let messages = self.messages.iter_mut().flat_map(|(_, from, to)| [from, to]);
        let texts = self.texts.iter_mut().flat_map(|(from, to)| [from, to]);
        buttons.chain(messages).chain(texts).for_each(|line| *line += by);
    }
}

/// A folder trust card's line (`market::folder_trust`): what it asks, then the keys that answer it, or its answer.
fn folder_trust_line(e: &Entry) -> Option<String> {
    let request = &e.data["connectionRequest"];
    if request["kind"] != "folderTrust" {
        return None;
    }
    let state = match request["status"].as_str() {
        Some("pending") => keys("y trust · n not now"),
        Some("ready") => tr("Trusted").into_owned(),
        Some("declined") => tr("Not trusted").into_owned(),
        other => other.unwrap_or_default().to_owned(),
    };
    Some(format!("{} · {state}", e.notice_text()))
}

fn switch_line(change: &serde_json::Value) -> Option<String> {
    let from = change["fromName"].as_str()?;
    let to = change["toName"].as_str()?;
    let label = tr(change["label"].as_str()?);
    let reset = change["resetsAt"]
        .as_i64()
        .filter(|_| change["back"] != true && change["reason"] == "usageLimit")
        .map(|ms| fill(&tr("Resets {time}"), &[("time", &when_future(ms))]))
        .map(|time| format!(" · {time}"))
        .unwrap_or_default();
    Some(format!("{from} → {to} ({label}{reset})"))
}

pub(super) fn gap(out: &mut Built) {
    if !out.lines.is_empty() {
        out.lines.push(Line::default());
    }
}

pub(super) fn name_style(color: &str) -> Style {
    let t = theme();
    if t.color { Style::default().fg(bot_color(color)).add_modifier(Modifier::BOLD) } else { t.bold }
}

pub(super) fn build_chat(app: &App, b: &Bot, width: usize) -> Built {
    let t = theme();
    let mut out = Built { sends_now: app.next_out(&b.id).map(|e| e.id.clone()), ..Built::default() };
    // Another computer's group shows only while that one can be read.
    if let Some(why) = b.owned_by.as_ref().and_then(OwnedBy::unreadable) {
        away(&mut out, b, &why, width);
        return out;
    }
    let entries = app.chat(&b.id);
    if entries.is_empty() {
        intro(&mut out, app, b, width);
        return out;
    }
    // A bot's messages arrive whole (Grok Bot's `send_message`); what it writes along the way isn't shown.
    for item in app.chat_items(&b.id) {
        match item {
            Item::Entry(e) => {
                entry_lines(&mut out, app, b, e, width);
            }
            Item::Conversation(e) => capsule(&mut out, app, &b.id, e, width),
            Item::Talks(talks) => more_rounds(&mut out, talks, width),
            Item::Requests(run) => request_run(&mut out, app, b, &run, width),
            Item::Steps(line) => led_to_it(&mut out, app, &line, width),
            Item::Runs { last, count } => {
                gap(&mut out);
                notice_line(&mut out, format!("{} ({count})", last.notice_text()), width);
            }
        }
    }
    // A turn in flight: who's on it and what they're doing.
    // A message doesn't end the turn: the bot may send several.
    if app.shows_activity(b) {
        let shows = if b.answering.is_empty() { super::activity::activity } else { super::activity::answering };
        shows(&mut out, app, b, &entries, width, super::super::details::enabled());
    } else if let Some(group) = b.away().filter(|_| b.busy()) {
        // Busy in a group it's in.
        let place = app.author_name(Some(group));
        gap(&mut out);
        let line = if b.status == Status::NeedsYou {
            Span::styled(format!(" ◆ {} · {place} · {}", tr("Needs you"), keys("! open")), t.amber)
        } else {
            let line = fill(&tr("Working · {title}"), &[("title", &place)]);
            Span::styled(format!(" {} {line}", spin(app)), t.secondary)
        };
        out.lines.push(Line::from(line));
    }
    out
}

/// Who of a group answers the user.
pub(super) fn who_answers() -> Cow<'static, str> {
    tr(
        "The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up.",
    )
}

/// In place of the messages of a group whose computer can't be read now: why.
fn away(out: &mut Built, b: &Bot, why: &str, width: usize) {
    let t = theme();
    out.lines.push(Line::default());
    out.lines.push(Line::from(vec![Span::raw("  "), Span::styled(b.name.clone(), t.bold)]));
    let words = [Span::styled(why.to_owned(), t.secondary)];
    out.lines.extend(md::wrap(&words, width.saturating_sub(1), &[Span::raw("  ")], &[Span::raw("  ")]));
}

/// An empty chat: who this is and how it works.
fn intro(out: &mut Built, app: &App, b: &Bot, width: usize) {
    // A conversation of two bots starts with what one asked: nothing to introduce.
    if b.conversation {
        return;
    }
    let t = theme();
    out.lines.push(Line::default());
    if !b.group {
        for row in large(&b.shape, &b.color, Mood::Idle) {
            out.lines.push(Line::from([vec![Span::raw("  ")], row.spans].concat()));
        }
        out.lines.push(Line::default());
    }
    out.lines.push(Line::from(vec![Span::raw("  "), Span::styled(b.name.clone(), t.bold)]));
    let (meta, hello) = if b.group {
        let names: Vec<String> = b.everyone().map(|m| app.author_name(Some(m))).collect();
        (
            format!("{} · {}", tr("Group chat"), names.join(", ")),
            format!("{} {}", who_answers(), tr("Each bot works in its own folder with its own tools.")),
        )
    } else {
        (
            format!("{} · {}", app.agent_name(&b.backend), b.folder(&app.home)),
            tr("Tell it what you need. You'll get a notification when it's done or needs you.").into_owned(),
        )
    };
    out.lines.push(Line::from(vec![Span::raw("  "), Span::styled(meta, t.secondary)]));
    if b.group && !b.description.is_empty() {
        out.lines.extend(md::wrap(
            &[Span::styled(b.description.clone(), t.text)],
            width,
            &[Span::raw("  ")],
            &[Span::raw("  ")],
        ));
    }
    out.lines.push(Line::default());
    out.lines.extend(md::wrap(&[Span::styled(hello, t.secondary)], width, &[Span::raw("  ")], &[Span::raw("  ")]));
}

/// A message's text, which find searches.
fn message_text(out: &mut Built, e: &Entry, width: usize) {
    let text_from = out.lines.len();
    let text = group_task_text(e);
    out.lines.extend(md::render(text.as_deref().unwrap_or(e.text()), width, 1));
    out.texts.push((text_from, out.lines.len()));
}

/// A member's line in a group about a task it started there (`data.groupTask`), in the user's language: how it
/// stands, its title, and the first line of its result, or the computer's words for why it didn't finish.
fn group_task_text(e: &Entry) -> Option<String> {
    use crate::chat::group::work::Line;
    use serde::Deserialize;
    let marker = &e.data["groupTask"];
    let status = Line::deserialize(&marker["status"]).ok()?;
    let line = fill(&tr(status.template()), &[("title", marker["title"].as_str()?)]);
    Some(match marker["summary"].as_str().filter(|s| !s.is_empty()) {
        Some(summary) if status == Line::Done => format!("{line}\n\n{summary}"),
        Some(why) => format!("{line}\n\n{}", tr(why)),
        None => line,
    })
}

/// The lines of answered requests with nothing between them on a thread's page, as a chat draws them.
pub(super) fn thread_request_lines(app: &App, b: &Bot, run: &[&Entry], width: usize) -> Vec<Line<'static>> {
    let mut out = Built::default();
    request_run(&mut out, app, b, run, width);
    out.lines
}

/// What a thread put in `b`'s chat (a card, a file, an artifact, a sign-in), drawn as the chat draws it, for the
/// thread's own transcript. `sends_now`: what `S` sends there (`App::next_out_of`).
pub(super) fn shared_entry_lines(
    app: &App,
    b: &Bot,
    e: &Entry,
    sends_now: Option<&str>,
    width: usize,
) -> Vec<Line<'static>> {
    let mut out = Built { sends_now: sends_now.map(str::to_owned), ..Built::default() };
    entry_lines(&mut out, app, b, e, width);
    out.lines
}

/// The lines of the capsule `e` on the page of a thread of `owner`, as a chat draws one.
pub(super) fn thread_capsule_lines(app: &App, owner: &str, e: &Entry, width: usize) -> Vec<Line<'static>> {
    let mut out = Built::default();
    capsule(&mut out, app, owner, e, width);
    out.lines
}

/// The line of folded talks on a thread's page, as a chat draws one.
pub(super) fn thread_talks_lines(talks: Talks<'_>, width: usize) -> Vec<Line<'static>> {
    let mut out = Built::default();
    more_rounds(&mut out, talks, width);
    out.lines
}

/// One chat entry.
fn entry_lines(out: &mut Built, app: &App, b: &Bot, e: &Entry, width: usize) {
    let t = theme();
    // In a group each reply is its author's; elsewhere the bot's own.
    let listed = |id: &serde_json::Value| app.face(id.as_str().unwrap_or_default());
    // A thread isn't listed: its title in its bot's color (`thread_name`).
    let author =
        if b.group { listed(&e.data["author"]).or_else(|| listed(&e.data["fromThread"]["botId"])) } else { Some(b) };
    match e.kind {
        Kind::User => {
            gap(out);
            let from = out.lines.len();
            let mut head = vec![
                Span::styled(format!(" {}", tr("You")), t.secondary.add_modifier(Modifier::BOLD)),
                Span::styled(format!(" {}", clock(e.created_at)), t.dim),
            ];
            if let Some(computer) = e.data["fromComputer"].as_str() {
                let from = fill(&tr("From {computer}"), &[("computer", computer)]);
                head.push(Span::styled(format!(" · {from}"), t.dim));
            }
            if e.data["status"] == "cancelled" {
                head.push(Span::styled(format!(" · {}", tr("Not sent — stopped")), t.red));
            }
            out.lines.push(Line::from(head));
            out.lines.extend(quote_line(e, width));
            let text = e.sent_text();
            let mut body = if text.is_empty() {
                vec![]
            } else {
                // The commands it named stand out as the composer drew them (the apps' capsules).
                let spans: Vec<Span> = app
                    .capsule_pieces(&text, crate::market::Words::of(&e.data))
                    .into_iter()
                    .map(|(capsule, s)| Span::styled(s.to_owned(), if capsule { t.chip() } else { t.text }))
                    .collect();
                md::wrap(&spans, width.saturating_sub(1), &[Span::raw(" › ")], &[Span::raw("   ")])
            };
            for (name, size) in e.attachments() {
                body.push(Line::from(vec![
                    Span::styled(" ▤ ", t.dim),
                    Span::styled(truncate(name, width.saturating_sub(14)), t.text),
                    Span::styled(format!("  {}", file_size(size)), t.dim),
                ]));
            }
            let text_from = out.lines.len();
            out.lines.extend(with_bg(body, width, t.band));
            out.texts.push((text_from, out.lines.len()));
            reactions(out, app, e);
            out.messages.push((e.id.clone(), from, out.lines.len()));
        }
        Kind::Agent if e.is_final() => {
            gap(out);
            let from = out.lines.len();
            let (name, color) = match author {
                Some(a) => (a.name.clone(), a.color.as_str()),
                // A conversation's other side elsewhere isn't a bot here.
                None => (app.author_name(e.data["author"].as_str()), "gray"),
            };
            let at = Span::styled(format!(" {}", clock(e.created_at)), t.dim);
            let room = width.saturating_sub(w(&at.content));
            let mut head = if e.data["fromThread"].is_object() && b.group {
                thread_name(out, e, &name, b.two_bots(), color, room)
            } else {
                vec![Span::styled(format!(" {name}"), name_style(color))]
            };
            let left = room.saturating_sub(head.iter().map(|s| w(&s.content)).sum());
            head.extend(asks(app, b, e, left));
            // Written in its own chat, not in a turn here.
            let from_chat = (e.data["fromChat"] == true).then(|| format!(" · {}", tr("From main chat")));
            let left = width.saturating_sub(w(&at.content) + head.iter().map(|s| w(&s.content)).sum::<usize>());
            head.extend(from_chat.filter(|said| w(said) <= left).map(|said| Span::styled(said, t.dim)));
            head.push(at);
            out.lines.push(Line::from(head));
            // What a thread shares through the chat (a file, a voice note, an artifact) says where it comes from.
            if let Some(from) = background_line(e) {
                out.lines
                    .push(Line::from(Span::styled(format!(" {}", truncate(&from, width.saturating_sub(2))), t.dim)));
            }
            out.lines.extend(quote_line(e, width));
            if let Some(title) = app.artifact_title(e) {
                out.lines.push(Line::from(Span::styled(
                    format!(" ▤ {}: {}", tr("Artifact"), truncate(&title, width.saturating_sub(10))),
                    t.text,
                )));
                let how = "Select this message, then press o to open it in the browser or f to save it.";
                out.lines.extend(card_keys(how, width));
            } else if let Some(files) = e.data["files"].as_array().filter(|files| !files.is_empty()) {
                for file in files {
                    let name = file["name"].as_str().map_or_else(|| tr("File"), Cow::Borrowed);
                    let size = file["size"].as_u64().unwrap_or(0);
                    out.lines.push(Line::from(Span::styled(
                        format!(" ▤ {} · {}", truncate(&name, width.saturating_sub(18)), file_size(size)),
                        t.text,
                    )));
                    out.lines.extend(card_keys("Select this message, then press f to download it.", width));
                }
                // A message's voice note: the terminal can't play it, so its line, then the message.
                if e.data["voiceNote"] == true {
                    message_text(out, e, width);
                }
            } else {
                let folds = e.data["foldable"] == true;
                let open = !folds || app.unfolded.contains(&e.id);
                if open {
                    message_text(out, e, width);
                } else {
                    out.lines.extend(md::render(&start_of(e.text()), width, 1));
                }
                if folds {
                    notice_line(out, fold_key(open), width);
                }
            }
            reactions(out, app, e);
            out.messages.push((e.id.clone(), from, out.lines.len()));
        }
        // Pickable waiting too: Work's `↵` on a task that needs you picks its card, which brings it on screen.
        Kind::Permission if e.settled_request() => request_run(out, app, author.unwrap_or(b), &[e], width),
        Kind::Permission => {
            gap(out);
            let from = out.lines.len();
            // A card in a group is its asking bot's.
            permission_card(out, app, e, author.unwrap_or(b), width);
            out.messages.push((e.id.clone(), from, out.lines.len()));
        }
        // A choice card is laid out like an approval card, the bot asking one of its own options.
        Kind::Decision => {
            gap(out);
            let from = out.lines.len();
            if e.pending() {
                decision_card(out, app, e, author.unwrap_or(b), width);
            } else {
                chosen_line(out, e);
            }
            out.messages.push((e.id.clone(), from, out.lines.len()));
        }
        Kind::Notice if e.is_silent_notice() => {}
        Kind::Notice if e.is_round() => super::conversation::round_divider(out, app, e, width),
        Kind::Notice if e.data["conclusion"].is_object() => super::conversation::conclusion_card(out, app, e, width),
        // Where the user started a new session: the lines above it stay, but its agent heard none of them.
        Kind::Notice if e.data["newSession"] == true => {
            gap(out);
            out.lines.push(Line::from(Span::styled(divider(&e.notice_text(), width), t.dim)));
        }
        Kind::Notice => {
            let from = out.lines.len();
            let text = if let Some(line) = folder_trust_line(e) {
                line
            } else if let Some(status) = e.data["connectionRequest"]["status"].as_str() {
                let request = &e.data["connectionRequest"];
                let title = request["title"].as_str().map_or_else(|| tr("Connect"), Cow::Borrowed);
                let state = match (status, request["kind"].as_str()) {
                    ("pending", Some("agent")) => "C sign in",
                    ("pending", _) => "C connect",
                    ("ready", Some("agent")) => "Signed in",
                    ("ready", Some("login")) => "Saved",
                    ("ready", _) => "Connected",
                    ("expired", _) => "Expired",
                    _ => "Cancelled",
                };
                format!("{title} · {} · {}", e.notice_text(), keys(state))
            } else if let Some(status) = e.data["handoff"]["status"].as_str() {
                // The chat starts over with a handoff: read it, edit it or keep the conversation while it's a draft.
                let hint = if status == "draft" { "o show · e edit · K keep this conversation" } else { "o show" };
                format!("{} · {}", e.notice_text(), keys(hint))
            } else if e.data["agentSwitch"].is_object() {
                // Another agent took over (or the bot's own came back): `o` shows what it was told.
                let hint = unfoldable(e).map_or_else(String::new, |_| format!(" · {}", keys("o what it was told")));
                // One the user made (another agent or login profile) says whether its handoff is still pending.
                let mark = if e.data["agentSwitch"]["manual"] == true { "⇄" } else { "↪" };
                let line = switch_line(&e.data["agentSwitch"]).unwrap_or_else(|| e.notice_text());
                format!("{mark} {line}{hint}")
            } else if e.call().is_some() {
                // A voice call's line: its title and length; `o` shows the conversation.
                format!("{} · {}", e.notice_text(), keys("o open the call"))
            } else if let Some(line) = model_fallback_line(e) {
                line
            } else if let Some(resend) = resend_line(e) {
                // A turn every agent rested for, going out again by itself when a limit resets.
                let add = app
                    .fallback_owner(&b.id, e)
                    .map_or_else(String::new, |_| format!(" · {}", keys("A add a fallback")));
                format!("{} · {resend}{add}", e.notice_text())
            } else if app.fallback_owner(&b.id, e).is_some() {
                format!("{} · {}", e.notice_text(), keys("A add a fallback"))
            } else if app.sandbox_owner(&b.id, e).is_some() {
                format!("{} · {}", e.notice_text(), keys("A open Sandbox settings"))
            } else if let Some(hint) = super::project_settings::offer_hint(b, e) {
                format!("{}{hint}", e.notice_text())
            } else if e.retries() {
                format!("{} · {}", e.notice_text(), keys("F try again"))
            } else if e.continues() {
                format!("{} · {}", e.notice_text(), keys("F continue"))
            } else if e.plan_thread().is_some() || app.opens_bot(e) {
                format!("{} · {}", e.notice_text(), keys("↵ open"))
            } else {
                e.notice_text()
            };
            gap(out);
            match e.data["style"].as_str() {
                Some("error") => out.lines.extend(md::wrap(
                    &[Span::styled(text, t.red)],
                    width,
                    &[Span::styled(" × ", t.red)],
                    &[Span::raw("   ")],
                )),
                _ => notice_line(out, text, width),
            }
            // What a background thread asks of the user here (a sign-in, a fallback) says where it comes from.
            if let Some(from) = background_line(e) {
                out.lines
                    .push(Line::from(Span::styled(format!("   {}", truncate(&from, width.saturating_sub(4))), t.dim)));
            }
            let folded = unfoldable(e);
            if app.unfolded.contains(&e.id) {
                let full = folded.map_or_else(|| call_lines(app, b, e), |f| vec![f.to_owned()]);
                for text in full {
                    out.lines.extend(md::wrap(
                        &[Span::styled(text, t.dim)],
                        width,
                        &[Span::raw("   │ ")],
                        &[Span::raw("   │ ")],
                    ));
                }
            }
            if e.data["connectionRequest"].is_object()
                || e.unfolds()
                || e.retries()
                || e.continues()
                || e.adds_fallback()
                || e.opens_sandbox()
                || e.plan_thread().is_some()
                || app.opens_bot(e)
            {
                out.messages.push((e.id.clone(), from, out.lines.len()));
            }
        }
        _ => {}
    }
}

/// The keys of a file or an artifact, under it.
fn card_keys(keys: &'static str, width: usize) -> Vec<Line<'static>> {
    md::wrap(&[Span::styled(tr(keys), theme().dim)], width, &[Span::raw("   ")], &[Span::raw("   ")])
}

/// A quiet line from the computer.
fn notice_line(out: &mut Built, text: String, width: usize) {
    let t = theme();
    out.lines.extend(md::wrap(&[Span::styled(text, t.dim)], width, &[Span::styled(" · ", t.dim)], &[Span::raw("   ")]));
}

/// `label` centered on a rule as wide as `width`: `──── New session ────`.
fn divider(label: &str, width: usize) -> String {
    let rule = width.saturating_sub(w(label) + 2);
    let left = rule / 2;
    format!("{} {label} {}", "─".repeat(left), "─".repeat(rule - left))
}

/// A notice of one model of a login reaching its own limit while the login carries on with the next one
/// (`modelFallback`), in the interface language: "Fable reached its weekly limit; Opus carries on", and when the
/// limit resets.
pub(super) fn model_fallback_line(e: &Entry) -> Option<String> {
    let switch = &e.data["modelFallback"];
    let (from, to) = (switch["from"].as_str()?, switch["to"].as_str()?);
    let line = fill(&tr("{from} reached its weekly limit; {to} carries on"), &[("from", from), ("to", to)]);
    Some(match switch["resetsAt"].as_i64() {
        Some(at) => format!("{line} · {}", fill(&tr("Usage resets {time}"), &[("time", &when_future(at))])),
        None => line,
    })
}

/// How a turn waiting for a limit to reset stands (`resend`), in the interface language: "Will resend at 15:00 ·
/// s cancels" while it waits, then "Resent at 15:00" or "Resend cancelled".
pub(super) fn resend_line(e: &Entry) -> Option<String> {
    let resend = &e.data["resend"];
    let at = resend["at"].as_i64()?;
    let time = when_future(at);
    Some(match resend["state"].as_str()? {
        "pending" => format!("{} · {}", fill(&tr("Will resend at {time}"), &[("time", &time)]), keys("s cancel")),
        "sent" => fill(&tr("Resent at {time}"), &[("time", &time)]),
        "cancelled" => tr("Resend cancelled").into_owned(),
        _ => return None,
    })
}

/// A voice call's conversation, oldest first: what was said (the voice's transcript) and the messages the call
/// carried, which the chat shows only here.
fn call_lines(app: &App, b: &Bot, line: &Entry) -> Vec<String> {
    let Some(call) = line.call() else { return Vec::new() };
    let mut said: Vec<(i64, String)> = line.data["transcript"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|l| {
            let who = tr(if l["from"] == "user" { "You" } else { "Voice" });
            (l["at"].as_i64().unwrap_or(line.created_at), format!("{who}: {}", l["text"].as_str().unwrap_or_default()))
        })
        .collect();
    let fetched = app.call_entries.get(call);
    if fetched.is_none() {
        said.push((i64::MAX, tr("Loading…").into_owned()));
    }
    // What the host sent of the call (`callEntries`) and the chat loaded here, each entry once (the chat's copy).
    let held = app.entries.get(&b.id).into_iter().flat_map(|m| m.values());
    let carried: BTreeMap<i64, &Entry> =
        fetched.into_iter().flatten().chain(held).filter(|e| e.call() == Some(call)).map(|e| (e.seq, e)).collect();
    for e in carried.into_values().filter(|e| e.kind == Kind::User || e.is_final()) {
        let who = match (e.kind, e.data["from"].as_str()) {
            (Kind::User, Some("voice")) => format!("{} → {}", tr("Voice"), b.name).into(),
            (Kind::User, _) => tr("You"),
            _ => Cow::Borrowed(b.name.as_str()),
        };
        said.push((e.created_at, format!("{who}: {}", e.text())));
    }
    said.sort_by_key(|(at, _)| *at);
    said.into_iter().map(|(_, text)| text).collect()
}

/// What a long text shows while it is folded: as much of it as one that doesn't fold may have.
pub(super) fn start_of(text: &str) -> String {
    let lines = text.lines().take(FOLD_LINES).collect::<Vec<_>>().join("\n");
    match lines.char_indices().nth(FOLD_CHARS) {
        Some((cut, _)) => format!("{}…", &lines[..cut]),
        None => lines,
    }
}

/// The key under a long text: what `o` does next.
pub(super) fn fold_key(open: bool) -> String {
    format!("o · {}", tr(if open { "Show less" } else { "Show more" }))
}

/// The full text a chat line folds away: a long message, what a handoff carries, or what an agent taking over was told.
pub(in crate::tui) fn unfoldable(e: &Entry) -> Option<&str> {
    if e.data["foldable"] == true {
        return Some(e.text());
    }
    e.data["handoff"]["text"].as_str().or_else(|| e.data["agentSwitch"]["carried"].as_str()).filter(|t| !t.is_empty())
}

/// The author of a message a thread wrote, in `color`, its bot's: its title, then small the app that started it, or
/// `bot`, its bot's name, on a page with two bots' (" Fix login · Egan ›"). A click or `o` opens it, where the host says
/// whose it is. One whose title the host hides is its bot, then words that say nothing of it.
fn thread_name(out: &mut Built, e: &Entry, bot: &str, two: bool, color: &str, width: usize) -> Vec<Span<'static>> {
    let (t, from) = (theme(), &e.data["fromThread"]);
    let Some(title) = from["title"].as_str().filter(|_| from["titleHidden"] != true) else {
        let said = super::thread::told_by(&e.data).map(|said| Span::styled(format!(" {said}"), t.dim));
        return [Some(Span::styled(format!(" {bot}"), name_style(color))), said].into_iter().flatten().collect();
    };
    let opens = e.asking_thread();
    let owner = from["app"]["label"].as_str().or_else(|| two.then_some(bot)).map(|by| format!(" · {by}"));
    let end = format!("{}{}", owner.unwrap_or_default(), if opens.is_some() { " ›" } else { "" });
    let title = truncate(title, width.saturating_sub(w(&end) + 1));
    if let Some((bot, task)) = opens {
        let click = Click::ThreadAsk { bot: bot.to_owned(), task: task.to_owned() };
        out.buttons.push((out.lines.len(), 1, u(w(&title) + w(&end)), click));
    }
    vec![Span::styled(format!(" {title}"), name_style(color)), Span::styled(end, t.dim)]
}

/// A message's reactions, under it: the user's, then the bots', each emoji with who chose it.
fn reactions(out: &mut Built, app: &App, e: &Entry) {
    let mut r: Vec<String> =
        e.data["reactions"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(str::to_owned)).collect();
    let mut bots: Vec<(&str, Vec<String>)> = vec![];
    for b in e.data["botReactions"].as_array().into_iter().flatten() {
        let (Some(emoji), Some(bot)) = (b["emoji"].as_str(), app.bots.get(b["bot"].as_str().unwrap_or_default()))
        else {
            continue;
        };
        match bots.iter_mut().find(|(e, _)| *e == emoji) {
            Some((_, names)) => names.push(bot.name.clone()),
            None => bots.push((emoji, vec![bot.name.clone()])),
        }
    }
    r.extend(bots.into_iter().map(|(emoji, names)| format!("{emoji} {}", names.join(", "))));
    if !r.is_empty() {
        out.lines.push(Line::from(Span::raw(format!("   {}", r.join("  ")))));
    }
}

/// A user message on one line: its text, then its files.
pub(super) fn user_line(e: &Entry) -> String {
    let files = e.attachments().iter().map(|(n, _)| format!("▤ {n}")).collect::<Vec<_>>().join("  ");
    [e.text(), files.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("  ")
}

pub(in crate::tui) fn file_size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{}.{} MB", bytes / 1_048_576, bytes % 1_048_576 * 10 / 1_048_576),
    }
}

/// The message a reply answers, on one line above its text.
fn quote_line(e: &Entry, width: usize) -> Option<Line<'static>> {
    let text = plain(e.data["replyTo"]["text"].as_str()?);
    Some(Line::from(Span::styled(format!(" ↳ “{}”", truncate(&text, width.saturating_sub(6))), theme().dim)))
}

#[cfg(test)]
pub(super) mod tests;
