//! A bot's Library (`docs/features/artifacts.md`): the artifacts it published and the files shared in its chat,
//! newest first; also the newest titles artifact cards show, and opening or saving an artifact.

mod exports;

pub(in crate::tui) use exports::ArtifactExports;

use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

use super::super::app::{App, Editor, Entry, Overlay};
use super::super::net::artifacts::ArtifactTo;
use super::{Fields, Input, Library, Page, Reply, Submit};
use crate::analytics::reported::Reported;
use crate::chat::artifacts::Artifact;
use crate::chat::files::SharedFile;

/// One row of a Library (`library {botId}`).
#[derive(Clone, Debug)]
pub enum LibraryItem {
    Artifact(Artifact),
    /// A file the bot shared (`readFile`).
    File {
        entry: String,
        file: SharedFile,
        at: i64,
    },
    /// A file the user attached (`readUpload`).
    Attachment {
        id: String,
        name: String,
        size: u64,
        at: i64,
    },
}

/// The newest artifact details for the cards, and the bots whose Library was requested for them.
#[derive(Default)]
pub struct ArtifactTitles {
    artifacts: HashMap<String, KnownArtifact>,
    asked: HashSet<String>,
    retry: HashSet<String>,
}

struct KnownArtifact {
    artifact: Artifact,
    // A reconnect can move an artifact's revision backward without rewinding the stream.
    connection: u64,
}

impl KnownArtifact {
    fn is_newer_than(&self, other: &Artifact, connection: u64) -> bool {
        self.connection == connection
            && if self.artifact.rev > 0 && other.rev > 0 {
                self.artifact.rev > other.rev
            } else {
                self.artifact.updated_at > other.updated_at
            }
    }

    fn title_revision_regressed(&self, other: &Artifact, connection: u64) -> bool {
        self.connection != connection
            && other.rev > 0
            && self.artifact.rev > other.rev
            && self.artifact.title != other.title
    }
}

impl ArtifactTitles {
    fn remember(&mut self, artifact: &Artifact, connection: u64) {
        self.artifacts.insert(artifact.id.clone(), KnownArtifact { artifact: artifact.clone(), connection });
    }
}

impl LibraryItem {
    fn parse(v: &Value) -> Option<Self> {
        let at = v["at"].as_i64().unwrap_or_default();
        let file = &v["file"];
        match v["kind"].as_str()? {
            "artifact" => serde_json::from_value(v["artifact"].clone()).ok().map(Self::Artifact),
            "file" => Some(Self::File {
                entry: v["entryId"].as_str()?.to_owned(),
                file: serde_json::from_value(file.clone()).ok()?,
                at,
            }),
            "attachment" => Some(Self::Attachment {
                id: file["id"].as_str()?.to_owned(),
                name: file["name"].as_str()?.to_owned(),
                size: file["size"].as_u64().unwrap_or_default(),
                at,
            }),
            _ => None,
        }
    }

    /// When it was published or shared (epoch ms): the list's order.
    pub fn at(&self) -> i64 {
        match self {
            Self::Artifact(a) => a.updated_at,
            Self::File { at, .. } | Self::Attachment { at, .. } => *at,
        }
    }
}

impl App {
    pub fn open_library(&mut self) {
        let Some(b) = self.bot().filter(|b| !b.group) else {
            self.flash("The Library belongs to a bot, not a group");
            return;
        };
        let bot = b.id.clone();
        let mut cached = if self.online { Vec::new() } else { self.offline_library_artifacts(&bot) };
        let items = if cached.is_empty() {
            self.ask_library(&bot);
            None
        } else {
            self.artifact_titles.retry.insert(bot.clone());
            cached.sort_by_key(|item| std::cmp::Reverse(item.at()));
            Some(cached)
        };
        self.overlays.push(Overlay::Library(Library { bot, items, cursor: 0 }));
    }

    fn ask_library(&self, bot: &str) {
        self.sheet("library", json!({"botId": bot}), self.library_reply(bot));
    }

    pub(super) fn library_reply(&self, bot: &str) -> Reply {
        Reply::Library { bot: bot.to_owned(), epoch: self.mirror_epoch(), connection: self.rpc_mirror_connection() }
    }

    pub(in crate::tui) fn resume_library_replies(&mut self) {
        if self.rpc_mirror_connection().is_some() {
            for bot in std::mem::take(&mut self.artifact_titles.retry) {
                self.ask_library(&bot);
            }
        }
    }

    pub(in crate::tui) fn rewind_library(&mut self) {
        self.discard_artifact_exports();
        self.artifact_titles = ArtifactTitles::default();
        for overlay in &mut self.overlays {
            if let Overlay::Library(library) = overlay {
                library.items = None;
            }
        }
    }

    pub(in crate::tui) fn reload_open_libraries(&self) {
        for overlay in &self.overlays {
            if let Overlay::Library(library) = overlay
                && library.items.is_none()
            {
                self.ask_library(&library.bot);
            }
        }
    }

    pub(in crate::tui) fn library_key(&mut self, mut l: Library, k: KeyEvent) -> Option<Overlay> {
        if let Some(page) = Page::Library.step(k) {
            self.open_page(page);
            return None;
        }
        let n = l.items.as_ref().map_or(0, Vec::len);
        let current = l.items.as_ref().and_then(|v| v.get(l.cursor)).cloned();
        let bot = l.bot.clone();
        match (k.code, current) {
            (KeyCode::Esc | KeyCode::Char('q' | 'L'), _) => return None,
            (KeyCode::Down | KeyCode::Char('j'), _) => l.cursor = (l.cursor + 1).min(n.saturating_sub(1)),
            (KeyCode::Up | KeyCode::Char('k'), _) => l.cursor = l.cursor.saturating_sub(1),
            (KeyCode::Enter | KeyCode::Char('o'), Some(LibraryItem::Artifact(a))) => {
                self.fetch_artifact(&bot, &a.id, ArtifactTo::Browser);
            }
            (KeyCode::Enter | KeyCode::Char('o'), Some(_)) => self.flash("f saves it to Downloads"),
            (KeyCode::Char('f'), Some(item)) => self.save_item(&bot, item),
            (KeyCode::Char('r'), Some(LibraryItem::Artifact(a))) => {
                self.overlays.push(Overlay::Library(l));
                self.overlays.push(Overlay::Fields(Box::new(rename_fields(bot, a.id, &a.title))));
                return None;
            }
            (KeyCode::Char('r'), Some(_)) => self.flash("Only artifacts can be renamed"),
            _ => {}
        }
        Some(Overlay::Library(l))
    }

    /// `f`: saves the row to Downloads, or stops the download running.
    fn save_item(&mut self, bot: &str, item: LibraryItem) {
        if self.cancel_download() {
            return;
        }
        match item {
            LibraryItem::Artifact(a) => self.fetch_artifact(bot, &a.id, ArtifactTo::Downloads),
            LibraryItem::File { entry, file, .. } => self.download_shared(entry, file),
            LibraryItem::Attachment { id, name, .. } => self.save_uploads(bot, vec![(id, name)]),
        }
    }

    /// A card's title: the newest one known (a rename or a publish since), else the card's own.
    pub(in crate::tui) fn artifact_title(&self, e: &Entry) -> Option<String> {
        let card = &e.data["artifact"];
        let id = card["id"].as_str()?;
        let title = self
            .artifact_titles
            .artifacts
            .get(id)
            .map_or_else(|| card["title"].as_str().unwrap_or_default(), |known| known.artifact.title.as_str());
        Some(title.to_owned())
    }

    /// A new entry in `bot`'s chat. One that adds to its Library (an artifact card, a message with files)
    /// reads an open Library again. An artifact card also reads it once a run, so every card of an artifact
    /// shows its newest title (a card keeps the title it was posted with).
    pub(in crate::tui) fn entry_added(&mut self, bot: &str, e: &Entry) {
        let open = self.overlays.iter().any(|o| matches!(o, Overlay::Library(l) if l.bot == bot));
        let first_card = e.artifact().is_some() && !self.artifact_titles.asked.contains(bot);
        if open && adds_to_library(e) || first_card {
            self.artifact_titles.asked.insert(bot.to_owned());
            self.ask_library(bot);
        }
    }

    /// A fetched Library: shown, and its artifacts' titles kept for their cards.
    pub(super) fn library_loaded(&mut self, bot: &str, asked_on: Option<u64>, value: &Value) {
        let connection = self.mirror_connection();
        let mut rev = 0;
        let mut title_revision_regressed = false;
        let mut items: Vec<_> =
            value["items"].as_array().into_iter().flatten().filter_map(LibraryItem::parse).collect();
        for item in &mut items {
            let LibraryItem::Artifact(a) = item else { continue };
            if let Some(known) = self.artifact_titles.artifacts.get(&a.id) {
                if known.is_newer_than(a, connection) {
                    *a = known.artifact.clone();
                    continue;
                }
                title_revision_regressed |= known.title_revision_regressed(a, connection);
            }
            rev = rev.max(a.rev);
        }
        if asked_on != Some(connection) || !self.send_receipts.accept_library_revision(connection, rev) {
            self.artifact_titles.retry.insert(bot.to_owned());
            self.resume_library_replies();
            return;
        }
        self.artifact_titles.retry.remove(bot);
        for item in &items {
            if let LibraryItem::Artifact(a) = item {
                self.artifact_exports.retain_version(a);
                self.artifact_titles.remember(a, connection);
            }
        }
        self.artifact_exports.keep_library_artifacts(bot, &items);
        if title_revision_regressed {
            self.track(Reported::LibraryTitleRevisionRegressed);
        }
        items.sort_by_key(|item| std::cmp::Reverse(item.at()));
        for o in &mut self.overlays {
            if let Overlay::Library(l) = o
                && l.bot == bot
            {
                l.cursor = l.cursor.min(items.len().saturating_sub(1));
                l.items = Some(items.clone());
            }
        }
    }

    /// An `artifact` event (a publish or a rename): its cards' title, and the open Library lists it first.
    pub(in crate::tui) fn artifact_changed(&mut self, v: &Value) {
        let Ok(artifact) = serde_json::from_value::<Artifact>(v.clone()) else { return };
        self.remember_artifact(&artifact);
    }

    fn remember_artifact(&mut self, artifact: &Artifact) {
        let connection = self.mirror_connection();
        let known = self.artifact_titles.artifacts.get(&artifact.id);
        if known.is_some_and(|known| known.is_newer_than(artifact, connection)) {
            return;
        }
        let title_revision_regressed = known.is_some_and(|known| known.title_revision_regressed(artifact, connection));
        self.artifact_exports.retain_version(artifact);
        self.artifact_titles.remember(artifact, connection);
        if title_revision_regressed {
            self.track(Reported::LibraryTitleRevisionRegressed);
        }
        for o in &mut self.overlays {
            let Overlay::Library(l) = o else { continue };
            let Some(items) = l.items.as_mut().filter(|_| l.bot == artifact.bot_id) else { continue };
            items.retain(|x| !matches!(x, LibraryItem::Artifact(a) if a.id == artifact.id));
            items.push(LibraryItem::Artifact(artifact.clone()));
            items.sort_by_key(|x| std::cmp::Reverse(x.at()));
        }
    }
}

/// Whether an entry puts something in its chat's Library: an artifact card, or a message with files the
/// bot shared or the user attached.
fn adds_to_library(e: &Entry) -> bool {
    e.artifact().is_some()
        || ["files", "attachments"].iter().any(|k| e.data[*k].as_array().is_some_and(|a| !a.is_empty()))
}

/// `r` on an artifact: its title in a field of its own.
fn rename_fields(bot: String, artifact: String, title: &str) -> Fields {
    Fields {
        title: "Rename artifact".into(),
        note: String::new(),
        choices: vec![],
        choice: 0,
        inputs: vec![Input {
            name: "title".into(),
            label: "Artifact title".into(),
            secret: false,
            required: true,
            multiline: false,
            placeholder: String::new(),
            ed: Editor::with(title),
        }],
        cursor: 0,
        error: None,
        saving: false,
        submit: Submit::RenameArtifact { bot, artifact },
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::app::Msg;
    use super::*;

    fn artifact(id: &str, title: &str, updated_at: i64) -> Value {
        json!({"id": id, "botId": "bot", "title": title, "size": 1, "sha256": "0".repeat(64),
               "createdAt": 0, "updatedAt": updated_at})
    }

    #[test]
    fn artifact_cards_and_messages_with_files_add_to_the_library() {
        let entry = |kind: &str, data: Value| {
            Entry::parse(&json!({"id": "e", "botId": "bot", "seq": 1, "kind": kind, "data": data})).expect("parses").1
        };
        let card = json!({"text": "Artifact: A", "final": true, "artifact": {"id": "a", "title": "A", "updatedAt": 1}});
        assert!(adds_to_library(&entry("agent", card)));
        let file = json!({"name": "a.csv", "id": "f", "size": 1, "sha256": ""});
        assert!(adds_to_library(&entry("agent", json!({"text": "", "final": true, "files": [file]}))));
        let attachment = json!({"id": "u", "name": "b.png", "size": 1});
        assert!(adds_to_library(&entry("user", json!({"text": "look", "attachments": [attachment]}))));
        assert!(!adds_to_library(&entry("user", json!({"text": "hi", "attachments": []}))));
        assert!(!adds_to_library(&entry("agent", json!({"text": "Done.", "final": true}))));
        assert!(!adds_to_library(&entry("tool", json!({"artifact": {"id": "a"}}))), "only a final reply is a card");
    }

    #[tokio::test]
    async fn artifact_events_rename_cards_and_move_the_artifact_to_the_top() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "bot", "name": "Artifacts"}})));
        let card = Entry::parse(&json!({"id": "e", "botId": "bot", "seq": 1, "kind": "agent",
            "data": {"text": "Artifact: Old", "final": true, "artifact": {"id": "a", "title": "Old", "updatedAt": 1}}}))
        .expect("a card parses")
        .1;
        assert_eq!(app.artifact_title(&card).as_deref(), Some("Old"));
        app.overlays.push(Overlay::Library(Library { bot: "bot".into(), items: None, cursor: 0 }));
        let file = json!({"id": "x", "name": "a.csv", "size": 9, "sha256": "0".repeat(64)});
        app.library_loaded(
            "bot",
            app.rpc_mirror_connection(),
            &json!({"items": [
                {"kind": "file", "at": 3, "entryId": "f", "file": file},
                {"kind": "attachment", "at": 2, "entryId": "u", "file": {"id": "y", "name": "b.png", "size": 4}},
                {"kind": "artifact", "at": 1, "artifact": artifact("a", "Old", 1)},
                {"kind": "unknown", "at": 0},
            ]}),
        );
        app.on_msg(Msg::Event(json!({"type": "artifact", "artifact": artifact("a", "New", 9)})));
        assert_eq!(app.artifact_title(&card).as_deref(), Some("New"), "the newest title");
        let Some(Overlay::Library(l)) = app.overlays.last() else { panic!("the Library stays open") };
        let rows: Vec<String> = l
            .items
            .iter()
            .flatten()
            .map(|item| match item {
                LibraryItem::Artifact(a) => format!("artifact {}", a.title),
                LibraryItem::File { file, .. } => format!("file {}", file.name),
                LibraryItem::Attachment { name, .. } => format!("attachment {name}"),
            })
            .collect();
        assert_eq!(rows, ["artifact New", "file a.csv", "attachment b.png"]);
        assert_eq!(app.send_receipts.begin_request().1.library, 0, "legacy rows carry no revision evidence");
    }

    fn revised_artifact(title: &str, at: i64, rev: i64) -> Value {
        let mut row = artifact("a", title, at);
        row["rev"] = rev.into();
        row
    }

    fn library_payload(row: &Value) -> Value {
        json!({"items": [
            {"kind": "artifact", "artifact": row},
            {"kind": "artifact", "artifact": {"rev": 999}},
            {"kind": "unknown", "artifact": revised_artifact("Ignored", 999, 999)},
        ]})
    }

    #[tokio::test]
    async fn a_fresh_library_read_replaces_titles_from_an_earlier_connection() {
        use std::sync::atomic::Ordering;

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let client = crate::tui::net::Client::new("http://127.0.0.1:1", None);
        let mut app = App::new(client.clone(), tx, String::new());
        app.overlays.push(Overlay::Library(Library { bot: "bot".into(), items: None, cursor: 0 }));
        let card = Entry::parse(&json!({"id": "e", "botId": "bot", "seq": 1, "kind": "agent",
            "data": {"final": true, "artifact": {"id": "a", "title": "Original card"}}}))
        .expect("a card parses")
        .1;
        let cursor = 20;
        client.rev.store(cursor, Ordering::Relaxed);
        app.on_msg(Msg::Event(json!({"type": "hello", "hostId": "host", "rev": cursor, "catchUp": 0})));
        let epoch = app.mirror_epoch();
        let old = app.library_reply("bot");
        let discarded = library_payload(&revised_artifact("Discarded rename", 30, 30));
        app.on_sheet_reply(old.clone(), Ok(discarded.clone()));
        assert_library_title(&app, &card, "Discarded rename");

        let receipts = app.send_receipts.clone();
        receipts.invalidate_connection();
        app.on_msg(Msg::Disconnected { since: cursor });
        let (connection, evidence) = receipts.begin_request();
        assert_eq!(evidence.library, 30);
        // The same-host hello is ahead of both the cursor and the Library evidence, so there is no Rewind.
        app.on_msg(Msg::Connected { since: cursor, connection, send_receipts: receipts });
        app.on_msg(Msg::Event(json!({"type": "hello", "hostId": "host", "rev": 35, "catchUp": 0})));
        assert_eq!(app.mirror_epoch(), epoch);
        let current = app.library_reply("bot");
        app.on_sheet_reply(current.clone(), Ok(library_payload(&revised_artifact("Restored title", 12, 12))));
        assert_library_title(&app, &card, "Restored title");
        assert_eq!(client.rev.load(Ordering::Relaxed), cursor);
        app.on_sheet_reply(old, Ok(discarded));
        assert_library_title(&app, &card, "Restored title");

        let event = |row: Value| Msg::Event(json!({"type": "artifact", "rev": row["rev"], "artifact": row}));
        app.on_msg(event(revised_artifact("Older replay", 40, 11)));
        assert_library_title(&app, &card, "Restored title");
        app.on_msg(event(revised_artifact("Current stream title", 12, 36)));
        app.on_sheet_reply(current.clone(), Ok(library_payload(&revised_artifact("Stale read", 41, 12))));
        app.on_sheet_reply(current.clone(), Ok(library_payload(&artifact("a", "Stale legacy read", 11))));
        assert_library_title(&app, &card, "Current stream title");
        app.on_sheet_reply(current.clone(), Ok(library_payload(&revised_artifact("Current read title", 12, 38))));
        app.on_msg(event(revised_artifact("Older stream title", 45, 37)));
        assert_library_title(&app, &card, "Current read title");
        app.on_msg(event(artifact("a", "Legacy update", 13)));
        app.on_sheet_reply(current, Ok(library_payload(&artifact("a", "Stale legacy read", 12))));
        assert_library_title(&app, &card, "Legacy update");
    }

    fn assert_library_title(app: &App, card: &Entry, expected: &str) {
        let Some(Overlay::Library(library)) = app.overlays.last() else { panic!("the Library stays open") };
        let Some([LibraryItem::Artifact(row)]) = library.items.as_deref() else { panic!("only the valid row shows") };
        assert_eq!(row.title, expected, "Library row");
        assert_eq!(app.artifact_title(card).as_deref(), Some(expected), "artifact card");
    }

    #[tokio::test]
    async fn catch_up_reports_the_title_correction_before_the_next_library_read() {
        use crate::tui::app::{next_request, recording_host};

        let (url, mut requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let client = crate::tui::net::Client::new(&url, Some("test"));
        let mut app = App::new(client, tx, url);
        app.artifact_changed(&revised_artifact("Discarded rename", 30, 30));

        let receipts = app.send_receipts.clone();
        let (connection, _) = receipts.begin_request();
        app.on_msg(Msg::Connected { since: 20, connection, send_receipts: receipts });
        app.on_msg(Msg::Event(json!({"type": "hello", "hostId": "host", "rev": 35, "catchUp": 1})));
        let restored = revised_artifact("Restored title", 25, 25);
        app.on_msg(Msg::Event(json!({"type": "artifact", "rev": 25, "artifact": restored})));

        let request = next_request(&mut requests).await;
        let (headers, body) = request.split_once("\r\n\r\n").expect("an HTTP request");
        assert!(headers.starts_with("POST /api/track "));
        assert_eq!(
            serde_json::from_str::<Value>(body).expect("the event body"),
            json!({"event": "library_title_revision_regressed", "app": "tui"})
        );
        let known = &app.artifact_titles.artifacts["a"];
        assert_eq!(known.artifact.title, "Restored title");
        let next_read = serde_json::from_value(restored).expect("a Library artifact");
        assert!(!known.title_revision_regressed(&next_read, connection));
    }

    #[test]
    fn older_rows_cannot_overwrite_current_library_or_card_titles() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new("http://127.0.0.1:1", None), tx, String::new());
        app.overlays.push(Overlay::Library(Library { bot: "bot".into(), items: None, cursor: 0 }));
        let reply = app.library_reply("bot");
        app.on_sheet_reply(reply.clone(), Ok(library_payload(&revised_artifact("Current", 3, 30))));
        app.on_sheet_reply(reply, Ok(library_payload(&revised_artifact("Old reply", 7, 27))));
        app.artifact_changed(&revised_artifact("Old replay", 8, 28));
        assert_eq!(app.artifact_titles.artifacts["a"].artifact.title, "Current");
        let Some(Overlay::Library(library)) = app.overlays.last() else { panic!("the Library stays open") };
        let Some([LibraryItem::Artifact(row)]) = library.items.as_deref() else { panic!("only the valid row shows") };
        assert_eq!(row.title, "Current");
        assert_eq!(app.send_receipts.begin_request().1.library, 30, "invalid rows are not restore evidence");
    }

    #[tokio::test]
    async fn an_old_link_library_reply_cannot_update_titles_or_restore_evidence() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(crate::tui::net::Client::new("http://127.0.0.1:1", None), tx, String::new());
        let old = app.library_reply("bot");
        let receipts = app.send_receipts.clone();
        receipts.invalidate_connection();
        let (connection, _) = receipts.begin_request();
        app.on_sheet_reply(old, Ok(library_payload(&revised_artifact("Old link", 1, 90))));
        assert!(app.artifact_titles.artifacts.is_empty());
        assert!(app.artifact_titles.retry.contains("bot"));
        app.on_msg(Msg::Connected { since: 20, connection, send_receipts: receipts.clone() });
        app.on_msg(Msg::Event(json!({"type": "hello", "rev": 25, "catchUp": 0})));
        assert!(app.artifact_titles.retry.is_empty(), "the read retries on the next hello");
        app.on_sheet_reply(app.library_reply("bot"), Ok(library_payload(&revised_artifact("Current link", 2, 24))));
        assert_eq!(app.artifact_titles.artifacts["a"].artifact.title, "Current link");
        assert_eq!(receipts.begin_request().1.library, 24);
    }

    #[tokio::test]
    async fn a_rewind_reloads_the_open_library_and_drops_old_responses() {
        use crate::tui::app::{After, SendReceipts};

        let old = json!({"items": [
            {"kind": "artifact", "artifact": artifact("a", "Edited", 9)},
            {"kind": "artifact", "artifact": artifact("b", "Created later", 8)},
        ]});
        let router = axum::Router::new().route(
            "/api/library",
            axum::routing::post(|| async {
                axum::Json(json!({"items": [{"kind": "artifact", "artifact": artifact("a", "From backup", 1)}]}))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("listen on loopback");
        let address = listener.local_addr().expect("the listener's address");
        let host = tokio::spawn(async move { axum::serve(listener, router).await.expect("serve test library") });
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let client = crate::tui::net::Client::new(&format!("http://{address}"), Some("fixture"));
        let mut app = App::new(client, tx, String::new());
        app.overlays.push(Overlay::Library(Library { bot: "bot".into(), items: None, cursor: 0 }));
        let before = app.library_reply("bot");
        app.on_sheet_reply(before.clone(), Ok(old.clone()));
        assert_eq!(app.artifact_titles.artifacts["a"].artifact.title, "Edited");

        app.on_msg(Msg::Rewind(SendReceipts::default()));
        app.on_msg(Msg::Reply(After::Sheet(before), Ok(old)));
        assert!(app.artifact_titles.artifacts.is_empty());
        assert!(matches!(app.overlays.last(), Some(Overlay::Library(library)) if library.items.is_none()));

        app.on_msg(Msg::ReplayComplete);
        let reply = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .expect("the open library was requested again")
            .expect("the library response");
        assert!(matches!(&reply, Msg::Reply(After::Sheet(Reply::Library { .. }), Ok(_))));
        app.on_msg(reply);
        let Some(Overlay::Library(library)) = app.overlays.last() else { panic!("the Library stays open") };
        let Some([LibraryItem::Artifact(restored)]) = library.items.as_deref() else {
            panic!("only the backed-up artifact stays in the Library");
        };
        assert_eq!(restored.title, "From backup");
        assert_eq!(restored.updated_at, 1);
        assert!(!app.artifact_titles.artifacts.contains_key("b"));
        host.abort();
    }
}
