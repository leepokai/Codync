//! Select history after opening the destination. A requested resume is not proof of continuity.
//! The view owns no transcript: each construction reads the permitted lane again.
use super::{Actor, Entry, Lane, Store, section};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Continuing,
    Returning(i64),
    Fresh,
}

impl Destination {
    fn opened(opened: Option<&str>, resume: Option<&str>, left: impl FnOnce() -> Option<i64>) -> Self {
        match opened.filter(|id| !id.is_empty()) {
            None => Self::Fresh,
            Some(id) if Some(id) == resume => Self::Continuing,
            Some(_) => left().filter(|seq| *seq >= 0).map_or(Self::Fresh, Self::Returning),
        }
    }
}

pub(super) struct View {
    pub(super) after: i64,
    pub(super) entries: Vec<Entry>,
    pub(super) history_len: usize,
}

impl View {
    fn read(store: &Store, chat: &str, after: i64, current: &[String]) -> anyhow::Result<Self> {
        let mut entries = store.messages_after(&Lane::main(chat), after, section::MAX_MESSAGES)?;
        // A mid-turn reply can follow a live input. Keep the reply inline, but never issue
        // a range that the reader could only reproduce by adding the excluded input back.
        entries.retain(section::heard);
        let history_len = entries.iter().take_while(|e| !current.contains(&e.id)).count();
        entries.retain(|e| !current.contains(&e.id));
        Ok(Self { after, entries, history_len })
    }
}

impl Actor {
    pub(super) fn destination(&self, resume: Option<&str>) -> Destination {
        let opened = self.session_id.as_deref().filter(|_| !self.session_fresh);
        Destination::opened(opened, resume, || self.left())
    }

    pub(super) fn history_view(&self, chat: &str, since: i64) -> Option<View> {
        let current = self.relay.attempt.as_ref().map(|a| a.entries.as_slice()).unwrap_or_default();
        let after = since.max(self.fresh(chat));
        match View::read(&self.hub.store, chat, after, current) {
            Ok(view) => Some(view),
            Err(error) => {
                tracing::warn!(error = format!("{error:#}"), "could not read handoff history");
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::hub;
    use crate::store::EntryKind;
    use serde_json::json;

    #[test]
    fn only_an_open_session_can_reuse_a_cursor() {
        use Destination::{Continuing, Fresh, Returning};
        for (opened, resume, left, expected) in [
            (None, Some("old"), Some(12), Fresh),
            (None, None, Some(12), Fresh),
            (Some(""), Some(""), Some(12), Fresh),
            (Some("parked"), None, Some(-1), Fresh),
            (Some("old"), Some("old"), Some(12), Continuing),
            (Some("other"), Some("old"), None, Fresh),
            (Some("parked"), Some("old"), Some(9), Returning(9)),
            (Some("parked"), None, Some(17), Returning(17)),
        ] {
            assert_eq!(Destination::opened(opened, resume, || left), expected);
        }
    }

    #[test]
    fn a_delta_keeps_original_ids_and_revisions_but_excludes_the_live_request() {
        let hub = hub();
        let insert = |chat, status| {
            hub.store
                .insert_entry(&Lane::main(chat), EntryKind::User, 1, &json!({"text":"same","status":status}))
                .unwrap()
        };
        let reset = insert("a", "sent");
        let known = insert("a", "sent");
        insert("b", "sent");
        for status in ["queued", "cancelled", "failed"] {
            insert("a", status);
        }
        let update = insert("a", "sent");
        let current = [insert("a", "sent").id];
        let range = |after| {
            View::read(&hub.store, "a", after, &current)
                .unwrap()
                .entries
                .into_iter()
                .map(|e| (e.id, e.rev))
                .collect::<Vec<_>>()
        };
        assert_eq!(range(reset.seq), [(known.id, known.rev), (update.id.clone(), update.rev)]);
        assert_eq!(range(known.seq), [(update.id, update.rev)]);
        assert_eq!(range(update.seq), [] as [(String, i64); 0]);
    }
}
