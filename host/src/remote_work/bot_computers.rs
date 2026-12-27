//! The bot's Computer tab, on the home computer: `botComputers` (the other computers and what each allows the bot,
//! asked now), `setBotComputer` (asks one for a grant, or gives it up), `stopRemoteWork` (stops a job there) and
//! `remoteBrowse` (a granted folder's folders, to pick one). Every client renders these; the grants themselves are set
//! on each computer (`setRemoteGrants` there, or its Allow card).

use super::computers::{self, Allowed, Row};
use super::grants::Sandbox;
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

/// `botComputers {botId}`: each of the user's other computers for this bot, what it allows, what the bot runs there;
/// `cloud`: this computer is a cloud computer, so the apps warn before one of its bots gets more elsewhere.
pub async fn list(hub: &Hub, b: &Value) -> Result<Value> {
    let bot = computers::owner(hub, str_arg(b, "botId")?);
    let rows = computers::refresh(hub, &bot).await;
    let bot = bot.as_str();
    let listed = futures::future::join_all(rows.iter().map(|row| async move {
        let mut shown = json!(row);
        if row.online && row.allowed.is_some() {
            shown["jobs"] = ask(hub, bot, row, Op::Jobs, json!({})).await.map_or(Value::Null, |v| v["jobs"].clone());
        }
        shown
    }))
    .await;
    let cloud = crate::remote::managed::is_managed(&hub.store);
    Ok(json!({"inNetwork": !hub.network.slots().is_empty(), "cloud": cloud, "computers": listed}))
}

/// `setBotComputer {botId, computer, on, files?, shell?, screen?, sandbox?, folders?}`: on asks that computer for the
/// grant (its Allow card; nothing is granted until someone allows it there, the sandbox turned off included); off gives
/// up every grant the bot has there, which stops its jobs.
pub async fn set(hub: &Hub, b: &Value) -> Result<Value> {
    let bot = computers::owner(hub, str_arg(b, "botId")?);
    let row = row(hub, &bot, str_arg(b, "computer")?)?;
    let wanted = wanted(row.pending.as_ref().or(row.allowed.as_ref()), b)?;
    // Every toggle lowered is the switch turned off.
    let on = b["on"] == true && !wanted.named().is_empty();
    if on {
        ask(hub, &bot, &row, Op::Request, json!(wanted)).await?;
    } else {
        ask(hub, &bot, &row, Op::Revoke, json!({})).await?;
    }
    let p = json!({"on": on, "files": wanted.files, "shell": wanted.shell, "screen": wanted.screen,
        "sandbox": wanted.sandbox.as_str(), "via": if on { "request" } else { "revoke" }});
    capture(hub, Event::BotComputerChanged, p.as_object().cloned().unwrap_or_default());
    list(hub, &json!({"botId": bot})).await
}

/// What the bot asks for: what it has or asked for already (else Files), with the toggles and folders `b` names.
fn wanted(had: Option<&Allowed>, b: &Value) -> Result<Allowed> {
    let mut wanted = had.cloned().unwrap_or(Allowed { files: true, ..Allowed::default() });
    let flag = |key: &str, now: &mut bool| {
        if let Some(on) = b[key].as_bool() {
            *now = on;
        }
    };
    flag("files", &mut wanted.files);
    flag("shell", &mut wanted.shell);
    flag("screen", &mut wanted.screen);
    match b["sandbox"].as_str() {
        Some("off") => wanted.sandbox = Sandbox::Off,
        Some("on") => wanted.sandbox = Sandbox::On,
        _ => {}
    }
    if !b["folders"].is_null() {
        wanted.folders = serde_json::from_value(b["folders"].clone()).context("`folders` is a list of paths")?;
    }
    // Shell runs in the files it may read: raising it raises files, lowering files lowers it.
    if b["shell"] == true {
        wanted.files = true;
    } else if b["files"] == false {
        wanted.shell = false;
    }
    Ok(wanted.normal())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_what_the_bot_has_and_names_only_what_moves() {
        let had = Allowed { files: true, screen: true, folders: vec!["/srv/app".into()], ..Allowed::default() };
        let raised = wanted(Some(&had), &json!({"shell": true})).expect("wanted");
        assert_eq!(raised, Allowed { shell: true, ..had.clone() }, "folders and screen stay");
        let lowered = wanted(Some(&raised), &json!({"files": false})).expect("wanted");
        assert_eq!((lowered.files, lowered.shell, lowered.screen), (false, false, true), "no shell without files");
        let fresh = wanted(None, &json!({"folders": ["/srv/tools"]})).expect("wanted");
        assert_eq!(fresh, Allowed { files: true, folders: vec!["/srv/tools".into()], ..Allowed::default() });
    }

    #[test]
    fn the_sandbox_switch_moves_alone_and_goes_back_on_with_shell() {
        let shell = Allowed { files: true, shell: true, folders: vec!["/srv/app".into()], ..Allowed::default() };
        assert_eq!(shell.sandbox, Sandbox::On, "on by default");
        let off = wanted(Some(&shell), &json!({"sandbox": "off"})).expect("wanted");
        assert_eq!(off, Allowed { sandbox: Sandbox::Off, ..shell.clone() });
        assert_eq!(wanted(Some(&off), &json!({"screen": true})).expect("wanted").sandbox, Sandbox::Off, "kept");
        let no_shell = wanted(Some(&off), &json!({"shell": false})).expect("wanted");
        assert_eq!(no_shell.sandbox, Sandbox::On, "shell off takes the switch back on");
    }
}
