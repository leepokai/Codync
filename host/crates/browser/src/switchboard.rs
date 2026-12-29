//! Several clients on Chrome's one debugging pipe. Each connects to a WebSocket on this computer whose address is a
//! secret, gets a browser session of its own (`Target.attachToBrowserTarget`), sees only that session's messages and the
//! tabs it opened, and may ask only what [`rules`] allow. The host asks through [`Switchboard::call`], without those rules.

use crate::install::hex;
use crate::{LockExt, rules};
use anyhow::{Context, Result, anyhow};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;

/// This side of Chrome's pipe: messages are JSON, each ended by a zero byte.
pub(crate) struct Pipe {
    pub reads: PipeReader,
    pub writes: PipeWriter,
}

/// How long the host waits for an answer.
const ANSWER: Duration = Duration::from_secs(30);
/// Messages a client may be behind before it is let go: Chrome's other clients don't wait for it.
const BEHIND: usize = 4096;
const HANDSHAKE: Duration = Duration::from_secs(5);

const HELD: &str = "The user is in control of the browser";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope<'a> {
    id: Option<u64>,
    #[serde(borrow)]
    method: Option<Cow<'a, str>>,
    #[serde(borrow)]
    session_id: Option<Cow<'a, str>>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    #[serde(borrow)]
    error: Option<&'a RawValue>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Sent<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<&'a RawValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<&'a RawValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'a RawValue>,
}

enum Asked {
    Host(oneshot::Sender<Result<Value>>),
    Client { client: u64, id: u64, while_held: bool, about: About },
}

/// Answers read on their way to the client.
enum About {
    /// Asked by the client of this path.
    NewTab(String),
    Tabs,
    Other,
}

struct Client {
    /// The path it came in by, which keeps its tabs when it comes back.
    path: String,
    /// Its browser session: what it sends without a session goes there.
    root: String,
    sends: mpsc::Sender<String>,
}

/// What Chrome told the host: about the browser itself, or on a session the host attached.
#[derive(Clone, Debug)]
pub struct Event {
    pub method: String,
    pub session: Option<String>,
    pub params: Value,
}

/// Events the host may be behind before it misses the oldest.
const EVENTS: usize = 256;

#[derive(Default)]
struct State {
    asked: HashMap<u64, Asked>,
    clients: HashMap<u64, Client>,
    /// Which client each session belongs to, and the tab it is on.
    sessions: HashMap<String, (u64, Option<String>)>,
    /// The secret path of each address given out, and the folder its client's uploads come from.
    addresses: HashMap<String, PathBuf>,
    tabs: HashMap<String, Tab>,
    /// Whose each closed tab was, as the path's clients hear of its end after the host does.
    ended: HashMap<String, String>,
    /// The tabs the client of each path used, the last one last: when that closes, the one before it is in front again.
    fronts: HashMap<String, Vec<String>>,
    /// The host's own session on each tab, by its id. It is there before the page runs, so it hears a question the page
    /// asks at once, which no session that comes later is told of.
    listening: HashMap<String, String>,
    /// The question each tab asks now, as a session on it was told.
    questions: HashMap<String, Question>,
}

/// What a page asks. Chrome takes the answer only on a session that was there when it asked.
#[derive(Clone, Debug)]
pub(crate) struct Question {
    pub(crate) session: String,
    /// The event's.
    pub(crate) params: Value,
}

struct Tab {
    /// The path whose client opened it, or a tab it was opened from.
    path: String,
    url: String,
}

impl State {
    fn front(&self, path: &str) -> Option<(&String, &Tab)> {
        let mut used = self.fronts.get(path).into_iter().flatten().rev();
        used.find_map(|id| self.tabs.get_key_value(id).filter(|(_, tab)| tab.path == path))
            .or_else(|| self.tabs.iter().find(|(_, tab)| tab.path == path))
    }
}

pub struct Switchboard {
    port: u16,
    next: AtomicU64,
    held: AtomicBool,
    writes: mpsc::UnboundedSender<String>,
    state: Mutex<State>,
    events: broadcast::Sender<Event>,
    /// Counts the changes of which tab is in front, where a tab is, and who has the browser.
    changes: watch::Sender<u64>,
    /// Turns true when Chrome is gone.
    gone: watch::Sender<bool>,
}

impl Switchboard {
    pub(crate) async fn start(pipe: Pipe) -> Result<Arc<Self>> {
        let listener = TcpListener::bind("127.0.0.1:0").await.context("opening the browser's switchboard")?;
        let port = listener.local_addr()?.port();
        let (writes, to_write) = mpsc::unbounded_channel();
        let board = Arc::new(Self {
            port,
            next: AtomicU64::new(1),
            held: AtomicBool::new(false),
            writes,
            state: Mutex::default(),
            events: broadcast::channel(EVENTS).0,
            changes: watch::channel(0).0,
            gone: watch::channel(false).0,
        });
        std::thread::Builder::new().name("browser-write".into()).spawn(move || write_all(pipe.writes, to_write))?;
        let reader = Arc::downgrade(&board);
        std::thread::Builder::new().name("browser-read".into()).spawn(move || read_all(pipe.reads, &reader))?;
        tokio::spawn(listen(listener, Arc::downgrade(&board), board.gone.subscribe()));
        Ok(board)
    }

    /// A new address for one client, whose uploads come from the folder `uploads`. Whoever knows it can use the browser.
    pub fn address(&self, uploads: PathBuf) -> Result<String> {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|e| anyhow!("no random numbers: {e}"))?;
        let path = format!("/{}", hex(&secret));
        let address = format!("ws://127.0.0.1:{}{path}", self.port);
        self.state().addresses.insert(path, uploads);
        Ok(address)
    }

    /// Ends `address`: lets its clients go and closes the tabs opened through it.
    pub async fn retire(&self, address: &str) {
        let path = path_of(address);
        let tabs: Vec<String> = {
            let mut state = self.state();
            state.addresses.remove(path);
            let clients: Vec<u64> = state.clients.iter().filter(|(_, c)| c.path == path).map(|(id, _)| *id).collect();
            for client in clients {
                state.forget(client);
            }
            state.fronts.remove(path);
            let theirs = state.tabs.iter().filter(|(_, tab)| tab.path == path).map(|(id, _)| id.clone()).collect();
            state.tabs.retain(|_, tab| tab.path != path);
            state.ended.retain(|_, of| of != path);
            theirs
        };
        self.changed();
        for tab in tabs {
            // One that closed meanwhile is what was wanted.
            let _ = self.call(None, "Target.closeTarget", json!({"targetId": tab})).await;
        }
    }

    /// While `held`, clients can neither read nor change a page: the user has the browser.
    pub fn hold(&self, held: bool) {
        self.held.store(held, Ordering::SeqCst);
        self.changed();
    }

    fn held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    /// Changes when another tab comes to the front, one goes to another address, or the user takes or gives back the
    /// browser.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// The tab the client of `address` is on, and the page it shows.
    pub fn front(&self, address: &str) -> Option<(String, String)> {
        let (state, path) = (self.state(), path_of(address));
        state.front(path).map(|(id, tab)| (id.clone(), tab.url.clone()))
    }

    /// Snapshot a single conversation without activating a tab or waking Chrome.
    /// The current tab comes first, then the others in stable target order.
    pub fn pages_of(&self, address: &str) -> Vec<(String, String)> {
        let (state, path) = (self.state(), path_of(address));
        let Some((front, _)) = state.front(path) else { return Vec::new() };
        let mut pages: Vec<_> = state.tabs.iter().filter(|(_, tab)| tab.path == path).collect();
        pages.sort_unstable_by_key(|(id, _)| (*id != front, *id));
        pages.into_iter().map(|(id, tab)| (id.clone(), tab.url.clone())).collect()
    }

    /// How many tabs the client of `address` has.
    pub fn tabs(&self, address: &str) -> usize {
        self.state().tabs.values().filter(|tab| tab.path == path_of(address)).count()
    }

    /// The sessions on pages, where the host may answer what a page asks.
    pub(crate) fn sessions(&self) -> Vec<String> {
        let state = self.state();
        let on_pages = state.sessions.iter().filter(|(_, (_, tab))| tab.is_some()).map(|(session, _)| session);
        on_pages.chain(state.listening.keys()).cloned().collect()
    }

    /// What `tab` asks now.
    pub(crate) fn question(&self, tab: &str) -> Option<Question> {
        self.state().questions.get(tab).cloned()
    }

    /// Opens a blank tab, which the client of `address` finds as its own.
    pub async fn open_tab(&self, address: &str) -> Result<()> {
        let made = self.call(None, "Target.createTarget", json!({"url": "about:blank"})).await?;
        let id = made["targetId"].as_str().context("no tab")?.to_owned();
        self.state().opened(id, path_of(address).to_owned(), true);
        self.changed();
        Ok(())
    }

    /// Has Chrome tell of every tab, which is how it is known where each is, and hold a new one until it is
    /// [listened to](Self::listen_to).
    pub(crate) async fn follow_tabs(&self) -> Result<()> {
        self.call(None, "Target.setDiscoverTargets", json!({"discover": true})).await?;
        let pages =
            json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true, "filter": [{"type": "page"}]});
        self.call(None, "Target.setAutoAttach", pages).await.map(|_| ())
    }

    /// Hears what the page of the host's own `session` asks, and lets the page run.
    fn listen_to(&self, session: &str) {
        for method in ["Page.enable", "Runtime.runIfWaitingForDebugger"] {
            self.tell_chrome(Some(session), method, &json!({}));
        }
    }

    fn changed(&self) {
        self.changes.send_modify(|n| *n += 1);
    }

    /// Asks Chrome as the host, on `session` or the browser itself.
    pub async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        let (answer, answered) = oneshot::channel();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.state().asked.insert(id, Asked::Host(answer));
        let params = serde_json::value::to_raw_value(&params)?;
        self.send(&Sent {
            id: Some(id),
            method: Some(method),
            session_id: session,
            params: Some(&params),
            ..Sent::default()
        });
        if *self.gone.borrow() {
            self.state().asked.remove(&id);
        }
        match tokio::time::timeout(ANSWER, answered).await {
            Ok(Ok(answer)) => answer.with_context(|| method.to_owned()),
            Ok(Err(_)) => Err(anyhow!("the browser has closed")),
            Err(_) => {
                self.state().asked.remove(&id);
                Err(anyhow!("{method}: the browser didn't answer"))
            }
        }
    }

    /// What Chrome tells the host from now on.
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Resolves when Chrome is gone.
    pub async fn closed(&self) {
        ended(&mut self.gone.subscribe()).await;
    }

    fn close_tab(&self, tab: &str) {
        self.tell_chrome(None, "Target.closeTarget", &json!({"targetId": tab}));
    }

    /// Asks Chrome as the host without waiting for the answer.
    fn tell_chrome(&self, session_id: Option<&str>, method: &str, params: &Value) {
        let params = serde_json::value::to_raw_value(params).ok();
        let id = Some(self.next.fetch_add(1, Ordering::Relaxed));
        self.send(&Sent { id, method: Some(method), session_id, params: params.as_deref(), ..Sent::default() });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.locked()
    }

    fn send(&self, message: &Sent<'_>) {
        // The writer ends only with Chrome, which `gone` tells.
        let _ = self.writes.send(text(message));
    }

    /// One message of Chrome: an answer goes to who asked, an event to whose session it is.
    fn heard(&self, message: &str) {
        let Ok(heard) = serde_json::from_str::<Envelope<'_>>(message) else {
            tracing::warn!("browser: a message of Chrome isn't one");
            return;
        };
        match (heard.id, heard.method.as_deref()) {
            (Some(id), _) => self.answered(id, &heard),
            (None, Some(event)) => self.happened(event, &heard),
            (None, None) => {}
        }
    }

    fn answered(&self, id: u64, heard: &Envelope<'_>) {
        let mut state = self.state();
        match state.asked.remove(&id) {
            Some(Asked::Host(answer)) => {
                let result = match heard.error {
                    Some(error) => Err(anyhow!("Chrome: {}", error.get())),
                    None => heard.result.map_or(Ok(Value::Null), |r| serde_json::from_str(r.get()).map_err(Into::into)),
                };
                let _ = answer.send(result);
            }
            Some(Asked::Client { client, id, while_held, about }) => {
                if let About::NewTab(path) = &about
                    && let Some(tab) = heard.result.and_then(|result| field(result, "targetId"))
                {
                    if state.addresses.contains_key(path) {
                        // One the bot had asked for before the user took over opens behind theirs.
                        state.opened(tab, path.clone(), !self.held());
                        self.changed();
                    } else {
                        // Its address was retired while it opened.
                        self.close_tab(&tab);
                    }
                }
                let Some((root, path)) = state.clients.get(&client).map(|c| (c.root.clone(), c.path.clone())) else {
                    return;
                };
                let tabs = match (about, heard.result) {
                    (About::Tabs, Some(result)) => Some(state.tabs_of(&path, result)),
                    _ => None,
                };
                let session = heard.session_id.as_deref().filter(|s| *s != root);
                // Asked before the user took over, answered with what is on the page now.
                let message = if self.held.load(Ordering::SeqCst) && !while_held {
                    refusal(id, session, HELD)
                } else {
                    let (result, error) = (tabs.as_deref().or(heard.result), heard.error);
                    text(&Sent { id: Some(id), session_id: session, result, error, ..Sent::default() })
                };
                state.tell(client, message);
            }
            None => {}
        }
    }

    fn happened(&self, event: &str, heard: &Envelope<'_>) {
        let mut state = self.state();
        let owned = heard.session_id.as_deref().and_then(|s| Some((s, state.sessions.get(s)?.0)));
        let Some((session, client)) = owned else {
            if let Some(session) = heard.session_id.as_deref().filter(|s| state.listening.contains_key(*s)) {
                if state.asked_on(event, session, heard.params) {
                    self.changed();
                }
                return;
            }
            if heard.session_id.is_none()
                && let Some(params) = heard.params
                && let Some(session) = state.listens(event, params)
            {
                self.listen_to(&session);
            }
            if heard.session_id.is_none()
                && let Some(params) = heard.params
                && state.followed(event, params, self.held())
            {
                self.changed();
            }
            drop(state);
            let params = heard.params.and_then(|p| serde_json::from_str(p.get()).ok()).unwrap_or_default();
            let session = heard.session_id.as_deref().map(str::to_owned);
            // Nobody listening is no loss.
            let _ = self.events.send(Event { method: event.to_owned(), session, params });
            return;
        };
        // A session under a client's session is the client's too.
        if let ("Target.attachedToTarget" | "Target.detachedFromTarget", Some(params)) = (event, heard.params)
            && let Some(child) = field(params, "sessionId")
        {
            if event == "Target.attachedToTarget" {
                let tab = serde_json::from_str::<Attached>(params.get()).ok().map(|of| of.target_info.target_id);
                state.sessions.insert(child, (client, tab));
            } else {
                state.sessions.remove(&child);
            }
        }
        if state.asked_on(event, session, heard.params) {
            self.changed();
        }
        if let ("Target.targetCreated" | "Target.targetInfoChanged" | "Target.targetDestroyed", Some(params)) =
            (event, heard.params)
            && !state.is_about_own_tab(client, params)
        {
            return;
        }
        let held = self.held.load(Ordering::SeqCst);
        if held && !rules::told_while_held(event) {
            return;
        }
        let silent = heard.params.filter(|_| held).and_then(|params| rules::without_words(event, params));
        let params = silent.as_deref().or(heard.params);
        let session = state.clients.get(&client).filter(|c| c.root != session).map(|_| session);
        let message = text(&Sent { method: Some(event), session_id: session, params, ..Sent::default() });
        state.tell(client, message);
    }

    /// One request of a client: passed on under a number of ours, or the answer it gets at once.
    fn requested(&self, client: u64, message: &str, uploads: &Path) -> Option<String> {
        let Ok(asked) = serde_json::from_str::<Envelope<'_>>(message) else {
            return Some(refusal(0, None, "Not a request"));
        };
        let (Some(id), Some(method)) = (asked.id, asked.method.as_deref()) else {
            return Some(refusal(asked.id.unwrap_or(0), None, "Not a request"));
        };
        let session = asked.session_id.as_deref();
        let refuse = |why: &str| Some(refusal(id, session, why));
        if !rules::known(method) {
            return refuse(&format!("'{method}' wasn't found"));
        }
        let while_held = rules::allowed_while_held(method);
        if self.held.load(Ordering::SeqCst) && !while_held {
            return refuse(HELD);
        }
        // Sent on as it was read here, so Chrome can't read it another way (a key given twice).
        let mut checked = None;
        if rules::has_checked_params(method) {
            let params = asked.params.and_then(|p| serde_json::from_str::<Value>(p.get()).ok()).unwrap_or_default();
            if let Err(why) = rules::check(method, &params, uploads) {
                return refuse(why);
            }
            checked = serde_json::value::to_raw_value(&params).ok();
        }
        let ours = self.next.fetch_add(1, Ordering::Relaxed);
        let to = {
            let mut state = self.state();
            let Client { root, path, .. } = state.clients.get(&client)?;
            let to = session.unwrap_or(root).to_owned();
            // Asked of the browser, Chrome would attach this client to every tab, the other clients' too.
            if to == *root && matches!(method, "Target.setAutoAttach" | "Target.autoAttachRelated") {
                return refuse(&format!("'{method}' wasn't found"));
            }
            // Another client's tab doesn't exist for this one.
            if let (
                "Target.attachToTarget" | "Target.closeTarget" | "Target.activateTarget" | "Target.getTargetInfo",
                Some(params),
            ) = (method, asked.params)
                && let Some(tab) = field(params, "targetId")
                && state.tabs.get(&tab).is_none_or(|tab| tab.path != *path)
            {
                return refuse("No target with given id found");
            }
            let Some((_, tab)) = state.sessions.get(&to).filter(|(of, _)| *of == client) else {
                return refuse("Session with given id not found.");
            };
            let about = match method {
                "Target.createTarget" => About::NewTab(path.clone()),
                "Target.getTargets" => About::Tabs,
                _ => About::Other,
            };
            // What only follows a tab is asked of every tab; the rest, of the one it is on.
            if !while_held
                && let Some(tab) = tab.as_ref().filter(|tab| state.tabs.contains_key(*tab))
                && state.fronts.get(path).and_then(|used| used.last()) != Some(tab)
            {
                let (path, tab) = (path.clone(), tab.clone());
                state.bring_front(&path, tab);
                self.changed();
            }
            state.asked.insert(ours, Asked::Client { client, id, while_held, about });
            to
        };
        self.send(&Sent {
            id: Some(ours),
            method: Some(method),
            session_id: Some(&to),
            params: checked.as_deref().or(asked.params),
            ..Sent::default()
        });
        None
    }

    /// Serves one client from its connection to its end.
    async fn serve(self: Arc<Self>, stream: TcpStream) -> Result<()> {
        let mut admitted = None;
        #[expect(clippy::result_large_err, reason = "the shape tungstenite's callback has")]
        let admit = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
            // A web page sends an Origin; no client of ours does.
            if !request.headers().contains_key("origin") {
                let path = request.uri().path();
                admitted = self.state().addresses.get(path).map(|uploads| (path.to_owned(), uploads.clone()));
            }
            if admitted.is_some() {
                return Ok(response);
            }
            let mut refused = ErrorResponse::new(None);
            *refused.status_mut() = StatusCode::FORBIDDEN;
            Err(refused)
        };
        let socket = tokio::time::timeout(HANDSHAKE, tokio_tungstenite::accept_hdr_async(stream, admit)).await??;
        let (path, uploads) = admitted.context("admitted without an address")?;
        let attached = self.call(None, "Target.attachToBrowserTarget", json!({})).await?;
        let root = attached["sessionId"].as_str().context("no browser session")?.to_owned();
        let client = self.next.fetch_add(1, Ordering::Relaxed);
        let (sends, mut to_send) = mpsc::channel(BEHIND);
        {
            let mut state = self.state();
            let served = Client { path, root: root.clone(), sends };
            // Its address may have been retired since it was let in: `sends` goes then, which ends it below.
            if state.addresses.contains_key(&served.path) {
                state.sessions.insert(root.clone(), (client, None));
                state.clients.insert(client, served);
            }
        }
        let (mut out, mut incoming) = socket.split();
        loop {
            tokio::select! {
                // None once the client was let go.
                message = to_send.recv() => {
                    let Some(message) = message else { break };
                    if out.send(Message::text(message)).await.is_err() { break }
                }
                message = incoming.next() => match message {
                    Some(Ok(Message::Text(message))) => {
                        if let Some(answer) = self.requested(client, &message, &uploads)
                            && out.send(Message::text(answer)).await.is_err() { break }
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    _ => break,
                },
                () = self.closed() => break,
            }
        }
        self.state().forget(client);
        if !*self.gone.borrow() {
            // Its sessions under this one end with it.
            let _ = self.call(None, "Target.detachFromTarget", json!({"sessionId": root})).await;
        }
        Ok(())
    }
}

impl State {
    /// The answer to `Target.getTargets` with the tabs of `path` alone.
    fn tabs_of(&self, path: &str, all: &RawValue) -> Box<RawValue> {
        let mut all: Value = serde_json::from_str(all.get()).unwrap_or_default();
        if let Some(tabs) = all["targetInfos"].as_array_mut() {
            tabs.retain(|tab| {
                tab["targetId"].as_str().and_then(|id| self.tabs.get(id)).is_some_and(|tab| tab.path == path)
            });
        }
        serde_json::value::to_raw_value(&all).expect("a value is JSON")
    }

    /// The tab `id` is of the client of `path`, which is on it now when it is `in_front`.
    fn opened(&mut self, id: String, path: String, in_front: bool) {
        if in_front {
            self.bring_front(&path, id.clone());
        }
        self.tabs.entry(id).or_insert_with(|| Tab { path, url: String::new() });
    }

    fn bring_front(&mut self, path: &str, tab: String) {
        let used = self.fronts.entry(path.to_owned()).or_default();
        used.retain(|id| *id != tab);
        used.push(tab);
    }

    /// Keeps up with what the page of `session` asks, a client's or the host's own; whether that changed.
    fn asked_on(&mut self, event: &str, session: &str, params: Option<&RawValue>) -> bool {
        let of_client = self.sessions.get(session).and_then(|(_, tab)| tab.as_ref());
        let Some(tab) = of_client.or_else(|| self.listening.get(session)).cloned() else { return false };
        match event {
            // The host's own session stays when a client goes, so what it heard is kept over what a client's did.
            "Page.javascriptDialogOpening"
                if self.questions.get(&tab).is_some_and(|now| self.listening.contains_key(&now.session)) =>
            {
                false
            }
            "Page.javascriptDialogOpening" => {
                let params = params.and_then(|p| serde_json::from_str(p.get()).ok()).unwrap_or_default();
                self.questions.insert(tab, Question { session: session.to_owned(), params });
                true
            }
            "Page.javascriptDialogClosed" => self.questions.remove(&tab).is_some(),
            _ => false,
        }
    }

    /// Keeps up with the host's own sessions on tabs; the one that came with a new tab.
    fn listens(&mut self, event: &str, params: &RawValue) -> Option<String> {
        let session = field(params, "sessionId")?;
        match event {
            "Target.attachedToTarget" => {
                let on = serde_json::from_str::<Attached>(params.get()).ok().filter(|on| on.waiting_for_debugger)?;
                self.listening.insert(session.clone(), on.target_info.target_id);
                Some(session)
            }
            "Target.detachedFromTarget" => {
                self.listening.remove(&session);
                None
            }
            _ => None,
        }
    }

    /// Whether what happened to a tab is this client's business.
    fn is_about_own_tab(&mut self, client: u64, params: &RawValue) -> bool {
        let Some(path) = self.clients.get(&client).map(|c| c.path.clone()) else { return false };
        let Ok(Told::Info { target_info: tab } | Told::Gone(tab)) = serde_json::from_str(params.get()) else {
            return false;
        };
        self.adopt(&tab);
        let owner = self.tabs.get(&tab.target_id).map(|tab| &tab.path).or_else(|| self.ended.get(&tab.target_id));
        owner == Some(&path)
    }

    /// A tab opened from one of a client's is that client's too.
    fn adopt(&mut self, tab: &TargetInfo) {
        let opener = tab.opener_id.as_ref().and_then(|opener| self.tabs.get(opener));
        if let Some(path) = opener.map(|opener| opener.path.clone()) {
            self.tabs.entry(tab.target_id.clone()).or_insert_with(|| Tab { path, url: String::new() });
        }
    }

    /// Keeps up with what Chrome tells the host of its tabs; whether that changed what is in front. A tab a page
    /// opened comes to the front while the user has the browser, as in theirs.
    fn followed(&mut self, event: &str, params: &RawValue, held: bool) -> bool {
        match (event, serde_json::from_str(params.get())) {
            ("Target.targetDestroyed", Ok(Told::Gone(gone))) => {
                let Some(tab) = self.tabs.remove(&gone.target_id) else { return false };
                self.questions.remove(&gone.target_id);
                if let Some(used) = self.fronts.get_mut(&tab.path) {
                    used.retain(|id| *id != gone.target_id);
                }
                self.ended.insert(gone.target_id, tab.path);
                true
            }
            ("Target.targetCreated" | "Target.targetInfoChanged", Ok(Told::Info { target_info: told })) => {
                self.adopt(&told);
                let created = event == "Target.targetCreated";
                let Some(tab) = self.tabs.get_mut(&told.target_id) else { return false };
                let moved = tab.url != told.url;
                tab.url = told.url;
                if held && created {
                    let path = tab.path.clone();
                    self.bring_front(&path, told.target_id);
                }
                moved || (held && created)
            }
            _ => false,
        }
    }

    /// Sends `message` to `client`; one too far behind is let go.
    fn tell(&mut self, client: u64, message: String) {
        let full = self.clients.get(&client).is_some_and(|c| c.sends.try_send(message).is_err());
        if full {
            tracing::warn!("browser: a client reads too slowly and was let go");
            self.forget(client);
        }
    }

    fn forget(&mut self, client: u64) {
        self.clients.remove(&client);
        self.sessions.retain(|_, (owner, _)| *owner != client);
        let (sessions, listening) = (&self.sessions, &self.listening);
        self.questions
            .retain(|_, asked| sessions.contains_key(&asked.session) || listening.contains_key(&asked.session));
        // A tab it asked for still opens, and is its address's or nobody's.
        self.asked.retain(|_, asked| match asked {
            Asked::Client { client: of, about, .. } => *of != client || matches!(about, About::NewTab(_)),
            Asked::Host(_) => true,
        });
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TargetInfo {
    target_id: String,
    opener_id: Option<String>,
    #[serde(default)]
    url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attached {
    target_info: TargetInfo,
    /// Only on a tab Chrome holds for the host: not on one the host attached to itself.
    #[serde(default)]
    waiting_for_debugger: bool,
}

/// What an event says of a tab.
#[derive(Deserialize)]
#[serde(untagged)]
enum Told {
    #[serde(rename_all = "camelCase")]
    Info {
        target_info: TargetInfo,
    },
    Gone(TargetInfo),
}

/// The secret path of an address.
fn path_of(address: &str) -> &str {
    address.rfind('/').map_or("", |at| &address[at..])
}

fn text(message: &Sent<'_>) -> String {
    serde_json::to_string(message).expect("a message is plain JSON")
}

fn refusal(id: u64, session: Option<&str>, why: &str) -> String {
    let mut refusal = json!({"id": id, "error": {"code": -32601, "message": why}});
    if let Some(session) = session {
        refusal["sessionId"] = session.into();
    }
    refusal.to_string()
}

/// One text of a small object: the rest of it isn't kept.
fn field(object: &RawValue, name: &str) -> Option<String> {
    let object: HashMap<Cow<'_, str>, &RawValue> = serde_json::from_str(object.get()).ok()?;
    serde_json::from_str(object.get(name)?.get()).ok()
}

async fn ended(gone: &mut watch::Receiver<bool>) {
    let _ = gone.wait_for(|gone| *gone).await;
}

async fn listen(listener: TcpListener, board: Weak<Switchboard>, mut gone: watch::Receiver<bool>) {
    loop {
        let stream = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => stream,
                Err(e) => {
                    tracing::warn!("browser: the switchboard couldn't take a connection: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
            () = ended(&mut gone) => return,
        };
        let Some(board) = board.upgrade() else { return };
        tokio::spawn(async move {
            if let Err(e) = board.serve(stream).await {
                tracing::debug!("browser: a client of the switchboard: {e:#}");
            }
        });
    }
}

/// Blocking, on a thread of its own: ends when the switchboard is dropped, which closes the pipe and with it Chrome.
fn write_all(mut pipe: PipeWriter, mut messages: mpsc::UnboundedReceiver<String>) {
    while let Some(message) = messages.blocking_recv() {
        let mut message = message.into_bytes();
        message.push(0);
        if pipe.write_all(&message).is_err() {
            return;
        }
    }
}

/// Blocking, on a thread of its own: ends when Chrome closes its end.
fn read_all(pipe: PipeReader, board: &Weak<Switchboard>) {
    let mut pipe = BufReader::with_capacity(1 << 16, pipe);
    let mut message = Vec::new();
    while pipe.read_until(0, &mut message).is_ok_and(|read| read > 0) {
        let Some(board) = board.upgrade() else { return };
        if message.pop() == Some(0)
            && let Ok(message) = std::str::from_utf8(&message)
        {
            board.heard(message);
        }
        message.clear();
    }
    if let Some(board) = board.upgrade() {
        board.gone.send_replace(true);
        // Whoever waits for an answer hears that none will come.
        board.state().asked.clear();
    }
}

#[cfg(test)]
mod tests;
