//! What a user message asks the agent: its id, the note on the message it replies to, its text with a
//! `/skill …` command expanded, then the paths of the files attached to it.

use crate::chat::{replies, uploads};
use crate::hub::Hub;
use crate::store::{BotConfig, Entry, Store};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// `skills`: what the asked bot's message may ask for (`market::Askable`). `root`: the chat's uploads (`uploads::root`; a group's
/// own in a group). `data`: the message as saved in the chat (its text, who wrote it, its `{id, name}` attachments).
pub fn of_message(store: &Store, skills: crate::market::Askable<'_>, root: &Path, data: &Value) -> String {
    let text = data["text"].as_str().unwrap_or_default();
    let attachments = data["attachments"].as_array().map_or(&[][..], Vec::as_slice);
    let asked = crate::market::expand_command(store, skills, text, crate::market::Words::of(data));
    let asked = asked.as_deref().unwrap_or(text);
    let paths: Vec<PathBuf> = attachments.iter().filter_map(|meta| uploads::path_of(root, meta)).collect();
    if paths.is_empty() { asked.to_owned() } else { format!("{asked}{}", uploads::prompt_suffix(&paths)) }
}

/// What a user message `e` in `bot`'s own chat asks the agent, led by its id, which `send_message`'s `reply_to` quotes.
/// An agent's own `/command` goes without the id: it only runs while it starts the prompt. So does what the host
/// wrote (a task's brief): the user never sees it, so there is nothing to quote. An agent on its own
/// (`BotConfig::plain`) has no `send_message`: it hears the words alone.
pub fn of_entry(hub: &Hub, bot: &BotConfig, e: &Entry) -> String {
    let data = &e.data;
    // The agent's own skills count later in the user's message too: it reads their files first.
    let agent_skills = crate::agent::bot::agent_skills(hub, bot, data["text"].as_str().unwrap_or_default());
    let skills = crate::market::Askable { enabled: &bot.skills, agent: &agent_skills.found };
    let asked = of_message(&hub.store, skills, &uploads::root(bot), data);
    // An outside app's message (`work::external`) says whose it is, on a thread without a bot too.
    let asked = crate::chat::work::external::framed(data, &asked).unwrap_or(asked);
    // Who wrote it, when several people share the computer; a `/command` must still start the prompt.
    let sender = (!asked.starts_with('/')).then(|| crate::chat::senders::element(data)).flatten();
    if bot.plain {
        return [sender, Some(asked)].into_iter().flatten().collect::<Vec<_>>().join("\n");
    }
    // What a bot's chat passed on to its task's thread (`tell_thread`) says so to the thread, and so does its question
    // (`tell_thread`'s `reply`), which the thread's next message answers.
    let kind = if bot.plan { crate::chat::work::Kind::Plan } else { crate::chat::work::Kind::Work };
    let asked = match crate::chat::work::Passed::of(data) {
        Some(crate::chat::work::Passed::Asked) => crate::chat::work::asked(&asked, kind),
        Some(crate::chat::work::Passed::Told) => crate::chat::work::relayed(&asked, kind),
        None => asked,
    };
    let id = (!asked.starts_with('/') && data["from"] != "host").then(|| format!("[Codync: message {}]", e.id));
    let note = replies::note(hub, &bot.id, &data["replyTo"]);
    [sender, id, note, Some(asked)].into_iter().flatten().collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::chat::work::Kind;
    use crate::store::{EntryKind, Lane};
    use serde_json::json;

    /// Issue #402: the turn carries the user message's id, so the bot can quote it with `reply_to`.
    #[test]
    fn a_user_message_reaches_the_agent_with_its_id() {
        let hub = hub();
        let bot = bot("b", "Ann", "/tmp");
        hub.store.save_bot(&bot).unwrap();
        let chat = Lane::main("b");
        let earlier = hub.add_entry(&chat, EntryKind::Agent, 1, &json!({"text": "Plan ready", "final": true})).unwrap();
        let plain = hub.add_entry(&chat, EntryKind::User, 2, &json!({"text": "ship it"})).unwrap();
        assert_eq!(of_entry(&hub, &bot, &plain), format!("[Codync: message {}]\nship it", plain.id));
        let quote = replies::quote(&hub.store, "b", &earlier.id, None).unwrap();
        let reply = hub.add_entry(&chat, EntryKind::User, 3, &json!({"text": "why?", "replyTo": quote})).unwrap();
        assert_eq!(
            of_entry(&hub, &bot, &reply),
            format!("[Codync: message {}]\n[Codync: this replies to your message: \"Plan ready\"]\nwhy?", reply.id)
        );
        // The agent's own commands still lead the prompt.
        let command = hub.add_entry(&chat, EntryKind::User, 4, &json!({"text": "/compact keep notes"})).unwrap();
        assert_eq!(of_entry(&hub, &bot, &command), "/compact keep notes");
        let brief = hub.add_entry(&chat, EntryKind::User, 5, &json!({"text": "[Task] x", "from": "host"})).unwrap();
        assert_eq!(of_entry(&hub, &bot, &brief), "[Task] x", "a task's brief isn't a message to quote");
    }

    #[test]
    fn a_message_names_its_sender_first_but_never_before_a_command() {
        let hub = hub();
        let bot = bot("b", "Ann", "/tmp");
        hub.store.save_bot(&bot).unwrap();
        let chat = Lane::main("b");
        let sender = json!({"login": "alice", "name": "Alice"});
        let data = json!({"text": "ship it", "sender": sender});
        let element = crate::chat::senders::element(&data).unwrap();
        let sent = hub.add_entry(&chat, EntryKind::User, 1, &data).unwrap();
        let asked = of_entry(&hub, &bot, &sent);
        assert!(asked.starts_with(&format!("{element}\n")), "{asked}");
        assert!(asked.contains(&sent.id) && asked.ends_with("\nship it"), "{asked}");
        let plain = BotConfig { plain: true, ..bot.clone() };
        assert_eq!(of_entry(&hub, &plain, &sent), format!("{element}\nship it"));
        let command = hub.add_entry(&chat, EntryKind::User, 2, &json!({"text": "/compact", "sender": sender})).unwrap();
        assert_eq!(of_entry(&hub, &bot, &command), "/compact");
    }

    #[test]
    fn what_a_chat_passes_on_to_a_thread_says_so() {
        let hub = hub();
        let bot = bot("thread-1", "Ann", "/tmp");
        hub.store.save_bot(&bot).unwrap();
        let data = json!({"text": "Also the API page.", "from": "host", "relay": true});
        let relayed = hub.add_entry(&Lane::main("thread-1"), EntryKind::User, 1, &data).unwrap();
        assert_eq!(of_entry(&hub, &bot, &relayed), crate::chat::work::relayed("Also the API page.", Kind::Work));
        let data = json!({"text": "How far?", "from": "host", "relay": true, "ask": true});
        let asked = hub.add_entry(&Lane::main("thread-1"), EntryKind::User, 2, &data).unwrap();
        assert_eq!(of_entry(&hub, &bot, &asked), crate::chat::work::asked("How far?", Kind::Work));
        // A plan thread is told it plans on, not that it reports.
        let plan = BotConfig { plan: true, ..bot.clone() };
        let told = of_entry(&hub, &plan, &relayed);
        assert!(told.contains("go on planning") && !told.contains("report"), "{told}");
        let asked = of_entry(&hub, &plan, &asked);
        assert_eq!(asked, crate::chat::work::asked("How far?", Kind::Plan));
        assert!(asked.contains("goes back to that chat") && !asked.contains("report"), "{asked}");
    }
}
