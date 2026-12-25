//! What a message asks for by `/<id>`: the skills its words name (Codync's the bot has on, and the agent's own the
//! host found the file of), and the "read this skill first" lines the agent gets for them.

use crate::prompt::{Element, NoteKind};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// `/name rest` → `name` and the rest; the rest is `None` while the name is still being typed.
pub fn slash_command(text: &str) -> Option<(&str, Option<&str>)> {
    let body = text.strip_prefix('/')?;
    Some(match body.split_once(char::is_whitespace) {
        Some((name, rest)) => (name, Some(rest)),
        None => (body, None),
    })
}

/// The `/<id>` words of a message: each starts the text or follows whitespace, and runs to the next
/// whitespace. The composer shows the ones naming a skill as chips anywhere in the text.
pub(crate) fn slash_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(char::is_whitespace).filter_map(|word| word.strip_prefix('/')).filter(|id| !id.is_empty())
}

/// Whose a message's words are, which decides which of its `/<id>` words ask for a skill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Words {
    /// The user's own (typed or pasted into their box, where the desktop draws a skill word as a chip): one anywhere.
    User,
    /// The host's (a task's brief) or an outside app's (`work::external`): only a `/<id>` starting it.
    Written,
}

impl Words {
    /// The words of a saved user message's `data`.
    pub fn of(data: &Value) -> Self {
        if data["from"] == "host" || data.get("mcp").is_some() { Self::Written } else { Self::User }
    }
}

/// The skills a message to a bot may ask for by `/<id>`: Codync's skills it has on (`enabled`), and in a bot's own
/// chat the agent's own skills Codync found the file of (`agent`, by name: `agent::bot::commands::listed_skills`),
/// which count only later in the text (one starting it is the agent's own command, which runs as typed).
#[derive(Clone, Copy, Debug)]
pub struct Askable<'a> {
    pub enabled: &'a [String],
    pub agent: &'a [(String, PathBuf)],
}

impl<'a> Askable<'a> {
    /// Only Codync's skills (a group, or a message the agent's skills don't apply to).
    pub fn codync(enabled: &'a [String]) -> Self {
        Self { enabled, agent: &[] }
    }

    fn agent_file(&self, id: &str) -> Option<&'a Path> {
        self.agent.iter().find(|(name, _)| name == id).map(|(_, file)| file.as_path())
    }
}

/// A skill a message asked for, by the id written: one of Codync's, or the agent's own with its `SKILL.md`.
enum Asked<'t, 'a> {
    Codync(&'t str),
    Agent { id: &'t str, file: &'a Path },
}

impl Asked<'_, '_> {
    fn id(&self) -> &str {
        match self {
            Self::Codync(id) | Self::Agent { id, .. } => id,
        }
    }
}

/// The skills a message names as `/<id>` words, each once, in the order written. None when it starts with a `/name`
/// that isn't one of Codync's (one of the agent's own commands, a path): that message goes as typed.
fn asked_ids<'t, 'a>(skills: Askable<'a>, text: &'t str, words: Words) -> Vec<Asked<'t, 'a>> {
    let leading = slash_command(text).map(|(id, _)| id);
    if leading.is_some_and(|id| !skills.enabled.iter().any(|e| e == id)) {
        return Vec::new();
    }
    let mut ids: Vec<Asked<'t, 'a>> = Vec::new();
    for id in slash_words(text) {
        let starts = Some(id) == leading;
        if !(starts || words == Words::User) || ids.iter().any(|a| a.id() == id) {
            continue;
        }
        if skills.enabled.iter().any(|e| e == id) {
            ids.push(Asked::Codync(id));
        } else if let Some(file) = skills.agent_file(id).filter(|_| !starts) {
            ids.push(Asked::Agent { id, file });
        }
    }
    ids
}

/// Where a message asked for a skill: a `/<id>` starting it, or only later in the text (a composer chip).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillPlace {
    Start,
    Text,
}

/// What a message asked for, for analytics: where the first skill stands, how many of Codync's and of the agent's own,
/// and how many of the agent's own it named whose `SKILL.md` was gone (they went as plain text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillsAsked {
    pub place: SkillPlace,
    pub skills: usize,
    pub agent_skills: usize,
    pub agent_skills_missing: usize,
}

/// What `text` asks for among `skills`, for analytics, counting the agent's skills in `gone` (listed as skills, their
/// files gone) it would have asked for; `None` when it asks for none.
pub fn asked_skills(skills: Askable<'_>, gone: &[String], text: &str, words: Words) -> Option<SkillsAsked> {
    let agent_count = |ids: &[Asked<'_, '_>]| ids.iter().filter(|a| matches!(a, Asked::Agent { .. })).count();
    let ids = asked_ids(skills, text, words);
    let gone: Vec<(String, PathBuf)> = gone.iter().map(|name| (name.clone(), PathBuf::new())).collect();
    let agent_skills_missing = agent_count(&asked_ids(Askable { agent: &gone, ..skills }, text, words));
    if ids.is_empty() && agent_skills_missing == 0 {
        return None;
    }
    let starts =
        matches!(ids.first(), Some(Asked::Codync(id)) if slash_command(text).is_some_and(|(lead, _)| lead == *id));
    let agent_skills = agent_count(&ids);
    Some(SkillsAsked {
        place: if starts { SkillPlace::Start } else { SkillPlace::Text },
        skills: ids.len() - agent_skills,
        agent_skills,
        agent_skills_missing,
    })
}

/// A message naming `/<skill id>`s of `skills`, at its start or later in the text, asks for those skills: the agent
/// gets told to read each first (a `<codync_note kind="skill">` each). One that starts the message is taken off it
/// (the rest is the task); one later in the text stays where it was written. A message that starts with another
/// `/name` (the agent's own command) asks for none, and so does a later one the user didn't write (`Words`). `None`
/// sends the message as written.
pub fn expand_command<'t>(
    store: &crate::store::Store,
    skills: Askable<'_>,
    text: &'t str,
    words: Words,
) -> Option<Expanded<'t>> {
    let ids = asked_ids(skills, text, words);
    if ids.is_empty() {
        return None;
    }
    let installed = super::skills(store);
    let picked: Vec<(String, PathBuf)> = ids
        .iter()
        .filter_map(|asked| match asked {
            Asked::Codync(id) => {
                installed.iter().find(|s| s.id == *id).map(|s| (s.name.clone(), s.dir().join("SKILL.md")))
            }
            Asked::Agent { id, file } => Some(((*id).to_owned(), file.to_path_buf())),
        })
        .collect();
    if picked.is_empty() {
        return None;
    }
    // A skill's name and path are the user's: the sentence goes in whole as outside words.
    let notes = picked
        .iter()
        .map(|(name, file)| {
            // interface-text-ok: the agent reads it
            NoteKind::Skill.element().data(&format!(
                "The user picked the \"{name}\" skill for this message. Read {} first and follow it.",
                file.display()
            ))
        })
        .collect();
    let task = match slash_command(text) {
        Some((id, rest)) if matches!(ids.first(), Some(Asked::Codync(first)) if *first == id) => {
            rest.unwrap_or_default()
        }
        _ => text,
    };
    Some(Expanded { notes, task: task.trim() })
}

/// What a message that asks for skills becomes ([`expand_command`]): a note for each skill, then the task.
#[derive(Debug, PartialEq, Eq)]
pub struct Expanded<'t> {
    pub notes: Vec<Element>,
    pub task: &'t str,
}

impl Expanded<'_> {
    /// As the agent reads it with nothing around it: the notes, then the task.
    #[cfg(test)]
    fn render(&self) -> String {
        let notes = self.notes.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        if self.task.is_empty() { notes } else { format!("{notes}\n\n{}", self.task) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::{Skill, save};
    use serde_json::json;

    /// How a skill's note starts, naming `name`.
    fn picked(name: &str) -> String {
        format!("{}\nThe user picked the \"{name}\" skill", NoteKind::Skill.open())
    }

    /// How expanded words end: the last note, then `task`.
    fn then(task: &str) -> String {
        format!("{}\n\n{task}", crate::prompt::Tag::CodyncNote.close())
    }

    #[test]
    fn slash_commands_name_an_enabled_skill() {
        assert_eq!(slash_command("/pd"), Some(("pd", None)));
        assert_eq!(slash_command("/pdf merge\nthese"), Some(("pdf", Some("merge\nthese"))));
        assert_eq!(slash_command("hi /pdf"), None);

        let store = crate::store::Store::open(Path::new(":memory:")).expect("memory store");
        let pdf: Skill =
            serde_json::from_value(json!({"id": "pdf", "name": "PDF", "source": "custom"})).expect("skill");
        save(&store, "skills", std::slice::from_ref(&pdf)).expect("save skills");
        let on = ["pdf".to_owned()];
        let asked = expand_command(&store, Askable::codync(&on), "/pdf  merge these ", Words::User)
            .expect("an enabled skill")
            .render();
        assert!(asked.starts_with(&picked("PDF")), "{asked}");
        assert!(asked.contains(&pdf.dir().join("SKILL.md").display().to_string()));
        assert!(asked.ends_with(&then("merge these")), "{asked}");
        assert!(
            expand_command(&store, Askable::codync(&on), "/pdf", Words::User)
                .expect("no task")
                .render()
                .ends_with(&format!("follow it.\n{}", crate::prompt::Tag::CodyncNote.close()))
        );
        assert_eq!(
            expand_command(&store, Askable::codync(&[]), "/pdf merge", Words::User),
            None,
            "a skill the bot has off"
        );
        assert_eq!(
            expand_command(&store, Askable::codync(&on), "/compact", Words::User),
            None,
            "the agent's own commands pass through"
        );
        assert_eq!(expand_command(&store, Askable::codync(&on), "/pdfx", Words::User), None);
        assert_eq!(
            expand_command(&store, Askable::codync(&on), "see https://x/pdf", Words::User),
            None,
            "a URL's slash"
        );
    }

    #[test]
    fn a_skill_later_in_the_text_asks_for_it_too() {
        let store = crate::store::Store::open(Path::new(":memory:")).expect("memory store");
        let pdf: Skill =
            serde_json::from_value(json!({"id": "pdf", "name": "PDF", "source": "custom"})).expect("skill");
        let xlsx: Skill =
            serde_json::from_value(json!({"id": "xlsx", "name": "Sheets", "source": "custom"})).expect("skill");
        save(&store, "skills", &[pdf, xlsx]).expect("save skills");
        let on = ["pdf".to_owned(), "xlsx".to_owned()];
        let asked = expand_command(&store, Askable::codync(&on), "merge these with /pdf please", Words::User)
            .expect("a skill mid-text")
            .render();
        assert!(asked.starts_with(&picked("PDF")), "{asked}");
        assert!(asked.ends_with(&then("merge these with /pdf please")), "the words stay as written: {asked}");
        let both = expand_command(&store, Askable::codync(&on), "/pdf then\n/xlsx and /pdf again", Words::User)
            .expect("two skills")
            .render();
        assert_eq!(both.matches("The user picked").count(), 2, "each skill once: {both}");
        assert!(both.ends_with(&then("then\n/xlsx and /pdf again")), "{both}");
        assert_eq!(expand_command(&store, Askable::codync(&on), "a/pdf", Words::User), None, "inside a word");
        assert_eq!(
            expand_command(&store, Askable::codync(&on), "/compact keep /pdf notes", Words::User),
            None,
            "the agent's own command goes as typed"
        );
        assert_eq!(asked_skills(Askable::codync(&on), &[], "/review with /pdf", Words::User), None);
        assert_eq!(
            asked_skills(Askable::codync(&on), &[], "/pdf and /xlsx", Words::User),
            Some(SkillsAsked { place: SkillPlace::Start, skills: 2, agent_skills: 0, agent_skills_missing: 0 })
        );
        assert_eq!(
            asked_skills(Askable::codync(&on), &[], "use /xlsx", Words::User),
            Some(SkillsAsked { place: SkillPlace::Text, skills: 1, agent_skills: 0, agent_skills_missing: 0 })
        );
        assert_eq!(asked_skills(Askable::codync(&on), &[], "no skill /compact", Words::User), None);
    }

    #[test]
    fn the_agents_own_skill_later_in_the_text_is_read_from_its_file() {
        let store = crate::store::Store::open(Path::new(":memory:")).expect("memory store");
        let pdf: Skill =
            serde_json::from_value(json!({"id": "pdf", "name": "PDF", "source": "custom"})).expect("skill");
        save(&store, "skills", &[pdf]).expect("save skills");
        let on = ["pdf".to_owned()];
        let agent = [("eli5".to_owned(), PathBuf::from("/home/u/.claude/skills/eli5/SKILL.md"))];
        let skills = Askable { enabled: &on, agent: &agent };
        let asked =
            expand_command(&store, skills, "explain this /eli5 with /pdf", Words::User).expect("both skills").render();
        assert!(
            asked.starts_with(&format!(
                "{} for this message. Read /home/u/.claude/skills/eli5/SKILL.md first",
                picked("eli5")
            )),
            "{asked}"
        );
        assert_eq!(asked.matches("The user picked").count(), 2, "{asked}");
        assert!(asked.ends_with(&then("explain this /eli5 with /pdf")), "the words stay as written: {asked}");
        assert_eq!(
            expand_command(&store, skills, "/eli5 the sky", Words::User),
            None,
            "leading, it's the agent's command"
        );
        assert_eq!(expand_command(&store, skills, "/eli5 and /pdf", Words::User), None, "its command comes first");
        let brief = json!({"from": "host"});
        assert_eq!(expand_command(&store, skills, "see /eli5", Words::of(&brief)), None, "only the user's words");
        assert_eq!(
            asked_skills(skills, &[], "/pdf then /eli5", Words::User),
            Some(SkillsAsked { place: SkillPlace::Start, skills: 1, agent_skills: 1, agent_skills_missing: 0 })
        );
        assert_eq!(
            asked_skills(skills, &[], "try /eli5", Words::User),
            Some(SkillsAsked { place: SkillPlace::Text, skills: 0, agent_skills: 1, agent_skills_missing: 0 })
        );
        let gone = ["tidy".to_owned()];
        assert_eq!(
            asked_skills(skills, &gone, "try /eli5 and /tidy", Words::User),
            Some(SkillsAsked { place: SkillPlace::Text, skills: 0, agent_skills: 1, agent_skills_missing: 1 })
        );
        assert_eq!(
            asked_skills(Askable::codync(&on), &gone, "just /tidy", Words::User),
            Some(SkillsAsked { place: SkillPlace::Text, skills: 0, agent_skills: 0, agent_skills_missing: 1 }),
            "a skill whose file is gone still counts, as missing"
        );
        assert_eq!(asked_skills(Askable::codync(&on), &gone, "/tidy now", Words::User), None, "leading, a command");
        assert_eq!(expand_command(&store, Askable::codync(&on), "try /eli5", Words::User), None, "a group has none");
    }

    #[test]
    fn only_the_users_words_ask_for_a_skill_later_in_the_text() {
        let store = crate::store::Store::open(Path::new(":memory:")).expect("memory store");
        let health: Skill =
            serde_json::from_value(json!({"id": "health", "name": "Health", "source": "custom"})).expect("skill");
        save(&store, "skills", &[health]).expect("save skills");
        let on = ["health".to_owned()];
        let text = "why does GET /health 500?";
        let app = json!({"text": text, "mcp": {"label": "Linear", "client": "c"}, "pasted": [text]});
        assert_eq!(expand_command(&store, Askable::codync(&on), text, Words::of(&app)), None, "an outside app's words");
        let brief = json!({"text": text, "from": "host"});
        assert_eq!(expand_command(&store, Askable::codync(&on), text, Words::of(&brief)), None, "the host's brief");
        assert!(
            expand_command(&store, Askable::codync(&on), "/health check", Words::of(&brief)).is_some(),
            "a leading one still asks"
        );
        // The known limit: a path the user writes into their box that matches a skill id asks for it too.
        assert!(expand_command(&store, Askable::codync(&on), text, Words::User).is_some(), "the user's own words");
    }
}
