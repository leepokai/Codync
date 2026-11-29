//! `thread_list`: the threads a caller sees, live ones first, then the ended ones a page at a time from the box and
//! the archive.

use super::{bot_of, sees};
use crate::chat::team::control::clients::Principal;
use crate::chat::team::control::{Caller, invalid, reachable};
use crate::chat::work::{self, external};
use crate::hub::Hub;
use crate::store::BotConfig;
use anyhow::Result;
use serde_json::{Value, json};
use std::sync::Arc;

const PAGE: usize = 20;
/// Archive pages one `thread_list` call looks through for threads the caller sees.
const SCAN_PAGES: usize = 10;

/// A thread row as an app reads it.
fn shown(cfg: &BotConfig, row: &Value) -> Value {
    json!({
        "botId": cfg.id, "bot": if cfg.plain { Value::Null } else { cfg.name.clone().into() },
        "taskId": row["id"], "title": row["title"], "status": row["status"], "activity": row["activity"],
        "wait": row["wait"], "startedAt": row["startedAt"], "endedAt": row["endedAt"], "result": row["result"],
        "agent": row["runsOn"], "folder": row["folder"], "startedBy": row["startedBy"]["label"],
    })
}

pub async fn list(hub: &Arc<Hub>, me: &Caller<'_>, args: &Value) -> Result<Value> {
    let p = me.principal.clone();
    let (hub, args) = (hub.clone(), args.clone());
    tokio::task::spawn_blocking(move || list_now(&hub, &p, &args)).await?
}

fn list_now(hub: &Arc<Hub>, p: &Principal, args: &Value) -> Result<Value> {
    let limit = usize::try_from(args["limit"].as_u64().unwrap_or(PAGE as u64)).unwrap_or(PAGE).clamp(1, 50);
    let status = args["status"].as_str();
    let only = args["botId"].as_str();
    let mut boxes: Vec<BotConfig> = if let Some(bot) = only {
        bot_of(hub, bot).into_iter().collect()
    } else {
        let mut all = reachable(hub, p);
        all.extend(hub.store.bots()?.into_iter().filter(|r| !r.deleted && r.config.plain).map(|r| r.config));
        all
    };
    boxes.retain(|cfg| if cfg.plain { p.plain_threads } else { p.reaches(cfg) });
    let seen = |row: &Value| {
        let cfg = boxes.iter().find(|cfg| row["botId"] == cfg.id.as_str())?;
        let wanted = sees(p, cfg, external::client_of(row)) && status.is_none_or(|s| row["status"] == s);
        wanted.then(|| shown(cfg, row))
    };
    let (rows, next) = match args["cursor"].as_str() {
        None => {
            let rows = boxes.iter().flat_map(|cfg| {
                external::rows(hub, cfg).into_iter().map(|mut row| {
                    row["botId"] = cfg.id.clone().into();
                    row
                })
            });
            first_page(rows.filter_map(|row| seen(&row)).collect(), limit)
        }
        Some(cursor) => {
            let before = cursor.parse::<i64>().map_err(|_| invalid("cursor is next from thread_list"))?;
            older_page(hub, only, before, limit, seen)?
        }
    };
    Ok(json!({"threads": rows, "next": next.map(|n| n.to_string())}))
}

/// Keeps the first `keep` of `rows` (newest end first) and every other that ended with the last of them, so a page
/// never splits the ones that ended at once. Where the next page starts, when some went.
fn cut(rows: &mut Vec<Value>, keep: usize) -> Option<i64> {
    if rows.len() <= keep {
        return None;
    }
    let edge = rows.get(keep.checked_sub(1)?)?["endedAt"].as_i64()?;
    rows.retain(|r| r["endedAt"].as_i64() >= Some(edge));
    Some(edge)
}

/// The first page: every live thread, then the latest ended ones up to `limit`. It always leads on, to the ones it
/// left out and the archive.
fn first_page(rows: Vec<Value>, limit: usize) -> (Vec<Value>, Option<i64>) {
    let (mut live, mut ended): (Vec<Value>, Vec<Value>) = rows.into_iter().partition(|r| r["endedAt"].is_null());
    live.sort_by_key(|r| std::cmp::Reverse(r["startedAt"].as_i64()));
    ended.sort_by_key(|r| std::cmp::Reverse(r["endedAt"].as_i64()));
    let keep = limit.saturating_sub(live.len());
    if keep == 0 {
        ended.clear();
    }
    let next = cut(&mut ended, keep)
        .or_else(|| ended.last().and_then(|r| r["endedAt"].as_i64()))
        .unwrap_or_else(crate::store::now_ms);
    live.extend(ended);
    (live, Some(next))
}

/// Ended threads before `before` the caller sees (`seen`), from the archive's pages, until `limit` of them or
/// [`SCAN_PAGES`] pages; where the next page starts, while more may come.
fn older_page(
    hub: &Hub,
    only: Option<&str>,
    mut before: i64,
    limit: usize,
    seen: impl Fn(&Value) -> Option<Value>,
) -> Result<(Vec<Value>, Option<i64>)> {
    let mut rows = Vec::new();
    for _ in 0..SCAN_PAGES {
        let (page, more) = work::archive::older_page(hub, only, before)?;
        rows.extend(page.iter().filter_map(&seen));
        let edge = page.last().and_then(|r| r["endedAt"].as_i64());
        match edge {
            Some(edge) if more => before = edge,
            _ => {
                let next = cut(&mut rows, limit);
                return Ok((rows, next));
            }
        }
        if rows.len() >= limit {
            break;
        }
    }
    // More may come past what was looked at: from there, or from the last row shown.
    let next = cut(&mut rows, limit).unwrap_or(before);
    Ok((rows, Some(next)))
}
