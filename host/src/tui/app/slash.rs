//! The composer's `/` commands, all of them while the draft is just `/partial`: Codync's built-in ones run here or
//! fill in; a skill fills in `/<id> `, which the host turns into "read this skill first" (`market::expand_command`).
//! A group offers its members' skills. A bot's own chat also lists its agent's commands (`agentCommands`), which fill
//! in `/<name> ` and go to the agent as typed. A `/` later in the text (`slash_trigger`, the same rule as the desktop's
//! and the phones') offers only the skills, Codync's and the agent's own the host can hand over by file (`skill`): the
//! others work only at the start of a message. A command shows as a capsule (the chip style) where it acts
//! (`capsule_pieces`; docs/design/visual-language.md, "Slash commands").

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;

use super::{After, App, Bot, Editor};
use crate::agent::bot::CommandSource;
use crate::analytics::reported::{ChipPlace, PlanPickedAt, Reported};

/// The first host that answers `/side` off to the side; an older one would run it as a turn of the bot's.
const SIDE_SINCE: &str = "2.55.0";
/// The first host that reads a `/<skill id>` later in a message, not only at its start.
const MID_TEXT_SKILL_SINCE: &str = "2.57.1";

/// The first host that draws `/new`'s *New session* divider: with an older one only ^k's confirmed one shows.
const NEW_SESSION_SINCE: &str = "2.57.3";

/// What `/new` says in the list, the same on every client.
const NEW_SESSION_DETAIL: &str = "Start over with a fresh context; the messages above stay in the chat";

/// What Plan says in the list where the bot has no plan mode here (`planUnavailable`), the same on every client.
pub const PLAN_UNAVAILABLE_DETAIL: &str = "Not available here";

/// What picking a command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashAction {
    DevServers,
    /// A read-only question answered from the chat so far (`chat::side`), filled in as `/side `.
    Side,
    /// The bot's agent starts a new session (`newSession`), under the chat's *New session* divider.
    NewSession,
    /// A plan thread on a topic (`chat::work::plan`), filled in as `/plan `.
    Plan,
    /// What this chat is carrying (`sessionContext`), without a model turn.
    Context,
    Skill,
    /// One of the agent's own commands; `title` names the agent. `skill`: one of its skills the host hands over by
    /// file, which counts later in the text too. `source`: where it comes from, which its row names.
    Agent {
        skill: bool,
        source: CommandSource,
    },
}

/// A command's `/<name>` leading the draft: one piece the caret stays off and Backspace takes whole.
pub struct LeadingCapsule<'a> {
    /// `/<name>`, the capsule.
    pub head: &'a str,
    /// What follows it, its space first.
    pub rest: &'a str,
}

/// A command the list offers.
pub struct SlashCommand {
    /// What follows the `/`.
    pub name: String,
    pub title: String,
    pub detail: String,
    pub action: SlashAction,
}

impl SlashCommand {
    /// A skill: Codync's, or the agent's own the host hands over by file. It is listed later in the text too, and is a
    /// capsule there.
    fn is_skill(&self) -> bool {
        matches!(self.action, SlashAction::Skill | SlashAction::Agent { skill: true, .. })
    }

    /// The row's text after `/name`: a built-in command's title, else where the command comes from (the other apps'
    /// row icon, in words: the agent's name for its own commands and skills), then what it does.
    pub fn about(&self) -> String {
        let label = match self.action {
            SlashAction::Skill => "Codync",
            SlashAction::Agent { source: CommandSource::Command | CommandSource::Skill, .. }
            | SlashAction::DevServers
            | SlashAction::Side
            | SlashAction::NewSession
            | SlashAction::Plan
            | SlashAction::Context => self.title.as_str(),
            SlashAction::Agent { source: CommandSource::Plugin, .. } => "plugin",
            SlashAction::Agent { source: CommandSource::Mcp, .. } => "MCP",
        };
        if self.detail.is_empty() { label.to_owned() } else { format!("{label} · {}", self.detail.replace('\n', " ")) }
    }
}

/// Where a `/` list may show (the phones' `SlashPlace`): a draft that is just `/partial` lists everything; mid-text
/// only skills, since built-in and agent commands only work at the start of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashPlace {
    WholeDraft,
    MidText,
}

/// A `/partial` the cursor ends: where its `/` is and the cursor (byte offsets), what follows the `/`, and where it
/// is. Its `/` starts the text or follows whitespace (a URL's or `and/or`'s doesn't count), and the cursor ends the
/// word.
#[derive(Debug, PartialEq, Eq)]
pub struct SlashTrigger<'a> {
    pub start: usize,
    pub end: usize,
    pub query: &'a str,
    pub place: SlashPlace,
}

impl SlashTrigger<'_> {
    /// `text` with `/<name>` in place of the `/partial`, then a space unless whitespace already follows, and the
    /// cursor after what went in (the desktop's `skillInsert`).
    fn fill(&self, text: &str, name: &str) -> Editor {
        let spaced = text[self.end..].starts_with(char::is_whitespace);
        let insert = if spaced { format!("/{name}") } else { format!("/{name} ") };
        Editor {
            cursor: self.start + insert.len(),
            text: format!("{}{insert}{}", &text[..self.start], &text[self.end..]),
        }
    }
}

pub fn slash_trigger(text: &str, cursor: usize) -> Option<SlashTrigger<'_>> {
    if text[cursor..].chars().next().is_some_and(|c| !c.is_whitespace()) {
        return None;
    }
    let before = &text[..cursor];
    let start =
        before.rfind(char::is_whitespace).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let query = before[start..].strip_prefix('/')?;
    let place = if start == 0 && cursor == text.len() { SlashPlace::WholeDraft } else { SlashPlace::MidText };
    Some(SlashTrigger { start, end: cursor, query, place })
}

impl App {
    /// The bots `bot`'s commands reach: the bot, or a group's members.
    fn reached<'a>(&'a self, bot: &'a Bot) -> Vec<&'a Bot> {
        if bot.group { bot.members.iter().filter_map(|m| self.bots.get(m)).collect() } else { vec![bot] }
    }

    /// Codync's own commands the chat offers.
    fn built_in(&self) -> Vec<SlashCommand> {
        let servers = self.bot().filter(|bot| !bot.dev_servers.is_empty()).map(|bot| SlashCommand {
            name: "servers".into(),
            title: "Dev servers".into(),
            detail: bot.dev_servers.iter().map(|server| server.name.as_str()).collect::<Vec<_>>().join(", "),
            action: SlashAction::DevServers,
        });
        let side =
            self.bot().filter(|bot| !bot.group && crate::compat::at_least(&self.host_version, SIDE_SINCE)).map(|bot| {
                // Where no OS sandbox holds the bot's agent, the row says why (the host's words, as on every client).
                let detail = bot.side_unavailable.clone();
                SlashCommand {
                    name: "side".into(),
                    title: "Side question".into(),
                    detail: detail.unwrap_or_else(|| {
                        "Ask one question about the chat so far, read only, without a new turn".into()
                    }),
                    action: SlashAction::Side,
                }
            });
        // The same as the bot's menu, without its confirm: typing it is the ask. Only a bot's own chat.
        let new_session = self
            .bot()
            .filter(|bot| !bot.group && crate::compat::at_least(&self.host_version, NEW_SESSION_SINCE))
            .map(|_| SlashCommand {
                name: "new".into(),
                title: "New session".into(),
                detail: NEW_SESSION_DETAIL.into(),
                action: SlashAction::NewSession,
            });
        // A bot's own chat, on a host that has plan threads; still listed where the bot has no plan mode here, as
        // unavailable, so picking it says why.
        let plan = self.bot().filter(|bot| !bot.group && self.plan_threads).map(|bot| SlashCommand {
            name: "plan".into(),
            title: "Plan".into(),
            detail: if bot.plan_unavailable.is_some() {
                PLAN_UNAVAILABLE_DETAIL
            } else {
                "Plan it in a read-only thread before any work starts"
            }
            .into(),
            action: SlashAction::Plan,
        });
        // `/codync-context`: Claude Code's own `/context` stays reachable.
        let context = self.bot().filter(|bot| !bot.group).map(|_| SlashCommand {
            name: "codync-context".into(),
            title: "Context".into(),
            detail: "What this chat is carrying, without a model turn".into(),
            action: SlashAction::Context,
        });
        servers.into_iter().chain(side).chain(new_session).chain(context).chain(plan).collect()
    }

    /// Built-in commands, then the skills the bot (or any member of a group) has on, whose name
    /// or title holds the `/partial` being typed; only the skills for a `/` later in the text.
    pub fn slash_commands(&self) -> Vec<SlashCommand> {
        let draft = self.draft();
        if self.slash_closed_here(&draft.text) {
            return vec![];
        }
        let Some(trigger) = slash_trigger(&draft.text, draft.cursor) else { return vec![] };
        let (query, place) = (trigger.query.to_lowercase(), trigger.place);
        self.all_commands()
            .into_iter()
            // Later in the text only skills, and only on a host that reads them there.
            .filter(|c| {
                place == SlashPlace::WholeDraft
                    || (c.is_skill() && crate::compat::at_least(&self.host_version, MID_TEXT_SKILL_SINCE))
            })
            .filter(|c| {
                // An agent command's title is its agent's name, which would match every one of them.
                c.name.to_lowercase().contains(&query)
                    || (!matches!(c.action, SlashAction::Agent { .. }) && c.title.to_lowercase().contains(&query))
            })
            .collect()
    }

    /// `text` as runs, `true` for each `/<name>` word drawn as a capsule (the desktop's `draftPieces`), one starting
    /// the text or following whitespace, up to the next whitespace: any command the chat offers leading it, and a skill
    /// later in the text too. Only a text that starts with no `/name`, or with a Codync skill, has those: after any
    /// other the agent gets the text as typed. One later in the text counts only in the user's own words
    /// (`market::Words`) and on a host that reads it there, the host's rule (`market::expand_command`).
    pub fn capsule_pieces<'a>(&self, text: &'a str, words: crate::market::Words) -> Vec<(bool, &'a str)> {
        self.pieces(text, words, &self.all_commands())
    }

    /// [`Self::capsule_pieces`] for a message in one of `bot`'s threads: `/codync-context`, its skills and its agent's
    /// commands, not the chat's own (`/side`, `/new`, `/plan`), as the apps' thread bubbles draw them.
    pub fn thread_capsule_pieces<'a>(
        &self,
        bot: &Bot,
        text: &'a str,
        words: crate::market::Words,
    ) -> Vec<(bool, &'a str)> {
        self.pieces(text, words, &self.thread_commands(bot))
    }

    /// Commands a thread lists: `/codync-context`, then the bot's skills and its agent's commands.
    pub fn thread_commands(&self, bot: &Bot) -> Vec<SlashCommand> {
        let mut commands = Vec::new();
        if !bot.group {
            commands.push(SlashCommand {
                name: "codync-context".into(),
                title: "Context".into(),
                detail: "What this chat is carrying, without a model turn".into(),
                action: SlashAction::Context,
            });
        }
        commands.extend(self.chat_commands(bot, &commands));
        commands
    }

    /// The `/` list for a thread's draft, filtered as the chat's is.
    pub fn thread_slash_commands(&self, sheet: &crate::tui::manage::ThreadSheet) -> Vec<SlashCommand> {
        if sheet.slash_closed.as_ref().is_some_and(|text| text == &sheet.draft.text) {
            return vec![];
        }
        let Some(bot) = self.bots.get(&sheet.bot) else { return vec![] };
        let Some(trigger) = slash_trigger(&sheet.draft.text, sheet.draft.cursor) else { return vec![] };
        let (query, place) = (trigger.query.to_lowercase(), trigger.place);
        self.thread_commands(bot)
            .into_iter()
            .filter(|c| {
                place == SlashPlace::WholeDraft
                    || (c.is_skill() && crate::compat::at_least(&self.host_version, MID_TEXT_SKILL_SINCE))
            })
            .filter(|c| {
                c.name.to_lowercase().contains(&query)
                    || (!matches!(c.action, SlashAction::Agent { .. }) && c.title.to_lowercase().contains(&query))
            })
            .collect()
    }

    fn pieces<'a>(
        &self,
        text: &'a str,
        words: crate::market::Words,
        commands: &[SlashCommand],
    ) -> Vec<(bool, &'a str)> {
        let lead = crate::market::slash_command(text).map(|(name, _)| name);
        let later = lead.is_none_or(|name| is_codync_skill(commands, name))
            && words == crate::market::Words::User
            && crate::compat::at_least(&self.host_version, MID_TEXT_SKILL_SINCE);
        let (mut pieces, mut from, mut start) = (Vec::new(), 0, 0);
        for (i, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
            if !c.is_whitespace() {
                continue;
            }
            let capsule = text[start..i].strip_prefix('/').is_some_and(|name| {
                commands.iter().any(|command| command.name == name && (start == 0 || later && command.is_skill()))
            });
            if capsule {
                if from < start {
                    pieces.push((false, &text[from..start]));
                }
                pieces.push((true, &text[start..i]));
                from = i;
            }
            start = i + c.len_utf8();
        }
        if from < text.len() {
            pieces.push((false, &text[from..]));
        }
        pieces
    }

    /// The command leading the draft as one capsule: its `/<name>` and then the space the list fills in (`/name` alone is
    /// still being written, and `/name` and a new line is no capsule).
    fn leading_capsule<'a>(&self, text: &'a str) -> Option<LeadingCapsule<'a>> {
        let (name, _) = crate::market::slash_command(text)?;
        let (head, rest) = text.split_at(1 + name.len());
        (rest.starts_with(' ') && self.all_commands().iter().any(|c| c.name == name))
            .then_some(LeadingCapsule { head, rest })
    }

    /// A key that deletes back from right after the draft's leading capsule (Backspace, ^H and the word and line cuts) takes the
    /// whole command out, leaving what was typed after it; Backspace or ^H at the end of a capsule's `/<name>` later in
    /// the text takes that whole word (the desktop's capsule goes the same way). Returns whether it did.
    pub(super) fn capsule_key(&mut self, k: KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let backspace = k.code == KeyCode::Backspace || ctrl && k.code == KeyCode::Char('h');
        if !(backspace || ctrl && matches!(k.code, KeyCode::Char('w' | 'u'))) {
            return false;
        }
        let draft = self.draft();
        let edited = match self.leading_capsule(&draft.text) {
            Some(chip) if draft.cursor == chip.head.len() + 1 => {
                Some((ChipPlace::Start, Editor { text: chip.rest[1..].to_owned(), cursor: 0 }))
            }
            _ if backspace => {
                // The capsule drawn there (`capsule_pieces`), so Backspace takes whole only what shows as one.
                let mut end = 0;
                let start = self.capsule_pieces(&draft.text, crate::market::Words::User).into_iter().find_map(
                    |(chip, piece)| {
                        end += piece.len();
                        (chip && end == draft.cursor).then(|| end - piece.len())
                    },
                );
                start.map(|start| {
                    let place = if start == 0 { ChipPlace::Start } else { ChipPlace::Text };
                    let text = format!("{}{}", &draft.text[..start], &draft.text[draft.cursor..]);
                    (place, Editor { text, cursor: start })
                })
            }
            _ => None,
        };
        let Some((key, (place, edited))) = self.selected.clone().zip(edited) else { return false };
        self.drafts.insert(key, edited);
        self.track(Reported::SkillChipRemoved { place });
        true
    }

    /// The caret stays after the leading capsule: the command is one piece, not text to edit inside.
    pub(super) fn keep_off_capsule(&mut self) {
        let draft = self.draft();
        let Some(chip) = self.leading_capsule(&draft.text) else { return };
        if draft.cursor <= chip.head.len()
            && let Some(e) = self.selected.clone().and_then(|key| self.drafts.get_mut(&key))
        {
            e.cursor = chip.head.len() + 1;
        }
    }

    /// Every command the chat offers, before the `/partial` filter.
    fn all_commands(&self) -> Vec<SlashCommand> {
        let built_in = self.built_in();
        let rest = self.bot().map(|bot| self.chat_commands(bot, &built_in)).unwrap_or_default();
        built_in.into_iter().chain(rest).collect()
    }

    /// `bot`'s skills (a group's: its members') and its agent's commands, but for those named like one of `built_in`.
    fn chat_commands(&self, bot: &Bot, built_in: &[SlashCommand]) -> Vec<SlashCommand> {
        let bots = self.reached(bot);
        let skills = self.plugins.1.iter().filter_map(|s| {
            let id = s["id"].as_str()?;
            bots.iter().any(|b| b.skills.iter().any(|on| on == id)).then(|| SlashCommand {
                name: id.to_owned(),
                title: s["name"].as_str().unwrap_or(id).to_owned(),
                detail: s["description"].as_str().unwrap_or_default().to_owned(),
                action: SlashAction::Skill,
            })
        });
        let agent = Some(bot).filter(|b| !b.group).into_iter().flat_map(|bot| {
            let named = self.agent_name(bot.agent_step.as_deref().unwrap_or(&bot.backend));
            bot.agent_commands.iter().map(move |c| SlashCommand {
                name: c.name.clone(),
                title: named.clone(),
                detail: c.about.clone(),
                action: SlashAction::Agent { skill: c.skill, source: c.source },
            })
        });
        // An agent's command named like one of Codync's is the host's (`agent/bot/commands.rs` hides it there too).
        let agent = agent.filter(|c| built_in.iter().all(|b| b.name != c.name));
        skills.chain(agent).collect()
    }

    /// Whether Esc closed the list on this chat's `draft`.
    fn slash_closed_here(&self, draft: &str) -> bool {
        self.slash_closed.as_ref().is_some_and(|(key, text)| self.selected.as_ref() == Some(key) && text == draft)
    }

    /// A changed draft opens the list Esc closed again.
    pub(super) fn slash_reopen(&mut self) {
        if !self.slash_closed_here(&self.draft().text) {
            self.slash_closed = None;
        }
    }

    /// The highlighted row of `count`: kept while the draft stays the same, else the first.
    pub fn slash_selected(&self, count: usize) -> usize {
        let (draft, index) = &self.slash_pick;
        if *draft == self.draft().text { (*index).min(count.saturating_sub(1)) } else { 0 }
    }

    /// Keys while the list is up: ↑/↓ move, Tab or Return runs the highlighted command (Return sends a skill whose name
    /// is already typed out, and later in the text always sends: only Tab picks there), Esc closes the list until the
    /// draft changes. Returns whether it took the key.
    pub(super) fn slash_key(&mut self, k: KeyEvent) -> bool {
        if !k.modifiers.is_empty() {
            return false;
        }
        let commands = self.slash_commands();
        let Some(n) = std::num::NonZeroUsize::new(commands.len()).map(usize::from) else { return false };
        let draft = self.draft();
        let typed = draft.text.clone();
        let Some(trigger) = slash_trigger(&draft.text, draft.cursor) else { return false };
        let (query, place) = (trigger.query.to_owned(), trigger.place);
        let sel = self.slash_selected(n);
        match k.code {
            KeyCode::Down => self.slash_pick = (typed, (sel + 1) % n),
            KeyCode::Up => self.slash_pick = (typed, (sel + n - 1) % n),
            KeyCode::Esc => self.slash_closed = self.selected.clone().map(|key| (key, typed)),
            KeyCode::Tab | KeyCode::Enter => {
                let picked = &commands[sel];
                if self.unavailable(picked) {
                    self.plan_unavailable_picked();
                    return true;
                }
                let fills = matches!(picked.action, SlashAction::Skill | SlashAction::Agent { .. });
                if k.code == KeyCode::Enter && (place == SlashPlace::MidText || fills && query == picked.name) {
                    return false;
                }
                self.run_slash(picked);
            }
            _ => return false,
        }
        true
    }

    /// Keys while a thread's `/` list is up, as [`Self::slash_key`] does for a chat. Returns whether it took the key.
    pub(in crate::tui) fn thread_slash_key(
        &mut self,
        sheet: &mut crate::tui::manage::ThreadSheet,
        k: KeyEvent,
    ) -> bool {
        if !k.modifiers.is_empty() {
            return false;
        }
        let commands = self.thread_slash_commands(sheet);
        let Some(n) = std::num::NonZeroUsize::new(commands.len()).map(usize::from) else { return false };
        let typed = sheet.draft.text.clone();
        let Some(trigger) = slash_trigger(&sheet.draft.text, sheet.draft.cursor) else { return false };
        let (query, place) = (trigger.query.to_owned(), trigger.place);
        let sel = if sheet.slash_pick.0 == typed { sheet.slash_pick.1.min(n - 1) } else { 0 };
        match k.code {
            KeyCode::Down => sheet.slash_pick = (typed, (sel + 1) % n),
            KeyCode::Up => sheet.slash_pick = (typed, (sel + n - 1) % n),
            KeyCode::Esc => sheet.slash_closed = Some(typed),
            KeyCode::Tab | KeyCode::Enter => {
                let picked = &commands[sel];
                let fills = matches!(picked.action, SlashAction::Skill | SlashAction::Agent { .. });
                if k.code == KeyCode::Enter && (place == SlashPlace::MidText || fills && query == picked.name) {
                    return false;
                }
                if picked.action == SlashAction::Context {
                    sheet.draft = Editor::default();
                    self.open_context(&sheet.bot, Some(&sheet.thread));
                } else {
                    sheet.draft = slash_trigger(&sheet.draft.text, sheet.draft.cursor).map_or_else(
                        || Editor::with(&format!("/{} ", picked.name)),
                        |t| t.fill(&sheet.draft.text, &picked.name),
                    );
                }
            }
            _ => return false,
        }
        true
    }

    /// A draft that is just a built-in command (`/new`) runs it instead of being sent; a `/plan` the bot has no plan
    /// mode for goes to the host, which says why. Returns whether it did.
    pub(super) fn built_in_command(&mut self, text: &str) -> bool {
        let Some(name) = text.strip_prefix('/') else { return false };
        let Some(command) = self.built_in().into_iter().find(|c| c.name == name && !self.unavailable(c)) else {
            return false;
        };
        self.run_slash(&command);
        true
    }

    fn run_slash(&mut self, command: &SlashCommand) {
        let fill = match command.action {
            SlashAction::DevServers => {
                self.open_dev_servers();
                Editor::default()
            }
            SlashAction::NewSession => {
                if let Some(bot) = self.bot().map(|b| b.id.clone()) {
                    self.call("newSession", json!({"botId": bot, "via": "command"}), After::Nothing);
                }
                Editor::default()
            }
            SlashAction::Context => {
                if let Some(bot) = self.bot().map(|b| b.id.clone()) {
                    self.open_context(&bot, None);
                }
                Editor::default()
            }
            // In place of the `/partial`, wherever it is in the text.
            SlashAction::Skill | SlashAction::Agent { .. } | SlashAction::Side | SlashAction::Plan => {
                let draft = self.draft();
                slash_trigger(&draft.text, draft.cursor).map_or_else(
                    || Editor::with(&format!("/{} ", command.name)),
                    |t| t.fill(&draft.text, &command.name),
                )
            }
        };
        if let Some(key) = self.selected.clone() {
            self.drafts.insert(key, fill);
        }
    }

    /// Whether `command` is listed but can't run here: Plan, where the chat's bot has no plan mode (`planUnavailable`).
    pub fn unavailable(&self, command: &SlashCommand) -> bool {
        command.action == SlashAction::Plan && self.bot().is_some_and(|bot| bot.plan_unavailable.is_some())
    }

    /// The unavailable Plan was picked: the host's words say why (the draft stays), counted as `plan_unavailable`.
    fn plan_unavailable_picked(&mut self) {
        let Some(why) = self.bot().and_then(|bot| bot.plan_unavailable.clone()) else { return };
        self.flash(&why.text);
        self.track(Reported::PlanUnavailable { reason: why.reason, at: PlanPickedAt::Command });
    }

    /// Starting a `/` loads the computer's skills again, so the menu is current.
    pub(super) fn slash_typed(&self) {
        let draft = self.draft();
        if slash_trigger(&draft.text, draft.cursor).is_some_and(|t| t.query.is_empty()) {
            self.call("skills", json!({}), After::Skills);
        }
    }
}

/// `id` is one of Codync's skills among `commands`: the only kind the host reads leading a message with more after it.
fn is_codync_skill(commands: &[SlashCommand], id: &str) -> bool {
    commands.iter().any(|c| c.action == SlashAction::Skill && c.name == id)
}

#[cfg(test)]
mod tests {
    use super::super::{Bot, test_app};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use serde_json::json;

    fn app_with(bot: &serde_json::Value) -> super::App {
        let mut app = test_app();
        app.bots.insert("b".into(), Bot::parse(bot).expect("a bot parses"));
        app.selected = Some("b".into());
        app.plugins.1 = vec![
            json!({"id": "pdf", "name": "pdf", "description": "PDFs"}),
            json!({"id": "docx", "name": "docx"}),
            json!({"id": "xlsx", "name": "xlsx"}),
        ];
        app
    }

    fn names(app: &super::App) -> Vec<String> {
        app.slash_commands().into_iter().map(|c| c.name).collect()
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[tokio::test]
    async fn the_side_row_says_why_where_no_sandbox_holds_the_bot() {
        let why = "Side questions run in the OS sandbox, which can't hold this bot's agent here: no sandbox.";
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "sideUnavailable": why}));
        app.drafts.insert("b".into(), super::Editor::with("/side"));
        let side = app.slash_commands().into_iter().find(|c| c.name == "side").expect("listed");
        assert_eq!(side.detail, why, "the host's words, as on every client");
        let mut app = app_with(&json!({"id": "b", "name": "Bot"}));
        app.drafts.insert("b".into(), super::Editor::with("/side"));
        let side = app.slash_commands().into_iter().find(|c| c.name == "side").expect("listed");
        assert_eq!(side.detail, "Ask one question about the chat so far, read only, without a new turn");
    }

    #[tokio::test]
    async fn the_list_offers_built_in_commands_then_the_bots_skills() {
        let mut app =
            app_with(&json!({"id": "b", "name": "Bot", "skills": ["pdf", "docx"], "fastModeSupport": "offered"}));
        app.drafts.insert("b".into(), super::Editor::with("/"));
        assert_eq!(
            names(&app),
            ["side", "new", "codync-context", "pdf", "docx"],
            "only skills the bot has on, no Fast mode row"
        );
        app.drafts.insert("b".into(), super::Editor::with("/new"));
        assert_eq!(names(&app), ["new"], "the bot menu's New session, as a command");
        app.drafts.insert("b".into(), super::Editor::with("/fa"));
        assert!(names(&app).is_empty(), "Fast mode is the bot's setting, not a command");
    }

    #[test]
    fn a_slash_after_a_space_or_at_a_line_start_triggers_but_not_inside_a_word() {
        use super::{SlashPlace, SlashTrigger, slash_trigger};
        let (whole, mid) = (SlashPlace::WholeDraft, SlashPlace::MidText);
        assert_eq!(slash_trigger("/pd", 3), Some(SlashTrigger { start: 0, end: 3, query: "pd", place: whole }));
        assert_eq!(slash_trigger("use /pd now", 7), Some(SlashTrigger { start: 4, end: 7, query: "pd", place: mid }));
        assert_eq!(slash_trigger("hi\n/", 4), Some(SlashTrigger { start: 3, end: 4, query: "", place: mid }));
        assert_eq!(slash_trigger("/pd more", 3).map(|t| t.place), Some(mid), "text after it");
        assert_eq!(slash_trigger("and/or", 4), None, "inside a word");
        assert_eq!(slash_trigger("https://a/b", 11), None, "a URL");
        assert_eq!(slash_trigger("/pdf", 3), None, "the cursor inside the word");
        assert_eq!(slash_trigger("é /x", 5).map(|t| t.start), Some(3), "byte offsets");
    }

    #[test]
    fn a_fill_replaces_the_partial_and_puts_the_cursor_after_its_space() {
        use super::slash_trigger;
        let fill = |text: &str, cursor: usize, name: &str| {
            let filled = slash_trigger(text, cursor).expect("a trigger").fill(text, name);
            format!("{}|{}", &filled.text[..filled.cursor], &filled.text[filled.cursor..])
        };
        assert_eq!(fill("/pd", 3, "pdf"), "/pdf |");
        assert_eq!(fill("use /pd", 7, "pdf"), "use /pdf |");
        assert_eq!(fill("use /pd this", 7, "pdf"), "use /pdf| this", "the space already there");
        assert_eq!(fill("one\n/\ntwo", 5, "pdf"), "one\n/pdf|\ntwo", "a newline kept");
    }

    #[tokio::test]
    async fn a_slash_later_in_the_text_offers_the_skills_and_picks_in_place() {
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "skills": ["pdf"], "fastModeSupport": "offered"}));
        app.drafts.insert("b".into(), super::Editor { text: "merge /p these".into(), cursor: 8 });
        assert_eq!(names(&app), ["pdf"], "only skills mid-text");
        app.host_version = "2.56.2".into();
        assert!(names(&app).is_empty(), "an older host reads a skill only at the start");
        app.host_version = "2.57.1".into();
        assert!(!app.slash_key(key(KeyCode::Enter)), "Return sends: only Tab picks later in the text");
        assert!(app.slash_key(key(KeyCode::Tab)), "Tab picks the skill");
        let draft = app.draft();
        assert_eq!(draft.text, "merge /pdf these");
        assert_eq!(draft.cursor, 10, "the cursor after it");
        app.drafts.insert("b".into(), super::Editor { text: "merge /p".into(), cursor: 8 });
        assert!(app.slash_key(key(KeyCode::Tab)));
        assert_eq!(app.draft().text, "merge /pdf ", "a space after it at the end");

        app.drafts.insert("b".into(), super::Editor { text: "ls /".into(), cursor: 4 });
        assert!(app.slash_key(key(KeyCode::Esc)), "Esc closes the list");
        assert!(names(&app).is_empty(), "closed while the draft stays the same");
        app.drafts.insert("b".into(), super::Editor { text: "ls /p".into(), cursor: 5 });
        assert_eq!(names(&app), ["pdf"], "a change opens it again");

        app.drafts.insert("b".into(), super::Editor { text: "/".into(), cursor: 1 });
        assert!(app.slash_key(key(KeyCode::Esc)));
        assert_eq!(names(&app), Vec::<String>::new(), "closed on a bare `/`");
        app.drafts.insert("b".into(), super::Editor::default());
        app.slash_reopen();
        app.drafts.insert("b".into(), super::Editor { text: "/".into(), cursor: 1 });
        assert!(!names(&app).is_empty(), "a `/` typed again lists again");
    }

    #[tokio::test]
    async fn arrows_pick_a_row_and_return_runs_it() {
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "skills": ["pdf"], "fastModeSupport": "offered"}));
        app.drafts.insert("b".into(), super::Editor::with("/"));
        assert!(app.slash_key(key(KeyCode::Up)), "up wraps to the last row");
        assert_eq!(app.slash_selected(4), 3);
        assert!(app.slash_key(key(KeyCode::Enter)), "Return on a skill fills it in");
        assert_eq!(app.draft().text, "/pdf ");
        assert!(names(&app).is_empty(), "the list closes once the name is done");
        app.drafts.insert("b".into(), super::Editor::with("/pdf"));
        assert!(!app.slash_key(key(KeyCode::Enter)), "a skill already typed out sends");
        app.drafts.insert("b".into(), super::Editor::with("/ne"));
        assert!(app.slash_key(key(KeyCode::Tab)), "a built-in command runs");
        assert_eq!(app.draft().text, "", "and the draft clears");
    }

    #[tokio::test]
    async fn the_agents_own_commands_follow_the_skills_and_fill_in() {
        let commands = json!([{"name": "review", "description": "Review the changes"}, {"name": "compact"},
            {"name": "plan", "description": "", "hint": "what to plan"}]);
        let mut app = app_with(
            &json!({"id": "b", "name": "Bot", "backend": "custom", "skills": ["pdf"], "fastModeSupport": "unsupported", "agentCommands": commands}),
        );
        app.drafts.insert("b".into(), super::Editor::with("/"));
        assert_eq!(names(&app), ["side", "new", "codync-context", "pdf", "review", "compact", "plan"]);
        let about: Vec<String> = app.slash_commands().iter().skip(4).map(super::SlashCommand::about).collect();
        assert_eq!(about, ["custom · Review the changes", "custom", "custom · what to plan"], "marked with the agent");
        app.drafts.insert("b".into(), super::Editor::with("/cust"));
        assert!(names(&app).is_empty(), "the agent's name isn't a command's");
        app.drafts.insert("b".into(), super::Editor::with("/rev"));
        assert!(app.slash_key(key(KeyCode::Enter)), "Return fills it in");
        assert_eq!(app.draft().text, "/review ");
        app.drafts.insert("b".into(), super::Editor::with("/review"));
        assert!(!app.slash_key(key(KeyCode::Enter)), "a command already typed out sends");

        // A host with plan threads: `/plan` is Codync's, beside `/side`, and the agent's own `plan` is hidden.
        app.plan_threads = true;
        app.drafts.insert("b".into(), super::Editor::with("/"));
        assert_eq!(names(&app), ["side", "new", "codync-context", "plan", "pdf", "review", "compact"]);
        app.drafts.insert("b".into(), super::Editor::with("/pla"));
        assert!(app.slash_key(key(KeyCode::Enter)), "Return fills it in");
        assert_eq!(app.draft().text, "/plan ");
    }

    #[tokio::test]
    async fn each_agent_row_names_where_its_command_comes_from() {
        let commands = json!([{"name": "compact", "description": "Shrink"},
            {"name": "eli5", "description": "Explain", "skill": true},
            {"name": "gstack:review", "skill": true, "source": "plugin"},
            {"name": "mcp:github:pr", "description": "A PR", "source": "mcp"},
            {"name": "old", "skill": true}]);
        let mut app = app_with(
            &json!({"id": "b", "name": "Bot", "backend": "custom", "skills": ["pdf"], "agentCommands": commands}),
        );
        app.drafts.insert("b".into(), super::Editor::with("/"));
        let about: Vec<String> = app.slash_commands().iter().skip(3).map(super::SlashCommand::about).collect();
        assert_eq!(
            about,
            ["Codync · PDFs", "custom · Shrink", "custom · Explain", "plugin", "MCP · A PR", "custom"],
            "Codync's skill, the agent's name for its commands and skills, then the other sources in words"
        );
    }

    #[tokio::test]
    async fn the_agents_own_skills_are_offered_later_in_the_text_too() {
        let commands = json!([{"name": "eli5", "description": "Explain simply", "skill": true}, {"name": "compact"}]);
        let mut app = app_with(
            &json!({"id": "b", "name": "Bot", "backend": "custom", "skills": ["pdf"], "fastModeSupport": "unsupported", "agentCommands": commands}),
        );
        app.drafts.insert("b".into(), super::Editor::with("explain /"));
        assert_eq!(names(&app), ["pdf", "eli5"], "the agent's skill, not its other commands");
        app.drafts.insert("b".into(), super::Editor::with("explain /el"));
        assert!(app.slash_key(key(KeyCode::Tab)), "Tab picks it");
        assert_eq!(app.draft().text, "explain /eli5 ");
        let pieces = app.capsule_pieces("explain /eli5 now", crate::market::Words::User);
        assert_eq!(pieces, [(false, "explain "), (true, "/eli5"), (false, " now")], "drawn as a chip");
        let leading = app.capsule_pieces("/eli5 this with /pdf", crate::market::Words::User);
        assert_eq!(
            leading,
            [(true, "/eli5"), (false, " this with /pdf")],
            "starting it, the agent's skill is a chip that runs as typed, so nothing after it asks"
        );
        assert_eq!(app.capsule_pieces("/eli5", crate::market::Words::User), [(true, "/eli5")], "typed in full");
        assert_eq!(
            app.capsule_pieces("/compact /pdf", crate::market::Words::User),
            [(true, "/compact"), (false, " /pdf")],
            "the agent's command leads as a capsule, and goes as typed: no skill after it"
        );
        assert_eq!(
            app.capsule_pieces("then /compact it", crate::market::Words::User),
            [(false, "then /compact it")],
            "a command that is no skill acts only leading the message"
        );
        let plugin = json!([{"name": "eli5:eli5", "description": "(eli5) Explain simply", "skill": true}]);
        let with_plugin = app_with(
            &json!({"id": "b", "name": "Bot", "backend": "custom", "skills": [], "fastModeSupport": "unsupported", "agentCommands": plugin}),
        );
        assert_eq!(
            with_plugin.capsule_pieces("/eli5:eli5 this", crate::market::Words::User),
            [(true, "/eli5:eli5"), (false, " this")],
            "a plugin's skill leads as one chip, name and all"
        );
        assert_eq!(app.leading_capsule("/eli5 x").map(|c| c.head), Some("/eli5"), "one chip");
        app.drafts.insert("b".into(), super::Editor { text: "/eli5".into(), cursor: 5 });
        assert!(app.capsule_key(key(KeyCode::Backspace)), "typed in full, Backspace takes it whole");
        assert_eq!(app.draft().text, "");
        app.drafts.insert("b".into(), super::Editor { text: "/eli5 x".into(), cursor: 6 });
        assert!(app.capsule_key(key(KeyCode::Backspace)), "right after the chip and its space");
        assert_eq!(app.draft().text, "x");
        app.drafts.insert("b".into(), super::Editor { text: "explain /eli5".into(), cursor: 13 });
        assert!(app.capsule_key(key(KeyCode::Backspace)), "Backspace takes it whole");
        assert_eq!(app.draft().text, "explain ");
    }

    #[tokio::test]
    async fn a_group_offers_its_members_skills() {
        let mut app = app_with(&json!({"id": "b", "name": "Bea", "skills": ["docx"], "fastModeSupport": "offered"}));
        let members = [("c", "Cal", json!(["xlsx", "docx"])), ("d", "Dot", json!([]))];
        for (id, name, skills) in members {
            let bot = json!({"id": id, "name": name, "skills": skills, "fastModeSupport": "offered"});
            app.bots.insert(id.into(), Bot::parse(&bot).expect("a bot parses"));
        }
        let group = json!({"id": "g", "kind": "group", "members": ["b", "c", "d"]});
        app.bots.insert("g".into(), Bot::parse(&group).expect("a group parses"));
        app.selected = Some("g".into());
        app.drafts.insert("g".into(), super::Editor::with("/"));
        assert_eq!(names(&app), ["docx", "xlsx"], "every member's skills, once each, and no Fast mode");
        assert!(!app.built_in_command("/fast"), "it reaches the bots as typed");
    }

    #[tokio::test]
    async fn servers_opens_the_sheet_only_while_the_bot_has_some() {
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "devServers": []}));
        assert!(!names(&app).contains(&"servers".to_owned()));
        assert!(!app.built_in_command("/servers"), "reaches the agent as typed");
        assert!(app.overlays.is_empty());

        let server = json!({"id": "a", "name": "web", "status": "running", "ports": [], "managed": true});
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "devServers": [server]}));
        app.drafts.insert("b".into(), super::Editor::with("/"));
        assert!(names(&app).contains(&"servers".to_owned()));
        assert!(!app.built_in_command("/servers now"), "only the bare command");
        assert!(app.built_in_command("/servers"));
        assert!(matches!(app.overlays.last(), Some(super::super::Overlay::DevServers(_))));
    }

    #[tokio::test]
    async fn a_picked_skill_is_one_chip_that_backspace_takes_out_whole() {
        let commands = json!([{"name": "gstack", "description": ""}]);
        let mut app = app_with(
            &json!({"id": "b", "name": "Bot", "skills": ["pdf"], "fastModeSupport": "offered", "agentCommands": commands}),
        );
        let head = |text| app.leading_capsule(text).map(|c| c.head);
        assert_eq!(head("/pdf merge"), Some("/pdf"));
        assert_eq!(head("/gstack x"), Some("/gstack"), "an agent's own command is a capsule leading the box");
        assert_eq!(head("/side why"), Some("/side"), "so is a side question");
        assert_eq!(head("/fast "), None, "no command by that name");
        assert_eq!(head("/pd merge"), None);
        assert_eq!(head("/pdf\nmerge"), None, "only the space the list fills in");
        assert!(app.leading_capsule("/pdf").is_none(), "only once its space is typed");

        let skills = |app: &super::App, text, words| -> Vec<String> {
            app.capsule_pieces(text, words).into_iter().filter(|p| p.0).map(|p| p.1.to_owned()).collect()
        };
        assert_eq!(skills(&app, "/pdf merge\nthen /pdf and/pdf /pdfx", crate::market::Words::User), ["/pdf", "/pdf"]);
        assert_eq!(
            skills(&app, "/gstack keep /pdf", crate::market::Words::User),
            ["/gstack"],
            "the agent's own command goes as typed: no skill after it"
        );
        assert!(skills(&app, "/unknown /pdf", crate::market::Words::User).is_empty(), "nor after an unlisted one");
        assert!(skills(&app, "keep /gstack", crate::market::Words::User).is_empty(), "a command only leading");
        assert_eq!(
            skills(&app, "/pdf with /pdf", crate::market::Words::Written),
            ["/pdf"],
            "the host's words: only a leading one"
        );
        let pieces = app.capsule_pieces("use /pdf now", crate::market::Words::User);
        assert_eq!(pieces, [(false, "use "), (true, "/pdf"), (false, " now")]);

        app.drafts.insert("b".into(), super::Editor::with("/pdf ab"));
        app.drafts.get_mut("b").expect("the draft").cursor = 2;
        app.keep_off_capsule();
        assert_eq!(app.draft().cursor, 5, "the caret can't sit inside the chip");
        assert!(app.capsule_key(key(KeyCode::Backspace)), "Backspace right after it");
        assert_eq!(app.draft().text, "ab", "the words after it stay");
        assert!(!app.capsule_key(key(KeyCode::Backspace)), "no chip left");

        // ^H, which many terminals send for Backspace, does the same.
        app.drafts.insert("b".into(), super::Editor::with("/pdf ab"));
        app.drafts.get_mut("b").expect("the draft").cursor = 5;
        assert!(app.capsule_key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::CONTROL)));
        assert_eq!(app.draft().text, "ab");

        // Later in the text, Backspace at the end of a skill's word takes the word.
        app.drafts.insert("b".into(), super::Editor::with("merge /pdf now"));
        app.drafts.get_mut("b").expect("the draft").cursor = 10;
        assert!(app.capsule_key(key(KeyCode::Backspace)));
        assert_eq!((app.draft().text.as_str(), app.draft().cursor), ("merge  now", 6));
        app.drafts.insert("b".into(), super::Editor::with("see a/pdf /pd"));
        for cursor in [9, 13] {
            app.drafts.get_mut("b").expect("the draft").cursor = cursor;
            assert!(!app.capsule_key(key(KeyCode::Backspace)), "inside a word, or not a skill");
        }
    }

    #[tokio::test]
    async fn sending_just_a_built_in_command_runs_it() {
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "fastModeSupport": "offered"}));
        assert!(!app.built_in_command("/fast"), "Fast mode isn't a command: it reaches the agent");
        assert!(app.built_in_command("/new"), "a bare /new starts a new session, with no confirm");
        assert_eq!(app.draft().text, "");
        assert!(app.built_in_command("/codync-context"), "a bare /codync-context opens the sheet");
        assert!(matches!(app.overlays.last(), Some(super::super::Overlay::Context(_))));
        app.overlays.clear();
        assert!(!app.built_in_command("/context"), "Claude Code's own /context stays reachable");
        app.drafts.insert("b".into(), super::Editor::with("/si"));
        assert!(app.slash_commands().iter().any(|c| c.name == "side"), "a side question is listed");
        assert!(app.built_in_command("/side"), "a bare /side fills in the question");
        assert_eq!(app.draft().text, "/side ");
        app.host_version = "2.54.0".into();
        assert!(!app.built_in_command("/side"), "an older host would run it as a turn");
        assert!(!app.built_in_command("/new"), "an older host draws no divider: ^k's New session, with its confirm");
        assert!(!app.built_in_command("/plan"), "a host without plan threads: it reaches the agent");
        assert_eq!(app.capsule_pieces("/plan x", crate::market::Words::User), [(false, "/plan x")], "nor a capsule");
        app.plan_threads = true;
        assert!(app.built_in_command("/plan"), "a bare /plan fills in the topic");
        assert_eq!(app.draft().text, "/plan ");
    }

    #[tokio::test]
    async fn plan_without_plan_mode_here_is_listed_unavailable_and_says_why_instead_of_filling_in() {
        let text = "Plan mode isn't available here: this computer can't run the OS sandbox.";
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "fastModeSupport": "unsupported",
            "planUnavailable": {"reason": "computer", "text": text}}));
        app.plan_threads = true;
        app.drafts.insert("b".into(), super::Editor::with("/pla"));
        let listed = app.slash_commands();
        let plan = listed.iter().find(|c| c.name == "plan").expect("still listed");
        assert!(app.unavailable(plan), "drawn dimmed");
        assert_eq!(plan.about(), "Plan · Not available here");
        assert!(app.slash_key(key(KeyCode::Enter)), "Return takes the key");
        assert_eq!(app.draft().text, "/pla", "nothing filled in");
        assert_eq!(app.hint.as_ref().map(|(h, _)| h.as_str()), Some(text), "the host's words say why");
        assert!(app.slash_key(key(KeyCode::Tab)), "so does Tab");
        assert_eq!(app.draft().text, "/pla");
        assert!(!app.built_in_command("/plan"), "a /plan typed out goes to the host, which says why");

        let mut odd =
            app_with(&json!({"id": "b", "name": "Bot", "planUnavailable": {"reason": "vault", "text": text}}));
        odd.plan_threads = true;
        let why = odd.bots["b"].plan_unavailable.clone().expect("a reason this terminal doesn't know still reads");
        assert_eq!(why.reason, crate::analytics::reported::PlanReason::Other);
        let plain = app_with(&json!({"id": "b", "name": "Bot", "planUnavailable": null}));
        assert!(plain.bots["b"].plan_unavailable.is_none(), "plan mode works here");
    }

    #[tokio::test]
    async fn a_sent_plan_or_side_question_leads_with_its_capsule() {
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "skills": ["pdf"]}));
        app.plan_threads = true;
        let written = crate::market::Words::Written;
        for words in [crate::market::Words::User, written] {
            assert_eq!(app.capsule_pieces("/plan the launch", words), [(true, "/plan"), (false, " the launch")]);
            assert_eq!(app.capsule_pieces("/side why /pdf", words), [(true, "/side"), (false, " why /pdf")]);
        }
        assert_eq!(app.capsule_pieces("/pdf then /pdf", written), [(true, "/pdf"), (false, " then /pdf")]);
        assert_eq!(app.capsule_pieces("so /plan it", crate::market::Words::User), [(false, "so /plan it")]);
    }

    #[tokio::test]
    async fn a_threads_message_draws_its_bots_skills_and_agent_commands_but_not_codyncs_own() {
        let commands = json!([{"name": "ego-browser", "skill": true}, {"name": "review"}]);
        let mut app = app_with(
            &json!({"id": "b", "name": "Bot", "backend": "custom", "skills": ["pdf"], "agentCommands": commands}),
        );
        app.plan_threads = true;
        // Read from wherever the thread is open: its bot's commands, not the selected chat's.
        app.selected = None;
        let bot = app.bots["b"].clone();
        let user = crate::market::Words::User;
        assert_eq!(
            app.thread_capsule_pieces(&bot, "/ego-browser 看我的 e2b", user),
            [(true, "/ego-browser"), (false, " 看我的 e2b")]
        );
        assert_eq!(
            app.thread_capsule_pieces(&bot, "/pdf then /pdf", user),
            [(true, "/pdf"), (false, " then "), (true, "/pdf")]
        );
        assert_eq!(app.thread_capsule_pieces(&bot, "/review it", user), [(true, "/review"), (false, " it")]);
        assert_eq!(app.thread_capsule_pieces(&bot, "/plan x", user), [(false, "/plan x")], "the bot's own chat's");
        assert_eq!(app.thread_capsule_pieces(&bot, "/new", user), [(false, "/new")]);
        assert_eq!(
            app.thread_capsule_pieces(&bot, "/codync-context", user),
            [(true, "/codync-context")],
            "a thread lists Context"
        );
        app.selected = None;
        let mut sheet = crate::tui::manage::ThreadSheet::new("b".into(), "i".into(), "thread-1".into());
        sheet.draft = crate::tui::app::Editor::with("/");
        let names: Vec<String> = app.thread_slash_commands(&sheet).into_iter().map(|c| c.name).collect();
        assert!(names.contains(&"codync-context".into()), "{names:?}");
        assert!(!names.iter().any(|n| n == "side" || n == "new" || n == "plan"), "{names:?}");
    }
}
