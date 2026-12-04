//! The composer's `/` commands, all of them while the draft is just `/partial`: Fast mode runs here
//! (`updateBot`); a skill fills in `/<id> `, which the host turns into "read this skill first"
//! (`market::expand_command`). A group offers the same, over its members. A bot's own chat also lists its agent's
//! commands (`agentCommands`), which fill in `/<name> ` and go to the agent as typed. A `/` later in the text
//! (`slash_trigger`, the same rule as the desktop's and the phones') offers only the skills, Codync's and the agent's
//! own the host can hand over by file (`skill`): the others work only at the start of a message.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::json;

use super::{After, App, Bot, Editor};
use crate::analytics::reported::{ChipPlace, Reported};

/// The first host that answers `/side` off to the side; an older one would run it as a turn of the bot's.
const SIDE_SINCE: &str = "2.55.0";
/// The first host that reads a `/<skill id>` later in a message, not only at its start.
const MID_TEXT_SKILL_SINCE: &str = "2.57.1";

/// The first host that draws `/new`'s *New session* divider: with an older one only ^k's confirmed one shows.
const NEW_SESSION_SINCE: &str = "2.57.3";

/// What `/new` says in the list, the same on every client.
const NEW_SESSION_DETAIL: &str = "Start over with a fresh context; the messages above stay in the chat";

/// What picking a command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashAction {
    Fast,
    DevServers,
    /// A read-only question answered from the chat so far (`chat::side`), filled in as `/side `.
    Side,
    /// The bot's agent starts a new session (`newSession`), under the chat's *New session* divider.
    NewSession,
    /// A plan thread on a topic (`chat::work::plan`), filled in as `/plan `.
    Plan,
    Skill,
    /// One of the agent's own commands; `title` names the agent. `skill`: one of its skills the host hands over by
    /// file, which counts later in the text too.
    Agent {
        skill: bool,
    },
}

/// A skill's `/<id>` leading the draft: one piece the caret stays off and Backspace takes whole.
pub struct Chip<'a> {
    /// `/<id>`, the chip.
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
    /// A skill: Codync's, or the agent's own the host hands over by file. It is listed later in the text too, and
    /// shows as a chip.
    fn is_skill(&self) -> bool {
        matches!(self.action, SlashAction::Skill | SlashAction::Agent { skill: true })
    }

    /// The row's text after `/name`.
    pub fn about(&self) -> String {
        match self.action {
            SlashAction::Skill | SlashAction::Agent { .. } if self.detail.is_empty() => self.title.clone(),
            SlashAction::Skill => self.detail.replace('\n', " "),
            SlashAction::Agent { .. } => format!("{} · {}", self.title, self.detail.replace('\n', " ")),
            SlashAction::Fast
            | SlashAction::DevServers
            | SlashAction::Side
            | SlashAction::NewSession
            | SlashAction::Plan => {
                format!("{} · {}", self.title, self.detail)
            }
        }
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
    /// The bots the commands reach: the selected bot, or a group's members.
    fn reached(&self) -> Vec<&Bot> {
        let Some(bot) = self.bot() else { return vec![] };
        if bot.group { bot.members.iter().filter_map(|m| self.bots.get(m)).collect() } else { vec![bot] }
    }

    /// The bots `/fast` sets: those reached that offer Fast mode.
    fn fast_bots(&self) -> Vec<&Bot> {
        self.reached().into_iter().filter(|b| b.fast_shown()).collect()
    }

    /// Fast mode, when the bot (or any member of a group) offers it.
    fn built_in(&self) -> Vec<SlashCommand> {
        let bots = self.fast_bots();
        let detail = match bots.as_slice() {
            [] => None,
            [bot] if self.bot().is_some_and(|b| !b.group) => Some(bot.fast_detail()),
            _ => Some(group_fast_detail(&bots)),
        };
        let fast = detail.map(|detail| SlashCommand {
            name: "fast".into(),
            title: "Fast mode".into(),
            detail,
            action: SlashAction::Fast,
        });
        let servers = self.bot().filter(|bot| !bot.dev_servers.is_empty()).map(|bot| SlashCommand {
            name: "servers".into(),
            title: "Dev servers".into(),
            detail: bot.dev_servers.iter().map(|server| server.name.as_str()).collect::<Vec<_>>().join(", "),
            action: SlashAction::DevServers,
        });
        let side =
            self.bot().filter(|bot| !bot.group && crate::compat::at_least(&self.host_version, SIDE_SINCE)).map(|_| {
                SlashCommand {
                    name: "side".into(),
                    title: "Side question".into(),
                    detail: "Ask one question about the chat so far, without tools or a new turn (Claude Code bots)"
                        .into(),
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
        // A bot's own chat, on a host that has plan threads.
        let plan = self.bot().filter(|bot| !bot.group && self.plan_threads).map(|_| SlashCommand {
            name: "plan".into(),
            title: "Plan".into(),
            detail: "Plan it in a read-only thread before any work starts".into(),
            action: SlashAction::Plan,
        });
        fast.into_iter().chain(servers).chain(side).chain(new_session).chain(plan).collect()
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

    /// `text` as runs, `true` for each `/<id>` word naming a skill the chat offers (the desktop's `draftPieces`): one
    /// starting the text or following whitespace, up to the next whitespace. A text starting with another `/name` (the
    /// agent's own command) has none, and one starting with the agent's own skill only that one (the agent runs it as
    /// typed); one later in the text counts only in the user's own words (`market::Words`) and on a host that reads it
    /// there, the host's rule (`market::expand_command`).
    pub fn skill_pieces<'a>(&self, text: &'a str, words: crate::market::Words) -> Vec<(bool, &'a str)> {
        let commands = self.all_commands();
        let lead = crate::market::slash_command(text).map(|(name, _)| name);
        if lead.is_some_and(|name| !is_skill(&commands, name)) {
            return vec![(false, text)];
        }
        let agent_led = lead.is_some_and(|name| !is_codync_skill(&commands, name));
        let later = !agent_led
            && words == crate::market::Words::User
            && crate::compat::at_least(&self.host_version, MID_TEXT_SKILL_SINCE);
        let (mut pieces, mut from, mut start) = (Vec::new(), 0, 0);
        for (i, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
            if !c.is_whitespace() {
                continue;
            }
            if (start == 0 || later) && text[start..i].strip_prefix('/').is_some_and(|id| is_skill(&commands, id)) {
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

    /// The skill leading the draft as one chip: its `/<id>` and then the space the list fills in (`/name` alone is still
    /// being written, and `/name` and a new line is no chip).
    fn draft_chip<'a>(&self, text: &'a str) -> Option<Chip<'a>> {
        let (name, _) = crate::market::slash_command(text)?;
        let (head, rest) = text.split_at(1 + name.len());
        (rest.starts_with(' ') && is_skill(&self.all_commands(), name)).then_some(Chip { head, rest })
    }

    /// A key that deletes back from right after the draft's chip (Backspace, ^H and the word and line cuts) takes the
    /// whole skill out, leaving what was typed after it; Backspace or ^H at the end of a skill's `/<id>` later in the
    /// text takes that whole word (the desktop's chip goes the same way). Returns whether it did.
    pub(super) fn chip_key(&mut self, k: KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let backspace = k.code == KeyCode::Backspace || ctrl && k.code == KeyCode::Char('h');
        if !(backspace || ctrl && matches!(k.code, KeyCode::Char('w' | 'u'))) {
            return false;
        }
        let draft = self.draft();
        let edited = match self.draft_chip(&draft.text) {
            Some(chip) if draft.cursor == chip.head.len() + 1 => {
                Some((ChipPlace::Start, Editor { text: chip.rest[1..].to_owned(), cursor: 0 }))
            }
            _ if backspace => {
                // The chip drawn there (`skill_pieces`), so Backspace takes whole only what shows as one.
                let mut end = 0;
                let start =
                    self.skill_pieces(&draft.text, crate::market::Words::User).into_iter().find_map(|(chip, piece)| {
                        end += piece.len();
                        (chip && end == draft.cursor).then(|| end - piece.len())
                    });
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

    /// The caret stays after the chip: the skill is one piece, not text to edit inside.
    pub(super) fn keep_off_chip(&mut self) {
        let draft = self.draft();
        let Some(chip) = self.draft_chip(&draft.text) else { return };
        if draft.cursor <= chip.head.len()
            && let Some(e) = self.selected.clone().and_then(|key| self.drafts.get_mut(&key))
        {
            e.cursor = chip.head.len() + 1;
        }
    }

    /// Every command the chat offers, before the `/partial` filter.
    fn all_commands(&self) -> Vec<SlashCommand> {
        let bots = self.reached();
        let skills = self.plugins.1.iter().filter_map(|s| {
            let id = s["id"].as_str()?;
            bots.iter().any(|b| b.skills.iter().any(|on| on == id)).then(|| SlashCommand {
                name: id.to_owned(),
                title: s["name"].as_str().unwrap_or(id).to_owned(),
                detail: s["description"].as_str().unwrap_or_default().to_owned(),
                action: SlashAction::Skill,
            })
        });
        let agent = self.bot().filter(|b| !b.group).into_iter().flat_map(|bot| {
            let named = self.agent_name(bot.agent_step.as_deref().unwrap_or(&bot.backend));
            bot.agent_commands.iter().map(move |c| SlashCommand {
                name: c.name.clone(),
                title: named.clone(),
                detail: c.about.clone(),
                action: SlashAction::Agent { skill: c.skill },
            })
        });
        // An agent's command named like one of Codync's is the host's (`agent/bot/commands.rs` hides it there too).
        let built_in = self.built_in();
        let agent: Vec<SlashCommand> = agent.filter(|c| built_in.iter().all(|b| b.name != c.name)).collect();
        built_in.into_iter().chain(skills).chain(agent).collect()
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

    /// A draft that is just a built-in command (`/fast`) runs it instead of being sent.
    /// Returns whether it did.
    pub(super) fn built_in_command(&mut self, text: &str) -> bool {
        let Some(name) = text.strip_prefix('/') else { return false };
        let Some(command) = self.built_in().into_iter().find(|c| c.name == name) else { return false };
        self.run_slash(&command);
        true
    }

    fn run_slash(&mut self, command: &SlashCommand) {
        let fill = match command.action {
            // Each bot's own setting, so it holds in its own chat too.
            SlashAction::Fast => {
                let bots = self.fast_bots();
                let on = !bots.is_empty() && bots.iter().all(|b| b.fast_mode);
                for b in bots {
                    self.call("updateBot", json!({"id": b.id, "fastMode": !on}), After::Nothing);
                }
                self.flash(if on { "Fast mode off" } else { "Fast mode on" });
                Editor::default()
            }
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

    /// Starting a `/` loads the computer's skills again, so the menu is current.
    pub(super) fn slash_typed(&self) {
        let draft = self.draft();
        if slash_trigger(&draft.text, draft.cursor).is_some_and(|t| t.query.is_empty()) {
            self.call("skills", json!({}), After::Skills);
        }
    }
}

/// `id` is a skill among `commands`, Codync's or the agent's own.
fn is_skill(commands: &[SlashCommand], id: &str) -> bool {
    commands.iter().any(|c| c.is_skill() && c.name == id)
}

/// `id` is one of Codync's skills among `commands`: the only kind the host reads leading a message with more after it.
fn is_codync_skill(commands: &[SlashCommand], id: &str) -> bool {
    commands.iter().any(|c| c.action == SlashAction::Skill && c.name == id)
}

/// A group's Fast mode: on when every member offering it has it on; then the first member whose
/// agent refused it says why.
fn group_fast_detail(bots: &[&Bot]) -> String {
    if !bots.iter().all(|b| b.fast_mode) {
        return "Turn on for every bot here: faster replies and more usage".into();
    }
    bots.iter()
        .find_map(|b| b.fast_refusal().map(|why| format!("{}: {why}", b.name)))
        .unwrap_or_else(|| "Turn off for every bot here and return to standard speed".into())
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
    async fn the_list_offers_built_in_commands_then_the_bots_skills() {
        let mut app =
            app_with(&json!({"id": "b", "name": "Bot", "skills": ["pdf", "docx"], "fastModeSupport": "offered"}));
        app.drafts.insert("b".into(), super::Editor::with("/"));
        assert_eq!(names(&app), ["fast", "side", "new", "pdf", "docx"], "only skills the bot has on");
        app.drafts.insert("b".into(), super::Editor::with("/new"));
        assert_eq!(names(&app), ["new"], "the bot menu's New session, as a command");
        app.bots.get_mut("b").expect("the bot").fast_support = "unknown".into();
        app.drafts.insert("b".into(), super::Editor::with("/"));
        assert_eq!(names(&app), ["fast", "side", "new", "pdf", "docx"], "offered until the agent says otherwise");
        app.bots.get_mut("b").expect("the bot").fast_support = "unsupported".into();
        assert_eq!(names(&app), ["side", "new", "pdf", "docx"], "no Fast mode on offer");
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
        assert_eq!(app.slash_selected(3), 2);
        assert!(app.slash_key(key(KeyCode::Enter)), "Return on a skill fills it in");
        assert_eq!(app.draft().text, "/pdf ");
        assert!(names(&app).is_empty(), "the list closes once the name is done");
        app.drafts.insert("b".into(), super::Editor::with("/pdf"));
        assert!(!app.slash_key(key(KeyCode::Enter)), "a skill already typed out sends");
        app.drafts.insert("b".into(), super::Editor::with("/fa"));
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
        assert_eq!(names(&app), ["side", "new", "pdf", "review", "compact", "plan"]);
        let about: Vec<String> = app.slash_commands().iter().skip(3).map(super::SlashCommand::about).collect();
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
        assert_eq!(names(&app), ["side", "new", "plan", "pdf", "review", "compact"]);
        app.drafts.insert("b".into(), super::Editor::with("/pla"));
        assert!(app.slash_key(key(KeyCode::Enter)), "Return fills it in");
        assert_eq!(app.draft().text, "/plan ");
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
        let pieces = app.skill_pieces("explain /eli5 now", crate::market::Words::User);
        assert_eq!(pieces, [(false, "explain "), (true, "/eli5"), (false, " now")], "drawn as a chip");
        let leading = app.skill_pieces("/eli5 this with /pdf", crate::market::Words::User);
        assert_eq!(
            leading,
            [(true, "/eli5"), (false, " this with /pdf")],
            "starting it, the agent's skill is a chip that runs as typed, so nothing after it asks"
        );
        assert_eq!(app.skill_pieces("/eli5", crate::market::Words::User), [(true, "/eli5")], "typed in full");
        assert_eq!(app.skill_pieces("/compact /pdf", crate::market::Words::User), [(false, "/compact /pdf")]);
        let plugin = json!([{"name": "eli5:eli5", "description": "(eli5) Explain simply", "skill": true}]);
        let with_plugin = app_with(
            &json!({"id": "b", "name": "Bot", "backend": "custom", "skills": [], "fastModeSupport": "unsupported", "agentCommands": plugin}),
        );
        assert_eq!(
            with_plugin.skill_pieces("/eli5:eli5 this", crate::market::Words::User),
            [(true, "/eli5:eli5"), (false, " this")],
            "a plugin's skill leads as one chip, name and all"
        );
        assert_eq!(app.draft_chip("/eli5 x").map(|c| c.head), Some("/eli5"), "one chip");
        app.drafts.insert("b".into(), super::Editor { text: "/eli5".into(), cursor: 5 });
        assert!(app.chip_key(key(KeyCode::Backspace)), "typed in full, Backspace takes it whole");
        assert_eq!(app.draft().text, "");
        app.drafts.insert("b".into(), super::Editor { text: "/eli5 x".into(), cursor: 6 });
        assert!(app.chip_key(key(KeyCode::Backspace)), "right after the chip and its space");
        assert_eq!(app.draft().text, "x");
        app.drafts.insert("b".into(), super::Editor { text: "explain /eli5".into(), cursor: 13 });
        assert!(app.chip_key(key(KeyCode::Backspace)), "Backspace takes it whole");
        assert_eq!(app.draft().text, "explain ");
    }

    #[tokio::test]
    async fn a_group_offers_its_members_fast_mode_and_skills() {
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
        assert_eq!(names(&app), ["fast", "docx", "xlsx"], "every member's skills, once each");
        let detail = |app: &super::App| app.slash_commands().remove(0).detail;
        assert!(detail(&app).starts_with("Turn on for every bot here"));
        app.bots.get_mut("b").expect("Bea").fast_mode = true;
        assert!(detail(&app).starts_with("Turn on"), "on only when every member has it on");
        app.bots.get_mut("d").expect("Dot").fast_support = "unsupported".into();
        app.bots.get_mut("c").expect("Cal").fast_mode = true;
        assert!(detail(&app).starts_with("Turn off for every bot here"), "Dot has no Fast mode to count");
        let cal = app.bots.get_mut("c").expect("Cal");
        (cal.fast_support, cal.fast_issue) = ("refused".into(), Some("requires extra usage".into()));
        assert!(detail(&app).starts_with("Cal: The agent turned it off: requires extra usage"));
        assert!(app.built_in_command("/fast"), "a bare /fast runs in a group too");
        assert_eq!(app.hint.as_ref().map(|(text, _)| text.as_str()), Some("Fast mode off"));
        for id in ["b", "c"] {
            let bot = app.bots.get_mut(id).expect("a member");
            (bot.fast_mode, bot.fast_support) = (false, "unsupported".into());
        }
        app.drafts.insert("g".into(), super::Editor::with("/"));
        assert_eq!(names(&app), ["docx", "xlsx"], "no member offers Fast mode");
        assert!(!app.built_in_command("/fast"), "then it reaches the bots as typed");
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
        let head = |text| app.draft_chip(text).map(|c| c.head);
        assert_eq!(head("/pdf merge"), Some("/pdf"));
        assert_eq!(head("/gstack x"), None, "an agent's own command stays text");
        assert_eq!(head("/side why"), None, "so does a side question");
        assert_eq!(head("/fast "), None, "Fast mode runs, never sits in the box");
        assert_eq!(head("/pd merge"), None);
        assert_eq!(head("/pdf\nmerge"), None, "only the space the list fills in");
        assert!(app.draft_chip("/pdf").is_none(), "only once its space is typed");

        let skills = |app: &super::App, text, words| -> Vec<String> {
            app.skill_pieces(text, words).into_iter().filter(|p| p.0).map(|p| p.1.to_owned()).collect()
        };
        assert_eq!(skills(&app, "/pdf merge\nthen /pdf and/pdf /pdfx", crate::market::Words::User), ["/pdf", "/pdf"]);
        assert!(
            skills(&app, "/gstack keep /pdf", crate::market::Words::User).is_empty(),
            "the agent's own command goes as typed"
        );
        assert_eq!(
            skills(&app, "/pdf with /pdf", crate::market::Words::Written),
            ["/pdf"],
            "the host's words: only a leading one"
        );
        let pieces = app.skill_pieces("use /pdf now", crate::market::Words::User);
        assert_eq!(pieces, [(false, "use "), (true, "/pdf"), (false, " now")]);

        app.drafts.insert("b".into(), super::Editor::with("/pdf ab"));
        app.drafts.get_mut("b").expect("the draft").cursor = 2;
        app.keep_off_chip();
        assert_eq!(app.draft().cursor, 5, "the caret can't sit inside the chip");
        assert!(app.chip_key(key(KeyCode::Backspace)), "Backspace right after it");
        assert_eq!(app.draft().text, "ab", "the words after it stay");
        assert!(!app.chip_key(key(KeyCode::Backspace)), "no chip left");

        // ^H, which many terminals send for Backspace, does the same.
        app.drafts.insert("b".into(), super::Editor::with("/pdf ab"));
        app.drafts.get_mut("b").expect("the draft").cursor = 5;
        assert!(app.chip_key(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::CONTROL)));
        assert_eq!(app.draft().text, "ab");

        // Later in the text, Backspace at the end of a skill's word takes the word.
        app.drafts.insert("b".into(), super::Editor::with("merge /pdf now"));
        app.drafts.get_mut("b").expect("the draft").cursor = 10;
        assert!(app.chip_key(key(KeyCode::Backspace)));
        assert_eq!((app.draft().text.as_str(), app.draft().cursor), ("merge  now", 6));
        app.drafts.insert("b".into(), super::Editor::with("see a/pdf /pd"));
        for cursor in [9, 13] {
            app.drafts.get_mut("b").expect("the draft").cursor = cursor;
            assert!(!app.chip_key(key(KeyCode::Backspace)), "inside a word, or not a skill");
        }
    }

    #[tokio::test]
    async fn sending_just_a_built_in_command_runs_it() {
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "fastModeSupport": "offered"}));
        assert!(!app.built_in_command("/fast please"), "only the bare command");
        assert!(app.built_in_command("/new"), "a bare /new starts a new session, with no confirm");
        assert_eq!(app.draft().text, "");
        app.drafts.insert("b".into(), super::Editor::with("/si"));
        assert!(app.slash_commands().iter().any(|c| c.name == "side"), "a side question is listed");
        assert!(app.built_in_command("/side"), "a bare /side fills in the question");
        assert_eq!(app.draft().text, "/side ");
        app.host_version = "2.54.0".into();
        assert!(!app.built_in_command("/side"), "an older host would run it as a turn");
        assert!(!app.built_in_command("/new"), "an older host draws no divider: ^k's New session, with its confirm");
        assert!(app.built_in_command("/fast"));
        assert!(!app.built_in_command("/plan"), "a host without plan threads: it reaches the agent");
        app.plan_threads = true;
        assert!(app.built_in_command("/plan"), "a bare /plan fills in the topic");
        assert_eq!(app.draft().text, "/plan ");
        app.bots.get_mut("b").expect("the bot").fast_support = "unsupported".into();
        assert!(!app.built_in_command("/fast"), "without Fast mode it reaches the agent");
    }
}
