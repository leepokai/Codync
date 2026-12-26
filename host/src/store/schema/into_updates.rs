//! Step 24: a task takes new words (`chat::work::update`, docs/features/work.md). In one transaction, once the host
//! before stopped (`Store::take_over`):
//!
//! - what the user (`notes`) and the bot (`relayed`) said about a task later is one list that says who (`later`), the
//!   user's first, as a thread was told them: when each was said, nobody kept;
//! - the question a task and its reports were for says where it was asked (`askedFrom`, `from`), also in the reports a
//!   round is about to read;
//! - a title from before may be the user's own, which nothing kept: it stays theirs (`titleBy`);
//! - a bot's question to its own thread is no longer about finished work alone ([`questions`]).

use super::into_rounds::pairs;
use anyhow::Result;
use rusqlite::{Connection, Transaction, params};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub(super) fn migrate(tx: &Transaction<'_>) -> Result<()> {
    let mut chats = HashMap::new();
    for (key, data) in pairs(tx, "SELECT k, v FROM kv WHERE k GLOB 'work.*'", [])? {
        let Ok(mut tasks) = serde_json::from_str::<Vec<Value>>(&data) else { continue };
        for task in &mut tasks {
            task_moves(task, &mut chats);
        }
        tx.execute("UPDATE kv SET v = ?2 WHERE k = ?1", params![key, Value::from(tasks).to_string()])?;
    }
    for (row, data) in pairs(tx, "SELECT CAST(rowid AS TEXT), data FROM thread_archive", [])? {
        let Ok(mut task) = serde_json::from_str::<Value>(&data) else { continue };
        task_moves(&mut task, &mut chats);
        tx.execute("UPDATE thread_archive SET data = ?2 WHERE rowid = ?1", params![row, task.to_string()])?;
    }
    let rounds: Vec<(String, i64, String)> = {
        let mut st = tx.prepare("SELECT page, n, data FROM rounds WHERE instr(data, '\"outcome\"') > 0")?;
        st.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect::<rusqlite::Result<_>>()?
    };
    for (page, n, data) in rounds {
        let Ok(mut round) = serde_json::from_str::<Value>(&data) else { continue };
        reports(&mut round, &chats);
        tx.execute("UPDATE rounds SET data = ?3 WHERE page = ?1 AND n = ?2", params![page, n, round.to_string()])?;
    }
    tx.execute("INSERT INTO kv(k, v) VALUES('schema', '24') ON CONFLICT(k) DO UPDATE SET v = '24'", [])?;
    Ok(())
}

/// Before the steps that read questions: how a bot asks its own thread goes by its new name.
pub(super) fn questions(c: &Connection) -> Result<()> {
    c.execute(
        "UPDATE questions SET data = json_set(data, '$.via', 'ownThread') WHERE json_extract(data, '$.via') = 'finished'",
        [],
    )?;
    Ok(())
}

/// `task` as this host keeps it. `chats`: the chat each task was handed out in, by its id.
fn task_moves(task: &mut Value, chats: &mut HashMap<String, Value>) {
    let chat = task["chat"].clone();
    if let Some(id) = task["id"].as_str() {
        chats.insert(id.to_owned(), chat.clone());
    }
    let Some(fields) = task.as_object_mut() else { return };
    let said = |fields: &mut Map<String, Value>, key: &str, by: &str| -> Vec<Value> {
        let words = fields.remove(key).and_then(|words| serde_json::from_value::<Vec<String>>(words).ok());
        words.unwrap_or_default().into_iter().map(|text| json!({"by": {"kind": by}, "text": text})).collect()
    };
    let mut later = said(fields, "notes", "user");
    later.extend(said(fields, "relayed", "bot"));
    if !later.is_empty() {
        fields.insert("later".into(), later.into());
    }
    if let Some(question) = fields.remove("question").filter(Value::is_string) {
        fields.insert("askedFrom".into(), json!([place(&chat, question)]));
    }
    fields.insert("titleBy".into(), "user".into());
    reports(task, chats);
}

/// Where question `question` was asked, in `chat` (none: the bot's own).
fn place(chat: &Value, question: Value) -> Value {
    let mut place = Map::new();
    if !chat.is_null() {
        place.insert("chat".into(), chat.clone());
    }
    if question.is_string() {
        place.insert("question".into(), question);
    }
    place.into()
}

/// Each report in `value`, wherever it is, says where what it is of was asked for.
fn reports(value: &mut Value, chats: &HashMap<String, Value>) {
    match value {
        Value::Object(fields) => {
            let of = fields.get("task").or_else(|| fields.get("item")).and_then(Value::as_str).map(str::to_owned);
            if let Some(of) = of.filter(|_| fields.contains_key("outcome") && fields.contains_key("hops")) {
                let question = fields.remove("question").unwrap_or_default();
                fields.insert("from".into(), place(chats.get(&of).unwrap_or(&Value::Null), question));
            }
            fields.values_mut().for_each(|value| reports(value, chats));
        }
        Value::Array(values) => values.iter_mut().for_each(|value| reports(value, chats)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    #[test]
    fn a_task_from_before_keeps_what_was_said_and_where_its_report_goes() {
        let dir = std::env::temp_dir().join(format!("codync-updates-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let store = Store::open(&dir.join("t.db")).expect("opened");
        let report =
            json!({"task": "i1", "title": "Docs", "outcome": {"Ok": "Done."}, "hops": 1, "at": 5, "question": "q1"});
        let group = json!({"group": {"id": "p1", "name": "Mika"}});
        let task = json!({"id": "i1", "title": "Docs", "brief": "x", "status": "stopped", "order": 1, "createdAt": 0,
            "notes": ["skip the API"], "relayed": ["and the guide"], "question": "q1", "chat": group, "report": report});
        store.kv_set("work.b1", &json!([task]).to_string()).expect("a box");
        store.archive_tasks("b1", &[("i1".into(), None, 1, task.to_string())]).expect("archived");
        {
            let mut c = crate::LockExt::locked(&store.db);
            let round = json!({"page": "p1", "sides": {"b1": {"turn": {"why": {"report": [report]}}}}});
            c.execute("INSERT INTO rounds(page, n, state, data) VALUES('p1', 1, 'open', ?1)", [round.to_string()])
                .expect("a round");
            c.execute(
                "INSERT INTO questions(id, page, round, asked_at, open, data) VALUES('q', 'p1', 1, 0, 1, ?1)",
                [json!({"via": "finished"}).to_string()],
            )
            .expect("a question");
            let tx = c.transaction().expect("begun");
            questions(&tx).expect("renamed");
            migrate(&tx).expect("moved");
            tx.commit().expect("kept");
            let read = |sql: &str| -> Value {
                let text: String = c.query_row(sql, [], |row| row.get(0)).expect("a row");
                serde_json::from_str(&text).expect("json")
            };
            let from = json!({"chat": group, "question": "q1"});
            let round = read("SELECT data FROM rounds");
            assert_eq!(round["sides"]["b1"]["turn"]["why"]["report"][0]["from"], from);
            assert_eq!(read("SELECT data FROM questions")["via"], "ownThread");
            for task in
                [read("SELECT data FROM thread_archive"), read("SELECT v FROM kv WHERE k = 'work.b1'")[0].clone()]
            {
                let said = json!([
                    {"by": {"kind": "user"}, "text": "skip the API"}, {"by": {"kind": "bot"}, "text": "and the guide"},
                ]);
                assert_eq!((&task["later"], &task["askedFrom"]), (&said, &json!([from])));
                assert_eq!((&task["report"]["from"], &task["titleBy"]), (&from, &json!("user")));
                for gone in ["notes", "relayed", "question"] {
                    assert!(task.get(gone).is_none(), "{gone}");
                }
                assert!(task.get("stoppedBy").is_none(), "nobody kept who stopped it, so it counts as the user's");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
