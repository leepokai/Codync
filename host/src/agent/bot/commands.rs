//! The agent's own `/` commands (ACP `available_commands_update`): the latest list per bot, shown in the apps'
//! `/` list while it belongs to the agent the bot runs on. A message in the bot's own chat that starts with one
//! goes to the agent as typed, so the agent runs it. One that is a skill Codync can find the file of (`skill`) also
//! counts later in the text, where the agent reads its file first (`market::expand_command`); docs/features/marketplace.md,
//! "Commands".

use super::Actor;
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use codync_agent::events::Command;
use codync_agent::skill_files::{self, PluginEntry};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Names kept off the agent's list: Codync's own side questions, new session, plan threads and the terminal's dev
/// servers take them first, and `fast` is Fast mode, which Codync sets per bot (its run options, the bot's settings)
/// so the agent's own `/fast` would switch it behind Codync's back.
const BUILT_IN: [&str; 5] = ["fast", "side", "new", "servers", "plan"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCommand {
    /// What follows the `/`.
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// What to type after the name, for a command that takes input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// One of the agent's skills whose `SKILL.md` Codync found (`codync_agent::skill_files`): it counts later in a
    /// message too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skill: bool,
    /// Where the command comes from, for the icon its row and capsule show (docs/design/visual-language.md, "Slash
    /// commands"). Worked out from `name` and `skill` each time the list is served ([`CommandSource::of`]), so a
    /// list an older host saved shows right too.
    #[serde(default)]
    pub source: CommandSource,
}

/// Where one of the agent's commands comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandSource {
    /// The agent's own command (`compact`, `model`), or a skill it brings whose file Codync doesn't know.
    #[default]
    Command,
    /// One of the agent's skills Codync found the `SKILL.md` of (the user's or the project's).
    Skill,
    /// A plugin's skill or command, listed as `<plugin>:<name>`.
    Plugin,
    /// An MCP server's prompt, listed as `mcp:<server>:<prompt>`.
    Mcp,
}

impl CommandSource {
    /// The source of the command `name`; `skill`: Codync found its skill file.
    fn of(name: &str, skill: bool) -> Self {
        if name.starts_with("mcp:") {
            Self::Mcp
        } else if name.contains(':') {
            Self::Plugin
        } else if skill {
            Self::Skill
        } else {
            Self::Command
        }
    }
}

/// The list as an agent last sent it.
#[derive(Serialize, Deserialize)]
struct Listed {
    agent: String,
    commands: Vec<AgentCommand>,
    /// The `SKILL.md` of each skill the agent named one for, by the skill's name (Codex, whose skills follow its login
    /// profile's folder). Others are looked up where the agent keeps them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    files: BTreeMap<String, PathBuf>,
}

/// Where a bot's list is saved: this, then the bot's id.
const KEY_PREFIX: &str = "agent.commands.";

fn key(bot: &str) -> String {
    format!("{KEY_PREFIX}{bot}")
}

/// The commands the agent listed, each name once; a name with a space can't be typed, so it's left out. `is_skill`
/// tells the agent's skills Codync can hand over by file.
fn parse(commands: &[Command], is_skill: impl Fn(&str) -> bool) -> Vec<AgentCommand> {
    let mut seen = HashSet::new();
    commands
        .iter()
        .filter_map(|c| {
            let name = c.name.trim().trim_start_matches('/');
            let typable = !name.is_empty() && !name.contains(char::is_whitespace);
            (typable && seen.insert(name.to_owned())).then(|| {
                let skill = is_skill(name);
                AgentCommand {
                    name: name.to_owned(),
                    description: c.description.as_deref().unwrap_or_default().trim().to_owned(),
                    hint: c.hint.as_deref().map(str::trim).filter(|h| !h.is_empty()).map(str::to_owned),
                    skill,
                    source: CommandSource::of(name, skill),
                }
            })
        })
        .collect()
}

/// What `agent` last listed for `bot`, without the names Codync's own commands and the bot's skills take:
/// typing those runs Codync's. Empty when another agent listed it.
pub fn listed(store: &Store, bot: &str, agent: &str, enabled_skills: &[String]) -> Vec<AgentCommand> {
    saved_for(store, bot, agent).map_or_else(Vec::new, |saved| offered(saved.commands, enabled_skills))
}

/// The list `agent` last sent for `bot`, as it was saved.
fn saved_for(store: &Store, bot: &str, agent: &str) -> Option<Listed> {
    store.kv_get(&key(bot)).and_then(|v| serde_json::from_str::<Listed>(&v).ok()).filter(|saved| saved.agent == agent)
}

/// Those of `commands` the bot's apps offer ([`listed`]).
fn offered(commands: Vec<AgentCommand>, enabled_skills: &[String]) -> Vec<AgentCommand> {
    commands
        .into_iter()
        .filter(|c| !BUILT_IN.contains(&c.name.as_str()) && !enabled_skills.contains(&c.name))
        .map(|c| AgentCommand { source: CommandSource::of(&c.name, c.skill), ..c })
        .collect()
}

/// Automatic compaction uses the agent's commands, not the precedence for user-entered slash commands.
pub(super) fn compaction_command(store: &Store, bot: &str, agent: &str) -> Option<String> {
    let saved = saved_for(store, bot, agent);
    resolve_compaction(agent, saved.as_ref().map_or(&[], |saved| saved.commands.as_slice()))
}

/// Whether user-entered command precedence would have left automatic compaction with no command.
pub(super) fn compaction_command_shadowed(store: &Store, cfg: &BotConfig, command: &str) -> bool {
    let enabled = crate::chat::context::enabled_skills(store, cfg);
    command.strip_prefix('/').is_some_and(|name| enabled.iter().any(|skill| skill == name))
        && resolve_compaction(&cfg.backend, &listed(store, &cfg.id, &cfg.backend, &enabled)).is_none()
}

fn resolve_compaction(agent: &str, commands: &[AgentCommand]) -> Option<String> {
    codync_agent::compaction::command(agent, commands.iter().filter(|c| !c.skill).map(|c| c.name.as_str()))
}

/// The native Codex adapter always lists its own `/compact`, never a skill by that name.
fn codex_compact(agent: &str, name: &str) -> bool {
    agent == "codex" && name == "compact"
}

/// The `SKILL.md` of the skill `name` that `agent` lists for `cfg`'s bot: the one the agent `named`, else where the
/// agent itself would take it from (`codync_agent::skill_files`). Blocking: it looks at the disk.
fn skill_file(cfg: &BotConfig, agent: &str, named: Option<&Path>, name: &str) -> Option<PathBuf> {
    if codex_compact(agent, name) {
        return None;
    }
    if let Some(named) = named {
        return named.is_file().then(|| named.to_path_buf());
    }
    let home = dirs::home_dir()?;
    skill_files::find(agent, Path::new(&cfg.cwd), &home, name)
}

/// What [`remark_saved`] changed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Remarked {
    /// The chats whose list changed: a thread's own bot for a thread's list, each once.
    pub bots: BTreeSet<String>,
    /// Commands marked as skills now: a list saved unmarked, the bug this mends.
    pub marked: usize,
    /// Commands no longer skills: their file went since.
    pub unmarked: usize,
    /// The plugins' `<plugin>:<name>` the saved lists hold, each once per agent, by what they are.
    pub plugin: PluginNames,
}

/// How many `<plugin>:<name>` commands are which [`PluginEntry`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PluginNames {
    pub skills: usize,
    pub commands: usize,
    /// Neither where the plugin is installed: a plugin layout Codync doesn't know, so its skills stay plain text.
    pub unknown: usize,
}

impl PluginNames {
    fn count(&mut self, entry: Option<&PluginEntry>) {
        match entry {
            Some(PluginEntry::Skill(_)) => self.skills += 1,
            Some(PluginEntry::Command) => self.commands += 1,
            Some(PluginEntry::Unknown) => self.unknown += 1,
            None => {}
        }
    }
}

/// Marks again which saved commands are skills Codync finds the file of, for the agent each list came from: a list
/// keeps its marks from when it arrived, so one saved before a host knew to mark skills (or before a skill's file
/// came or went) would otherwise wait for the bot's agent to start again. A list the bot's agent replaced meanwhile
/// is left as it is. Blocking: it looks at the disk; run once as the host starts.
pub fn remark_saved(store: &Store) -> Remarked {
    dirs::home_dir().map(|home| remark_saved_in(store, &home)).unwrap_or_default()
}

/// [`remark_saved`] with the user's `home`.
fn remark_saved_in(store: &Store, home: &Path) -> Remarked {
    let mut remarked = Remarked::default();
    // Lists repeat the same names: each looked up once per agent and folder, a plugin's once per agent.
    let mut found: HashMap<(String, String, String), bool> = HashMap::new();
    let mut plugins: HashMap<(String, String), bool> = HashMap::new();
    for saved_key in store.kv_prefix(KEY_PREFIX) {
        let Some(id) = saved_key.strip_prefix(KEY_PREFIX) else { continue };
        let Some(text) = store.kv_get(&saved_key) else { continue };
        let (Ok(mut saved), Ok(Some(bot))) = (serde_json::from_str::<Listed>(&text), store.bot(id)) else {
            continue;
        };
        if bot.deleted {
            continue;
        }
        let (mut marked, mut unmarked) = (0, 0);
        for c in &mut saved.commands {
            let skill = if codex_compact(&saved.agent, &c.name) {
                false
            } else if let Some(file) = saved.files.get(&c.name) {
                file.is_file()
            } else if c.name.contains(':') {
                *plugins.entry((saved.agent.clone(), c.name.clone())).or_insert_with(|| {
                    let entry = skill_files::plugin_entry(&saved.agent, home, &c.name);
                    remarked.plugin.count(entry.as_ref());
                    matches!(entry, Some(PluginEntry::Skill(_)))
                })
            } else {
                let at = (saved.agent.clone(), bot.config.cwd.clone(), c.name.clone());
                *found.entry(at).or_insert_with(|| {
                    skill_files::find(&saved.agent, Path::new(&bot.config.cwd), home, &c.name).is_some()
                })
            };
            marked += usize::from(skill && !c.skill);
            unmarked += usize::from(!skill && c.skill);
            c.skill = skill;
        }
        if marked + unmarked == 0 {
            continue;
        }
        let new = serde_json::to_string(&saved).expect("a command list is plain data and always serializes");
        match store.kv_replace(&saved_key, &text, &new) {
            Ok(true) => {
                remarked.bots.insert(bot.config.thread_of.unwrap_or_else(|| id.to_owned()));
                remarked.marked += marked;
                remarked.unmarked += unmarked;
            }
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(bot = %id, error = format!("{error:#}"), "couldn't mark the agent's skills again");
            }
        }
    }
    remarked
}

/// The agent's skills a message names as `/<name>` words ([`listed_skills`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct NamedSkills {
    /// By name with their `SKILL.md`: the ones a message may name later in its text (`market::expand_command`).
    pub found: Vec<(String, PathBuf)>,
    /// Listed as skills, but their `SKILL.md` is gone by now: they go as plain text.
    pub gone: Vec<String>,
}

/// The agent's skills `text` names as `/<name>` words, among those `cfg`'s bot lists for the agent it runs on now (a
/// fallback's while it answers). Only a named skill's file is looked up, so a message without one touches no disk.
pub fn listed_skills(hub: &Hub, cfg: &BotConfig, text: &str) -> NamedSkills {
    let named: HashSet<&str> = crate::market::slash_words(text).collect();
    if named.is_empty() {
        return NamedSkills::default();
    }
    let agent = hub.running_agent(cfg);
    let mut skills = NamedSkills::default();
    let Some(saved) = saved_for(&hub.store, &cfg.id, &agent) else { return skills };
    let enabled = crate::chat::context::enabled_skills(&hub.store, cfg);
    for command in offered(saved.commands, &enabled).into_iter().filter(|c| c.skill && named.contains(c.name.as_str()))
    {
        match skill_file(cfg, &agent, saved.files.get(&command.name).map(PathBuf::as_path), &command.name) {
            Some(file) => skills.found.push((command.name, file)),
            None => skills.gone.push(command.name),
        }
    }
    skills
}

/// Whether `text` opens with `/<name>` of a skill the bot's agent has on disk but left out of the list it sent: it
/// goes as plain text. `false` before the agent sent a list. Blocking: it looks at the disk.
pub fn opens_with_unlisted_skill(hub: &Hub, cfg: &BotConfig, text: &str) -> bool {
    let Some((name, _)) = crate::market::slash_command(text) else { return false };
    if BUILT_IN.contains(&name) || crate::chat::context::enabled_skills(&hub.store, cfg).iter().any(|s| s == name) {
        return false;
    }
    let agent = hub.running_agent(cfg);
    let Some(saved) = saved_for(&hub.store, &cfg.id, &agent) else { return false };
    !saved.commands.iter().any(|c| c.name == name) && skill_file(cfg, &agent, None, name).is_some()
}

impl Actor {
    /// Keeps the commands the running agent just listed, and tells the apps when they changed.
    pub(super) fn note_commands(&self, commands: &[Command]) {
        let agent = &self.cfg.backend;
        let files: BTreeMap<String, PathBuf> =
            commands.iter().filter_map(|c| Some((c.name.clone(), c.skill_file.clone()?))).collect();
        let commands =
            parse(commands, |name| skill_file(&self.cfg, agent, files.get(name).map(PathBuf::as_path), name).is_some());
        let listed = Listed { agent: agent.clone(), commands, files };
        let text = serde_json::to_string(&listed).expect("a command list is plain data and always serializes");
        let key = key(&self.cfg.id);
        if self.hub.store.kv_get(&key).as_deref() == Some(text.as_str()) {
            return;
        }
        if let Err(error) = self.hub.store.kv_set(&key, &text) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the agent's commands");
            return;
        }
        self.hub.emit_bot(&self.cfg.id);
    }

    /// `text` starts with a command the running agent lists: the message goes to it as typed.
    pub(super) fn is_agent_command(&self, text: &str) -> bool {
        let Some((name, _)) = crate::market::slash_command(text) else { return false };
        let skills = crate::chat::context::enabled_skills(&self.hub.store, &self.cfg);
        listed(&self.hub.store, &self.cfg.id, &self.cfg.backend, &skills).iter().any(|c| c.name == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_list_keeps_each_typable_name_once_with_its_description_and_hint() {
        let update = json!({"sessionUpdate": "available_commands_update", "availableCommands": [
            {"name": "review", "description": " Review the changes ", "input": {"hint": "what to look at"}},
            {"name": "/compact", "description": "Summarize the conversation"},
            {"name": "review", "description": "again"},
            {"name": "two words"},
            {"description": "no name"},
        ]});
        let codync_agent::events::Event::Commands(commands) = codync_agent::events::Event::parse(&update) else {
            panic!("a command list")
        };
        assert_eq!(
            parse(&commands, |name| name == "review"),
            vec![
                AgentCommand {
                    name: "review".into(),
                    description: "Review the changes".into(),
                    hint: Some("what to look at".into()),
                    skill: true,
                    source: CommandSource::Skill,
                },
                AgentCommand {
                    name: "compact".into(),
                    description: "Summarize the conversation".into(),
                    hint: None,
                    skill: false,
                    source: CommandSource::Command,
                },
            ]
        );
    }

    #[test]
    fn the_list_follows_the_agent_and_leaves_codyncs_own_names_out() {
        let path = std::env::temp_dir().join(format!("codync-agent-commands-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path).expect("temp store");
        let skills = ["release".to_owned()];
        let commands = ["review", "fast", "release", "servers"].map(|name| AgentCommand {
            name: name.into(),
            description: String::new(),
            hint: None,
            skill: false,
            source: CommandSource::Command,
        });
        let saved = Listed { agent: "claude".into(), commands: commands.to_vec(), files: BTreeMap::new() };
        store.kv_set(&key("b"), &serde_json::to_string(&saved).unwrap()).unwrap();
        let names = |agent| listed(&store, "b", agent, &skills).into_iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(names("claude"), ["review"]);
        assert!(names("codex").is_empty(), "another agent's list isn't this one's");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn compaction_ignores_agent_skills_and_other_agents_lists() {
        let hub = crate::chat::calls::context::tests::hub();
        let listed = json!({"agent": "opencode", "commands": [
            {"name": "compact", "skill": true}, {"name": "compress"},
        ]});
        hub.store.kv_set(&key("thread"), &listed.to_string()).unwrap();
        assert_eq!(compaction_command(&hub.store, "thread", "opencode").as_deref(), Some("/compress"));
        assert_eq!(compaction_command(&hub.store, "thread", "gemini"), None);
        assert_eq!(compaction_command(&hub.store, "thread", "kilo").as_deref(), Some("/compact"));
        assert_eq!(compaction_command(&hub.store, "parent", "opencode"), None);
    }

    #[test]
    fn a_skill_collision_is_counted_only_if_it_would_leave_no_compaction_command() {
        use crate::chat::calls::context::tests::{bot, hub};

        let hub = hub();
        let mut parent = bot("parent", "Parent", "/tmp");
        parent.skills = vec!["compress".into(), "compact".into()];
        hub.store.save_bot(&parent).unwrap();
        let mut thread = bot("thread", "Thread", "/tmp");
        thread.backend = "opencode".into();
        thread.thread_of = Some(parent.id);
        let save = |names: &[&str]| {
            let commands: Vec<_> = names.iter().map(|name| json!({"name": name})).collect();
            let listed = json!({"agent": "opencode", "commands": commands});
            hub.store.kv_set(&key("thread"), &listed.to_string()).unwrap();
        };
        save(&["compress"]);
        assert!(compaction_command_shadowed(&hub.store, &thread, "/compress"));
        save(&["compress", "summarize"]);
        assert!(!compaction_command_shadowed(&hub.store, &thread, "/compress"));
        thread.backend = "kilo".into();
        assert!(!compaction_command_shadowed(&hub.store, &thread, "/compact"), "Kilo has its unlisted fallback");
    }

    #[test]
    fn a_fallback_agents_skill_later_in_the_text_is_read_from_its_file() {
        let hub = crate::chat::calls::context::tests::hub();
        let project = std::env::temp_dir().join(format!("codync-agent-skills-{}", uuid::Uuid::new_v4()));
        let file = project.join(".agents/skills").join("tidy").join("SKILL.md");
        std::fs::create_dir_all(file.parent().expect("a skill's folder")).unwrap();
        std::fs::write(&file, "---\nname: tidy\n---\n").unwrap();
        let cfg = crate::chat::calls::context::tests::bot("b", "Ann", &project.to_string_lossy());
        hub.store.save_bot(&cfg).unwrap();
        let tidy = AgentCommand {
            name: "tidy".into(),
            description: String::new(),
            hint: None,
            skill: true,
            source: CommandSource::Skill,
        };
        let saved = Listed { agent: "codex".into(), commands: vec![tidy], files: BTreeMap::new() };
        hub.store.kv_set(&key("b"), &serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(
            listed_skills(&hub, &cfg, "fix /tidy now"),
            NamedSkills::default(),
            "on its own agent, codex's list isn't its"
        );
        let step = crate::hub::AgentStep { agent: "codex".into(), ..crate::hub::AgentStep::new(&cfg, 1, None) };
        hub.set_runtime("b", |rt| rt.agent_step = Some(step));
        assert_eq!(listed_skills(&hub, &cfg, "fix /tidy now").found, [("tidy".to_owned(), file.clone())]);
        assert_eq!(listed_skills(&hub, &cfg, "fix it now"), NamedSkills::default(), "a message naming none");
        let e = hub
            .add_entry(
                &crate::store::Lane::main("b"),
                crate::store::EntryKind::User,
                1,
                &json!({"text": "fix /tidy now"}),
            )
            .unwrap();
        let prompt = crate::chat::prompt::of_entry(&hub, &cfg, &e);
        let read = format!("The user picked the \"tidy\" skill for this message. Read {} first", file.display());
        assert!(prompt.contains(&read), "{prompt}");
        std::fs::remove_file(&file).unwrap();
        let gone = listed_skills(&hub, &cfg, "fix /tidy now");
        assert_eq!((gone.found.len(), gone.gone), (0, vec!["tidy".to_owned()]), "its file deleted since");
        let _ = std::fs::remove_dir_all(&project);
    }

    /// Codex on a login profile keeps its skills in that profile's folder, which only Codex names.
    #[test]
    fn a_skill_the_agent_names_the_file_of_is_read_from_there() {
        let hub = crate::chat::calls::context::tests::hub();
        let root = std::env::temp_dir().join(format!("codync-agent-named-{}", uuid::Uuid::new_v4()));
        let file = root.join("profile/skills/notes/SKILL.md");
        std::fs::create_dir_all(file.parent().expect("a skill's folder")).unwrap();
        std::fs::write(&file, "---\nname: notes\n---\n").unwrap();
        let cfg = crate::chat::calls::context::tests::bot("b", "Ann", &root.to_string_lossy());
        let cfg = BotConfig { backend: "codex".into(), ..cfg };
        hub.store.save_bot(&cfg).unwrap();
        let list = json!({"agent": "codex", "commands": [{"name": "notes"}], "files": {"notes": file}});
        hub.store.kv_set(&key("b"), &list.to_string()).unwrap();
        assert_eq!(remark_saved(&hub.store).marked, 1, "found where the agent said");
        assert_eq!(listed_skills(&hub, &cfg, "see /notes first").found, [("notes".to_owned(), file.clone())]);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(listed_skills(&hub, &cfg, "see /notes first").gone, ["notes"]);
        assert_eq!(remark_saved(&hub.store).unmarked, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_owners_skill_takes_precedence_over_a_codex_profile_skill_in_its_thread() {
        let hub = crate::chat::calls::context::tests::hub();
        let file = std::env::temp_dir().join(format!("codync-skill-{}.md", uuid::Uuid::new_v4()));
        std::fs::write(&file, "# Notes").unwrap();
        let mut owner = crate::chat::calls::context::tests::bot("b", "Owner", "/tmp");
        owner.skills = vec!["notes".into()];
        hub.store.save_bot(&owner).unwrap();
        let mut thread = crate::chat::calls::context::tests::bot("thread", "Thread", "/tmp");
        thread.thread_of = Some(owner.id.clone());
        thread.backend = "codex".into();
        let list = json!({"agent": "codex", "commands": [{"name": "notes", "skill": true}], "files": {"notes": file}});
        hub.store.kv_set(&key(&thread.id), &list.to_string()).unwrap();
        assert_eq!(listed_skills(&hub, &thread, "use /notes"), NamedSkills::default(), "the owner's skill wins");

        owner.skills.clear();
        hub.store.save_bot(&owner).unwrap();
        assert_eq!(listed_skills(&hub, &thread, "use /notes").found, [("notes".to_owned(), file.clone())]);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_message_that_opens_with_a_skill_the_agent_left_out_is_told_apart() {
        let hub = crate::chat::calls::context::tests::hub();
        let project = std::env::temp_dir().join(format!("codync-unlisted-{}", uuid::Uuid::new_v4()));
        let skill = project.join(".agents/skills/tidy");
        std::fs::create_dir_all(&skill).unwrap();
        std::fs::write(skill.join("SKILL.md"), "---\nname: tidy\n---\n").unwrap();
        let cfg = crate::chat::calls::context::tests::bot("b", "Ann", &project.to_string_lossy());
        let cfg = BotConfig { backend: "codex".into(), ..cfg };
        hub.store.save_bot(&cfg).unwrap();
        let list = |names: &[&str]| {
            let commands: Vec<_> = names.iter().map(|n| json!({"name": n})).collect();
            hub.store.kv_set(&key("b"), &json!({"agent": "codex", "commands": commands}).to_string()).unwrap();
        };
        assert!(!opens_with_unlisted_skill(&hub, &cfg, "/tidy now"), "the agent sent no list yet");
        list(&["compact"]);
        assert!(opens_with_unlisted_skill(&hub, &cfg, "/tidy now"));
        for text in ["fix /tidy", "/gone", "/compact", "hello"] {
            assert!(!opens_with_unlisted_skill(&hub, &cfg, text), "{text}");
        }
        list(&["compact", "tidy"]);
        assert!(!opens_with_unlisted_skill(&hub, &cfg, "/tidy now"));
        let _ = std::fs::remove_dir_all(&project);
    }

    #[test]
    fn a_list_saved_before_skills_were_marked_is_marked_as_the_host_starts() {
        let hub = crate::chat::calls::context::tests::hub();
        let project = std::env::temp_dir().join(format!("codync-agent-remark-{}", uuid::Uuid::new_v4()));
        let file = project.join(".agents/skills/tidy/SKILL.md");
        std::fs::create_dir_all(file.parent().expect("a skill's folder")).unwrap();
        std::fs::write(&file, "---\nname: tidy\n---\n").unwrap();
        let compact = project.join(".agents/skills/compact");
        std::fs::create_dir_all(&compact).unwrap();
        std::fs::write(compact.join("SKILL.md"), "---\nname: compact\n---\n").unwrap();
        let cfg = crate::chat::calls::context::tests::bot("b", "Ann", &project.to_string_lossy());
        hub.store.save_bot(&cfg).unwrap();
        // As an older host saved it: no `skill` field at all.
        let old = json!({"agent": "codex", "commands": [{"name": "tidy"}, {"name": "compact"}]});
        hub.store.kv_set(&key("b"), &old.to_string()).unwrap();
        let skills = |store: &Store| {
            let saved: Listed = serde_json::from_str(&store.kv_get(&key("b")).unwrap()).unwrap();
            saved.commands.into_iter().filter(|c| c.skill).map(|c| c.name).collect::<Vec<_>>()
        };
        assert_eq!(skills(&hub.store), Vec::<String>::new());
        let remarked = |marked, unmarked| Remarked {
            bots: BTreeSet::from(["b".to_owned()]),
            marked,
            unmarked,
            ..Remarked::default()
        };
        assert_eq!(remark_saved(&hub.store), remarked(1, 0));
        assert_eq!(skills(&hub.store), ["tidy"], "marked for the agent that listed it");
        assert_eq!(compaction_command(&hub.store, "b", "codex").as_deref(), Some("/compact"));
        assert_eq!(remark_saved(&hub.store), Remarked::default(), "nothing to change the second time");
        std::fs::remove_file(&file).unwrap();
        assert_eq!(remark_saved(&hub.store), remarked(0, 1));
        assert_eq!(skills(&hub.store), Vec::<String>::new(), "its file deleted since");
        let _ = std::fs::remove_dir_all(&project);
    }

    #[test]
    fn a_plugins_skill_in_a_saved_list_is_marked_and_each_plugin_name_counted_once() {
        let hub = crate::chat::calls::context::tests::hub();
        let root = std::env::temp_dir().join(format!("codync-agent-plugins-{}", uuid::Uuid::new_v4()));
        let (home, project) = (root.join("home"), root.join("project"));
        let plugin = home.join(".codex/plugins/cache/market/tools/1.0.0");
        std::fs::create_dir_all(plugin.join("skills/lint")).unwrap();
        std::fs::write(plugin.join("skills/lint/SKILL.md"), "# Lint").unwrap();
        std::fs::create_dir_all(plugin.join("commands")).unwrap();
        std::fs::write(plugin.join("commands/deploy.md"), "# Deploy").unwrap();
        std::fs::create_dir_all(&project).unwrap();
        let list = json!({"agent": "codex", "commands": [
            {"name": "tools:lint"}, {"name": "tools:deploy"}, {"name": "tools:missing"}, {"name": "compact"},
        ]});
        for id in ["b", "c"] {
            hub.store.save_bot(&crate::chat::calls::context::tests::bot(id, id, &project.to_string_lossy())).unwrap();
            hub.store.kv_set(&key(id), &list.to_string()).unwrap();
        }
        let remarked = remark_saved_in(&hub.store, &home);
        assert_eq!(remarked.plugin, PluginNames { skills: 1, commands: 1, unknown: 1 }, "once per agent and name");
        assert_eq!((remarked.marked, remarked.bots.len()), (2, 2));
        let saved: Listed = serde_json::from_str(&hub.store.kv_get(&key("c")).unwrap()).unwrap();
        let skills: Vec<_> = saved.commands.into_iter().filter(|c| c.skill).map(|c| c.name).collect();
        assert_eq!(skills, ["tools:lint"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn each_command_is_served_with_where_it_comes_from_even_from_a_list_saved_without_it() {
        let path = std::env::temp_dir().join(format!("codync-agent-sources-{}.db", uuid::Uuid::new_v4()));
        let store = Store::open(&path).expect("temp store");
        let cfg: BotConfig =
            serde_json::from_value(json!({"id": "b", "name": "Bot", "backend": "claude", "cwd": "/tmp"}))
                .expect("valid bot");
        // As an older host saved it: no `source`.
        let old = json!({"agent": "claude", "commands": [
            {"name": "compact"}, {"name": "gstack", "skill": true}, {"name": "vercel:deploy"},
            {"name": "figma:figma-use", "skill": true}, {"name": "mcp:github:issue_to_fix_workflow"}, {"name": "fast"},
        ]});
        store.kv_set(&key("b"), &old.to_string()).unwrap();
        let sources: Vec<_> =
            listed(&store, &cfg.id, "claude", &cfg.skills).into_iter().map(|c| (c.name, c.source)).collect();
        assert_eq!(
            sources,
            [
                ("compact".to_owned(), CommandSource::Command),
                ("gstack".to_owned(), CommandSource::Skill),
                ("vercel:deploy".to_owned(), CommandSource::Plugin),
                ("figma:figma-use".to_owned(), CommandSource::Plugin),
                ("mcp:github:issue_to_fix_workflow".to_owned(), CommandSource::Mcp),
            ],
            "and the agent's own `fast` stays off the list"
        );
        let _ = std::fs::remove_file(&path);
    }
}
