//! The Context overlay: what this session is carrying, without a model turn.

use super::super::app::{App, LastTurn, occupancy};
use super::super::l10n::{fill, tr};
use super::super::manage::Fetched;
use super::super::md::truncate;
use super::buffer::{centered, frame_box, put, u};
use super::style::theme;
use crate::chat::work::context_use;
use crate::tui::app::ContextSheet;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use serde_json::Value;

/// A count in a few characters: 812, 42.3k, 1.2M.
pub(in crate::tui) fn compact_count(n: u64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    let (div, unit) = if n < 1_000_000 { (1000, "k") } else { (1_000_000, "M") };
    let tenths = n.saturating_mul(10).saturating_add(div / 2) / div;
    if tenths >= 1000 {
        format!("{}{unit}", n.saturating_add(div / 2) / div)
    } else if tenths.is_multiple_of(10) {
        format!("{}{unit}", tenths / 10)
    } else {
        format!("{}.{}{unit}", tenths / 10, tenths % 10)
    }
}

fn percent_of(used: u64, size: u64) -> u64 {
    context_use::percent(used, size)
}

fn hit_percent(rate: f64) -> String {
    format!("{:.0}", rate * 100.0)
}

fn occupancy_tokens(v: &Value, fallback: Option<&LastTurn>) -> Option<(u64, u64, u64, u64)> {
    let turn = &v["lastTurn"];
    if turn.is_object() {
        return Some((
            turn["cachedReadTokens"].as_u64().unwrap_or(0),
            turn["cachedWriteTokens"].as_u64().unwrap_or(0),
            turn["inputTokens"].as_u64().unwrap_or(0),
            turn["outputTokens"].as_u64().unwrap_or(0),
        ));
    }
    fallback.map(|t| (t.cached_read, t.cached_write, t.input, t.output))
}

/// The sheet's lines, from the host's `sessionContext` answer, with the bot's slim head as fallback.
pub(in crate::tui) fn context_lines(app: &App, sheet: &ContextSheet) -> Vec<String> {
    match &sheet.fetched {
        Fetched::Loading => return vec![tr("Loading…").into_owned()],
        Fetched::Failed(_) => return vec![tr("Couldn't load context").into_owned(), tr("r retries").into_owned()],
        Fetched::Loaded => {}
    }
    let v = &sheet.insight;
    let bot = sheet.thread.is_none().then(|| app.bots.get(&sheet.bot)).flatten();
    let mut lines = Vec::new();
    let head = occupancy(&v["occupancy"]).or_else(|| bot.and_then(|b| b.context));
    if let Some((used, size)) = head {
        let percent = percent_of(used, size).to_string();
        lines.push(format!(
            "{}  {}",
            fill(&tr("{percent}% full"), &[("percent", &percent)]),
            fill(&tr("{used} of {size} tokens"), &[("used", &compact_count(used)), ("size", &compact_count(size))])
        ));
    }
    let cache_line = v["lastTurn"]["cache"]
        .as_str()
        .or_else(|| v["cache"].as_str())
        .map(|cache| match cache {
            "read" => "Cache read",
            "cold" => "Cache cold",
            _ => "No cache reading",
        })
        .or_else(|| bot.and_then(|b| b.last_turn.as_ref()).map(LastTurn::cache_line))
        .unwrap_or("No cache reading");
    lines.push(tr(cache_line).into_owned());
    if let Some(rate) = v["sessionHitRate"]
        .as_f64()
        .or_else(|| v["lastTurn"]["hitRate"].as_f64())
        .or_else(|| bot.and_then(|b| b.last_turn.as_ref()).and_then(|t| t.hit_rate))
    {
        lines.push(fill(&tr("{percent}% cache hit"), &[("percent", &hit_percent(rate))]));
    }
    let turn = occupancy_tokens(v, bot.and_then(|b| b.last_turn.as_ref()));
    if let Some((read, write, input, output)) = turn {
        lines.push(format!(
            "{} read · {} write · {} in · {} out",
            compact_count(read),
            compact_count(write),
            compact_count(input),
            compact_count(output)
        ));
    }
    let ttl = bot.and_then(|b| b.cache_ttl.as_ref());
    if let Some(warm) = v["ttl"]["warmFor"].as_u64().or_else(|| ttl.and_then(|t| t.warm_for)) {
        lines.push(fill(&tr("Cache warm for {minutes} min"), &[("minutes", &warm.to_string())]));
    }
    if let Some(cold) = v["ttl"]["coldAfter"].as_u64().or_else(|| ttl.and_then(|t| t.cold_after)) {
        lines.push(format!("Cache cold after {cold} min"));
    }
    if let Some(source) = v["ttl"]["source"].as_str().or_else(|| ttl.and_then(|t| t.source.as_deref())) {
        lines.push(format!("TTL {source}"));
    }
    if let Some(n) = v["compactions"].as_u64().filter(|&n| n > 0) {
        lines.push(fill(&tr("Compacted {count} times"), &[("count", &n.to_string())]));
    }
    if let Some(bytes) = v["snapshotBytes"].as_u64() {
        lines.push(fill(&tr("Codync's instructions: {bytes} bytes"), &[("bytes", &bytes.to_string())]));
    }
    if v["rebasePending"] == true {
        lines.push(tr("Codync's instructions have changed and wait for a rebase").into_owned());
    }
    if let Some(series) = v["series"].as_array().filter(|s| !s.is_empty()) {
        lines.push(String::new());
        lines.push(tr("This session").into_owned());
        let percents: Vec<String> = series
            .iter()
            .filter_map(|p| {
                let used = p["used"].as_u64()?;
                let size = p["size"].as_u64().filter(|&s| s > 0)?;
                Some(format!("{}%", percent_of(used, size)))
            })
            .collect();
        if !percents.is_empty() {
            lines.push(percents.join(" · "));
        }
    }
    if let Some(events) = v["events"].as_array().filter(|s| !s.is_empty()) {
        lines.push(String::new());
        lines.push(tr("Window").into_owned());
        for event in events {
            if let Some(kind) = event["kind"].as_str() {
                lines.push(kind.to_owned());
            }
        }
    }
    if let Some(files) = v["files"].as_array().filter(|s| !s.is_empty()) {
        lines.push(String::new());
        lines.push(tr("Files").into_owned());
        for file in files {
            let path = file["path"].as_str().unwrap_or_default();
            let added = file["added"].as_u64().unwrap_or(0);
            let removed = file["removed"].as_u64().unwrap_or(0);
            lines.push(format!("{path}  +{added} −{removed}"));
        }
    }
    if let Some(commands) = v["commands"].as_array().filter(|s| !s.is_empty()) {
        lines.push(String::new());
        lines.push(tr("Commands").into_owned());
        for command in commands {
            let text = command["command"].as_str().or_else(|| command["title"].as_str()).unwrap_or("Command");
            lines.push(text.to_owned());
        }
    }
    if sheet.thread.is_none()
        && let Some(family) = v["family"].as_array().filter(|rows| rows.len() > 1)
    {
        lines.push(String::new());
        lines.push(tr("Family").into_owned());
        for row in family {
            let name = row["name"].as_str().or_else(|| row["id"].as_str()).unwrap_or_default();
            match occupancy(&row["context"]) {
                Some((used, size)) => {
                    let percent = percent_of(used, size).to_string();
                    lines.push(format!("{name}  {}", fill(&tr("{percent}% full"), &[("percent", &percent)])));
                }
                None => lines.push(name.to_owned()),
            }
        }
    }
    if lines.is_empty() {
        lines.push(tr("Nothing yet.").into_owned());
    }
    lines
}

fn frame(area: Rect, rows: usize) -> (Rect, usize) {
    let r = centered(area, 78, u(rows + 5).max(10).min(area.height.saturating_sub(2)));
    (r, usize::from(r.height.saturating_sub(4)))
}

/// How far the Context overlay scrolls on a screen `height` rows tall.
pub(in crate::tui) fn context_scroll_max(app: &App, sheet: &ContextSheet, height: u16) -> usize {
    let rows = context_lines(app, sheet).len();
    let (_, fits) = frame(Rect::new(0, 0, 80, height), rows);
    rows.saturating_sub(fits)
}

pub(super) fn context(buf: &mut Buffer, area: Rect, app: &App, sheet: &ContextSheet) {
    let t = theme();
    let lines = context_lines(app, sheet);
    let (r, fits) = frame(area, lines.len());
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("Context").as_ref(), t.text)));
    let top = inner.y + 1;
    let scroll = sheet.scroll.min(lines.len().saturating_sub(fits));
    for (y, line) in (top..).zip(lines.iter().skip(scroll).take(fits)) {
        let style = if line.is_empty() {
            t.dim
        } else if matches!(line.as_str(), "This session" | "Window" | "Files" | "Commands" | "Family")
            || line == tr("This session").as_ref()
            || line == tr("Window").as_ref()
            || line == tr("Files").as_ref()
            || line == tr("Commands").as_ref()
            || line == tr("Family").as_ref()
        {
            t.bold
        } else {
            t.secondary
        };
        put(buf, inner.x, y, inner.width, &truncate(line, usize::from(inner.width)), style.patch(t.panel));
    }
    let scrolls = if lines.len() > fits { "↑↓ scroll · " } else { "" };
    let retry = if matches!(sheet.fetched, Fetched::Failed(_)) { "r retries · " } else { "" };
    put(buf, inner.x, inner.bottom() - 1, inner.width, &format!("{retry}{scrolls}esc close"), t.dim.patch(t.panel));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::screen;
    use crate::tui::manage::Fetched;
    use serde_json::{Value, json};

    fn loaded(insight: Value) -> ContextSheet {
        ContextSheet { bot: "b".into(), thread: None, fetched: Fetched::Loaded, insight, scroll: 0 }
    }

    #[test]
    fn the_sheet_lists_occupancy_cache_series_events_files_commands_and_family() {
        let sheet = loaded(json!({
            "occupancy": {"used": 176_000, "size": 200_000},
            "lastTurn": {"cache": "read", "hitRate": 0.8},
            "sessionHitRate": 0.8,
            "ttl": {"warmFor": 5},
            "compactions": 2,
            "snapshotBytes": 1200,
            "series": [{"used": 50, "size": 100}, {"used": 88, "size": 100}],
            "events": [{"kind": "compaction"}],
            "files": [{"path": "src/lib.rs", "added": 3, "removed": 1}],
            "commands": [{"command": "cargo test"}],
            "family": [
                {"id": "b", "name": "Bot", "context": {"used": 176_000, "size": 200_000}},
                {"id": "t", "name": "Fix login", "context": {"used": 10, "size": 100}},
            ],
        }));
        let app = crate::tui::app::test_app();
        let lines = context_lines(&app, &sheet);
        let text = lines.join("\n");
        assert!(text.contains("88% full"), "{text}");
        assert!(text.contains("176k of 200k tokens"), "{text}");
        assert!(text.contains("Cache read"), "{text}");
        assert!(text.contains("80% cache hit"), "{text}");
        assert!(text.contains("Cache warm for 5 min"), "{text}");
        assert!(text.contains("50% · 88%"), "{text}");
        assert!(text.contains("compaction"), "{text}");
        assert!(text.contains("src/lib.rs"), "{text}");
        assert!(text.contains("cargo test"), "{text}");
        assert!(text.contains("Fix login"), "{text}");
    }

    #[tokio::test]
    async fn a_failed_load_says_so() {
        let sheet = ContextSheet {
            bot: "b".into(),
            thread: None,
            fetched: Fetched::Failed("offline".into()),
            insight: Value::Null,
            scroll: 0,
        };
        let app = crate::tui::app::test_app();
        let area = Rect::new(0, 0, 80, 24);
        let drawn = screen(area, |buf| context(buf, area, &app, &sheet));
        let text = drawn.join("\n");
        assert!(text.contains("Couldn't load context"), "{text}");
    }
}
