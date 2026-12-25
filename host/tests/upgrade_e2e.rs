//! A new version's first start on the database an older host was still writing when a command of the new version opened
//! it, as `codync-host install` does before it stops that host.

use common::host::Host;
use serde_json::{Value, json};
use std::path::Path;

/// Runs a command of this version that opens `home`'s database beside whatever host serves it.
fn opens_beside(home: &Path) {
    let done = std::process::Command::new(common::host_binary())
        .arg("reset-token")
        .env("CODYNC_HOME", home)
        .env("CODYNC_CLOUD", "off")
        .env("CODYNC_VAULT", "folder")
        .output()
        .expect("run the command");
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
}

fn setup(db: &rusqlite::Connection, id: &str) -> Value {
    let row = "SELECT config FROM bots WHERE id = ?1";
    let config: String = db.query_row(row, [id], |r| r.get(0)).expect("a bot's row");
    serde_json::from_str(&config).expect("a setup")
}

#[tokio::test]
async fn what_an_older_host_writes_until_it_stops_is_brought_up_to_date_too() {
    let mut host = Host::start().await;
    let ada = host.fixture_bot("Ada", "instructions_agent.py", "").await;
    let bo = host.fixture_bot("Bo", "instructions_agent.py", "").await;
    let (asked, brought) = ("11111111-1111-4111-8111-111111111111", "22222222-2222-4222-8222-222222222222");
    host.restart(|home| {
        let db = rusqlite::Connection::open(home.join("codync.db")).expect("the database");
        let mut talk = setup(&db, &ada);
        for (name, value) in [
            ("name", json!("Ada and Bo")),
            ("kind", json!("group")),
            ("members", json!([ada, bo])),
            ("conversation", json!({})),
        ] {
            talk[name] = value;
        }
        for id in [asked, brought] {
            talk["id"] = id.into();
            let row = "INSERT INTO bots(id, rev, config) VALUES(?1, 1, ?2)";
            db.execute(row, [id, &talk.to_string()]).expect("a conversation");
        }
        db.execute("UPDATE kv SET v = '18' WHERE k = 'schema'", []).expect("an older host's database");
        opens_beside(home);

        // The older host goes on as it knows it.
        let request = json!({"text": "x", "final": true, "author": ada, "request": {"id": "r", "from": ada, "to": bo,
            "status": "completed", "level": "ask"}});
        db.execute(
            "INSERT INTO entries(id, bot_id, rev, kind, turn, data, created_at, updated_at)
               VALUES('r', ?1, 1, 'agent', 1, ?2, 1, 1)",
            [asked, &request.to_string()],
        )
        .expect("a request");
        let level = "INSERT INTO kv(k, v) VALUES('conversation.ceiling.' || ?1 || '.elsewhere', 'auto')";
        db.execute(level, [brought]).expect("a level");
        let mode = "UPDATE bots SET config = json_set(config, '$.mode', 'high') WHERE id = ?1";
        db.execute(mode, [&ada]).expect("a mode");
    })
    .await;

    let db = rusqlite::Connection::open(host.home.join("codync.db")).expect("the database");
    assert_eq!(setup(&db, asked)["conversation"]["floor"], "ask");
    assert_eq!(setup(&db, brought)["conversation"]["floor"], "auto");
    assert_eq!(setup(&db, &ada)["mode"], Value::Null, "no agent has it as a mode");
}
