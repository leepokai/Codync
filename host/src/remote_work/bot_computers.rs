//! The bot's Computer tab, on the home computer: `botComputers` (the other computers and what each allows the bot,
//! asked now), `setBotComputer` (asks one for a grant, or gives it up), `stopRemoteWork` (stops a job there) and
//! `remoteBrowse` (a granted folder's folders, to pick one). Every client renders these; the grants themselves are set
//! on each computer (`setRemoteGrants` there, or its Allow card).

use super::computers::{self, Allowed, Row};
use crate::analytics::{Event, capture};
use crate::hub::Hub;
use crate::network::calls::{self, Ask, Op};
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use std::time::Duration;

const ASK_FOR: Duration = Duration::from_secs(15);

fn str_arg<'a>(b: &'a Value, key: &str) -> Result<&'a str> {
    b[key].as_str().filter(|s| !s.trim().is_empty()).with_context(|| format!("`{key}` is required"))
}

fn row(hub: &Hub, bot: &str, computer: &str) -> Result<Row> {
    computers::named(hub, bot, computer).map_err(|why| anyhow!(why))
}

async fn ask(hub: &Hub, bot: &str, row: &Row, op: Op, args: Value) -> Result<Value> {
    let ask = Ask { limit: ASK_FOR, ..Ask::new(computers::caller(hub, bot, ""), op, args) };
    calls::ask(hub, &row.computer, ask).await.map(|(v, _)| v).map_err(|e| anyhow!("{e}"))
}

/// `botComputers {botId}`: each of the user's other computers for this bot, what it allows, what the bot runs there.
pub async fn list(hub: &Hub, b: &Value) -> Result<Value> {
    let bot = computers::owner(hub, str_arg(b, "botId")?);
    let rows = computers::refresh(hub, &bot).await;
    let mut listed = Vec::new();
    for row in &rows {
        let mut shown = json!(row);
        if row.online && row.allowed.is_some() {
            shown["jobs"] = ask(hub, &bot, row, Op::Jobs, json!({})).await.map_or(Value::Null, |v| v["jobs"].clone());
        }
        listed.push(shown);
    }
    Ok(json!({"inNetwork": !hub.network.slots().is_empty(), "computers": listed}))
}

/// `setBotComputer {botId, computer, on, files?, shell?, screen?, folders?}`: on asks that computer for the grant (its
/// Allow card; nothing is granted until someone allows it there); off gives up every grant the bot has there, which
/// stops its jobs.
pub async fn set(hub: &Hub, b: &Value) -> Result<Value> {
    let bot = computers::owner(hub, str_arg(b, "botId")?);
    let row = row(hub, &bot, str_arg(b, "computer")?)?;
    let on = b["on"] == true;
    let wanted = Allowed {
        files: b["files"] == true || b["shell"] == true,
        shell: b["shell"] == true,
        screen: b["screen"] == true,
        folders: serde_json::from_value(b["folders"].clone()).unwrap_or_default(),
    };
    if on {
        ask(hub, &bot, &row, Op::Request, json!(wanted)).await?;
    } else {
        ask(hub, &bot, &row, Op::Revoke, json!({})).await?;
    }
    let p = json!({"on": on, "files": wanted.files, "shell": wanted.shell, "screen": wanted.screen,
        "via": if on { "request" } else { "revoke" }});
    capture(hub, Event::BotComputerChanged, p.as_object().cloned().unwrap_or_default());
    list(hub, &json!({"botId": bot})).await
}

/// `stopRemoteWork {botId, computer, id}`: stops one of the bot's jobs there.
pub async fn stop(hub: &Hub, b: &Value) -> Result<Value> {
    let bot = computers::owner(hub, str_arg(b, "botId")?);
    let row = row(hub, &bot, str_arg(b, "computer")?)?;
    ask(hub, &bot, &row, Op::Job, json!({"id": str_arg(b, "id")?, "action": "stop"})).await
}

/// `remoteBrowse {botId, computer, path?}`: the folders in a folder the bot was granted there (no path: those folders).
pub async fn browse(hub: &Hub, b: &Value) -> Result<Value> {
    let bot = computers::owner(hub, str_arg(b, "botId")?);
    let row = row(hub, &bot, str_arg(b, "computer")?)?;
    ask(hub, &bot, &row, Op::Browse, json!({"path": b["path"]})).await
}
