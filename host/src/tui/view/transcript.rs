//! A chat's lines: messages, the messages replies quote, turns and reactions.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::super::app::{App, Bot, Click, Entry, Exchange, Item, Kind, Status, group};
use super::super::l10n::{fill, tr};
use super::super::md::{self, truncate, width as w};
use super::avatar::{Mood, large, person};
use super::buffer::u;
use super::chat::with_bg;
use super::permission::{background_line, chosen_line, decided_line, decision_card, permission_card};
use super::roster::plain;
use super::style::{bot_color, spin, theme};
use super::time::clock;
use super::usage::when_future;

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
    /// Drawn on a task's thread page, which has no trace pane: a card leaves out the `t` that shows more there.
    pub(super) thread: bool,
    /// What `S` sends now on this page (`App::next_out`): a card whose answer waits names the key when it is that one.
    pub(super) sends_now: Option<String>,
}

struct TurnInfo {
    steps: usize,
    files: BTreeSet<String>,
    /// The turn's last message to the user: the steps line goes under it.
    last_message: Option<String>,
}

fn turn_info(entries: &[&Entry]) -> HashMap<i64, TurnInfo> {
    let mut m: HashMap<i64, TurnInfo> = HashMap::new();
    for e in entries {
        let ti = m.entry(e.turn).or_insert_with(|| TurnInfo { steps: 0, files: BTreeSet::new(), last_message: None });
        // Counted as the working line counts them while the turn runs.
        ti.steps += usize::from(e.is_working_step());
        match e.kind {
            Kind::Tool => {
                for d in e.data["diffs"].as_array().into_iter().flatten() {
                    if let Some(p) = d["path"].as_str() {
                        ti.files.insert(p.to_owned());
                    }
                }
            }
            Kind::Agent if e.is_final() => ti.last_message = Some(e.id.clone()),
            _ => {}
        }
    }
    m
}

/// A folder trust card's line (`market::folder_trust`): what it asks, then the keys that answer it, or its answer.
fn folder_trust_line(e: &Entry) -> Option<String> {
    let request = &e.data["connectionRequest"];
    if request["kind"] != "folderTrust" {
        return None;
    }
    let state = match request["status"].as_str() {
        Some("pending") => format!("y {} · n {}", tr("trusts"), tr("not now")),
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
    let entries = app.chat(&b.id);
    let info = turn_info(&entries);
    if entries.is_empty() {
        intro(&mut out, app, b, width);
        return out;
    }
    if !app.history_complete(&b.id) {
        out.lines.push(Line::from(Span::styled(" ↑ older messages load when you scroll up", t.dim)));
    }
    // A bot's messages arrive whole (Grok Bot's `send_message`); what it writes along the way is trace.
    for item in group(&entries, super::super::routine_runs::shown()) {
        match item {
            Item::Entry(e) => {
                entry_lines(&mut out, app, b, e, &info, width);
            }
            Item::Conversation(run) => conversation_line(&mut out, app, &b.id, &b.id, &run, width),
            Item::Runs { last, count } => {
                gap(&mut out);
                notice_line(&mut out, format!("{} ({count})", last.notice_text()), width);
            }
        }
    }
    // A turn in flight: who's on it and what they're doing.
    // A message doesn't end the turn: the bot may send several.
    if app.shows_activity(b) {
        super::activity::activity(&mut out, app, b, &entries, width, super::super::details::enabled());
    } else if let Some(group) = b.away().filter(|_| b.busy()) {
        // Busy in a group it's in.
        let place = app.author_name(Some(group));
        gap(&mut out);
        let line = if b.status == Status::NeedsYou {
            Span::styled(format!(" ◆ Needs you in {place} · ! opens it"), t.amber)
        } else {
            Span::styled(format!(" {} Working in {place}", spin(app)), t.secondary)
        };
        out.lines.push(Line::from(line));
    }
    out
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
        let names: Vec<String> = b.members.iter().map(|m| app.author_name(Some(m))).collect();
        (
            format!("group · {}", names.join(", ")),
            "Everyone answers in turn unless you @mention someone. Each bot works in its own folder with its own tools."
                .to_owned(),
        )
    } else {
        (
            format!("{} · {}", b.backend, b.folder(&app.home)),
            format!("Say what you need. {} works in the background and pings you when it's done or needs you.", b.name),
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
/// stands, its title, and the first line of its result.
fn group_task_text(e: &Entry) -> Option<String> {
    use serde::Deserialize;
    let marker = &e.data["groupTask"];
    let status = crate::chat::group::work::Line::deserialize(&marker["status"]).ok()?;
    let line = fill(&tr(status.template()), &[("title", marker["title"].as_str()?)]);
    Some(match marker["summary"].as_str().filter(|s| !s.is_empty()) {
        Some(summary) => format!("{line}\n\n{summary}"),
        None => line,
    })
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
    let mut out = Built { thread: true, sends_now: sends_now.map(str::to_owned), ..Built::default() };
    entry_lines(&mut out, app, b, e, &HashMap::new(), width);
    out.lines
}

/// The lines of a conversation's capsule on the page of `owner`'s thread `thread`, as a chat draws one.
pub(super) fn thread_capsule_lines(
    app: &App,
    thread: &str,
    owner: &str,
    run: &[&Entry],
    width: usize,
) -> Vec<Line<'static>> {
    let mut out = Built { thread: true, ..Built::default() };
    conversation_line(&mut out, app, thread, owner, run, width);
    out.lines
}

/// One chat entry.
fn entry_lines(out: &mut Built, app: &App, b: &Bot, e: &Entry, info: &HashMap<i64, TurnInfo>, width: usize) {
    let t = theme();
    // In a group each reply is its author's; elsewhere the bot's own.
    let listed = |id: &serde_json::Value| app.bots.get(id.as_str().unwrap_or_default());
    // A thread isn't listed: its bot, then the thread itself (`asking_thread`).
    let author =
        if b.group { listed(&e.data["author"]).or_else(|| listed(&e.data["fromThread"]["botId"])) } else { Some(b) };
    match e.kind {
        Kind::User => {
            gap(out);
            let from = out.lines.len();
            let mut head = vec![
                Span::styled(" you", t.secondary.add_modifier(Modifier::BOLD)),
                Span::styled(format!(" {}", clock(e.created_at)), t.dim),
            ];
            if e.data["status"] == "cancelled" {
                head.push(Span::styled(" · not sent", t.red));
            }
            out.lines.push(Line::from(head));
            out.lines.extend(quote_line(e, width));
            let mut body = if e.text().is_empty() {
                vec![]
            } else {
                // The commands it named stand out as the composer drew them (the apps' capsules).
                let spans: Vec<Span> = app
                    .capsule_pieces(e.text(), crate::market::Words::of(&e.data))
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
            let mut head = vec![
                Span::styled(format!(" {name}"), name_style(color)),
                Span::styled(format!(" {}", clock(e.created_at)), t.dim),
            ];
            if b.group {
                head.extend(asking_thread(out, e, head.iter().map(|s| w(&s.content)).sum(), width));
            }
            out.lines.push(Line::from(head));
            // What a thread shares through the chat (a file, a voice note, an artifact) says where it comes from.
            if let Some(from) = background_line(e) {
                out.lines
                    .push(Line::from(Span::styled(format!(" {}", truncate(&from, width.saturating_sub(2))), t.dim)));
            }
            out.lines.extend(quote_line(e, width));
            if let Some(title) = app.artifact_title(e) {
                out.lines.push(Line::from(Span::styled(
                    format!(" ▤ Artifact: {}", truncate(&title, width.saturating_sub(10))),
                    t.text,
                )));
                out.lines.push(Line::from(Span::styled(
                    "   Select this message, then o opens it in the browser · f saves it",
                    t.dim,
                )));
            } else if let Some(files) = e.data["files"].as_array().filter(|files| !files.is_empty()) {
                for file in files {
                    let name = file["name"].as_str().unwrap_or("file");
                    let size = file["size"].as_u64().unwrap_or(0);
                    out.lines.push(Line::from(Span::styled(
                        format!(" ▤ {} · {}", truncate(name, width.saturating_sub(18)), file_size(size)),
                        t.text,
                    )));
                    out.lines.push(Line::from(Span::styled(
                        "   Select this message, then f to download · f again cancels",
                        t.dim,
                    )));
                }
                // A message's voice note: the terminal can't play it, so its line, then the message.
                if e.data["voiceNote"] == true {
                    message_text(out, e, width);
                }
            } else if e.data["foldable"] == true && !app.unfolded.contains(&e.id) {
                let preview = e.text().lines().take(6).collect::<Vec<_>>().join("\n");
                out.lines.extend(md::render(&truncate(&preview, 600), width, 1));
                notice_line(out, format!("o · {}", tr("Show more")), width);
            } else {
                message_text(out, e, width);
                if e.data["foldable"] == true {
                    notice_line(out, format!("o · {}", tr("Show less")), width);
                }
            }
            reactions(out, app, e);
            out.messages.push((e.id.clone(), from, out.lines.len()));
            if let Some(ti) = info.get(&e.turn).filter(|ti| ti.steps > 0 && ti.last_message.as_ref() == Some(&e.id)) {
                let files = if ti.files.is_empty() {
                    String::new()
                } else {
                    format!(" · {} file{} changed", ti.files.len(), if ti.files.len() == 1 { "" } else { "s" })
                };
                out.lines.push(Line::from(Span::styled(
                    format!("   ↳ {} step{}{files} · o opens them", ti.steps, if ti.steps == 1 { "" } else { "s" }),
                    t.dim,
                )));
            }
        }
        // Pickable waiting too: Work's `↵` on a task that needs you picks its card, which brings it on screen.
        Kind::Permission => {
            gap(out);
            let from = out.lines.len();
            if e.pending() {
                // A card in a group is its asking bot's.
                permission_card(out, app, e, author.unwrap_or(b), width);
            } else {
                decided_line(out, e);
            }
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
                let hint = if e.data["connectionRequest"]["kind"] == "agent" { "C signs in" } else { "C connects" };
                format!(
                    "{} · {} · {}",
                    e.data["connectionRequest"]["title"].as_str().unwrap_or("Connect service"),
                    e.notice_text(),
                    if status == "pending" { hint } else { status }
                )
            } else if let Some(status) = e.data["handoff"]["status"].as_str() {
                // The chat starts over with a handoff: read it, edit it or keep the conversation while it's a draft.
                let hint =
                    if status == "draft" { " · o shows it · e edits · K keeps this chat" } else { " · o shows it" };
                format!("{}{hint}", e.notice_text())
            } else if e.data["agentSwitch"].is_object() {
                // Another agent took over (or the bot's own came back): `o` shows what it was told.
                let hint = if unfoldable(e).is_some() { " · o shows what it carried" } else { "" };
                // One the user made (another agent or login profile) says whether its handoff is still pending.
                let mark = if e.data["agentSwitch"]["manual"] == true { "⇄" } else { "↪" };
                let line = switch_line(&e.data["agentSwitch"]).unwrap_or_else(|| e.notice_text());
                format!("{mark} {line}{hint}")
            } else if e.call().is_some() {
                // A voice call's line: its title and length; `o` shows the conversation.
                format!("{} · o shows the call", e.notice_text())
            } else if let Some(line) = model_fallback_line(e) {
                line
            } else if let Some(resend) = resend_line(e) {
                // A turn every agent rested for, going out again by itself when a limit resets.
                let add = if app.fallback_owner(&b.id, e).is_some() { " · A adds a fallback" } else { "" };
                format!("{} · {resend}{add}", e.notice_text())
            } else if app.fallback_owner(&b.id, e).is_some() {
                format!("{} · A adds a fallback", e.notice_text())
            } else if app.sandbox_owner(&b.id, e).is_some() {
                format!("{} · A: {}", e.notice_text(), tr("Open Sandbox settings"))
            } else if let Some(hint) = super::project_settings::offer_hint(b, e) {
                format!("{}{hint}", e.notice_text())
            } else if e.retries() {
                format!("{} · F tries again", e.notice_text())
            } else if e.continues() {
                format!("{} · F continues", e.notice_text())
            } else if e.plan_thread().is_some() {
                format!("{} · {}", e.notice_text(), tr("↵ opens"))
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
            {
                out.messages.push((e.id.clone(), from, out.lines.len()));
            }
        }
        _ => {}
    }
    if let Some(cards) = e.data["reports"].as_array() {
        for card in cards {
            let Some((to, body)) = card["to"].as_str().zip(card["text"].as_str()) else { continue };
            let level =
                card["level"].as_str().and_then(level_word).map_or_else(String::new, |level| format!(" · {level}"));
            let title = if card["delivery"] == "history" {
                format!(" {} · {to} · {}{level}", tr("Conclusion"), tr("History only"))
            } else {
                format!(" ✓ {} → {to}{level}", tr("Conclusion"))
            };
            gap(out);
            let mut lines = md::wrap(&[Span::styled(title, t.text)], width, &[], &[]);
            if body.trim() == e.text().trim() {
                lines.extend(md::wrap(
                    &[Span::styled(tr("Same as the message above"), t.dim)],
                    width,
                    &[Span::raw(" ↑ ")],
                    &[],
                ));
            } else {
                lines.extend(md::render(body, width, 1));
            }
            out.lines.extend(with_bg(lines, width, t.band));
        }
    }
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
        "pending" => format!("{} · {}", fill(&tr("Will resend at {time}"), &[("time", &time)]), tr("s cancels")),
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
            let who = if l["from"] == "user" { "you" } else { "voice" };
            (l["at"].as_i64().unwrap_or(line.created_at), format!("{who}: {}", l["text"].as_str().unwrap_or_default()))
        })
        .collect();
    let fetched = app.call_entries.get(call);
    if fetched.is_none() {
        said.push((i64::MAX, "loading the call…".to_owned()));
    }
    // What the host sent of the call (`callEntries`) and the chat loaded here, each entry once (the chat's copy).
    let held = app.entries.get(&b.id).into_iter().flat_map(|m| m.values());
    let carried: BTreeMap<i64, &Entry> =
        fetched.into_iter().flatten().chain(held).filter(|e| e.call() == Some(call)).map(|e| (e.seq, e)).collect();
    for e in carried.into_values().filter(|e| e.kind == Kind::User || e.is_final()) {
        let who = match (e.kind, e.data["from"].as_str()) {
            (Kind::User, Some("voice")) => "voice → bot",
            (Kind::User, _) => "you",
            _ => b.name.as_str(),
        };
        said.push((e.created_at, format!("{who}: {}", e.text())));
    }
    said.sort_by_key(|(at, _)| *at);
    said.into_iter().map(|(_, text)| text).collect()
}

/// The full text a chat line folds away: what a handoff carries, or what an agent taking over was told.
pub(in crate::tui) fn unfoldable(e: &Entry) -> Option<&str> {
    if e.data["foldable"] == true {
        return Some(e.text());
    }
    e.data["handoff"]["text"].as_str().or_else(|| e.data["agentSwitch"]["carried"].as_str()).filter(|t| !t.is_empty())
}

/// The side a capsule in `lane` (a chat, or a thread of the bot `owner`) names, whose mark it shows: a bot's or a
/// thread's id, none for one that isn't on this computer. A thread that isn't a side itself is there through its bot:
/// what it asked in that bot's conversation the bot answered, and what the bot wrote for it went to the other side.
fn other_side<'a>(talk: &'a Bot, links: &[&serde_json::Value], lane: &'a str, owner: &'a str) -> Option<&'a str> {
    let side = if talk.members.iter().any(|m| m == lane) { lane } else { owner };
    if side != lane && talk.peer.is_none() && links.iter().any(|l| l["incoming"] == true || l["lead"] == "asked") {
        return Some(owner);
    }
    talk.members.iter().map(String::as_str).find(|m| *m != side)
}

/// A conversation's capsule in `lane`, a chat or a thread of the bot `owner`: `run`, never empty, the rows in a row
/// that lead to it ("· Messaged O Owen Ask ›", "· Asked by Fix login · Waiting for you ›"): who, the level they have
/// there, and how it stands, never what was said. What it settled on goes under it. A click or `↵` opens it.
fn conversation_line(out: &mut Built, app: &App, lane: &str, owner: &str, run: &[&Entry], width: usize) {
    let (Some(first), Some(last)) = (run.first(), run.last()) else { return };
    let links: Vec<&serde_json::Value> =
        run.iter().map(|e| &e.data["conversation"]).filter(|l| l.is_object()).collect();
    let conclusion = Some(&last.data["conclusion"]).filter(|c| c.is_object());
    let to = Exchange::of(run);
    let talk = to.as_ref().and_then(|to| app.bots.get(&to.conversation));
    let t = theme();
    gap(out);
    let from = out.lines.len();
    let says = |l: &&&serde_json::Value, words: &[&str]| l["status"].as_str().is_some_and(|s| words.contains(&s));
    let handed = links.iter().find(|l| l["lead"] == "handedOut");
    let open = links.iter().any(|l| says(&l, &["queued", "sent"]));
    let waiting = open && talk.is_some_and(|c| c.waiting > 0);
    // Handed out work stands as its task does; else one message that failed is worth a look.
    let failed = handed.map_or_else(
        || links.iter().any(|l| says(&l, &["failed", "cancelled"])),
        |l| says(&l, &["failed", "cancelled"]),
    );
    let one = links.last().filter(|_| links.len() == 1);
    let incoming = one.is_none_or(|l| l["incoming"] == true);
    let lead = match links.len() {
        _ if handed.is_some() => tr("Handed out").into_owned(),
        count if count > 1 => fill(&tr("{count} messages with"), &[("count", &count.to_string())]),
        _ => tr(match (one.is_some_and(|l| l["lead"] == "asked"), incoming) {
            (true, true) => "Asked by",
            (true, false) => "Asked",
            (false, true) => "From",
            (false, false) => "Messaged",
        })
        .into_owned(),
    };
    let answered = one.is_some_and(|l| l["lead"] == "asked" && l["incoming"] != true && l["status"] == "completed");
    let state = match () {
        () if waiting => Some("Waiting for you"),
        () if open => Some("Working"),
        () if failed => Some("Failed"),
        () if conclusion.is_some() => Some("Settled"),
        () if answered => Some("Answered"),
        () => None,
    };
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
    let level = level.and_then(level_word).map(|word| format!("  {}", tr(word)));
    let peer = talk.and_then(|c| other_side(c, &links, lane, owner)).and_then(|id| app.bots.get(id));
    let state = state.map(|word| format!(" · {}", tr(word)));
    // What follows the name is never cut off: the name gives way to it.
    let after: usize = [&application, &state, &level].into_iter().flatten().map(|s| w(s)).sum();
    let room = width.saturating_sub(w(&lead) + after + 8);
    let mut line = vec![Span::styled(format!("{lead} "), if failed { t.red } else { t.secondary })];
    if let Some(peer) = peer {
        line.extend([person(app, &peer.id), Span::raw(" ")]);
    }
    let color = peer.map_or("gray", |p| p.color.as_str());
    line.push(Span::styled(truncate(name, room), if failed { t.red } else { name_style(color) }));
    line.extend(application.map(|app| Span::styled(app, t.secondary)));
    line.extend(state.map(|state| Span::styled(state, tone)));
    line.extend(level.map(|level| Span::styled(level, t.secondary)));
    if let Some(to) = to {
        line.push(Span::styled(" ›", t.dim));
        let wide = u(line.iter().map(|s| w(&s.content)).sum());
        out.buttons.push((out.lines.len(), 3, wide, Click::Conversation(to)));
    }
    line.insert(0, Span::styled(mark, tone));
    out.lines.push(Line::from(line));
    if let Some(text) = conclusion.and_then(|c| c["text"].as_str()) {
        let indent = [Span::raw("   ")];
        out.lines.extend(md::wrap(&[Span::styled(text.to_owned(), t.secondary)], width, &indent, &indent));
        // Below Allow: whose words they are, and how far they were held.
        let held = conclusion.and_then(|c| level_word(c["level"].as_str()?)).filter(|level| *level != "Allow");
        if let (Some(level), Some(who)) = (held, conclusion.and_then(|c| c["from"].as_str())) {
            let words = fill(&tr("From {name}, at {level}"), &[("name", who), ("level", &tr(level))]);
            out.lines.extend(md::wrap(&[Span::styled(words, t.dim)], width, &indent, &indent));
        }
    }
    out.messages.push((first.id.clone(), from, out.lines.len()));
}

/// A level as the apps name it; none for a word this app doesn't know.
pub(super) fn level_word(level: &str) -> Option<&'static str> {
    match level {
        "allow" => Some("Allow"),
        "auto" => Some("Auto"),
        "ask" => Some("Ask"),
        _ => None,
    }
}

/// After the author's name (the first `at` columns) in a conversation between bots: the thread of theirs that asked
/// (" ↪ From thread Fix login ›"). A click or `o` opens it, where the host says whose it is.
fn asking_thread(out: &mut Built, e: &Entry, at: usize, width: usize) -> Option<Span<'static>> {
    let source = e.data["fromThread"].is_object().then(|| super::thread::told_by(&e.data)).flatten()?;
    let opens = e.asking_thread();
    let end = if opens.is_some() { " ›" } else { "" };
    let text = format!("↪ {}{end}", truncate(&source, width.saturating_sub(at + 6)));
    if let Some((bot, task)) = opens {
        let click = Click::ThreadAsk { bot: bot.to_owned(), task: task.to_owned() };
        out.buttons.push((out.lines.len(), u(at + 1), u(w(&text)), click));
    }
    Some(Span::styled(format!(" {text}"), theme().dim))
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
mod tests;
