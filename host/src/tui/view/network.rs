//! The network sheet: this computer's network of the user's computers.

use std::borrow::Cow;
use std::ops::Range;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use serde_json::Value;

use super::super::app::Editor;
use super::super::l10n::{self, fill, tr};
use super::super::manage::{CONNECTORS, NetworkSheet, Recovery, Setup, SetupField, Step, connector_name};
use super::super::md::{self, width as w};
use super::buffer::{centered, frame_box, paged, put, put_text, restyle, rput, tabs, text_lines, u};
use super::foot::ruled_foot;
use super::form_rows::{FormRows, only_field};
use super::network_assistants;
use super::network_rules::{self, rule_form, rules};
use super::overlay::input_line;
use super::style::theme;
use super::time::clock;

pub(super) fn network(buf: &mut Buffer, area: Rect, n: &NetworkSheet) {
    let t = theme();
    let r = centered(area, 84, area.height.saturating_sub(4).min(26));
    let inner = frame_box(buf, r, t.text, t.panel, Some((&tr("Network"), t.text)));
    let said = match &n.error {
        Some(error) => Some((tr(error), t.red)),
        None => n.busy.then(|| (tr("Working…"), t.dim)),
    };
    let said = said.or_else(|| picked(n, inner.width).map(|words| (words.into(), t.secondary)));
    let body = ruled_foot(buf, inner, said, keys(n));
    paged(buf, body, &n.scroll, |buf, all| {
        let mut y = all.y;
        // The rows the keys are on: none on a step that only says something.
        let mut on = y..y;
        match &n.step {
            Step::List => return list(buf, all, n, body.height),
            Step::Rules(at) => return rules(buf, all, n, *at),
            Step::Assistants(at) => return network_assistants::assistants(buf, all, n, *at),
            Step::Create(s) => on = setup(buf, all, &mut y, s, false),
            Step::Join(s) => on = setup(buf, all, &mut y, s, true),
            Step::NewRule(form) => on = rule_form(buf, all, &mut y, n, form),
            Step::Recover(code) => on = recover(buf, all, &mut y, code),
            Step::RenameAssistant { name, .. } => on = network_assistants::rename(buf, all, &mut y, name),
            Step::Recovery(r) => recovery(buf, all, &mut y, r),
            Step::Invite(invite) => invite_step(buf, all, &mut y, n, invite.as_ref()),
            Step::Remove { computer, cascade } => remove(buf, all, &mut y, computer, *cascade),
            Step::Leave => leave(buf, all, &mut y, n),
            Step::ForgetAssistant { client, .. } => network_assistants::forget(buf, all, &mut y, n, client),
        }
        (on, y)
    });
}

/// The picked computer in words, where it doesn't fit whole in `width` cells.
fn picked(n: &NetworkSheet, width: u16) -> Option<String> {
    let Step::List = &n.step else { return None };
    let words = computer_words(n.computers().get(n.cursor)?);
    let cut = w(&words[0]) > NAME;
    let words = words.join(" · ");
    (cut || w(&words) + 4 > usize::from(width)).then_some(words)
}

/// The keys of the sheet's step.
fn keys(n: &NetworkSheet) -> &'static str {
    match &n.step {
        Step::List if n.view.is_none() => "esc close",
        Step::List => match (n.joined(), n.may("canInvite"), n.may("canRecover")) {
            (false, ..) => "c create network · J join with invite · esc close",
            (true, true, false) => "i invite · p make admin · x remove · w rules · c new · J join · L leave · esc",
            (true, true, true) => "i invite · x remove · o recover · w rules · c new · J join · L leave · esc",
            (true, false, _) => "o recover ownership · w rules · c new · J join · L leave · esc",
        },
        Step::Create(_) | Step::Join(_) => "↵ done · tab next · ←→ connector · esc back",
        Step::Recovery(_) => "y copy · s I saved it",
        Step::Invite(_) => "y copy · n new invite · esc back",
        Step::Recover(_) => "↵ recover · esc back",
        Step::Remove { .. } => "↵ remove · c on/off · esc cancel",
        Step::Leave => "↵ leave · esc cancel",
        Step::Rules(at) => network_rules::keys(n, *at),
        Step::NewRule(_) => "↵ add · tab next · ←→ change · esc back",
        Step::Assistants(_) => "n rename · x forget · esc back",
        Step::RenameAssistant { .. } => "↵ save · esc back",
        Step::ForgetAssistant { .. } => "↵ forget · esc cancel",
    }
}

fn recovery(buf: &mut Buffer, body: Rect, y: &mut u16, r: &Recovery) {
    let t = theme();
    wrapped(buf, body, y, &tr("Save your recovery code"), t.bold);
    *y += 1;
    wrapped(buf, body, y, &r.code, t.bold);
    *y += 1;
    let note = tr(
        "It makes another computer the owner of {network} if {name} is lost. It's shown only once and kept on no computer.",
    );
    wrapped(buf, body, y, &fill(&note, &[("network", &r.network), ("name", &r.computer)]), t.secondary);
}

fn invite_step(buf: &mut Buffer, body: Rect, y: &mut u16, n: &NetworkSheet, invite: Option<&(String, i64)>) {
    let t = theme();
    wrapped(buf, body, y, &tr("Invite a computer"), t.bold);
    *y += 1;
    match invite {
        None => wrapped(buf, body, y, &tr("Getting an invite…"), t.dim),
        Some((code, until)) => {
            wrapped(buf, body, y, code, t.bold);
            *y += 1;
            let note = fill(
                &tr("One use. Works until {time} while {name} stays on."),
                &[("time", &clock(*until)), ("name", &n.computer())],
            );
            wrapped(buf, body, y, &note, t.secondary);
            let join = tr("On the other computer, choose Join with invite under Network.");
            wrapped(buf, body, y, &join, t.secondary);
        }
    }
}

fn recover(buf: &mut Buffer, body: Rect, y: &mut u16, code: &Editor) -> Range<u16> {
    let t = theme();
    wrapped(buf, body, y, &tr("Recover ownership"), t.bold);
    wrapped(buf, body, y, &tr("For when the owner is lost: this computer becomes the owner."), t.secondary);
    *y += 1;
    only_field(buf, body, y, code, "Recovery code")
}

fn leave(buf: &mut Buffer, body: Rect, y: &mut u16, n: &NetworkSheet) {
    let t = theme();
    let network = n.name();
    wrapped(buf, body, y, &tr("Leave {network}?").replace("{network}", network), t.red);
    let note = tr(
        "This computer stops being in {network}. The others keep listing it until the owner or an admin removes it there; rejoining needs a new invite.",
    );
    wrapped(buf, body, y, &note.replace("{network}", network), t.text);
}

fn remove(buf: &mut Buffer, body: Rect, y: &mut u16, computer: &str, cascade: bool) {
    let t = theme();
    wrapped(buf, body, y, &tr("Remove {name} from the network?").replace("{name}", computer), t.red);
    wrapped(buf, body, y, &tr("It can't come back with its current key."), t.text);
    *y += 1;
    let mark = if cascade { "◉" } else { "○" };
    wrapped(buf, body, y, &format!("{mark} {}", tr("Also remove the computers it invited")), t.text);
    wrapped(buf, body, y, &format!("  {}", tr("For a stolen computer.")), t.secondary);
}

/// The computers, or how to start; then the cloud assistants switch. `window` rows of it show at once. Returns the
/// picked computer's row and the row after the page's last one.
fn list(buf: &mut Buffer, body: Rect, n: &NetworkSheet, window: u16) -> (Range<u16>, u16) {
    let t = theme();
    let mut y = body.y;
    let mut picked = y..y + 1;
    if n.view.is_none() {
        put(buf, body.x, y, body.width, &tr("Loading…"), t.dim.patch(t.panel));
        return (picked, y + 1);
    }
    if let Some(current) = n.current() {
        y = networks_line(buf, body, y, n);
        let me = n.computer();
        let role = role_name(n.role());
        let connector = current["connector"].as_str().map_or_else(|| tr(CONNECTORS[0].0), connector_name);
        wrapped(buf, body, &mut y, &format!("{me} · {role} · {connector}"), t.secondary);
        y += 1;
        let computers: Vec<[String; 4]> = n.computers().iter().map(computer_words).collect();
        let columns = computer_columns(&computers, body.width);
        for (i, words) in computers.iter().enumerate() {
            computer_row(buf, body, y, (words, columns), i == n.cursor);
            if i == n.cursor {
                picked = y..y + 1;
            }
            y += 1;
        }
        if !n.rules().is_empty() {
            y += 1;
            wrapped(buf, body, &mut y, &tr("Who may message bots here"), t.bold);
            let under = Rect { x: body.x + 2, width: body.width.saturating_sub(2), ..body };
            for rule in n.rules().iter().take(RULES) {
                wrapped(buf, under, &mut y, &n.rule_text(rule), t.secondary);
            }
            if n.rules().len() > RULES {
                line(buf, under, &mut y, &l10n::keys("w show"), t.dim);
            }
        }
    } else {
        wrapped(buf, body, &mut y, &tr("Not in a network."), t.bold);
        let note = tr("Connect your computers so bots on one can message bots on another.");
        wrapped(buf, body, &mut y, &note, t.secondary);
    }
    // Under the sessions, a free line over each: the limit on their wakes, the assistants' addresses, the cloud switch.
    let wakes = n.session_wakes().map(session_wakes);
    let cloud = n.says("assistantsAvailable").then(|| assistants(n.says("assistants")));
    let apps = u16::from(!n.cloud_assistants().is_empty()) * 2;
    let switches = [&wakes, &cloud].into_iter().flatten().map(|switch| switch.height(body.width) + 1).sum::<u16>();
    // As many sessions as leave those in the window, and one at least.
    let rest = (body.y + window).saturating_sub(y + 2 + switches + apps);
    y = sessions(buf, body, y + 1, rest.max(2), n);
    if let Some(wakes) = wakes {
        y = wakes.draw(buf, body, y + 1);
    }
    if apps > 0 {
        network_assistants::summary(buf, body, y + 1, n);
        y += 2;
    }
    if let Some(cloud) = cloud {
        y = cloud.draw(buf, body, y + 1);
    }
    (picked, y)
}

/// The networks this computer is in, the shown one bracketed; switching only when there are several.
fn networks_line(buf: &mut Buffer, body: Rect, y: u16, n: &NetworkSheet) -> u16 {
    let t = theme();
    let several = n.networks().len() > 1;
    let end = if several {
        rput(buf, body.x + 12, body.right(), y, &l10n::keys("←→ network"), t.dim.patch(t.panel)) - 1
    } else {
        body.right()
    };
    let label = |(i, net): (usize, &Value)| {
        let name = net["name"].as_str().unwrap_or_default();
        let (text, style) =
            if i == n.net { (format!("‹ {name} ›"), t.bold) } else { (format!("  {name}  "), t.secondary) };
        (text, style.patch(t.panel))
    };
    let labels: Vec<(String, Style)> = n.networks().iter().enumerate().map(label).collect();
    tabs(buf, Rect::new(body.x, y, end - body.x, 1), &labels, n.net);
    y + 1
}

/// This computer's coding agents' sessions under their title, one line each in the host's order (running, then the
/// most recent, the older ones dimmed last), as many as `room` rows hold, then how many more there are.
fn sessions(buf: &mut Buffer, body: Rect, mut y: u16, room: u16, n: &NetworkSheet) -> u16 {
    let t = theme();
    let all = n.sessions();
    if all.is_empty() {
        return y.saturating_sub(1);
    }
    line(buf, body, &mut y, &tr("Agents"), t.bold);
    let room = usize::from(room);
    // The last row says how many more when they don't all fit.
    let fit = if all.len() > room { room.saturating_sub(1) } else { all.len() };
    for s in &all[..fit] {
        let runs = s["runs"] == true;
        let address = s["address"].as_str().unwrap_or_default();
        let title = s["title"].as_str();
        let state = match s["state"].as_str() {
            Some("working") => Some(tr("Working")),
            Some("idle") => Some(tr("Idle")),
            _ => None,
        };
        let tier = match s["tier"].as_str() {
            Some("pull") => Some(tr("Checks its mail")),
            Some("turn") => Some(tr("Told of mail at its next step")),
            Some("push") => Some(tr("Told of mail as it comes")),
            _ => None,
        };
        let mut detail: Vec<String> = [title.map(|_| address.into()), state.map(Into::into), tier.map(Into::into)]
            .into_iter()
            .flatten()
            .collect();
        let name = if s["older"] == true { t.dim } else { t.text };
        // Two columns for the dot and its space, two between title and details: the address goes in whole first, then
        // the state and the mail text as room allows, and the title gets what is left (12 to 34).
        let fixed = 2 + 2 + 12;
        let width = |d: &[String]| u16::try_from(md::width(&d.join(" · "))).unwrap_or(u16::MAX);
        while detail.len() > 1 && fixed + width(&detail) > body.width {
            detail.pop();
        }
        let detail = detail.join(" · ");
        // No state, no dot: unknown isn't offline.
        let dot = if s["state"].is_null() {
            " "
        } else if runs {
            "●"
        } else {
            "○"
        };
        let x = put(buf, body.x, y, 2, dot, if runs { t.text } else { t.dim }.patch(t.panel)) + 1;
        let rest = width(std::slice::from_ref(&detail));
        let room = body.width.saturating_sub(2 + 2 + rest).clamp(12, 34);
        let x =
            put(buf, x, y, room + 2, &md::truncate(title.unwrap_or(address), usize::from(room)), name.patch(t.panel));
        let x = x + 2;
        put(buf, x, y, body.right().saturating_sub(x), &detail, t.secondary.patch(t.panel));
        y += 1;
    }
    if fit < all.len() {
        line(
            buf,
            body,
            &mut y,
            &fill(&tr("More sessions: {count}"), &[("count", &(all.len() - fit).to_string())]),
            t.dim,
        );
    }
    y
}

/// A switch of the list: how it stands and its keys beside its label, or under it where they have no room, each on a line
/// of its own if need be; then what it does.
struct Switch {
    label: Cow<'static, str>,
    on: bool,
    state: String,
    keys: Cow<'static, str>,
    about: Cow<'static, str>,
}

impl Switch {
    /// The lines its state and its keys take under its label in `width` cells: none, one or two.
    fn under(&self, width: u16) -> u16 {
        let both = w(&self.state) + 2 + w(&self.keys);
        let fits = |before: usize| before + both <= usize::from(width);
        if fits(w(&self.label) + 2) { 0 } else { 2 - u16::from(fits(2)) }
    }

    fn height(&self, width: u16) -> u16 {
        1 + self.under(width) + u(text_lines(&self.about, width, usize::MAX).len())
    }

    /// Draws it from row `y` on; returns the row after it.
    fn draw(&self, buf: &mut Buffer, body: Rect, mut y: u16) -> u16 {
        let t = theme();
        if y >= body.bottom() {
            return y;
        }
        put(buf, body.x, y, body.width, &self.label, t.text.patch(t.panel));
        let state = if self.on { t.text } else { t.secondary }.patch(t.panel);
        let (keys, under) = (t.dim.patch(t.panel), self.under(body.width));
        if under == 0 {
            let x = rput(buf, body.x, body.right(), y, &self.keys, keys);
            rput(buf, body.x, x - 2, y, &self.state, state);
        } else if y + under < body.bottom() {
            y += under;
            let x = put(buf, body.x + 2, y + 1 - under, body.width - 2, &self.state, state) + 2;
            let x = if under > 1 { body.x + 2 } else { x };
            put(buf, x, y, body.right().saturating_sub(x), &self.keys, keys);
        }
        y += 1;
        wrapped(buf, body, &mut y, &self.about, t.secondary);
        y
    }
}

/// The computer's limit on a session's wakes by push: off, or how many an hour.
fn session_wakes(l: crate::store::Limit) -> Switch {
    Switch {
        label: tr("Limit session wake-ups"),
        on: l.on,
        state: if l.on {
            format!("◉ {} · {} {}", tr("On"), tr("Per hour"), l.at)
        } else {
            format!("○ {}", tr("Off"))
        },
        keys: if l.on { "u · - +" } else { "u" }.into(),
        about: tr(
            "A coding agent session on this computer is woken by new letters at most this many times an hour. Off: every letter can wake it.",
        ),
    }
}

/// The cloud assistants switch, for a computer in a Codync account (only there can they reach it).
fn assistants(on: bool) -> Switch {
    Switch {
        label: tr("Cloud assistants"),
        on,
        state: if on { format!("◉ {}", tr("On")) } else { format!("○ {}", tr("Off")) },
        keys: l10n::keys("a on/off").into(),
        about: if on {
            tr(
                "ChatGPT or Claude in your Codync account can message this computer's bots. Codync's cloud can read these calls.",
            )
        } else {
            tr("Let ChatGPT or Claude message this computer's bots through your Codync account.")
        },
    }
}

/// The network's rules listed under its computers; `w` shows them all.
const RULES: usize = 3;

/// The most cells a computer's name gets on its row.
const NAME: usize = 20;

/// Fewer cells than this say nothing of a computer's bots.
const BOTS: u16 = 10;

/// A computer in words: its name, its role, how it stands and its bots.
fn computer_words(c: &Value) -> [String; 4] {
    let name = c["name"].as_str().unwrap_or_default();
    let state = if c["me"] == true {
        tr("This computer").into_owned()
    } else if c["online"] == true {
        format!("● {}", tr("Online"))
    } else {
        format!("○ {}", tr("Away"))
    };
    let bots: Vec<&str> = c["agents"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
    let offered = if bots.is_empty() { tr("No bots").into_owned() } else { bots.join(", ") };
    [name.to_owned(), role_name(c["role"].as_str().unwrap_or_default()), state, offered]
}

/// The cells of the computers' columns in `width`: their names give way last, their bots and roles first.
fn computer_columns(computers: &[[String; 4]], width: u16) -> [u16; 4] {
    let widest = |column: usize| u(computers.iter().map(|words| w(&words[column])).max().unwrap_or_default());
    let (state, room) = (widest(2), width.saturating_sub(2));
    let role = Some(widest(1)).filter(|role| role + state + 16 <= room).unwrap_or_default();
    let taken = state + 2 + if role > 0 { role + 2 } else { 0 };
    let name = widest(0).min(u(NAME)).min(room.saturating_sub(taken));
    let bots = Some(room.saturating_sub(name + taken + 2)).filter(|bots| *bots >= BOTS).unwrap_or_default();
    [name, role, state, bots]
}

fn computer_row(buf: &mut Buffer, body: Rect, y: u16, (words, columns): (&[String; 4], [u16; 4]), sel: bool) {
    let t = theme();
    let base = if sel { t.sel } else { t.panel };
    if sel {
        restyle(buf, Rect::new(body.x - 1, y, body.width + 2, 1), t.sel);
    }
    put(buf, body.x, y, 2, if sel { "▸" } else { " " }, t.secondary.patch(base));
    let mut x = body.x + 2;
    for ((word, column), style) in words.iter().zip(columns).zip([t.bold, t.text, t.secondary, t.secondary]) {
        if column > 0 {
            put(buf, x, y, column, word, style.patch(base));
            x += column + 2;
        }
    }
}

fn role_name(role: &str) -> String {
    tr(match role {
        "owner" => "Owner",
        "admin" => "Admin",
        _ => "Member",
    })
    .into_owned()
}

/// The fields of a network to create or, with an invite, to join; then what the connector means. Returns the rows of the
/// field in use.
fn setup(buf: &mut Buffer, body: Rect, y: &mut u16, s: &Setup, join: bool) -> Range<u16> {
    let t = theme();
    let title = if join { "Join with invite" } else { "Create network" };
    wrapped(buf, body, y, &tr(title), t.bold);
    *y += 1;
    let mut on = *y..*y;
    let label = |field: SetupField| {
        tr(match field {
            SetupField::Invite => "Invite",
            SetupField::Network => "Network name",
            SetupField::Name => "Computer name",
            SetupField::Connector => "Connector",
            SetupField::Relay => "Relay address",
        })
    };
    let labels: Vec<_> = s.fields(join).into_iter().map(label).collect();
    let rows = FormRows::of(labels.iter().map(AsRef::as_ref), body.width);
    for (field, label) in s.fields(join).into_iter().zip(&labels) {
        let (top, active) = (*y, field == s.field);
        let r = rows.label(buf, body, y, label, active);
        match field {
            SetupField::Invite => {
                input_line(buf, r, r.y, &s.invite, "Paste the invite from the other computer.", active, false);
            }
            SetupField::Network => {
                // interface-text-ok: a sample name
                let hint = if join { "From the invite" } else { "home" };
                input_line(buf, r, r.y, &s.network, hint, active, false);
            }
            SetupField::Name => input_line(buf, r, r.y, &s.name, "Host name", active, false),
            SetupField::Relay => input_line(buf, r, r.y, &s.relay, "https://relay.example.com", active, false),
            SetupField::Connector => {
                let shown = format!("‹ {} ›", tr(CONNECTORS[s.connector].0));
                put(buf, r.x, r.y, r.width, &shown, if active { t.bold } else { t.text }.patch(t.panel));
            }
        }
        if active {
            on = top..*y;
        }
    }
    *y += 1;
    wrapped(buf, body, y, &tr(CONNECTORS[s.connector].2), t.secondary);
    if s.field == SetupField::Connector {
        // What the choice means is part of it.
        on.end = *y;
    }
    on
}

pub(super) fn line(buf: &mut Buffer, body: Rect, y: &mut u16, text: &str, style: Style) {
    if *y < body.bottom() {
        put(buf, body.x, *y, body.width, text, style.patch(theme().panel));
        *y += 1;
    }
}

pub(super) fn wrapped(buf: &mut Buffer, body: Rect, y: &mut u16, text: &str, style: Style) {
    let below = Rect { y: *y, height: body.bottom().saturating_sub(*y), ..body };
    *y = put_text(buf, below, text, style.patch(theme().panel));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SHORT: u16 = 17;

    #[test]
    fn sessions_list_in_the_hosts_order_and_say_how_many_more_dont_fit() {
        let all = json!([
            {"address": "billing-claude", "title": "Fix refunds", "state": "working", "runs": true, "tier": "pull"},
            {"address": "web-codex", "state": "offline", "runs": false},
            {"address": "infra-codex", "older": true},
        ]);
        let text = |height: u16| {
            let view = json!({"joined": false, "sessions": all, "assistantsAvailable": true});
            let n = NetworkSheet { view: Some(view), ..Default::default() };
            let mut buf = Buffer::empty(Rect::new(0, 0, 100, height));
            let area = buf.area;
            network(&mut buf, area, &n);
            buf.content.iter().map(ratatui::buffer::Cell::symbol).collect::<String>()
        };
        let tall = text(30);
        // Network is out of beta: the sheet's title is the name alone.
        assert!(tall.contains("Network") && !tall.contains("Beta"), "{tall}");
        assert!(tall.contains("Agents") && tall.contains("Working · Checks its mail"), "{tall}");
        let at = |s: &str| tall.find(s).unwrap_or(usize::MAX);
        assert!(at("Fix refunds") < at("web-codex") && at("web-codex") < at("infra-codex"), "{tall}");
        assert!(tall.contains("● Fix refunds  billing-claude · Working"), "spaced apart: {tall}");
        assert!(tall.contains("○ web-codex") && tall.contains("  infra-codex"), "no state, no dot: {tall}");
        assert!(!tall.contains("More sessions"), "{tall}");
        let short = text(SHORT);
        assert!(short.contains("Fix refunds") && short.contains("More sessions: 2"), "{short}");
        assert!(short.contains("Cloud assistants"), "the switch keeps its row: {short}");
        // Narrow: the address stays whole, the mail text gives way first.
        let address = "a-very-long-repository-name-claude-40ch";
        let narrow = {
            let view = json!({"joined": false, "assistantsAvailable": true, "sessions": [
                {"address": address, "title": "A title long enough to be cut", "state": "working", "runs": true, "tier": "pull"},
            ]});
            let n = NetworkSheet { view: Some(view), ..Default::default() };
            let mut buf = Buffer::empty(Rect::new(0, 0, 64, 30));
            let area = buf.area;
            network(&mut buf, area, &n);
            buf.content.iter().map(ratatui::buffer::Cell::symbol).collect::<String>()
        };
        assert!(narrow.contains(address), "{narrow}");
        // Exactly enough room keeps the state: the check and the drawing count the same columns.
        let fits = |width: u16| {
            let view = json!({"joined": false, "assistantsAvailable": true, "sessions": [
                {"address": "billing-claude", "title": "A title long enough to be cut", "state": "working", "runs": true},
            ]});
            let n = NetworkSheet { view: Some(view), ..Default::default() };
            let mut buf = Buffer::empty(Rect::new(0, 0, width, 30));
            let area = buf.area;
            network(&mut buf, area, &n);
            buf.content
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
                .contains("billing-claude · Working")
        };
        // Wide characters count by the columns they take: at 46 a CJK address and its state still fit whole.
        let wide = {
            let view = json!({"joined": false, "assistantsAvailable": true, "sessions": [
                {"address": "界-codex", "title": "A title long enough to be cut", "state": "working", "runs": true},
            ]});
            let n = NetworkSheet { view: Some(view), ..Default::default() };
            let mut buf = Buffer::empty(Rect::new(0, 0, 46, 30));
            let area = buf.area;
            network(&mut buf, area, &n);
            buf.content.iter().map(ratatui::buffer::Cell::symbol).collect::<String>()
        };
        assert!(wide.contains("-codex · Working"), "{wide}");
        let first = (30..90).find(|w| fits(*w)).expect("the state fits somewhere");
        assert!((first..90).all(fits), "once it fits, wider keeps it");
    }
}
