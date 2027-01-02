//! What a step was asked and what it returned, whole, where its entry keeps only the start (`agent::bot::step_texts`).
//! Kept beside the entry and gone with it; never part of what a client is sent.

use super::entries::NOT_REMOVED;
use super::model::thread_ids;
use super::{Store, logged};
use crate::LockExt;
use anyhow::Result;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use rusqlite::{OptionalExtension as _, params};
use std::io::Write;

/// The table, made with the others (`Store::open`): nothing older changes, so the schema stays. Whatever deletes an
/// entry (a thread, a bot, a workflow's log) deletes its texts in the same statement, in an older host too: the SQLite
/// built in enforces foreign keys.
pub(super) const TABLES: &str = "CREATE TABLE IF NOT EXISTS step_texts(
        entry INTEGER NOT NULL REFERENCES entries(seq) ON DELETE CASCADE, part TEXT NOT NULL,
        at INTEGER NOT NULL, left_out INTEGER NOT NULL, body BLOB NOT NULL, PRIMARY KEY(entry, part));
     CREATE INDEX IF NOT EXISTS step_texts_at ON step_texts(at);";

/// One of a step's two long texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepPart {
    /// What it was asked: the call's arguments as JSON.
    Input,
    Output,
}

impl StepPart {
    fn as_str(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Output => "output",
        }
    }
}

/// A step's text as it is kept: all of it, or its start and its end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepText {
    pub text: String,
    /// How many bytes of its middle aren't kept.
    pub left_out: usize,
}

impl Store {
    /// Keeps `part` of the step whose entry is `seq`, in place of what was kept of it; none: nothing is kept. An entry
    /// that is gone or was taken back keeps nothing.
    pub fn set_step_text(&self, seq: i64, part: StepPart, text: Option<&StepText>) -> Result<()> {
        let Some(StepText { text, left_out }) = text else {
            let gone = "DELETE FROM step_texts WHERE entry = ?1 AND part = ?2";
            self.db.locked().execute(gone, params![seq, part.as_str()])?;
            return Ok(());
        };
        let mut body = ZlibEncoder::new(Vec::new(), Compression::default());
        body.write_all(text.as_bytes())?;
        let (body, left_out) = (body.finish()?, i64::try_from(*left_out)?);
        self.db.locked().execute(
            &format!(
                "INSERT INTO step_texts(entry, part, at, left_out, body)
                 SELECT seq, ?2, created_at, ?3, ?4 FROM entries WHERE seq = ?1 AND {NOT_REMOVED}
                 ON CONFLICT(entry, part) DO UPDATE SET left_out = excluded.left_out, body = excluded.body"
            ),
            params![seq, part.as_str(), left_out, body],
        )?;
        Ok(())
    }

    /// What is kept of `part` of the step whose entry is `seq`.
    pub fn step_text(&self, seq: i64, part: StepPart) -> Option<StepText> {
        let sql = "SELECT body, left_out FROM step_texts WHERE entry = ?1 AND part = ?2";
        let row = |r: &rusqlite::Row<'_>| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(1)?));
        let kept = self.db.locked().query_row(sql, params![seq, part.as_str()], row).optional();
        let (body, left_out) = logged("step_text", kept).flatten()?;
        let text = std::io::read_to_string(ZlibDecoder::new(&*body))
            .inspect_err(|error| tracing::warn!(error = format!("{error:#}"), "couldn't unpack a step's text"))
            .ok()?;
        Some(StepText { text, left_out: usize::try_from(left_out).unwrap_or_default() })
    }

    /// Keeps nothing any more of the step whose entry is `seq`.
    pub fn drop_step_texts(&self, seq: i64) -> Result<()> {
        self.db.locked().execute("DELETE FROM step_texts WHERE entry = ?1", [seq])?;
        Ok(())
    }

    /// Lets go of the texts of the steps made before `before` in every chat that stays (a bot's, a group's, a page's):
    /// a thread's go when it does.
    pub fn drop_step_texts_before(&self, before: i64) -> Result<()> {
        let sql = format!(
            "DELETE FROM step_texts WHERE at < ?1
               AND (SELECT {} FROM entries WHERE seq = step_texts.entry) IS NOT 1",
            thread_ids("bot_id")
        );
        self.db.locked().execute(&sql, [before])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_store;
    use crate::store::{Entry, EntryKind, Lane};
    use serde_json::json;

    fn step(s: &Store, chat: &str) -> Entry {
        s.insert_entry(&Lane::main(chat), EntryKind::Tool, 2, &json!({"title": "cargo test"})).unwrap()
    }

    fn whole(text: &str) -> StepText {
        StepText { text: text.to_owned(), left_out: 0 }
    }

    #[test]
    fn a_steps_text_goes_with_the_chat_it_is_in() {
        let s = temp_store();
        let (thread, other) = (step(&s, "thread-1"), step(&s, "b1"));
        for e in [&thread, &other] {
            s.set_step_text(e.seq, StepPart::Input, Some(&whole("{}"))).unwrap();
            s.set_step_text(e.seq, StepPart::Output, Some(&whole("all of it"))).unwrap();
        }
        s.delete_bot("thread-1").unwrap();
        assert_eq!(s.step_text(thread.seq, StepPart::Input), None);
        assert_eq!(s.step_text(thread.seq, StepPart::Output), None);
        assert_eq!(s.step_text(other.seq, StepPart::Output), Some(whole("all of it")));
        // What its agent still says of it finds no entry.
        s.set_step_text(thread.seq, StepPart::Output, Some(&whole("late"))).unwrap();
        assert_eq!(s.step_text(thread.seq, StepPart::Output), None);
    }

    #[test]
    fn a_step_a_rewind_takes_back_keeps_no_text_then_or_later() {
        let s = temp_store();
        let before = step(&s, "b1");
        let asked = s.insert_entry(&Lane::main("b1"), EntryKind::User, 2, &json!({"text": "go"})).unwrap();
        let after = step(&s, "b1");
        for e in [&before, &after] {
            s.set_step_text(e.seq, StepPart::Output, Some(&whole("all of it"))).unwrap();
        }
        s.rewind_entries("b1", asked.seq, asked.turn).unwrap();
        assert_eq!(s.step_text(after.seq, StepPart::Output), None);
        s.set_step_text(after.seq, StepPart::Output, Some(&whole("the result came after"))).unwrap();
        assert_eq!(s.step_text(after.seq, StepPart::Output), None);
        assert_eq!(s.step_text(before.seq, StepPart::Output), Some(whole("all of it")));
    }
}
