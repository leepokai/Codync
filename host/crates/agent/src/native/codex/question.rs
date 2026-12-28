//! Codex's own questions (`item/tool/requestUserInput`) in ACP's terms: each question a one-field form
//! (`elicitation/create`) whose options are Codex's, and the user's pick back as Codex's answer.

use serde_json::{Map, Value, json};

/// Codex's answer to `requestUserInput`'s `params`, each question put to the user with `ask(message, schema)` (a form's
/// `{action, content}` back) in turn. Once one goes unanswered the rest aren't asked: Codex goes on without them, as
/// its tool tells the model to when answers are missing.
pub async fn answers<F: Future<Output = Value>>(params: &Value, mut ask: impl FnMut(Value, Value) -> F) -> Value {
    let mut answers = Map::new();
    for question in params["questions"].as_array().into_iter().flatten() {
        let Some((id, schema)) = form(question) else { break };
        let reply = ask(question["question"].clone(), schema).await;
        let Some(picked) = answer(&reply, id) else { break };
        answers.insert(id.to_owned(), json!({"answers": [picked]}));
    }
    json!({"answers": answers})
}

/// The form that asks `question` (one of the request's `questions`): its id and requested schema, a choice among its
/// options, each answered with its label. `None` for a secret one, whose answer a card would show in the chat, or one
/// with no options to pick.
fn form(question: &Value) -> Option<(&str, Value)> {
    if question["isSecret"] == true {
        return None;
    }
    let id = question["id"].as_str()?;
    let options: Vec<Value> = question["options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|o| Some((o["label"].as_str()?, o["description"].as_str().unwrap_or_default())))
        .map(|(label, about)| json!({"const": label, "title": title(label, about)}))
        .collect();
    if options.is_empty() {
        return None;
    }
    let field = json!({"type": "string", "title": question["header"], "oneOf": options});
    Some((id, json!({"type": "object", "properties": {id: field}, "required": [id]})))
}

/// What a card shows for an option: its label and Codex's description of it, so the user sees the trade-off; the label
/// alone without one, or where both would pass the [`MAX_TITLE`] a card takes.
fn title(label: &str, about: &str) -> String {
    let both = format!("{label}: {about}");
    if about.is_empty() || both.chars().count() > MAX_TITLE { label.to_owned() } else { both }
}

/// The longest option a choice card takes (the host's `decision::options`); a longer one would lose the whole card.
const MAX_TITLE: usize = 200;

/// The option the user picked for question `id`, from the form's `{action, content}`; `None` when they didn't answer.
fn answer<'a>(reply: &'a Value, id: &str) -> Option<&'a str> {
    if reply["action"] != "accept" {
        return None;
    }
    reply["content"][id].as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question() -> Value {
        json!({"id": "db", "header": "Database", "question": "Which database?", "isOther": false, "isSecret": false,
            "options": [{"label": "Postgres", "description": "Server"}, {"label": "SQLite", "description": "File"}]})
    }

    #[test]
    fn a_question_is_a_choice_among_codexs_options() {
        let question = question();
        let (id, schema) = form(&question).expect("a form");
        assert_eq!(id, "db");
        assert_eq!(schema["required"], json!(["db"]));
        assert_eq!(schema["properties"]["db"]["oneOf"][1], json!({"const": "SQLite", "title": "SQLite: File"}));
        let mut bare = question;
        bare["options"][0]["description"] = "".into();
        let (_, schema) = form(&bare).expect("a form");
        assert_eq!(schema["properties"]["db"]["oneOf"][0], json!({"const": "Postgres", "title": "Postgres"}));
        assert_eq!(title("SQLite", &"long ".repeat(50)), "SQLite", "too long for a card");
    }

    #[test]
    fn a_secret_or_an_optionless_question_gets_no_card() {
        let mut secret = question();
        secret["isSecret"] = true.into();
        assert!(form(&secret).is_none(), "a card would show the secret in the chat");
        let mut bare = question();
        bare["options"] = Value::Null;
        assert!(form(&bare).is_none());
    }

    #[tokio::test]
    async fn the_users_picks_go_back_and_an_unanswered_question_ends_the_asking() {
        let mut second = question();
        second["id"] = "orm".into();
        let params = json!({"threadId": "t", "turnId": "u", "itemId": "i", "isBlocking": true,
            "questions": [question(), second]});
        let mut asked = Vec::new();
        let picked = answers(&params, |message, _| {
            asked.push(message);
            async { json!({"action": "accept", "content": {"db": "SQLite", "orm": "Postgres"}}) }
        })
        .await;
        assert_eq!(picked, json!({"answers": {"db": {"answers": ["SQLite"]}, "orm": {"answers": ["Postgres"]}}}));
        assert_eq!(asked.len(), 2, "every question is put to the user, never answered for them");
        let mut asked = 0;
        let stopped = answers(&params, |_, _| {
            asked += 1;
            async { json!({"action": "cancel"}) }
        })
        .await;
        assert_eq!((stopped, asked), (json!({"answers": {}}), 1));
    }

    #[test]
    fn only_an_accepted_form_answers() {
        let accepted = json!({"action": "accept", "content": {"db": "SQLite"}});
        assert_eq!(answer(&accepted, "db"), Some("SQLite"));
        assert_eq!(answer(&json!({"action": "cancel"}), "db"), None);
        assert_eq!(answer(&json!({"action": "decline"}), "db"), None);
    }
}
