//! `remote_copy`: a file or a folder from one computer to another, the home computer (no `computer`) or one the bot
//! may use. Files go one at a time: read whole from where they are (a `get` streams one), written in pieces where
//! they go (a `put` takes one), each landing at once when its last piece arrives. The home computer's side goes
//! through the same file ops, so its private places stay out of reach there too, and a sandboxed bot's copy reads and
//! changes only what its sandbox lets the bot itself.

use super::computers::{self, Row};
use super::files::{self, Answer, Fence, OpError, PIECE};
use super::grants::Grant;
use super::paths;
use crate::hub::Hub;
use crate::network::calls::{self, Ask, Cancelling, Op};
use crate::sandbox;
use anyhow::Context as _;
use base64::Engine;
use codync_network::{CallError, Frame};
use codync_sandbox::Policy;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;

/// How long a copy may take.
pub const TIMEOUT: Duration = Duration::from_mins(30);
/// How long one piece may take.
const PIECE_FOR: Duration = Duration::from_mins(2);

/// One end of a copy.
enum Side {
    Home,
    Remote(Box<Row>),
}

struct Place {
    side: Side,
    path: String,
}

impl Place {
    fn named(&self) -> String {
        match &self.side {
            Side::Home => format!("this computer:{}", self.path),
            Side::Remote(row) => format!("{}:{}", row.computer, self.path),
        }
    }
}

fn error(text: impl Into<String>) -> Value {
    json!({"content": [{"type": "text", "text": text.into()}], "isError": true})
}

/// `remote_copy {from: {computer?, path}, to: {computer?, path}}`, for chat `bot` of `owner`.
pub async fn run(hub: &Hub, bot: &str, owner: &str, session: &str, args: &Value) -> Value {
    let (from, to) = match (place(hub, owner, &args["from"]), place(hub, owner, &args["to"])) {
        (Ok(from), Ok(to)) => (from, to),
        (Err(e), _) | (_, Err(e)) => return e,
    };
    if matches!((&from.side, &to.side), (Side::Home, Side::Home)) {
        return error("both ends are this computer: copy with your own tools");
    }
    let held = match held(hub, bot).await {
        Ok(held) => held,
        Err(why) => return error(format!("{why:#}")),
    };
    let copier = Copier { hub, caller: computers::caller(hub, owner, session), held };
    match copier.copy(&from, &to).await {
        Ok(Copied { files, bytes, left_out }) => json!({"content": [{"type": "text", "text": format!(
            "copied {files} file(s), {bytes} bytes, from {} to {}{left_out}", from.named(), to.named())}]}),
        Err(why) => error(format!("copying {} to {}: {why}", from.named(), to.named())),
    }
}

fn place(hub: &Hub, owner: &str, given: &Value) -> Result<Place, Value> {
    let path = given["path"].as_str().map(str::trim).filter(|p| !p.is_empty());
    let Some(path) = path else { return Err(error("`from` and `to` each need a `path`")) };
    if let Err(why) = paths::plain(path) {
        crate::analytics::remote_path_mixed(hub, super::home::Mixed::PrefixInPath);
        return Err(error(format!("{why:#}")));
    }
    let side = match given["computer"].as_str().map(str::trim).filter(|c| !c.is_empty()) {
        None => Side::Home,
        Some(_) => Side::Remote(Box::new(super::home::computer_of(hub, owner, given)?)),
    };
    Ok(Place { side, path: path.to_owned() })
}

/// What holds the home computer's side of a copy for chat `bot`: its sandbox, none where it runs without one.
async fn held(hub: &Hub, bot: &str) -> anyhow::Result<Option<Arc<Policy>>> {
    let cfg = hub.store.bot(bot)?.context("unknown bot")?.config;
    Ok(sandbox::copier(&hub.store, &cfg).await?.map(Arc::new))
}

/// What a file op does to the home computer's file it names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Read,
    Change,
}

impl Does {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Change => "change",
        }
    }

    fn check(self, held: Option<&Policy>, args: &Value) -> anyhow::Result<()> {
        let path = Path::new(args["path"].as_str().unwrap_or_default().trim());
        match self {
            Self::Read => sandbox::check_read(held, path),
            Self::Change => sandbox::check_write(held, path),
        }
    }
}

/// The home computer's side of a copy: the same fence as a grant of `root` alone.
fn home_grant(root: &Path) -> Grant {
    let folder = paths::real(root).to_string_lossy().into_owned();
    Grant { files: true, folders: vec![folder], ..Grant::default() }
}

/// What a copy moved, and a sentence on what it left out (empty when it left nothing).
#[derive(Debug)]
struct Copied {
    files: usize,
    bytes: u64,
    left_out: String,
}

/// Tells the agent what `listed` (a `list`'s answer) left out of the folder (a single file leaves nothing out).
fn left_out(listed: &Value) -> String {
    let left = &listed["leftOut"];
    let first: Vec<&str> = left["first"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let count = left["count"].as_u64().unwrap_or(0);
    if count == 0 {
        return String::new();
    }
    let more = if count > first.len() as u64 { ", …" } else { "" };
    format!(
        ". Left out {count} git-ignored entries, links or .git: {}{more}. Copy any you need but .git by its own path",
        first.join(", ")
    )
}

/// Why a file op on the home computer didn't run through.
enum Stopped {
    /// The bot's sandbox keeps it from there.
    Held(String),
    Op(OpError),
}

struct Copier<'a> {
    hub: &'a Hub,
    caller: codync_network::Caller,
    /// The sandbox of the bot it is for ([`held`]).
    held: Option<Arc<Policy>>,
}

impl Copier<'_> {
    async fn ask(&self, row: &Row, op: Op, args: Value) -> Result<Value, String> {
        let ask = Ask { limit: PIECE_FOR, ..Ask::new(self.caller.clone(), op, args) };
        calls::ask(self.hub, &row.computer, ask).await.map(|(v, _)| v).map_err(|e| e.to_string())
    }

    /// Runs a file op on the home computer, as another computer's would, where the bot's sandbox lets it.
    async fn at_home(
        &self,
        root: &str,
        does: Does,
        op: fn(&Fence, &Value) -> Result<Answer, OpError>,
        args: Value,
    ) -> Result<Value, String> {
        let (grant, held) = (home_grant(Path::new(root)), self.held.clone());
        let done = tokio::task::spawn_blocking(move || {
            does.check(held.as_deref(), &args).map_err(|why| Stopped::Held(format!("{why:#}")))?;
            op(&Fence::new(&grant), &args).map_err(Stopped::Op)
        })
        .await;
        match done.map_err(|e| e.to_string())? {
            Ok(answer) => Ok(answer.result),
            Err(Stopped::Held(why)) => {
                crate::analytics::remote_copy_held(self.hub, does);
                Err(why)
            }
            Err(Stopped::Op(OpError::Refused(_, why))) => Err(why),
            Err(Stopped::Op(OpError::Failed(e))) => Err(format!("{e:#}")),
        }
    }

    /// Copies the files `from` lists to `to`.
    async fn copy(&self, from: &Place, to: &Place) -> Result<Copied, String> {
        let listed = match &from.side {
            Side::Home => self.at_home(&from.path, Does::Read, files::list, json!({"path": from.path})).await?,
            Side::Remote(row) => self.ask(row, Op::List, json!({"path": from.path})).await?,
        };
        let files: Vec<(String, u64)> = listed["files"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| (f["path"].as_str().unwrap_or_default().to_owned(), f["size"].as_u64().unwrap_or(0)))
            .collect();
        let mut bytes = 0;
        for (rel, size) in &files {
            let join = |base: &str| {
                if rel.is_empty() { base.to_owned() } else { format!("{}/{rel}", base.trim_end_matches(['/', '\\'])) }
            };
            let (source, target) = (join(&from.path), join(&to.path));
            let mut sink = Sink {
                copier: self,
                to,
                target: &target,
                transfer: uuid::Uuid::new_v4().to_string(),
                offset: 0,
                pending: Vec::new(),
            };
            let read = self.read(from, &source, *size, &mut sink).await;
            if let Err(why) = read {
                sink.abort().await;
                return Err(why);
            }
            sink.finish().await?;
            bytes += sink.offset;
        }
        Ok(Copied { files: files.len(), bytes, left_out: left_out(&listed) })
    }

    /// Reads file `source` on `from`'s side into `sink`.
    async fn read(&self, from: &Place, source: &str, size: u64, sink: &mut Sink<'_>) -> Result<(), String> {
        match &from.side {
            Side::Home => {
                // The same check a home `get` makes: inside the copied folder, nothing private.
                let checked = self.at_home(&from.path, Does::Read, files::get, json!({"path": source})).await?;
                if checked["size"].as_u64() != Some(size) {
                    return Err(format!("{source} changed while it was copied"));
                }
                let mut file = tokio::fs::File::open(source).await.map_err(|e| e.to_string())?;
                let mut buf = vec![0; PIECE];
                loop {
                    let n = file.read(&mut buf).await.map_err(|e| e.to_string())?;
                    if n == 0 {
                        return Ok(());
                    }
                    sink.write(&buf[..n]).await?;
                }
            }
            Side::Remote(row) => {
                let calling =
                    calls::call(self.hub, &row.computer, self.caller.clone(), Op::Get, json!({"path": source}), None)
                        .await
                        .map_err(|e| e.to_string())?;
                let mut held = Cancelling(Some(calling));
                let calling = held.0.as_mut().expect("held until it ends");
                loop {
                    match tokio::time::timeout(PIECE_FOR, calling.next()).await {
                        Ok(Ok(Frame::Chunk(bytes))) => sink.write(&bytes).await?,
                        Ok(Ok(Frame::Done(_))) => {
                            held.0 = None;
                            return Ok(());
                        }
                        Ok(Err(e)) => return Err(e.to_string()),
                        Err(_) => return Err(CallError::Lost(format!("{} stopped sending", row.computer)).to_string()),
                    }
                }
            }
        }
    }
}

/// Where one file goes, written in pieces of [`PIECE`].
struct Sink<'a> {
    copier: &'a Copier<'a>,
    to: &'a Place,
    target: &'a str,
    /// This file's copy, naming its partial file there.
    transfer: String,
    offset: u64,
    pending: Vec<u8>,
}

impl Sink<'_> {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.pending.extend_from_slice(bytes);
        while self.pending.len() > PIECE {
            let piece: Vec<u8> = self.pending.drain(..PIECE).collect();
            self.put(&piece, false).await?;
        }
        Ok(())
    }

    async fn finish(&mut self) -> Result<(), String> {
        let rest = std::mem::take(&mut self.pending);
        self.put(&rest, true).await
    }

    async fn put(&mut self, piece: &[u8], last: bool) -> Result<(), String> {
        if self.offset + piece.len() as u64 > files::COPY_MAX {
            return Err("a copy moves at most 2 GiB".into());
        }
        let data = base64::engine::general_purpose::STANDARD.encode(piece);
        let args =
            json!({"path": self.target, "transfer": self.transfer, "offset": self.offset, "data": data, "last": last});
        self.send(args).await?;
        self.offset += piece.len() as u64;
        Ok(())
    }

    async fn send(&self, args: Value) -> Result<Value, String> {
        match &self.to.side {
            Side::Home => self.copier.at_home(&self.to.path, Does::Change, files::put, args).await,
            Side::Remote(row) => self.copier.ask(row, Op::Put, args).await,
        }
    }

    /// Drops what was written of a file that couldn't be copied.
    async fn abort(&self) {
        let _ = self.send(json!({"path": self.target, "transfer": self.transfer, "abort": true})).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("codync-copy-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).expect("made");
        paths::real(&dir)
    }

    #[tokio::test]
    async fn a_folder_arrives_whole_in_pieces_and_nothing_half_written_stays() {
        let hub = crate::chat::calls::context::tests::hub();
        let (from, to) = (folder(), folder().join("copy"));
        let big: Vec<u8> = (0..PIECE * 2 + 1234).map(|i| u8::try_from(i % 251).expect("a byte")).collect();
        std::fs::create_dir_all(from.join("web")).expect("made");
        std::fs::write(from.join("big.bin"), &big).expect("written");
        std::fs::write(from.join("web/index.html"), "<p>hi</p>").expect("written");
        let copier = Copier { hub: &hub, caller: computers::caller(&hub, "lead", ""), held: None };
        let place = |p: &Path| Place { side: Side::Home, path: p.to_string_lossy().into_owned() };
        let copied = copier.copy(&place(&from), &place(&to)).await.expect("copied");
        assert_eq!((copied.files, copied.bytes, copied.left_out.as_str()), (2, big.len() as u64 + 9, ""));
        assert_eq!(std::fs::read(to.join("big.bin")).expect("read"), big);
        assert_eq!(std::fs::read_to_string(to.join("web/index.html")).expect("read"), "<p>hi</p>");
        let partial = std::fs::read_dir(&to)
            .expect("listed")
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains("codync-copy"));
        assert!(!partial, "no partial file left beside the copy");
    }

    #[tokio::test]
    async fn a_copy_of_a_folder_that_isnt_there_fails_instead_of_copying_nothing() {
        let hub = crate::chat::calls::context::tests::hub();
        let copier = Copier { hub: &hub, caller: computers::caller(&hub, "lead", ""), held: None };
        let place = |p: &Path| Place { side: Side::Home, path: p.to_string_lossy().into_owned() };
        let from = folder().join("missing");
        let why = copier.copy(&place(&from), &place(&folder().join("copy"))).await.expect_err("nothing to copy");
        assert!(why.contains("missing"), "{why}");
    }

    /// Links are followed before the sandbox is asked, and `..` never names a way out of the copied folder.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sandboxed_bots_copy_stays_where_its_sandbox_lets_it() {
        let hub = crate::chat::calls::context::tests::hub();
        let base = folder();
        for dir in ["given", "open", "hidden", "other"] {
            std::fs::create_dir_all(base.join(dir)).expect("made");
        }
        std::fs::write(base.join("given/a.txt"), "a").expect("written");
        std::fs::write(base.join("hidden/key"), "key").expect("written");
        std::os::unix::fs::symlink(base.join("hidden/key"), base.join("given/link")).expect("linked");
        std::os::unix::fs::symlink(base.join("other"), base.join("open/link")).expect("linked");
        let policy =
            Policy::default().write(base.join("open")).lock(base.join("open/.envrc")).hide(base.join("hidden"));
        let held = Some(Arc::new(policy));
        let copier = Copier { hub: &hub, caller: computers::caller(&hub, "lead", ""), held };
        let copy = async |from: &str, to: &str| {
            let place = |p: &str| Place { side: Side::Home, path: format!("{}/{p}", base.display()) };
            copier.copy(&place(from), &place(to)).await.map(|c| c.files)
        };
        assert_eq!(copy("given/a.txt", "open/new/a.txt").await, Ok(1));
        for from in ["hidden/key", "given/link", "given/../hidden/key", "hidden"] {
            let why = copy(from, "open/key").await.expect_err(from);
            assert!(why.contains("sandbox can read"), "{from}: {why}");
        }
        for to in ["other/a.txt", "open/link/a.txt", "open/.envrc", "open/../other/a.txt"] {
            assert!(copy("given/a.txt", to).await.is_err(), "{to}");
        }
        assert!(!base.join("open/key").exists() && !base.join("open/.envrc").exists());
        assert_eq!(std::fs::read_dir(base.join("other")).expect("listed").count(), 0, "nothing left there");
        std::fs::remove_dir_all(base).expect("cleaned");
    }

    #[test]
    fn a_copy_says_what_it_left_out() {
        assert_eq!(left_out(&json!({"files": []})), "", "a single file");
        let said = left_out(&json!({"leftOut": {"count": 3, "first": [".env", "dist"]}}));
        assert!(said.contains("3 git-ignored entries") && said.contains(".env, dist, …"), "{said}");
    }

    #[tokio::test]
    async fn a_copy_between_two_places_here_is_left_to_the_agents_own_tools() {
        let hub = crate::chat::calls::context::tests::hub();
        let args = json!({"from": {"path": "/a"}, "to": {"path": "/b"}});
        let answer = run(&hub, "lead", "lead", "", &args).await;
        assert_eq!(answer["isError"], true);
        let mixed = run(&hub, "lead", "lead", "", &json!({"from": {"path": "vps:/a"}, "to": {"path": "/b"}})).await;
        assert!(mixed["content"][0]["text"].as_str().is_some_and(|t| t.contains("names a computer")), "{mixed}");
    }
}
