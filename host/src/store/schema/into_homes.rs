//! Step 25: a thread is a home like a bot's chat (docs/features/conversations/questions.md). In
//! one transaction, once the host before stopped (`Store::take_over`):
//!
//! - what a thread asked goes back to that thread, its bot's own question too, as any home's does ([`questions`]);
//! - what its words hold a round by is kept under the thread, not under its task;
//! - the answers a thread was given are words passed on, as all that comes home is.

use super::into_rounds::pairs;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub(super) fn migrate(tx: &Transaction<'_>) -> Result<()> {
    tx.execute(
        "UPDATE entries SET data = json_set(json_remove(data, '$.botReply'), '$.relay', json('true'))
         WHERE instr(data, '\"botReply\"') > 0 AND json_valid(data) AND json_extract(data, '$.botReply') = 1",
        [],
    )?;
    tx.execute("INSERT INTO kv(k, v) VALUES('schema', '25') ON CONFLICT(k) DO UPDATE SET v = '25'", [])?;
    Ok(())
}

/// Before the steps that read questions and rounds: whom each question goes back to, in this host's words.
pub(super) fn questions(c: &Connection) -> Result<()> {
    let mut threads = HashMap::new();
    for (id, data) in pairs(c, "SELECT id, data FROM questions", [])? {
        let Ok(mut question) = serde_json::from_str::<Value>(&data) else { continue };
        if !goes_home(c, &mut question, &mut threads)? {
            continue;
        }
        c.execute("UPDATE questions SET data = ?2 WHERE id = ?1", params![id, question.to_string()])?;
    }
    if threads.is_empty() {
        return Ok(());
    }
    for (row, data) in pairs(c, "SELECT page || '#' || n, data FROM rounds", [])? {
        let Ok(mut round) = serde_json::from_str::<Value>(&data) else { continue };
        if by_thread(&mut round["levels"], &threads) {
            c.execute("UPDATE rounds SET data = ?2 WHERE page || '#' || n = ?1", params![row, round.to_string()])?;
        }
    }
    Ok(())
}

/// `question` as this host keeps it; `threads`: the thread of each task that asked one, by its id. Whether it changed.
fn goes_home(c: &Connection, question: &mut Value, threads: &mut HashMap<String, String>) -> Result<bool> {
    let back = &question["back"];
    let said = |key: &str| back[key].as_str().unwrap_or_default().to_owned();
    let (home, bot) = match back["to"].as_str() {
        Some("bot") => (said("bot"), said("bot")),
        Some("own") => (said("thread"), said("bot")),
        Some("thread") => {
            let (bot, task) = (said("botId"), said("taskId"));
            // One whose task is gone too has nobody but its bot left.
            let thread = thread_of(c, &bot, &task)?.unwrap_or_else(|| bot.clone());
            threads.insert(task, thread.clone());
            (thread, bot)
        }
        _ => return Ok(false),
    };
    question["back"] = json!({"to": "home", "home": home, "bot": bot});
    if question["via"] == "askChat" {
        question["via"] = "toBot".into();
    }
    for path in ["/asked", "/held", "/underWay/held"] {
        if let Some(levels) = question.pointer_mut(path) {
            by_thread(levels, threads);
        }
    }
    Ok(true)
}

/// Has what `levels` keeps under a task under its thread. Whether there was any.
fn by_thread(levels: &mut Value, threads: &HashMap<String, String>) -> bool {
    let Some(kept) = levels.as_object_mut().filter(|kept| kept.keys().any(|place| threads.contains_key(place))) else {
        return false;
    };
    let named = |(place, level)| (threads.get(&place).cloned().unwrap_or(place), level);
    *kept = std::mem::take(kept).into_iter().map(named).collect::<Map<_, _>>();
    true
}

/// The thread that works, or worked, on `task` of `bot`'s.
pub(super) fn thread_of(c: &Connection, bot: &str, task: &str) -> Result<Option<String>> {
    let kept: Option<String> =
        c.query_row("SELECT v FROM kv WHERE k = ?1", [format!("work.{bot}")], |row| row.get(0)).optional()?;
    let tasks: Vec<Value> = kept.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    let thread = tasks.iter().find(|t| t["id"] == task).and_then(|t| t["thread"].as_str());
    if thread.is_some() {
        return Ok(thread.map(str::to_owned));
    }
    let sql = "SELECT thread FROM thread_archive WHERE bot = ?1 AND task = ?2";
    Ok(c.query_row(sql, [bot, task], |row| row.get(0)).optional()?.flatten())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LockExt;
    use crate::store::Store;

    #[test]
    fn what_a_thread_asked_goes_back_to_that_thread() {
        let dir = std::env::temp_dir().join(format!("codync-homes-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let store = Store::open(&dir.join("t.db")).expect("opened");
        store.kv_set("work.b", &json!([{"id": "now", "thread": "t1"}]).to_string()).expect("a box");
        store.archive_tasks("b", &[("then".into(), Some("t2".into()), 1, "{}".into())]).expect("archived");
        let mut c = store.db.locked();
        let backs = [
            ("chat", json!({"to": "bot", "bot": "b"}), "toBot"),
            ("own", json!({"to": "own", "bot": "b", "thread": "t1", "task": "now"}), "askChat"),
            ("now", json!({"to": "thread", "taskId": "now", "title": "Docs", "botId": "b", "toChat": true}), "toBot"),
            ("then", json!({"to": "thread", "taskId": "then", "title": "Old", "botId": "b"}), "toThread"),
            ("gone", json!({"to": "thread", "taskId": "gone", "title": "Lost", "botId": "b"}), "toBot"),
            ("app", json!({"to": "mailbox", "asker": "x", "mailbox": "m", "signed": "X"}), "toThread"),
        ];
        for (id, back, via) in &backs {
            let data = json!({"back": back, "via": via, "asked": {"now": "ask", "": "auto"}});
            c.execute(
                "INSERT INTO questions(id, page, round, asked_at, open, data) VALUES(?1, 'p', 1, 0, 1, ?2)",
                [*id, data.to_string().as_str()],
            )
            .expect("a question");
        }
        let round = json!({"page": "p", "levels": {"now": "ask"}});
        c.execute("INSERT INTO rounds(page, n, state, data) VALUES('p', 1, 'open', ?1)", [round.to_string()])
            .expect("a round");
        c.execute(
            "INSERT INTO entries(id, bot_id, kind, turn, seq, rev, data, created_at, updated_at)
             VALUES('e', 't1', 'user', 1, 1, 1, ?1, 0, 0)",
            [json!({"text": "Bo replied", "botReply": true}).to_string()],
        )
        .expect("an answer");
        let tx = c.transaction().expect("begun");
        questions(&tx).expect("moved");
        migrate(&tx).expect("moved");
        tx.commit().expect("kept");
        let read = |sql: &str| -> Value {
            let text: String = c.query_row(sql, [], |row| row.get(0)).expect("a row");
            serde_json::from_str(&text).expect("json")
        };
        let of = |id: &str| read(&format!("SELECT data FROM questions WHERE id = '{id}'"));
        for (id, home) in [("chat", "b"), ("own", "t1"), ("now", "t1"), ("then", "t2"), ("gone", "b")] {
            assert_eq!(of(id)["back"], json!({"to": "home", "home": home, "bot": "b"}), "{id}");
        }
        assert_eq!(of("own")["via"], "toBot");
        assert_eq!(of("app")["back"]["to"], "mailbox");
        assert_eq!(of("now")["asked"], json!({"t1": "ask", "": "auto"}));
        assert_eq!(read("SELECT data FROM rounds")["levels"], json!({"t1": "ask"}));
        assert_eq!(read("SELECT data FROM entries"), json!({"text": "Bo replied", "relay": true}));
    }
}
