//! The MCP access sheet: the access rules for cloud assistants and this computer's sessions and from one outside app to
//! another (`accessRules` of the network view, saved whole with `setAccessRules`), then the outside apps that may drive this computer's threads
//! (`mcpClients`; docs/features/mcp-access.md), each at its own row. ←/→ changes the selected row's level, x deletes a
//! rule naming one sender or bot, d puts a default back (or an app's own level at the default it would follow), a adds one (who, which bot, how far), n gives a new app access (its token shown once, y copies the command with it), s lets
//! the selected app run routines and workflows (at Allow) or stops it, r renews an app, x revokes it after a second x.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};

use super::super::app::{After, App, Editor, Overlay, copy, cycle};
use super::Scroll;
use crate::access::{Kind, Level};

/// The groups of the access rules the sheet lists before the apps and their rules: the host's kind, its name, what it is.
pub const GROUPS: [(Kind, &str, &str); 2] = [
    (
        Kind::Cloud,
        "Cloud assistants",
        "ChatGPT or Claude through your Codync account. Codync's cloud can read these calls.",
    ),
    (
        Kind::Session,
        "Sessions on this computer",
        "Coding agents here without a token. Any program of yours can act as one.",
    ),
];

/// The group's kind when the sheet lists `rule` of it: every cloud and session rule, and of the apps' those from one
/// app to another and the defaults (an app's own level is on its row below). The default between apps shows once there
/// are two (`several`), or when it was changed.
fn listed(group: &Value, rule: &Value, several: bool) -> Option<Kind> {
    let kind = [Kind::Cloud, Kind::Session, Kind::App].into_iter().find(|k| group["kind"] == k.word())?;
    let shown = match (kind, rule["toKind"] == "app", is_default(rule)) {
        (Kind::App, true, true) => several || rule["access"] != rule["defaultLevel"],
        (Kind::App, to_app, default) => to_app || default,
        _ => true,
    };
    shown.then_some(kind)
}

/// Whether `rule` is one of Codync's own defaults, from a host that lets them change.
pub fn is_default(rule: &Value) -> bool {
    rule["defaultLevel"].is_string()
}

#[derive(Default)]
pub enum McpStep {
    #[default]
    List,
    /// Naming a new app.
    Name(Editor),
    /// The command with a new app's token, shown this once.
    Token(String),
    /// Asked once to revoke this app.
    Revoke(String),
    /// A new rule for cloud assistants or this computer's sessions.
    NewRule(RuleDraft),
}

/// The fields of the add-rule form, in the order tab goes through them.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum DraftField {
    #[default]
    Access,
    From,
    To,
}

const DRAFT_FIELDS: [DraftField; 3] = [DraftField::Access, DraftField::From, DraftField::To];

/// One sender the add-rule form offers.
pub struct DraftSender {
    pub kind: Kind,
    /// What `from` names after its kind, `*` for any.
    pub id: String,
    pub label: String,
}

/// A new rule as the form builds it: who (a group's kind and a sender of it, `*` for any), which bot (an app's: which
/// other app), how far.
/// The choices are taken when it opens, so a `network` event under the form doesn't move a pick.
pub struct RuleDraft {
    pub senders: Vec<DraftSender>,
    /// (bot id, its name), `*` first.
    pub bots: Vec<(String, String)>,
    /// (`app:<id>`, its name): the apps a rule can go between, none from a host without such rules.
    pub apps: Vec<(String, String)>,
    pub from: usize,
    pub to: usize,
    pub access: Level,
    pub field: DraftField,
}

impl RuleDraft {
    /// The sender kind picked.
    pub fn kind(&self) -> Kind {
        self.senders.get(self.from).map_or(Kind::Cloud, |s| s.kind)
    }

    /// Whom the picked sender's rule can name: every bot, or for an app the other apps.
    pub fn targets(&self) -> Vec<&(String, String)> {
        match self.senders.get(self.from) {
            Some(s) if s.kind == Kind::App => {
                self.apps.iter().filter(|(id, _)| id.strip_prefix("app:") != Some(s.id.as_str())).collect()
            }
            _ => self.bots.iter().collect(),
        }
    }

    /// Whether it is for any sender and any bot: the group's default itself.
    pub fn is_default(&self) -> bool {
        self.senders.get(self.from).is_some_and(|s| s.id == "*")
            && self.targets().get(self.to).is_some_and(|t| t.0 == "*")
    }

    /// The row it adds.
    pub fn row(&self) -> Value {
        let s = &self.senders[self.from];
        let (to, label) = self.targets()[self.to];
        let mut row = json!({"from": format!("{}:{}", s.kind.word(), s.id), "to": to, "access": self.access});
        if s.kind == Kind::App {
            // Shown before the host answers as it will list it.
            row["label"] = json!(s.label);
            row["toLabel"] = json!(label);
            row["toKind"] = "app".into();
        }
        row
    }
}

#[derive(Default)]
pub struct McpSheet {
    /// `mcpClients`' answer; none until it came, or from a host before MCP access.
    pub data: Option<Value>,
    /// The access rules, grouped, as the network view last brought them (`accessRules`).
    pub rules: Value,
    pub cursor: usize,
    /// How far on from it the page shows.
    pub scroll: Scroll,
    pub step: McpStep,
    pub error: Option<String>,
    /// Changes waiting for the one the host is taking now: sent one at a time, so they land in the order made.
    writes: std::collections::VecDeque<(&'static str, Value)>,
    /// A change is on its way to the host.
    writing: bool,
    /// A new app is being made: its reply carries the token, shown only once.
    creating: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum McpReply {
    View,
    Created,
    Changed,
}

impl McpSheet {
    /// The apps still let in, as the host lists them.
    pub fn apps(&self) -> Vec<&Value> {
        let all = self.data.as_ref().and_then(|d| d["clients"].as_array());
        all.into_iter().flatten().filter(|c| c["revokedAt"].is_null()).collect()
    }

    /// The rules the sheet lists, in order (`listed`): each with its group's kind.
    pub fn rule_rows(&self) -> Vec<(Kind, &Value)> {
        let several = !self.rule_apps().is_empty();
        let groups = self.rules.as_array().into_iter().flatten();
        let rows = groups.flat_map(|g| g["rows"].as_array().into_iter().flatten().map(move |r| (g, r)));
        rows.filter_map(|(g, r)| Some((listed(g, r, several)?, r))).collect()
    }

    /// This computer's own row, between its threads and bots (`access`, `defaultLevel`, `levels`, `detail`); none from a
    /// host without it.
    pub fn local(&self) -> Option<&Value> {
        self.rules.as_array().into_iter().flatten().find(|g| g["kind"] == "local" && is_default(g))
    }

    /// How many rows come before the apps': the rules, then this computer's own.
    pub fn rows_before_apps(&self) -> usize {
        self.rule_rows().len() + usize::from(self.local().is_some())
    }

    fn rows(&self) -> usize {
        self.rows_before_apps() + self.apps().len()
    }

    /// Whether the app `id` has no row of its own and follows the Any app default.
    pub fn follows_default(&self, id: &Value) -> bool {
        self.app_row(&json!("*")).is_some_and(is_default) && self.app_row(id).is_none_or(|r| r["inherited"] == true)
    }

    /// The row of the table with the app `id`'s own level, or the level it inherits.
    fn app_row(&self, id: &Value) -> Option<&Value> {
        let from = format!("app:{}", id.as_str()?);
        let rows = self.rules.as_array().into_iter().flatten().filter_map(|g| g["rows"].as_array()).flatten();
        rows.into_iter().find(|r| r["from"] == from.as_str() && r["to"] == "*")
    }

    /// What an app without a row of its own gets (`app:* → *`); Auto from a host that doesn't say.
    pub fn new_app_level(&self) -> &str {
        self.app_row(&json!("*")).and_then(|r| r["access"].as_str()).unwrap_or(Level::Auto.word())
    }

    /// Puts the selected default back, or has the selected app follow the default again, and the call that saves it;
    /// none on any other row.
    pub fn restore_selected(&mut self) -> Option<(&'static str, Value)> {
        if let Some(id) = self.app_mut().map(|a| a["id"].clone()) {
            // Only where there is a default to follow: an older host keeps the app's level with the app.
            if self.follows_default(&id) || self.default_for(Kind::App).is_none() {
                return None;
            }
            let from = format!("app:{}", id.as_str()?);
            self.remove_row(&from, &json!("*"));
            return Some(("setAccessRules", self.table()));
        }
        if let Some(local) = self.local_mut() {
            local["access"] = local["defaultLevel"].clone();
            return Some(("setAccessRules", json!({"local": local["access"]})));
        }
        let rule = self.rule_mut().filter(|r| is_default(r))?;
        rule["access"] = rule["defaultLevel"].clone();
        Some(("setAccessRules", self.table()))
    }

    fn remove_row(&mut self, from: &str, to: &Value) {
        for rows in self.rules.as_array_mut().into_iter().flatten().filter_map(|g| g["rows"].as_array_mut()) {
            rows.retain(|r| !(r["from"] == from && r["to"] == *to));
        }
    }

    /// This computer's own row, when it is the selected one.
    fn local_mut(&mut self) -> Option<&mut Value> {
        if self.cursor != self.rule_rows().len() {
            return None;
        }
        self.rules.as_array_mut()?.iter_mut().find(|g| g["kind"] == "local" && is_default(g))
    }

    /// The whole table as `setAccessRules` takes it, every group's rows in order. Not the ones the host filled in: sent
    /// back after the default moved, they would read as the user's own.
    fn table(&self) -> Value {
        let rows = self.rules.as_array().into_iter().flatten().filter_map(|g| g["rows"].as_array()).flatten();
        json!({"rows": rows.filter(|r| r["inherited"] != true).collect::<Vec<_>>()})
    }

    /// The selected rule, as the sheet shows it.
    fn rule_mut(&mut self) -> Option<&mut Value> {
        let (from, to) = {
            let rows = self.rule_rows();
            let rule = rows.get(self.cursor)?.1;
            (rule["from"].clone(), rule["to"].clone())
        };
        let rows = self.rules.as_array_mut()?.iter_mut().filter_map(|g| g["rows"].as_array_mut()).flatten();
        // Another computer's rows name an agent, never a `cloud:`, `session:` or `app:` sender.
        rows.into_iter().find(|r| r["from"] == from && r["to"] == to)
    }

    /// Deletes the selected rule when it names one sender or bot (a group's catch-all stays: it is the group's level).
    pub fn delete_selected(&mut self) -> Option<(&'static str, Value)> {
        let (from, to) = {
            let rule = self.rule_mut()?;
            (rule["from"].as_str()?.to_owned(), rule["to"].clone())
        };
        if from.ends_with(":*") && (to == "*" || to == "app:*") {
            return None;
        }
        self.remove_row(&from, &to);
        Some(("setAccessRules", self.table()))
    }

    /// The selected app, as the sheet shows it.
    fn app_mut(&mut self) -> Option<&mut Value> {
        let i = self.cursor.checked_sub(self.rows_before_apps())?;
        let all = self.data.as_mut()?["clients"].as_array_mut()?;
        all.iter_mut().filter(|c| c["revokedAt"].is_null()).nth(i)
    }

    /// Moves the selected row's level one step (`by`) on screen, and the call that tells the host. Shown at once, so
    /// a key pressed before the host answers steps on from it, never from the host's last answer.
    pub fn step_selected(&mut self, by: i8) -> Option<(&'static str, Value)> {
        if let Some(app) = self.app_mut().map(|a| a.clone()) {
            let level = step_level(self.app_level(&app), by, &Level::ALL);
            self.app_mut()?["access"] = json!(level);
            let id = app["id"].clone();
            // Its row in the table too, so a table saved before the host answers carries it.
            let from = format!("app:{}", id.as_str().unwrap_or_default());
            self.remove_row(&from, &json!("*"));
            let row = json!({"from": from, "to": "*", "access": level, "label": app["label"]});
            let apps = self.rules.as_array_mut().into_iter().flatten().find(|g| g["kind"] == Kind::App.word());
            if let Some(rows) = apps.and_then(|g| g["rows"].as_array_mut()) {
                rows.insert(0, row);
            }
            return Some(("mcpClientUpdate", json!({"id": id, "access": level})));
        }
        let step = |row: &mut Value| {
            let levels: Vec<Level> =
                serde_json::from_value(row["levels"].clone()).unwrap_or_else(|_| Level::ALL.to_vec());
            row["access"] = json!(step_level(row["access"].as_str().unwrap_or_default(), by, &levels));
        };
        if let Some(local) = self.local_mut() {
            step(local);
            return Some(("setAccessRules", json!({"local": local["access"]})));
        }
        let rule = self.rule_mut()?;
        step(rule);
        Some(("setAccessRules", self.table()))
    }

    /// The level the sheet shows for an app: the default's while it follows it.
    pub fn app_level<'a>(&'a self, app: &'a Value) -> &'a str {
        let level = if self.follows_default(&app["id"]) { Some(self.new_app_level()) } else { app["access"].as_str() };
        level.unwrap_or_default()
    }

    /// The default a new rule from `kind` comes before: its level; none from an older host.
    pub fn default_for(&self, kind: Kind) -> Option<&str> {
        let group = self.rules.as_array()?.iter().find(|g| g["kind"] == kind.word())?;
        let rows = group["rows"].as_array()?;
        rows.iter().find(|r| is_default(r) && (kind != Kind::App || r["toKind"] == "app"))?["access"].as_str()
    }

    /// The levels a new rule of `kind` can take, as the host sends them with its group.
    pub fn levels_of(&self, kind: Kind) -> Vec<Level> {
        let group = self.rules.as_array().into_iter().flatten().find(|g| g["kind"] == kind.word());
        group.and_then(|g| serde_json::from_value(g["levels"].clone()).ok()).unwrap_or_else(|| Level::ALL.to_vec())
    }

    /// The apps a rule can go between, as the host names them (`targets`); none while there are fewer than two, or from a
    /// host without such rules.
    fn rule_apps(&self) -> Vec<(String, String)> {
        let group = self.rules.as_array().into_iter().flatten().find(|g| g["kind"] == Kind::App.word());
        let named = |t: &Value| Some((t["id"].as_str()?.to_owned(), t["label"].as_str()?.to_owned()));
        let apps: Vec<_> =
            group.and_then(|g| g["targets"].as_array()).into_iter().flatten().filter_map(named).collect();
        if apps.len() > 1 { apps } else { Vec::new() }
    }

    /// Adds `row` at the top of its group (a rule naming one sender or bot comes first anyway), replacing one for the
    /// same sender and bot, and the call that saves the table.
    pub fn add(&mut self, kind: Kind, row: Value) -> Option<(&'static str, Value)> {
        let groups = self.rules.as_array_mut()?;
        if !groups.iter().any(|g| g["kind"] == kind.word()) {
            groups.push(json!({"kind": kind, "rows": []}));
        }
        let group = groups.iter_mut().find(|g| g["kind"] == kind.word())?;
        let rows = group["rows"].as_array_mut()?;
        rows.retain(|r| !(r["from"] == row["from"] && r["to"] == row["to"]));
        rows.insert(0, row);
        Some(("setAccessRules", self.table()))
    }

    /// Queues a change; the one to send now, when none is on its way.
    pub fn write(&mut self, method: &'static str, body: Value) -> Option<(&'static str, Value)> {
        self.writes.push_back((method, body));
        if self.writing { None } else { self.next_write() }
    }

    /// A change is on its way to the host, or waits to go.
    pub fn saving(&self) -> bool {
        self.writing || self.creating
    }

    /// The change to send once the host answered the last one, if one waits.
    pub fn next_write(&mut self) -> Option<(&'static str, Value)> {
        let next = self.writes.pop_front();
        self.writing = next.is_some();
        next
    }

    /// Switches whether the selected app may run routines and workflows, on screen at once as [`Self::step_selected`].
    pub fn switch_runs(&mut self) -> Option<Value> {
        let app = self.app_mut()?;
        let runs = app["runs"] != true;
        app["runs"] = runs.into();
        Some(json!({"id": app["id"], "runs": runs}))
    }
}

/// The level after (`+1`) or before (`-1`) `now` (as the host spells it) on `ladder`, staying within it.
pub fn step_level(now: &str, by: i8, ladder: &[Level]) -> Level {
    let at = Level::parse(now).and_then(|l| ladder.iter().position(|x| *x == l)).unwrap_or(0);
    let next = if by > 0 { (at + 1).min(ladder.len() - 1) } else { at.saturating_sub(1) };
    ladder[next]
}

/// Whole days an app's access has left, rounded up as the desktop app does; none once it expired.
pub fn days_left(expires_at: i64, now: i64) -> Option<i64> {
    let day = 86_400_000;
    let left = expires_at - now;
    (left > 0).then(|| (left + day - 1) / day)
}

impl App {
    pub fn open_mcp_access(&mut self) {
        self.call("mcpClients", json!({}), After::Mcp(McpReply::View));
        let rules = self.network["accessRules"].clone();
        self.overlays.push(Overlay::Mcp(Box::new(McpSheet { rules, ..McpSheet::default() })));
    }

    pub(in crate::tui) fn mcp_reply(&mut self, r: McpReply, res: Result<Value, String>) {
        let Some(Overlay::Mcp(s)) = self.overlays.iter_mut().rev().find(|o| matches!(o, Overlay::Mcp(_))) else {
            return;
        };
        if let McpReply::Changed = r {
            // The next change goes once this one landed; the list is read again after the last.
            let next = s.next_write();
            match res {
                Err(e) => s.error = Some(e),
                // `setAccessRules` answers with the network view.
                Ok(v) if v.get("accessRules").is_some() && next.is_none() => s.rules = v["accessRules"].clone(),
                Ok(_) => {}
            }
            return match next {
                Some((method, body)) => self.call(method, body, After::Mcp(McpReply::Changed)),
                None => self.call("mcpClients", json!({}), After::Mcp(McpReply::View)),
            };
        }
        if let McpReply::Created = r {
            s.creating = false;
        }
        match (r, res) {
            (_, Err(e)) => s.error = Some(e),
            (McpReply::View, Ok(v)) => {
                s.error = None;
                s.data = Some(v);
                s.rules = self.network["accessRules"].clone();
                s.cursor = s.cursor.min(s.rows().saturating_sub(1));
            }
            (McpReply::Created, Ok(v)) => {
                s.step = McpStep::Token(v["command"].as_str().unwrap_or_default().to_owned());
                s.scroll = Scroll::default();
                self.call("mcpClients", json!({}), After::Mcp(McpReply::View));
            }
            (McpReply::Changed, Ok(_)) => {}
        }
    }

    pub(in crate::tui) fn mcp_key(&mut self, mut s: Box<McpSheet>, k: KeyEvent) -> Option<Overlay> {
        let read_on = match &s.step {
            // The list's rows come first, and any key answers whether to revoke.
            McpStep::List | McpStep::Revoke(_) => false,
            McpStep::Token(_) => s.scroll.key(k),
            McpStep::Name(_) | McpStep::NewRule(_) => s.scroll.form_key(k),
        };
        if read_on {
            return Some(Overlay::Mcp(s));
        }
        let shown = std::mem::discriminant(&s.step);
        s.step = match std::mem::take(&mut s.step) {
            McpStep::List => return self.mcp_list_key(s, k),
            McpStep::Name(name) => self.mcp_name_key(&mut s, name, k),
            McpStep::Token(command) => self.mcp_token_key(command, k),
            McpStep::NewRule(draft) => self.mcp_rule_key(&mut s, draft, k),
            McpStep::Revoke(id) => {
                if k.code == KeyCode::Char('x') {
                    self.mcp_write(&mut s, "mcpClientRevoke", json!({"id": id}));
                }
                McpStep::List
            }
        };
        // Another step starts at its top.
        if std::mem::discriminant(&s.step) != shown {
            s.scroll = Scroll::default();
        }
        Some(Overlay::Mcp(s))
    }

    fn mcp_name_key(&mut self, s: &mut McpSheet, mut name: Editor, k: KeyEvent) -> McpStep {
        match k.code {
            KeyCode::Esc => McpStep::List,
            KeyCode::Enter if !name.text.trim().is_empty() => {
                // What a new app may do is the host's default.
                self.call("mcpClientCreate", json!({"label": name.text.trim()}), After::Mcp(McpReply::Created));
                // Open until the token comes, or it would be lost with the sheet.
                s.creating = true;
                McpStep::List
            }
            _ => {
                name.key(k);
                McpStep::Name(name)
            }
        }
    }

    /// The add-rule form, with every sender and bot this computer knows of.
    fn rule_draft(&self, s: &McpSheet) -> RuleDraft {
        let any = |label: &str| ("*".to_owned(), super::super::l10n::tr(label).into_owned());
        let sender = |kind, (id, label)| DraftSender { kind, id, label };
        let list = |key: &str| self.network[key].as_array().cloned().unwrap_or_default();
        let mut senders = vec![sender(Kind::Cloud, any("Any assistant"))];
        senders.extend(list("cloudAssistants").iter().map(|a| {
            let address = a["address"].as_str().unwrap_or_default();
            sender(Kind::Cloud, (a["clientId"].as_str().unwrap_or_default().to_owned(), format!("{address}@cloud")))
        }));
        senders.push(sender(Kind::Session, any("Any session")));
        senders.extend(list("sessions").iter().map(|x| {
            let address = x["address"].as_str().unwrap_or_default().to_owned();
            sender(Kind::Session, (address.clone(), address))
        }));
        let mut bots: Vec<(String, String)> = self
            .bots
            .values()
            .filter(|b| !b.hidden && !b.conversation)
            .map(|b| (b.id.clone(), b.name.clone()))
            .collect();
        bots.sort_by_key(|b| b.1.to_lowercase());
        bots.insert(0, any("Any bot here"));
        let apps = s.rule_apps();
        let id = |app: &str| app.trim_start_matches("app:").to_owned();
        senders.extend(apps.iter().map(|(app, label)| sender(Kind::App, (id(app), label.clone()))));
        let access = *s.levels_of(Kind::Cloud).first().unwrap_or(&Level::Deny);
        RuleDraft { senders, bots, apps, from: 0, to: 0, access, field: DraftField::default() }
    }

    fn mcp_rule_key(&mut self, s: &mut McpSheet, mut d: RuleDraft, k: KeyEvent) -> McpStep {
        let i = DRAFT_FIELDS.iter().position(|f| *f == d.field).unwrap_or(0);
        let by: isize = match k.code {
            KeyCode::Esc => return McpStep::List,
            KeyCode::Enter => {
                let kind = d.kind();
                if let Some((method, body)) = s.add(kind, d.row()) {
                    self.mcp_write(s, method, body);
                }
                return McpStep::List;
            }
            KeyCode::Tab | KeyCode::Down => {
                d.field = DRAFT_FIELDS[cycle(i, 1, DRAFT_FIELDS.len())];
                return McpStep::NewRule(d);
            }
            KeyCode::BackTab | KeyCode::Up => {
                d.field = DRAFT_FIELDS[cycle(i, -1, DRAFT_FIELDS.len())];
                return McpStep::NewRule(d);
            }
            KeyCode::Left | KeyCode::Char('h') => -1,
            KeyCode::Right | KeyCode::Char('l' | ' ') => 1,
            _ => return McpStep::NewRule(d),
        };
        match d.field {
            DraftField::Access => {
                d.access = step_level(d.access.word(), if by > 0 { 1 } else { -1 }, &s.levels_of(d.kind()));
            }
            DraftField::From => {
                let before = d.kind();
                d.from = cycle(d.from, by, d.senders.len());
                // A bot's place isn't an app's, and an app's own place is left out of its list.
                if before == Kind::App || d.kind() == Kind::App {
                    d.to = 0;
                }
                let levels = s.levels_of(d.kind());
                if !levels.contains(&d.access) {
                    d.access = levels.first().copied().unwrap_or(Level::Deny);
                }
            }
            DraftField::To => d.to = cycle(d.to, by, d.targets().len()),
        }
        McpStep::NewRule(d)
    }

    fn mcp_token_key(&mut self, command: String, k: KeyEvent) -> McpStep {
        match k.code {
            KeyCode::Char('y') => {
                copy(&command);
                self.flash("Copied: it isn't shown again");
                McpStep::Token(command)
            }
            KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => McpStep::List,
            _ => McpStep::Token(command),
        }
    }

    /// Sends a change to the host, after any still on its way.
    fn mcp_write(&self, s: &mut McpSheet, method: &'static str, body: Value) {
        if let Some((method, body)) = s.write(method, body) {
            self.call(method, body, After::Mcp(McpReply::Changed));
        }
    }

    fn mcp_list_key(&mut self, mut s: Box<McpSheet>, k: KeyEvent) -> Option<Overlay> {
        let app = s.cursor.checked_sub(s.rows_before_apps()).and_then(|i| s.apps().get(i).map(|a| (*a).clone()));
        let rows = s.rows();
        let McpSheet { scroll, cursor, .. } = &mut *s;
        if scroll.rows_key(cursor, rows, k) {
            return Some(Overlay::Mcp(s));
        }
        s.scroll = Scroll::default();
        match k.code {
            // It stays open until every change it sent has landed, so closing it never drops one.
            KeyCode::Esc | KeyCode::Char('q') if s.saving() => self.flash("Saving…"),
            KeyCode::Esc | KeyCode::Char('q') => return None,
            KeyCode::Char('n') => s.step = McpStep::Name(Editor::default()),
            KeyCode::Char('a') => s.step = McpStep::NewRule(self.rule_draft(&s)),
            KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | 'l') => {
                let by = if matches!(k.code, KeyCode::Right | KeyCode::Char('l')) { 1 } else { -1 };
                if let Some((method, body)) = s.step_selected(by) {
                    self.mcp_write(&mut s, method, body);
                }
            }
            KeyCode::Char('d') => {
                if let Some((method, body)) = s.restore_selected() {
                    self.mcp_write(&mut s, method, body);
                }
            }
            KeyCode::Char('s') => {
                if let Some(body) = s.switch_runs() {
                    self.mcp_write(&mut s, "mcpClientUpdate", body);
                }
            }
            KeyCode::Char('r') => {
                if let Some(app) = app {
                    self.mcp_write(&mut s, "mcpClientUpdate", json!({"id": app["id"], "renew": true}));
                }
            }
            KeyCode::Char('x') => {
                if let Some(id) = app.as_ref().and_then(|a| a["id"].as_str()) {
                    s.step = McpStep::Revoke(id.to_owned());
                } else if let Some((method, body)) = s.delete_selected() {
                    self.mcp_write(&mut s, method, body);
                }
            }
            _ => {}
        }
        Some(Overlay::Mcp(s))
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::test_app;
    use super::super::network::tests::key;
    use super::*;

    fn rules() -> Value {
        json!([
            {"kind": "cloud", "levels": ["deny", "read", "ask", "auto", "allow"], "rows": [
                {"from": "cloud:*", "to": "b1", "access": "deny", "levels": ["deny", "read", "ask", "auto", "allow"]},
                {"from": "cloud:*", "to": "*", "access": "auto", "levels": ["deny", "read", "ask", "auto", "allow"]},
            ]},
            {"kind": "session", "rows": [{"from": "session:*", "to": "*", "access": "auto"}]},
            {"kind": "computer", "network": "n", "rows": [{"from": "*@laptop", "to": "*", "access": "ask", "network": "n"}]},
        ])
    }

    #[test]
    fn a_level_steps_along_the_ladder_and_stops_at_its_ends_and_days_round_up() {
        assert_eq!(step_level("ask", 1, &Level::ALL), Level::Auto);
        assert_eq!(step_level("allow", 1, &Level::ALL), Level::Allow);
        assert_eq!(step_level("read", -1, &Level::ALL), Level::Deny);
        assert_eq!(step_level("unknown", 1, &Level::ALL), Level::Read, "an unknown level starts from the least");
        assert_eq!(step_level("deny", 1, &Level::MAILBOX), Level::Allow, "a row's own ladder");
        let day = 86_400_000;
        assert_eq!(
            (days_left(10 + day / 2, 10), days_left(10 + 3 * day, 10), days_left(10, 10)),
            (Some(1), Some(3), None)
        );
        let sheet = McpSheet {
            data: Some(json!({"clients": [{"id": "a", "revokedAt": null}, {"id": "b", "revokedAt": 5}]})),
            rules: rules(),
            ..McpSheet::default()
        };
        assert_eq!(sheet.apps().len(), 1, "a revoked app is gone from the list");
        assert_eq!(
            sheet.rows(),
            4,
            "three cloud and session rules, then the app; another computer's are the network's"
        );
    }

    #[test]
    fn keys_pressed_before_the_host_answers_step_on_from_what_the_sheet_shows() {
        let mut sheet = McpSheet {
            data: Some(
                json!({"clients": [{"id": "gone", "revokedAt": 5}, {"id": "a", "access": "ask", "runs": false, "revokedAt": null}]}),
            ),
            rules: rules(),
            cursor: 3,
            ..McpSheet::default()
        };
        let access = |s: &mut McpSheet, by| s.step_selected(by).map(|(_, body)| body["access"].clone());
        assert_eq!(access(&mut sheet, 1), Some(json!("auto")));
        assert_eq!(access(&mut sheet, 1), Some(json!("allow")), "twice is two steps");
        assert_eq!(access(&mut sheet, -1), Some(json!("auto")), "and back is one step back");
        assert_eq!(sheet.switch_runs().map(|b| b["runs"].clone()), Some(json!(true)));
        assert_eq!(sheet.switch_runs().map(|b| b["runs"].clone()), Some(json!(false)), "a second s switches it back");
        sheet.cursor = 1;
        let (method, body) = sheet.step_selected(-1).unwrap();
        assert_eq!(method, "setAccessRules");
        let table = body["rows"].as_array().unwrap();
        assert_eq!(table.len(), 4, "the whole table, another computer's rows too");
        assert_eq!((&table[1]["from"], &table[1]["access"]), (&json!("cloud:*"), &json!("ask")));
        assert_eq!(table[3]["network"], "n");
        assert_eq!(sheet.delete_selected(), None, "a group's catch-all stays");
        sheet.cursor = 0;
        let (_, body) = sheet.delete_selected().unwrap();
        assert_eq!(body["rows"].as_array().unwrap().len(), 3, "a rule naming one bot goes");
    }

    #[tokio::test]
    async fn the_list_shows_its_picked_row_again_after_a_token_page_read_to_its_end() {
        let mut app = test_app();
        let sheet = McpSheet {
            data: Some(json!({"clients": []})),
            rules: rules(),
            step: McpStep::Token("claude mcp add codync".into()),
            ..McpSheet::default()
        };
        sheet.scroll.max.set(9);
        sheet.scroll.page.set(4);
        let Some(Overlay::Mcp(sheet)) = app.mcp_key(Box::new(sheet), key(KeyCode::PageDown)) else {
            panic!("kept open")
        };
        let Some(Overlay::Mcp(sheet)) = app.mcp_key(sheet, key(KeyCode::Char('y'))) else { panic!("kept open") };
        assert_eq!(sheet.scroll.at(), 2, "copying the command doesn't lose the place");
        let Some(Overlay::Mcp(sheet)) = app.mcp_key(sheet, key(KeyCode::Enter)) else { panic!("kept open") };
        assert!(matches!(sheet.step, McpStep::List));
        assert_eq!(sheet.scroll.top, None, "the list starts at the row that is picked");
    }

    #[test]
    fn a_new_rule_goes_first_in_its_group_and_replaces_one_for_the_same_sender_and_bot() {
        let mut sheet = McpSheet { rules: rules(), ..McpSheet::default() };
        let d = RuleDraft {
            senders: vec![
                DraftSender { kind: Kind::Cloud, id: "*".into(), label: "Any".into() },
                DraftSender { kind: Kind::Session, id: "api".into(), label: "api".into() },
            ],
            bots: vec![("*".into(), "Any".into()), ("b1".into(), "Reviewer".into())],
            apps: vec![],
            from: 1,
            to: 1,
            access: Level::Read,
            field: DraftField::default(),
        };
        assert_eq!(d.kind(), Kind::Session);
        let (method, body) = sheet.add(d.kind(), d.row()).unwrap();
        assert_eq!(method, "setAccessRules");
        let table = body["rows"].as_array().unwrap();
        assert_eq!(table[2], json!({"from": "session:api", "to": "b1", "access": "read"}), "before the catch-all");
        assert_eq!(table[3]["from"], "session:*");
        let (_, again) =
            sheet.add(Kind::Session, json!({"from": "session:api", "to": "b1", "access": "deny"})).unwrap();
        assert_eq!(again["rows"].as_array().unwrap().len(), 5, "the same sender and bot replace, never double");
        assert_eq!(sheet.levels_of(Kind::Cloud).len(), 5);
    }

    /// A host's table with the defaults: Zed has a row of its own, Cursor follows Any app.
    fn with_defaults() -> McpSheet {
        let default = |from: &str, to: &str, access: &str, level: &str| json!({"from": from, "to": to, "access": access, "defaultLevel": level});
        let mut between = default("app:*", "app:*", "allow", "allow");
        between["toKind"] = "app".into();
        let rules = json!([
            {"kind": "cloud", "rows": [default("cloud:*", "*", "auto", "deny")]},
            {"kind": "app", "targets": [{"id": "app:zed", "label": "Zed"}, {"id": "app:cursor", "label": "Cursor"}], "rows": [
                {"from": "app:zed", "to": "*", "access": "ask"},
                {"from": "app:cursor", "to": "*", "access": "auto", "inherited": true},
                between,
                default("app:*", "*", "auto", "auto"),
            ]},
            {"kind": "local", "rows": [], "access": "allow", "defaultLevel": "allow", "levels": ["deny", "ask", "allow"]},
        ]);
        let data = json!({"clients": [
            {"id": "zed", "label": "Zed", "access": "ask", "revokedAt": null},
            {"id": "cursor", "label": "Cursor", "access": "auto", "revokedAt": null},
        ]});
        McpSheet { rules, data: Some(data), ..McpSheet::default() }
    }

    #[test]
    fn a_default_is_changed_and_put_back_and_an_app_without_a_row_follows_it() {
        let mut s = with_defaults();
        let listed: Vec<_> = s.rule_rows().iter().map(|(_, r)| (r["from"].clone(), r["to"].clone())).collect();
        assert_eq!(listed, [("cloud:*", "*"), ("app:*", "app:*"), ("app:*", "*")].map(|(f, t)| (json!(f), json!(t))));

        s.cursor = 0;
        let (_, body) = s.restore_selected().unwrap();
        assert_eq!(body["rows"][0]["access"], "deny");
        assert!(s.delete_selected().is_none(), "a default is put back, never deleted");

        // Any app goes to Ask: the app that follows it shows so, and is never sent as a row of its own.
        s.cursor = 2;
        let (_, body) = s.step_selected(-1).unwrap();
        assert!(body["rows"].as_array().unwrap().iter().all(|r| r["from"] != "app:cursor"));
        let apps: Vec<_> = s.apps().iter().map(|a| s.app_level(a).to_owned()).collect();
        assert_eq!((apps, s.new_app_level()), (vec!["ask".to_owned(), "ask".to_owned()], "ask"));

        // This computer's own row is sent by itself.
        s.cursor = 3;
        assert_eq!(s.step_selected(-1).unwrap(), ("setAccessRules", json!({"local": "ask"})));
        assert_eq!(s.restore_selected().unwrap(), ("setAccessRules", json!({"local": "allow"})));
    }

    #[test]
    fn an_app_is_given_a_level_of_its_own_and_goes_back_to_the_default() {
        let mut s = with_defaults();
        s.cursor = 5;
        assert!(s.restore_selected().is_none(), "Cursor follows the default already");
        let (method, body) = s.step_selected(1).unwrap();
        assert_eq!((method, body), ("mcpClientUpdate", json!({"id": "cursor", "access": "allow"})));
        assert!(!s.follows_default(&json!("cursor")));
        let (_, body) = s.restore_selected().unwrap();
        assert!(body["rows"].as_array().unwrap().iter().all(|r| r["from"] != "app:cursor"));
        assert!(s.follows_default(&json!("cursor")));
        assert_eq!(s.app_level(s.apps()[1]), "auto");
    }

    #[test]
    fn a_host_whose_defaults_do_not_change_has_nothing_to_put_back() {
        let mut s = McpSheet { rules: rules(), ..McpSheet::default() };
        for at in 0..s.rows() {
            s.cursor = at;
            assert!(s.restore_selected().is_none());
        }
        assert!(s.local().is_none());
        assert_eq!(s.new_app_level(), "auto");
    }

    #[test]
    fn a_rule_between_two_apps_is_listed_alone_among_the_apps_rows_and_never_names_the_sender() {
        let mut rules = rules();
        let app = |from: &str, to: &str, access: &str| json!({"from": from, "to": to, "access": access});
        let mut between = app("app:zed", "app:cursor", "ask");
        between["toKind"] = "app".into();
        let targets = json!([{"id": "app:zed", "label": "Zed"}, {"id": "app:cursor", "label": "Cursor"}]);
        let rows = json!([between, app("app:zed", "*", "auto"), app("app:cursor", "b1", "ask")]);
        rules.as_array_mut().unwrap().push(json!({"kind": "app", "targets": targets, "rows": rows}));
        let mut sheet = McpSheet { rules, ..McpSheet::default() };
        let listed: Vec<_> = sheet.rule_rows().iter().map(|(kind, r)| (*kind, r["to"].clone())).collect();
        assert_eq!(listed.len(), 4);
        assert_eq!(listed[3], (Kind::App, json!("app:cursor")), "an app's own level is on its row below");

        sheet.cursor = 3;
        let (_, body) = sheet.step_selected(-1).unwrap();
        assert!(body["rows"].as_array().unwrap().iter().any(|r| r["to"] == "app:cursor" && r["access"] == "read"));
        let (_, body) = sheet.delete_selected().unwrap();
        let left = body["rows"].as_array().unwrap();
        assert!(left.iter().all(|r| r["to"] != "app:cursor"));
        assert_eq!(left.iter().filter(|r| r["from"] == "app:zed").count(), 1, "its own level stays");

        let apps = sheet.rule_apps();
        let draft = RuleDraft {
            senders: vec![DraftSender { kind: Kind::App, id: "zed".into(), label: "Zed".into() }],
            bots: vec![("*".into(), "Any".into())],
            apps,
            from: 0,
            to: 0,
            access: Level::Deny,
            field: DraftField::default(),
        };
        assert_eq!(draft.targets(), [&("app:cursor".to_owned(), "Cursor".to_owned())]);
        let row = draft.row();
        assert_eq!((&row["from"], &row["to"]), (&json!("app:zed"), &json!("app:cursor")));
        let (_, body) = sheet.add(Kind::App, row).unwrap();
        assert!(body["rows"].as_array().unwrap().iter().any(|r| r["to"] == "app:cursor" && r["access"] == "deny"));

        // A host without such rules names no targets: the form offers none.
        sheet.rules.as_array_mut().unwrap().last_mut().unwrap()["targets"] = Value::Null;
        assert_eq!(sheet.rule_apps(), []);
    }

    #[test]
    fn changes_go_to_the_host_one_at_a_time_in_the_order_made() {
        let mut sheet = McpSheet::default();
        let up = json!({"rows": []});
        let down = json!({"rows": [{"from": "cloud:*", "to": "*", "access": "deny"}]});
        assert_eq!(sheet.write("setAccessRules", up.clone()), Some(("setAccessRules", up)));
        assert_eq!(sheet.write("setAccessRules", down.clone()), None, "the second waits for the first");
        assert!(sheet.saving(), "and the sheet stays open meanwhile");
        assert_eq!(sheet.next_write(), Some(("setAccessRules", down)), "and goes once it landed");
        assert_eq!(sheet.next_write(), None);
        assert!(!sheet.saving());
        let making = McpSheet { creating: true, ..McpSheet::default() };
        assert!(making.saving(), "a new app's token is on its way: the sheet stays open for it");
        assert_eq!(sheet.write("mcpClientRevoke", json!({"id": "a"})).map(|(m, _)| m), Some("mcpClientRevoke"));
    }
}
