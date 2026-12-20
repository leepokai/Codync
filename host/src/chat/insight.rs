//! What a chat is carrying: occupancy, last turn's cache, the session's window events, and folds of
//! the transcript. The host owns the numbers; a client draws them. Detail loads when a Context
//! sheet opens (`sessionContext`); the slim head rides the bot or the thread's work row.

use crate::chat::work::context_use;
use crate::hub::Hub;
use crate::store::{Store, TurnUsage, now_ms};
use anyhow::{Result, anyhow};
use codync_mem::compaction::Conversation;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Occupancy of the bot's own chat: `"<session> <used> <size>"`.
fn bot_key(bot: &str) -> String {
    format!("bot.context.{bot}")
}

/// The bot's last reading of `session`, when that is still the session it is in.
pub fn bot_read(store: &Store, bot: &str, session: Option<&str>) -> Option<(u64, u64)> {
    let session = session?;
    let value = store.kv_get(&bot_key(bot))?;
    let mut parts = value.split(' ');
    let saved = parts.next()?;
    let used = parts.next()?.parse().ok()?;
    let size = parts.next()?.parse().ok()?;
    (saved == session && size > 0).then_some((used, size))
}

/// The reading as the bot wire carries it.
pub fn bot_wire(store: &Store, bot: &str, session: Option<&str>) -> Option<Value> {
    if let Some((used, size)) = bot_read(store, bot, session) {
        return Some(json!({"used": used, "size": size}));
    }
    // After a restart the live kv may be empty; the conversation compaction already saved is the last reading.
    let session = session?;
    let c: Conversation = store.kv_get_json(&format!("compaction.{bot}.{session}"))?;
    (c.size > 0).then_some(json!({"used": c.used, "size": c.size}))
}

/// Last turn of `chat`, slim enough for the wire.
pub fn last_turn_wire(store: &Store, chat: &str) -> Option<Value> {
    let row = store.last_turn_usage(chat).ok().flatten()?;
    Some(turn_json(&row))
}

/// The live cache TTL of the bot's current session, where one was learned. Bounds go out in minutes:
/// the store keeps milliseconds, and a Context sheet says "Cache warm for {minutes} min".
pub fn ttl_wire(store: &Store, bot: &str, session: Option<&str>) -> Option<Value> {
    let session = session?;
    let raw = store.kv_get(&format!("cache.{bot}.{session}"))?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    let ttl = v.get("ttl")?;
    Some(json!({
        "warmFor": ttl_minutes(ttl.get("warmFor").or_else(|| ttl.get("warm_for"))),
        "coldAfter": ttl_minutes(ttl.get("coldAfter").or_else(|| ttl.get("cold_after"))),
        "source": ttl.get("source"),
    }))
}

/// Milliseconds as whole minutes, rounded; none when the bound is missing.
fn ttl_minutes(v: Option<&Value>) -> Value {
    let Some(ms) = v.and_then(Value::as_i64).or_else(|| v.and_then(Value::as_u64).and_then(|n| i64::try_from(n).ok()))
    else {
        return Value::Null;
    };
    json!((ms.max(0) + 30_000) / 60_000)
}

/// The bot's own chat reported `used` of `size`. Same whole-percent throttle as a thread.
pub fn record_bot(hub: &Hub, bot: &str, session: &str, used: u64, size: u64) {
    if used == 0 || size == 0 {
        return;
    }
    let before = bot_read(&hub.store, bot, Some(session));
    if let Err(error) = hub.store.kv_set(&bot_key(bot), &format!("{session} {used} {size}")) {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't record the chat's context use");
        return;
    }
    append_series(&hub.store, bot, session, used, size, before);
    if before.is_none_or(|before| shown(before) != shown((used, size))) {
        hub.emit_bot(bot);
    }
}

/// A thread's reading: series first, then the live pair `context_use` keeps. The series compares
/// against that live pair, so this runs before the live pair is overwritten.
pub fn record_thread_use(hub: &Hub, thread: &str, session: &str, used: u64, size: u64) {
    record_thread(&hub.store, thread, session, used, size);
    context_use::record(hub, thread, used, size);
}

/// A thread's occupancy series. Call before [`context_use::record`] overwrites the live pair.
pub fn record_thread(store: &Store, thread: &str, session: &str, used: u64, size: u64) {
    if used == 0 || size == 0 {
        return;
    }
    let before = context_use::read(store, thread);
    append_series(store, thread, session, used, size, before);
}

/// The chat starts a new conversation.
pub fn forget_bot(hub: &Hub, bot: &str) {
    if hub.store.kv_get(&bot_key(bot)).is_none() {
        return;
    }
    match hub.store.kv_delete(&bot_key(bot)) {
        Ok(()) => hub.emit_bot(bot),
        Err(error) => tracing::warn!(bot, error = format!("{error:#}"), "couldn't forget the chat's context use"),
    }
}

fn append_series(store: &Store, chat: &str, session: &str, used: u64, size: u64, before: Option<(u64, u64)>) {
    if before.is_some_and(|before| shown(before) == shown((used, size))) {
        return;
    }
    if let Err(error) = store.append_occupancy(chat, session, now_ms(), used, size) {
        tracing::warn!(chat, error = format!("{error:#}"), "couldn't append occupancy");
    }
}

fn shown((used, size): (u64, u64)) -> (u64, u64) {
    (context_use::percent(used, size), size)
}

/// Whether this agent's `session/prompt` usage uses Codync's uncached-`inputTokens` shape.
pub fn known_usage_shape(backend: &str) -> bool {
    matches!(backend, "claude" | "codex")
}

/// Cache of one turn: `read` when anything came from the cache, `cold` when usage arrived with no
/// read, `none` when the agent sent no usage or its shape is unknown.
pub fn cache_of(usage: Option<&Value>, known: bool) -> &'static str {
    let Some(usage) = usage.filter(|u| u.is_object()) else { return "none" };
    if !known {
        return "none";
    }
    if usage["cachedReadTokens"].as_u64().unwrap_or(0) > 0 { "read" } else { "cold" }
}

/// Hit rate from uncached input; none when the shape is unknown or the denominator is 0.
pub fn hit_rate(usage: &Value, known: bool) -> Option<f64> {
    if !known {
        return None;
    }
    let read = usage["cachedReadTokens"].as_u64().unwrap_or(0);
    let write = usage["cachedWriteTokens"].as_u64().unwrap_or(0);
    let input = usage["inputTokens"].as_u64().unwrap_or(0);
    let den = read + write + input;
    (den > 0).then_some(read as f64 / den as f64)
}

/// Persist one finished turn. Compaction turns are left out by the caller.
pub fn record_turn(store: &Store, bot: &str, chat: &str, session: &str, backend: &str, usage: Option<&Value>) {
    let known = known_usage_shape(backend);
    let cache = cache_of(usage, known);
    let (input, cached_read, cached_write, output, hit, writes) = match usage.filter(|u| u.is_object()) {
        Some(u) if known => (
            u["inputTokens"].as_u64().unwrap_or(0),
            u["cachedReadTokens"].as_u64().unwrap_or(0),
            u["cachedWriteTokens"].as_u64().unwrap_or(0),
            u["outputTokens"].as_u64().unwrap_or(0),
            hit_rate(u, true),
            u["_meta"]["cacheWrites"].is_object().then(|| u["_meta"]["cacheWrites"].to_string()),
        ),
        _ => (0, 0, 0, 0, None, None),
    };
    let row = TurnUsage {
        bot: bot.to_owned(),
        chat: chat.to_owned(),
        session: session.to_owned(),
        at: now_ms(),
        input,
        cached_read,
        cached_write,
        output,
        cache: cache.to_owned(),
        hit_rate: hit,
        cache_writes: writes,
    };
    if let Err(error) = store.insert_turn_usage(&row) {
        tracing::warn!(chat, error = format!("{error:#}"), "couldn't keep the turn's usage");
    }
}

/// A window event of `chat`.
pub fn record_event(
    store: &Store,
    chat: &str,
    session: &str,
    kind: &str,
    before: Option<(u64, u64)>,
    after: Option<(u64, u64)>,
) {
    let event = crate::store::insight::ContextEvent { chat, session, at: now_ms(), kind, before, after, cache: None };
    if let Err(error) = store.insert_context_event(&event) {
        tracing::warn!(chat, error = format!("{error:#}"), "couldn't record a context event");
    }
}

fn turn_json(row: &TurnUsage) -> Value {
    json!({
        "at": row.at,
        "inputTokens": row.input,
        "cachedReadTokens": row.cached_read,
        "cachedWriteTokens": row.cached_write,
        "outputTokens": row.output,
        "cache": row.cache,
        "hitRate": row.hit_rate,
        "cacheWrites": row.cache_writes.as_ref().and_then(|s| serde_json::from_str::<Value>(s).ok()),
    })
}

/// Session hit rate: total cached reads over billed input of turns whose shape is known.
fn session_hit_rate(rows: &[TurnUsage]) -> Option<f64> {
    let mut read = 0u64;
    let mut den = 0u64;
    for row in rows {
        if row.hit_rate.is_none() {
            continue;
        }
        read += row.cached_read;
        den += row.cached_read + row.cached_write + row.input;
    }
    (den > 0).then_some(read as f64 / den as f64)
}

/// The Context sheet: slim head plus the detail the sheet asked for.
pub fn session_context(hub: &Hub, bot_id: &str, thread_id: Option<&str>, detail: bool) -> Result<Value> {
    let chat = thread_id.unwrap_or(bot_id);
    let row = hub.store.bot(chat)?.filter(|r| !r.deleted).ok_or_else(|| anyhow!("unknown bot"))?;
    let cfg = &row.config;
    if thread_id.is_some() && cfg.thread_of.as_deref() != Some(bot_id) && cfg.id != bot_id {
        anyhow::bail!("unknown thread");
    }
    let session = row.session_id.clone();
    let occupancy = if cfg.is_thread() {
        context_use::wire(&hub.store, chat)
    } else {
        bot_wire(&hub.store, chat, session.as_deref())
    };
    let last = session
        .as_deref()
        .and_then(|sid| hub.store.session_turn_usage(chat, sid).ok().and_then(|rows| rows.last().cloned()));
    let session_rows =
        session.as_deref().and_then(|sid| hub.store.session_turn_usage(chat, sid).ok()).unwrap_or_default();
    let snapshot = session.as_deref().and_then(|sid| crate::chat::context::load(&hub.store, cfg.owner(), sid));
    let snapshot_bytes = snapshot.as_ref().map(|s| s.system.len() as u64);
    let rebase_pending = snapshot.as_ref().is_some_and(|s| {
        let memory = crate::chat::memory::current_revision(&hub.store, cfg.owner());
        s.memory != memory
    });
    let compaction = session
        .as_deref()
        .and_then(|sid| hub.store.kv_get_json::<Conversation>(&format!("compaction.{}.{sid}", cfg.owner())));
    let mut out = json!({
        "occupancy": occupancy,
        "lastTurn": last.as_ref().map(turn_json),
        "sessionHitRate": session_hit_rate(&session_rows),
        "ttl": ttl_wire(&hub.store, cfg.owner(), session.as_deref()),
        "compactions": compaction.as_ref().map(|c| c.compactions),
        "compaction": cfg.compaction,
        "snapshotBytes": snapshot_bytes,
        "rebasePending": rebase_pending,
        "cache": last.as_ref().map_or("none", |r| r.cache.as_str()),
    });
    if !detail {
        return Ok(out);
    }
    if let Some(sid) = session.as_deref() {
        out["series"] = json!(hub.store.occupancy_series(chat, sid)?);
        out["events"] = json!(hub.store.context_events(chat, sid)?);
    } else {
        out["series"] = json!([]);
        out["events"] = json!([]);
    }
    let tools = hub.store.tool_entries(chat)?;
    out["files"] = fold_files(&tools);
    out["commands"] = fold_commands(&tools);
    out["family"] = family(hub, bot_id)?;
    Ok(out)
}

fn fold_files(tools: &[crate::store::Entry]) -> Value {
    let mut files: BTreeMap<String, FileFold> = BTreeMap::new();
    for entry in tools {
        let kind = entry.data["toolKind"].as_str().unwrap_or("other");
        let mut paths: Vec<String> = Vec::new();
        if let Some(locations) = entry.data["locations"].as_array() {
            for loc in locations {
                if let Some(path) = loc["path"].as_str().or_else(|| loc.as_str()) {
                    paths.push(path.to_owned());
                }
            }
        }
        if let Some(diffs) = entry.data["diffs"].as_array() {
            for diff in diffs {
                if let Some(path) = diff["path"].as_str() {
                    paths.push(path.to_owned());
                    let row = files.entry(path.to_owned()).or_default();
                    row.added += diff["added"].as_u64().unwrap_or(0);
                    row.removed += diff["removed"].as_u64().unwrap_or(0);
                    row.written += 1;
                }
            }
        }
        for path in paths {
            let row = files.entry(path).or_default();
            match kind {
                "read" => row.read += 1,
                "edit" | "write" => row.written += 1,
                "search" => row.searched += 1,
                _ => row.other += 1,
            }
            row.incomplete |= entry.data["locations"].as_array().is_none_or(Vec::is_empty)
                && entry.data["diffs"].as_array().is_none_or(Vec::is_empty);
        }
    }
    json!(
        files
            .into_iter()
            .take(200)
            .map(|(path, f)| json!({
                "path": path,
                "read": f.read,
                "written": f.written,
                "searched": f.searched,
                "other": f.other,
                "added": f.added,
                "removed": f.removed,
                "incomplete": f.incomplete,
            }))
            .collect::<Vec<_>>()
    )
}

#[derive(Default)]
struct FileFold {
    read: u64,
    written: u64,
    searched: u64,
    other: u64,
    added: u64,
    removed: u64,
    incomplete: bool,
}

fn fold_commands(tools: &[crate::store::Entry]) -> Value {
    let mut rows = Vec::new();
    for entry in tools {
        if entry.data["toolKind"] != "execute" {
            continue;
        }
        let started = entry.data["startedAt"].as_i64();
        let completed = entry.data["completedAt"].as_i64();
        let duration = match (started, completed) {
            (Some(a), Some(b)) if b >= a => Some(b - a),
            _ => None,
        };
        rows.push(json!({
            "title": entry.data["title"],
            "status": entry.data["status"],
            "command": entry.data["input"]["command"].as_str().or_else(|| entry.data["input"].as_str()),
            "durationMs": duration,
            "incomplete": duration.is_none(),
            "at": entry.created_at,
        }));
        if rows.len() == 200 {
            break;
        }
    }
    json!(rows)
}

fn family(hub: &Hub, bot_id: &str) -> Result<Value> {
    let Some(row) = hub.store.bot(bot_id)?.filter(|r| !r.deleted) else {
        return Ok(json!([]));
    };
    let bot = hub.bot_json(&row);
    let mut rows = vec![json!({
        "id": bot_id,
        "kind": "chat",
        "name": row.config.name,
        "context": bot.get("context").cloned().unwrap_or(Value::Null),
        "lastTurn": bot.get("lastTurn").cloned().unwrap_or(Value::Null),
    })];
    if let Some(work) = bot["work"].as_array() {
        for task in work {
            rows.push(json!({
                "id": task["id"],
                "kind": "thread",
                "name": task["title"],
                "status": task["status"],
                "context": task.get("context").cloned().unwrap_or(Value::Null),
                "plan": task.get("plan").cloned().unwrap_or(Value::Null),
                "thread": task.get("thread").cloned().unwrap_or(Value::Null),
            }));
        }
    }
    Ok(json!(rows))
}

/// Daily totals of tokens and cache for the Usage area. `days` is 1, 7 or 30.
pub fn usage_insight(store: &Store, days: i64, bot: Option<&str>) -> Result<Value> {
    let days = match days {
        1 | 7 | 30 => days,
        _ => 7,
    };
    let since = now_ms() - days * 24 * 60 * 60 * 1000;
    let rows = match bot {
        Some(bot) => store.bot_turn_usage_since(bot, since)?,
        None => store.turn_usage_since(since)?,
    };
    let mut billed = 0u64;
    let mut read = 0u64;
    let mut write = 0u64;
    let mut input = 0u64;
    let mut output = 0u64;
    let mut known = 0u64;
    let mut by_day: BTreeMap<i64, DayFold> = BTreeMap::new();
    for row in &rows {
        billed += row.cached_read + row.cached_write + row.input;
        read += row.cached_read;
        write += row.cached_write;
        input += row.input;
        output += row.output;
        if row.hit_rate.is_some() {
            known += 1;
        }
        let day = row.at / (24 * 60 * 60 * 1000);
        let fold = by_day.entry(day).or_default();
        fold.turns += 1;
        fold.read += row.cached_read;
        fold.write += row.cached_write;
        fold.input += row.input;
        fold.output += row.output;
    }
    let den = read + write + input;
    Ok(json!({
        "days": days,
        "turns": rows.len(),
        "knownTurns": known,
        "cachedReadTokens": read,
        "cachedWriteTokens": write,
        "inputTokens": input,
        "outputTokens": output,
        "billedInput": billed,
        "hitRate": (den > 0 && known > 0).then_some(read as f64 / den as f64),
        "byDay": by_day.into_iter().map(|(day, f)| json!({
            "day": day,
            "turns": f.turns,
            "cachedReadTokens": f.read,
            "cachedWriteTokens": f.write,
            "inputTokens": f.input,
            "outputTokens": f.output,
        })).collect::<Vec<_>>(),
    }))
}

#[derive(Default)]
struct DayFold {
    turns: u64,
    read: u64,
    write: u64,
    input: u64,
    output: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};

    #[test]
    fn a_known_shape_reports_hit_rate_and_an_unknown_one_does_not() {
        let usage = json!({"cachedReadTokens": 80, "cachedWriteTokens": 10, "inputTokens": 10});
        assert_eq!(hit_rate(&usage, true), Some(0.8));
        assert_eq!(hit_rate(&usage, false), None);
        assert_eq!(cache_of(Some(&usage), true), "read");
        assert_eq!(cache_of(Some(&json!({"inputTokens": 4})), true), "cold");
        assert_eq!(cache_of(None, true), "none");
    }

    #[test]
    fn bot_occupancy_is_kept_for_the_active_session_only() {
        let hub = hub();
        hub.store.save_bot(&bot("b", "B", "/tmp")).unwrap();
        record_bot(&hub, "b", "s1", 176_000, 200_000);
        assert_eq!(bot_wire(&hub.store, "b", Some("s1")), Some(json!({"used": 176_000, "size": 200_000})));
        assert_eq!(bot_read(&hub.store, "b", Some("s2")), None, "another session");
        forget_bot(&hub, "b");
        assert_eq!(bot_wire(&hub.store, "b", Some("s1")), None);
    }

    #[test]
    fn a_thread_keeps_occupancy_history_across_readings() {
        let hub = hub();
        record_thread_use(&hub, "thread-1", "s1", 100_000, 200_000);
        record_thread_use(&hub, "thread-1", "s1", 176_000, 200_000);
        let series = hub.store.occupancy_series("thread-1", "s1").unwrap();
        assert!(!series.is_empty(), "the Context sheet needs the thread's series");
        assert_eq!(series.last().unwrap()["used"], 176_000);
        assert_eq!(context_use::read(&hub.store, "thread-1"), Some((176_000, 200_000)));
    }

    #[test]
    fn a_cache_ttl_goes_out_in_minutes() {
        let hub = hub();
        hub.store
            .kv_set(
                "cache.b.s1",
                &json!({"ttl": {"warmFor": 300_000, "coldAfter": 3_600_000, "source": "claude"}}).to_string(),
            )
            .unwrap();
        assert_eq!(
            ttl_wire(&hub.store, "b", Some("s1")),
            Some(json!({"warmFor": 5, "coldAfter": 60, "source": "claude"}))
        );
    }

    #[test]
    fn a_turn_is_kept_and_folded_into_the_ledger() {
        let hub = hub();
        let usage = json!({"inputTokens": 10, "cachedReadTokens": 80, "cachedWriteTokens": 10, "outputTokens": 5});
        record_turn(&hub.store, "b", "b", "s1", "claude", Some(&usage));
        let last = hub.store.last_turn_usage("b").unwrap().unwrap();
        assert_eq!((last.cache.as_str(), last.cached_read), ("read", 80));
        let insight = usage_insight(&hub.store, 7, Some("b")).unwrap();
        assert_eq!(insight["turns"], 1);
        assert_eq!(insight["hitRate"], 0.8);
    }
}
