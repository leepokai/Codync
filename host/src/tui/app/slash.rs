//! The composer's `/` commands, all of them while the draft is just `/partial`: Fast mode runs here
//! (`updateBot`); a skill fills in `/<id> `, which the host turns into "read this skill first"
//! (`market::expand_command`). A group offers the same, over its members. A bot's own chat also lists its agent's
//! commands (`agentCommands`), which fill in `/<name> ` and go to the agent as typed. A `/` later in the text
//! (`slash_trigger`, the same rule as the desktop's and the phones') offers only the skills: the others work only
//! at the start of a message.

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::json;

use super::{After, App, Bot, Editor};

/// The first host that answers `/side` off to the side; an older one would run it as a turn of the bot's.
const SIDE_SINCE: &str = "2.55.0";
/// The first host that reads a `/<skill id>` later in a message, not only at its start.
const MID_TEXT_SKILL_SINCE: &str = "2.56.3";

/// What picking a command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashAction {
    Fast,
    DevServers,
    /// A read-only question answered from the chat so far (`chat::side`), filled in as `/side `.
    Side,
    Skill,
    /// One of the agent's own commands; `title` names the agent.
    Agent,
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
    /// The row's text after `/name`.
    pub fn about(&self) -> String {
        match self.action {
            SlashAction::Skill | SlashAction::Agent if self.detail.is_empty() => self.title.clone(),
            SlashAction::Skill => self.detail.replace('\n', " "),
            SlashAction::Agent => format!("{} · {}", self.title, self.detail.replace('\n', " ")),
            SlashAction::Fast | SlashAction::DevServers | SlashAction::Side => {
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
        fast.into_iter().chain(servers).chain(side).collect()
    }

    /// Built-in commands, then the skills the bot (or any member of a group) has on, whose name
    /// or title holds the `/partial` being typed; only the skills for a `/` later in the text.
    pub fn slash_commands(&self) -> Vec<SlashCommand> {
        let draft = self.draft();
        let Some(trigger) = slash_trigger(&draft.text, draft.cursor) else { return vec![] };
        let (query, place) = (trigger.query.to_lowercase(), trigger.place);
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
            bot.agent_commands.iter().map(move |(name, detail)| SlashCommand {
                name: name.clone(),
                title: named.clone(),
                detail: detail.clone(),
                action: SlashAction::Agent,
            })
        });
        self.built_in()
            .into_iter()
            .chain(skills)
            .chain(agent)
            // Later in the text only skills, and only on a host that reads them there.
            .filter(|c| {
                place == SlashPlace::WholeDraft
                    || (c.action == SlashAction::Skill
                        && crate::compat::at_least(&self.host_version, MID_TEXT_SKILL_SINCE))
            })
            .filter(|c| {
                // An agent command's title is its agent's name, which would match every one of them.
                c.name.to_lowercase().contains(&query)
                    || (c.action != SlashAction::Agent && c.title.to_lowercase().contains(&query))
            })
            .collect()
    }

    /// The highlighted row of `count`: kept while the draft stays the same, else the first.
    pub fn slash_selected(&self, count: usize) -> usize {
        let (draft, index) = &self.slash_pick;
        if *draft == self.draft().text { (*index).min(count.saturating_sub(1)) } else { 0 }
    }

    /// Keys while the list is up: ↑/↓ move, Tab or Return runs the highlighted command (Return
    /// sends a skill whose name is already typed out). Returns whether it took the key.
    pub(super) fn slash_key(&mut self, k: KeyEvent) -> bool {
        if !k.modifiers.is_empty() {
            return false;
        }
        let commands = self.slash_commands();
        let Some(n) = std::num::NonZeroUsize::new(commands.len()).map(usize::from) else { return false };
        let draft = self.draft();
        let typed = draft.text.clone();
        let query = slash_trigger(&draft.text, draft.cursor).map(|t| t.query.to_owned()).unwrap_or_default();
        let sel = self.slash_selected(n);
        match k.code {
            KeyCode::Down => self.slash_pick = (typed, (sel + 1) % n),
            KeyCode::Up => self.slash_pick = (typed, (sel + n - 1) % n),
            KeyCode::Tab | KeyCode::Enter => {
                let picked = &commands[sel];
                let fills = matches!(picked.action, SlashAction::Skill | SlashAction::Agent);
                if k.code == KeyCode::Enter && fills && query == picked.name {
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
            // In place of the `/partial`, wherever it is in the text.
            SlashAction::Skill | SlashAction::Agent | SlashAction::Side => {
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
        assert_eq!(names(&app), ["fast", "side", "pdf", "docx"], "only skills the bot has on");
        app.drafts.insert("b".into(), super::Editor::with("/new"));
        assert!(names(&app).is_empty(), "a new session is in the ^k menu");
        app.bots.get_mut("b").expect("the bot").fast_support = "unknown".into();
        app.drafts.insert("b".into(), super::Editor::with("/"));
        assert_eq!(names(&app), ["fast", "side", "pdf", "docx"], "offered until the agent says otherwise");
        app.bots.get_mut("b").expect("the bot").fast_support = "unsupported".into();
        assert_eq!(names(&app), ["side", "pdf", "docx"], "no Fast mode on offer");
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
        app.host_version = "2.56.3".into();
        assert!(app.slash_key(key(KeyCode::Enter)), "Return picks the skill");
        let draft = app.draft();
        assert_eq!(draft.text, "merge /pdf these");
        assert_eq!(draft.cursor, 10, "the cursor after it");
        app.drafts.insert("b".into(), super::Editor { text: "merge /p".into(), cursor: 8 });
        assert!(app.slash_key(key(KeyCode::Tab)));
        assert_eq!(app.draft().text, "merge /pdf ", "a space after it at the end");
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
        assert_eq!(names(&app), ["side", "pdf", "review", "compact", "plan"]);
        let about: Vec<String> = app.slash_commands().iter().skip(2).map(super::SlashCommand::about).collect();
        assert_eq!(about, ["custom · Review the changes", "custom", "custom · what to plan"], "marked with the agent");
        app.drafts.insert("b".into(), super::Editor::with("/cust"));
        assert!(names(&app).is_empty(), "the agent's name isn't a command's");
        app.drafts.insert("b".into(), super::Editor::with("/rev"));
        assert!(app.slash_key(key(KeyCode::Enter)), "Return fills it in");
        assert_eq!(app.draft().text, "/review ");
        app.drafts.insert("b".into(), super::Editor::with("/review"));
        assert!(!app.slash_key(key(KeyCode::Enter)), "a command already typed out sends");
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
    async fn sending_just_a_built_in_command_runs_it() {
        let mut app = app_with(&json!({"id": "b", "name": "Bot", "fastModeSupport": "offered"}));
        assert!(!app.built_in_command("/fast please"), "only the bare command");
        assert!(!app.built_in_command("/new"), "reaches the agent as typed");
        app.drafts.insert("b".into(), super::Editor::with("/si"));
        assert!(app.slash_commands().iter().any(|c| c.name == "side"), "a side question is listed");
        assert!(app.built_in_command("/side"), "a bare /side fills in the question");
        assert_eq!(app.draft().text, "/side ");
        app.host_version = "2.54.0".into();
        assert!(!app.built_in_command("/side"), "an older host would run it as a turn");
        assert!(app.built_in_command("/fast"));
        app.bots.get_mut("b").expect("the bot").fast_support = "unsupported".into();
        assert!(!app.built_in_command("/fast"), "without Fast mode it reaches the agent");
    }
}
