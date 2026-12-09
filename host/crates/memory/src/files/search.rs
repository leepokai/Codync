//! `search_memory`: lines of the live files that hold the query's words, the lines with the most words first.

use rusqlite::{Connection, params};
use serde::Serialize;

use super::{MAIN, layer_of};
use crate::store::Result;

/// At most this many words of a query count, as in `search_history`.
const TERMS: usize = 8;

/// A line of a live file that contains a search.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub bot: Option<String>,
    pub name: String,
    /// 1-based.
    pub line: usize,
    pub text: String,
}

/// The distinct lowercase words of `query` a search looks for, at most [`TERMS`] of them.
pub fn terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for term in query.to_lowercase().split_whitespace() {
        if terms.len() == TERMS {
            break;
        }
        if !terms.iter().any(|t| t == term) {
            terms.push(term.to_owned());
        }
    }
    terms
}

/// Lines of the live files a bot sees (its own, and the shared ones when it uses them) that contain a word of
/// `query`, ignoring case: the lines with the most of its words first, then those whose note's name holds more of
/// them, then in file order.
pub fn search(conn: &Connection, bot: &str, shared: bool, query: &str, limit: usize) -> Result<Vec<Hit>> {
    let terms = terms(query);
    if terms.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT f.bot, f.name, v.content FROM memory_files f JOIN memory_file_versions v ON v.id = f.version
         WHERE f.hash != '' AND (f.bot = ?1 OR (?2 AND f.bot = '')) ORDER BY f.bot = '', f.name",
    )?;
    let rows = stmt.query_map(params![bot, shared], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?))
    })?;
    let mut ranked = Vec::new();
    for row in rows {
        let (owner, name, content) = row?;
        let topic = if name == MAIN { String::new() } else { name.trim_end_matches(".md").to_lowercase() };
        let in_name: Vec<bool> = terms.iter().map(|t| topic.contains(t.as_str())).collect();
        for (i, line) in content.unwrap_or_default().lines().enumerate() {
            let lower = line.to_lowercase();
            let in_line: Vec<bool> = terms.iter().map(|t| lower.contains(t.as_str())).collect();
            let words = in_line.iter().filter(|w| **w).count();
            if words == 0 {
                continue;
            }
            let with_name = in_line.iter().zip(&in_name).filter(|(l, n)| **l || **n).count();
            let hit = Hit { bot: layer_of(owner.clone()), name: name.clone(), line: i + 1, text: line.to_owned() };
            ranked.push((words, with_name, hit));
        }
    }
    // Stable, so lines that rank the same keep their file order.
    ranked.sort_by_key(|(words, with_name, _)| std::cmp::Reverse((*words, *with_name)));
    Ok(ranked.into_iter().take(limit).map(|(.., hit)| hit).collect())
}
