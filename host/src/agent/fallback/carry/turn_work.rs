//! Structured summary of what a failed attempt already did in the running turn, for the next agent taking over
//! (`carry::takeover`). Keeps the handoff compact and high-signal: changed files (reusing `ledger`), concise
//! single-line deduplicated commands (with Claude Code's description when present, failed first), other non-read
//! actions, messages sent to the user, and recent real progress notes (skipping streamed quota/limit notices).

use super::super::reason;
use super::ledger::{self, Ended, FILES, LINE, one_line};
use crate::store::Entry;
use codync_agent::acp::truncate;

/// Caps per section beside the ledger's; anything beyond is counted ("- and N more").
const COMMANDS: usize = 8;
const OTHER: usize = 6;
const INSPECTED: usize = 5;
const NOTES: usize = 3;
/// Longest progress note quoted, in bytes.
const NOTE_QUOTE: usize = 600;
/// Longest user-facing message quoted, in bytes.
const SENT_QUOTE: usize = 2_000;

/// Summarizes what one failed attempt did this turn: its `tools` (oldest first), the messages it `sent` the user,
/// and its streamed progress `notes` (oldest first). `None` when it did nothing worth passing on.
pub fn so_far(tools: &[Entry], sent: &[String], notes: &[String]) -> Option<String> {
    let work: Vec<&Entry> = tools.iter().filter(|e| e.data["bookkeeping"] != true).collect();
    let files = ledger::files(work.iter().rev().copied());
    let commands = summarize_commands(&work);
    let other = summarize_other(&work);
    let inspected = if files.is_empty() && commands.is_empty() && other.is_empty() {
        summarize_inspected(&work)
    } else {
        Vec::new()
    };

    let mut sections = Vec::new();
    if let Some(s) = ledger::section("Files changed:", files.iter().map(ledger::Changed::line), FILES) {
        sections.push(s);
    }
    if let Some(s) = ledger::section("Commands run:", commands.iter().map(ActionLine::render), COMMANDS) {
        sections.push(s);
    }
    if let Some(s) = ledger::section("Other actions:", other.iter().map(ActionLine::render), OTHER) {
        sections.push(s);
    }
    if let Some(s) = ledger::section("Inspected:", inspected.iter().map(ActionLine::render), INSPECTED) {
        sections.push(s);
    }
    if !sent.is_empty() {
        let lines: Vec<String> =
            sent.iter().map(|m| format!("- \"{}\"", truncate(super::checked(m.trim()), SENT_QUOTE))).collect();
        sections.push(format!("Told the user:\n{}", lines.join("\n")));
    }
    let real_notes: Vec<&str> =
        notes.iter().map(|n| n.trim()).filter(|n| !n.is_empty() && !reason::is_limit_notice(n)).collect();
    if !real_notes.is_empty() {
        let shown = &real_notes[real_notes.len().saturating_sub(NOTES)..];
        let lines: Vec<String> =
            shown.iter().map(|n| format!("- \"{}\"", truncate(super::checked(n), NOTE_QUOTE))).collect();
        let heading = if shown.len() == 1 { "Last progress note:" } else { "Recent progress notes:" };
        sections.push(format!("{heading}\n{}", lines.join("\n")));
    }

    (!sections.is_empty()).then(|| sections.join("\n"))
}

struct ActionLine {
    key: String,
    label: String,
    ended: Ended,
    count: usize,
}

impl ActionLine {
    fn render(&self) -> String {
        let label = truncate(super::checked(&self.label), LINE);
        let repeat = if self.count > 1 { format!(" (×{})", self.count) } else { String::new() };
        self.ended.listed(&format!("{label}{repeat}"))
    }
}

/// `actions` with the failed and unfinished ones first, each group in its order.
fn failed_first(actions: Vec<ActionLine>) -> Vec<ActionLine> {
    let (bad, ok): (Vec<_>, Vec<_>) = actions.into_iter().partition(|a| a.ended != Ended::Completed);
    bad.into_iter().chain(ok).collect()
}

/// Inserts or updates a deduplicated action entry (iterated newest first so the newest status & label win).
fn record_action(out: &mut Vec<ActionLine>, key: String, label: String, ended: Ended) {
    if key.is_empty() || label.is_empty() {
        return;
    }
    if let Some(existing) = out.iter_mut().find(|a| a.key == key) {
        existing.count += 1;
    } else {
        out.push(ActionLine { key, label, ended, count: 1 });
    }
}

/// Commands (`toolKind == "execute"`), newest first, deduplicated by normalized command, failed/unfinished first.
/// Uses the agent's own 1-line `input.description` (Claude Code's Bash description) ahead of the command when present.
fn summarize_commands(work: &[&Entry]) -> Vec<ActionLine> {
    let mut out = Vec::new();
    for entry in work.iter().rev().filter(|e| e.data["toolKind"] == "execute") {
        let cmd = one_line(entry.data["title"].as_str().unwrap_or_default());
        if cmd.is_empty() {
            continue;
        }
        let desc = entry.data["input"]["description"].as_str().map(one_line).filter(|d| !d.is_empty());
        let label = match desc {
            Some(d) if d != cmd => format!("{d}: {cmd}"),
            _ => cmd.clone(),
        };
        record_action(&mut out, cmd, label, Ended::of(entry));
    }
    failed_first(out)
}

/// Non-read, non-execute actions not already listed under `Files changed` (MCP calls, subagents, web fetches, edits
/// without diffs, failed edits), newest first, failed/unfinished first.
fn summarize_other(work: &[&Entry]) -> Vec<ActionLine> {
    let mut out = Vec::new();
    for entry in work.iter().rev() {
        let kind = entry.data["toolKind"].as_str().unwrap_or("other");
        if matches!(kind, "execute" | "read" | "search" | "think") {
            continue;
        }
        let ended = Ended::of(entry);
        let has_diffs = entry.data["diffs"].as_array().is_some_and(|d| !d.is_empty());
        if ended == Ended::Completed && has_diffs {
            continue;
        }
        let raw = entry.data["tool"]["title"].as_str().or_else(|| entry.data["title"].as_str()).unwrap_or_default();
        let label = one_line(raw);
        record_action(&mut out, label.clone(), label, ended);
    }
    failed_first(out)
}

/// Read/search calls when the turn made no edits, commands or other actions yet, newest first.
fn summarize_inspected(work: &[&Entry]) -> Vec<ActionLine> {
    let mut out = Vec::new();
    for entry in work.iter().rev() {
        let kind = entry.data["toolKind"].as_str().unwrap_or("other");
        if !matches!(kind, "read" | "search") {
            continue;
        }
        let label = one_line(entry.data["title"].as_str().unwrap_or_default());
        record_action(&mut out, label.clone(), label, Ended::of(entry));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::EntryKind;
    use serde_json::json;

    fn tool(seq: i64, data: serde_json::Value) -> Entry {
        Entry {
            id: format!("t{seq}"),
            seq,
            bot_id: "b".into(),
            rev: seq,
            kind: EntryKind::Tool.as_str().into(),
            turn: 1,
            data,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn collapses_multiline_scripts_deduplicates_commands_and_skips_quota_notices() {
        let heredoc = "cd /repo\ncat > shot.ts <<'E'\nline1\nline2\nE\nnpm run e2e";
        let tools = vec![
            tool(
                1,
                json!({
                    "title": "Edit src/McpCard.tsx",
                    "toolKind": "edit",
                    "status": "completed",
                    "diffs": [{"path": "src/McpCard.tsx", "isNew": false}],
                }),
            ),
            tool(
                2,
                json!({
                    "title": heredoc,
                    "toolKind": "execute",
                    "status": "completed",
                    "input": {"description": "Capture MCP screenshot"},
                }),
            ),
            tool(
                3,
                json!({
                    "title": heredoc,
                    "toolKind": "execute",
                    "status": "completed",
                    "input": {"description": "Capture MCP screenshot"},
                }),
            ),
            tool(
                4,
                json!({
                    "title": "cargo test",
                    "toolKind": "execute",
                    "status": "failed",
                }),
            ),
            tool(
                5,
                json!({
                    "title": "Read /tmp/mcp.png",
                    "toolKind": "read",
                    "status": "completed",
                }),
            ),
            tool(
                6,
                json!({
                    "title": "mcp__memory__edit_memory",
                    "toolKind": "other",
                    "status": "completed",
                    "bookkeeping": true,
                }),
            ),
        ];
        let notes = vec![
            "Finished MCP card UI and i18n updates.".to_owned(),
            "Running cargo test next.".to_owned(),
            "You've hit your 5-hour limit · resets 3:50am (Asia/Taipei)".to_owned(),
        ];

        let summary = so_far(&tools, &[], &notes).expect("summary");
        assert!(summary.contains("Files changed:\n- src/McpCard.tsx (modified)"), "{summary}");
        assert!(summary.contains("Commands run:\n- cargo test (failed)\n- Capture MCP screenshot:"), "{summary}");
        assert!(summary.contains("(×2)"), "repeated command is counted once: {summary}");
        assert!(!summary.lines().any(|l| l == "line1" || l == "line2"), "multiline script collapsed: {summary}");
        assert!(!summary.contains("Read /tmp/mcp.png"), "read noise omitted when real work exists: {summary}");
        assert!(!summary.contains("edit_memory"), "bookkeeping omitted: {summary}");
        assert!(summary.contains("Finished MCP card UI") && summary.contains("Running cargo test next."), "{summary}");
        assert!(!summary.contains("5-hour limit"), "quota error never shown as progress note: {summary}");
    }

    #[test]
    fn a_withheld_note_keeps_the_other_actions_visible() {
        let note = format!("{}ghp_{}", "x ".repeat(NOTE_QUOTE / 2 - 5), "R8xK2mP9qL4vN7wT3yH6jB1cF5dG0sA2eZ8u");
        let text = so_far(&[], &["Check the receipt.".into()], &[note]).unwrap();
        assert!(text.contains("Check the receipt.") && text.contains("[withheld]"));
        assert!(!text.contains("ghp_"));
    }

    #[test]
    fn read_only_turn_lists_inspected_files() {
        let tools = vec![
            tool(1, json!({"title": "Read src/a.rs", "toolKind": "read", "status": "completed"})),
            tool(2, json!({"title": "Read src/a.rs", "toolKind": "read", "status": "completed"})),
            tool(3, json!({"title": "Grep fallback", "toolKind": "search", "status": "completed"})),
        ];
        let summary = so_far(&tools, &[], &[]).expect("inspected summary");
        assert!(summary.contains("Inspected:\n- Grep fallback\n- Read src/a.rs (×2)"), "{summary}");
    }

    #[test]
    fn empty_or_limit_only_turn_returns_none() {
        let notes = vec!["Usage Limit Reached\nQuota exceeded".to_owned()];
        assert_eq!(so_far(&[], &[], &notes), None);
    }

    #[test]
    fn progress_note_mentioning_usage_limit_in_middle_is_kept() {
        let notes = vec!["Fixed the usage limit fallback test in carry.rs.".to_owned()];
        let summary = so_far(&[], &[], &notes).expect("real note kept");
        assert!(summary.contains("Last progress note:\n- \"Fixed the usage limit fallback test"), "{summary}");
    }
}
