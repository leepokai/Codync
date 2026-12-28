//! Step 26: groups run in rounds as every page does (docs/features/groups-and-replies.md). In one transaction, once the
//! host before stopped (`Store::take_over`):
//!
//! - a message that asks somebody something lists whom it asks, each with how it stands;
//! - how many turns a member's chat in a group had taken goes: its session is new with each round.

use super::SAID;
use anyhow::Result;
use rusqlite::Transaction;

pub(super) fn migrate(tx: &Transaction<'_>) -> Result<()> {
    tx.execute(
        &format!(
            "UPDATE entries SET data = json_set(data, '$.request.to', json_array(json_patch(
                 json_object('id', json_extract(data, '$.request.to'), 'state', json_extract(data, '$.request.state')),
                 json_object('detail', json_extract(data, '$.request.detail')))))
             WHERE {SAID} AND json_valid(data) AND json_type(data, '$.request.to') = 'text'
               AND json_type(data, '$.request.from') = 'text'"
        ),
        [],
    )?;
    tx.execute("DELETE FROM kv WHERE k GLOB 'group.chat.turns.*'", [])?;
    tx.execute("INSERT INTO kv(k, v) VALUES('schema', '26') ON CONFLICT(k) DO UPDATE SET v = '26'", [])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LockExt;
    use crate::store::{EntryKind, Lane, Store};
    use serde_json::json;

    #[test]
    fn a_question_lists_whom_it_asks() {
        let dir = std::env::temp_dir().join(format!("codync-into-groups-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let store = Store::open(&dir.join("t.db")).expect("opened");
        let add = |request| {
            let data = json!({"text": "Is it done?", "request": request});
            store.insert_entry(&Lane::main("page"), EntryKind::Agent, 1, &data).expect("saved").id
        };
        let answered = add(json!({"id": "q1", "from": "a", "to": "b", "state": "answered"}));
        let failed = add(json!({"id": "q2", "from": "a", "to": "b", "state": "failed", "detail": "Gone."}));
        let listed = add(json!({"id": "q3", "from": "a", "to": [{"id": "b", "state": "waiting"}], "state": "waiting"}));
        store.kv_set("group.chat.turns.groupchat-g.b", "2").expect("kept");
        {
            let mut db = store.db.locked();
            let tx = db.transaction().expect("a transaction");
            migrate(&tx).expect("moved");
            tx.commit().expect("saved");
        }
        let to = |id: &str| store.entry(id).expect("there").data["request"]["to"].clone();
        assert_eq!(to(&answered), json!([{"id": "b", "state": "answered"}]));
        assert_eq!(to(&failed), json!([{"id": "b", "state": "failed", "detail": "Gone."}]));
        assert_eq!(to(&listed), json!([{"id": "b", "state": "waiting"}]));
        assert_eq!(store.kv_get("group.chat.turns.groupchat-g.b"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
