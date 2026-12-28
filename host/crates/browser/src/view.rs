//! What the user sees of a conversation's tab, and does in it: pictures while someone looks, on a session of the
//! host's own, and their clicks and keys. What they type is in no error and no log.

use crate::LockExt;
use crate::rules;
use crate::switchboard::{Event, Question, Switchboard};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, watch};

/// How long [`View::next`] waits for another picture: less than an app waits for an answer.
const WAIT: Duration = Duration::from_secs(10);
/// Pictures stop this long after the last one was asked for.
const REST: Duration = Duration::from_secs(15);
/// The longest side of a picture, in pixels.
const SIDE: u32 = 1024;
const QUALITY: u32 = 55;

/// One tab set, watched. It costs nothing while nobody looks.
pub struct View {
    board: Arc<Switchboard>,
    /// The switchboard address whose client's tabs these are.
    address: String,
    shown: watch::Sender<Shown>,
    /// When someone last looked; none once the pictures stopped.
    looked: Mutex<Option<Instant>>,
}

/// What there is to see now.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    /// Another one for each change; never one an earlier view gave.
    pub number: u64,
    pub picture: Option<Arc<Picture>>,
    /// A question the page put over itself, which no picture shows.
    pub dialog: Option<Dialog>,
    on: Option<On>,
}

/// The tab shown, and the host's session on it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct On {
    tab: String,
    session: String,
}

#[derive(Debug)]
pub struct Picture {
    /// Base64.
    pub jpeg: String,
    /// The page's own size, which a place on it is measured in.
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Dialog {
    /// `alert`, `confirm`, `prompt` or `beforeunload`.
    pub kind: String,
    pub text: String,
}

impl Dialog {
    /// The one that event `params` tells of.
    fn of(params: &Value) -> Self {
        let text = |key: &str| params[key].as_str().unwrap_or_default().chars().take(1000).collect();
        Self { kind: text("type"), text: text("message") }
    }
}

/// What the user does. Places are parts of the picture, from 0 to 1.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Input {
    Pointer {
        phase: Phase,
        x: f64,
        y: f64,
        #[serde(default)]
        button: Button,
        /// 2 for the second press of a double click.
        #[serde(default = "one")]
        count: u8,
    },
    Scroll {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
    },
    Text {
        text: String,
    },
    Key {
        key: String,
        #[serde(default)]
        shift: bool,
    },
    SelectAll,
    Go {
        url: String,
    },
    Back,
    Forward,
    Reload,
    Dialog {
        accept: bool,
        text: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Down,
    Move,
    /// Moving with the button down.
    Drag,
    Up,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Button {
    #[default]
    Left,
    Middle,
    Right,
}

const fn one() -> u8 {
    1
}

impl View {
    pub fn new(board: Arc<Switchboard>, address: String) -> Arc<Self> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let shown = Shown { number: u64::try_from(now).unwrap_or_default(), ..Shown::default() };
        Arc::new(Self { board, address, shown: watch::channel(shown).0, looked: Mutex::default() })
    }

    /// What there is to see once it isn't `seen` any more, or as it is after a while and when the browser closes.
    pub async fn next(self: &Arc<Self>, seen: u64) -> Shown {
        self.look();
        let mut shown = self.shown.subscribe();
        let another = shown.wait_for(|s| s.number != seen && (s.picture.is_some() || s.dialog.is_some()));
        tokio::select! {
            Ok(shown) = another => return shown.clone(),
            () = self.board.closed() => {}
            () = tokio::time::sleep(WAIT) => {}
        }
        self.shown.borrow().clone()
    }

    /// Does what the user did, in the tab in front. A question it makes the page ask holds the page's answer, and
    /// another tab in front loses it (a link that opens one), so neither is waited for.
    pub async fn act(self: &Arc<Self>, input: Input) -> Result<()> {
        self.look();
        let mut shown = self.shown.subscribe();
        // The view follows a tab that has just come in front a moment later: what is done then is meant for that one.
        let in_front = |on: &On| self.board.front(&self.address).is_some_and(|(tab, _)| tab == on.tab);
        let now = shown.wait_for(|s| s.on.as_ref().is_some_and(in_front));
        let Ok(Ok(now)) = tokio::time::timeout(WAIT, now).await.map(|now| now.map(|now| now.clone())) else {
            bail!("The browser has no page open.")
        };
        let answers = matches!(input, Input::Dialog { .. });
        tokio::select! {
            biased;
            over = shown.wait_for(|s| s.on != now.on || (s.dialog.is_some() && !answers)) => {
                over.map(|_| ()).context("the view has ended")
            }
            done = self.enter(input, &now) => done,
        }
    }

    async fn enter(&self, input: Input, now: &Shown) -> Result<()> {
        let session = now.on.as_ref().map(|on| on.session.as_str());
        let place = |x: f64, y: f64| {
            let picture = now.picture.as_ref().context("The page isn't shown yet.")?;
            anyhow::Ok((x.clamp(0.0, 1.0) * picture.width, y.clamp(0.0, 1.0) * picture.height))
        };
        match input {
            Input::Pointer { phase, x, y, button, count } => {
                let (x, y) = place(x, y)?;
                let (kind, held) = match phase {
                    Phase::Down => ("mousePressed", 1),
                    Phase::Move => ("mouseMoved", 0),
                    Phase::Drag => ("mouseMoved", 1),
                    Phase::Up => ("mouseReleased", 0),
                };
                let button = if phase == Phase::Move { json!("none") } else { json!(button) };
                let event = json!({"type": kind, "x": x, "y": y, "button": button, "buttons": held,
                    "clickCount": if phase == Phase::Move { 0 } else { count.clamp(1, 3) }});
                self.ask(session, "Input.dispatchMouseEvent", event).await?;
            }
            Input::Scroll { x, y, dx, dy } => {
                let (x, y) = place(x, y)?;
                let event = json!({"type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy});
                self.ask(session, "Input.dispatchMouseEvent", event).await?;
            }
            Input::Text { text } => {
                let mut letters = text.chars();
                match (letters.next(), letters.next()) {
                    // As a key, which is what a page that counts keys waits for.
                    (Some(letter), None) if !letter.is_control() => {
                        self.press(session, json!({"key": text, "text": text})).await?;
                    }
                    _ => self.ask(session, "Input.insertText", json!({"text": text})).await?,
                }
            }
            Input::Key { key, shift } => {
                let Some((code, text)) = key_code(&key) else { bail!("The browser doesn't take that key.") };
                let mut event = json!({"key": key, "code": key, "windowsVirtualKeyCode": code,
                    "modifiers": if shift { 8 } else { 0 }});
                if let Some(text) = text {
                    event["text"] = text.into();
                }
                self.press(session, event).await?;
            }
            Input::SelectAll => self.press(session, json!({"key": "", "commands": ["selectAll"]})).await?,
            Input::Go { url } => {
                ensure!(rules::web_page(&url), "Only http and https addresses can be opened.");
                let went = self.board.call(session, "Page.navigate", json!({"url": url})).await?;
                if let Some(why) = went["errorText"].as_str().filter(|why| *why != "net::ERR_ABORTED") {
                    bail!("The page didn't open ({why}).");
                }
            }
            Input::Back => self.step(session, -1).await?,
            Input::Forward => self.step(session, 1).await?,
            Input::Reload => self.ask(session, "Page.reload", json!({})).await?,
            Input::Dialog { accept, text } => {
                let answer = json!({"accept": accept, "promptText": text.unwrap_or_default()});
                self.ask(session, "Page.handleJavaScriptDialog", answer).await?;
            }
        }
        Ok(())
    }

    async fn ask(&self, session: Option<&str>, method: &str, params: Value) -> Result<()> {
        self.board.call(session, method, params).await.map(|_| ())
    }

    async fn press(&self, session: Option<&str>, mut key: Value) -> Result<()> {
        key["type"] = if key["text"].is_null() { "rawKeyDown" } else { "keyDown" }.into();
        self.ask(session, "Input.dispatchKeyEvent", key.clone()).await?;
        if let Some(key) = key.as_object_mut() {
            key.remove("text");
            key.remove("commands");
        }
        key["type"] = "keyUp".into();
        self.ask(session, "Input.dispatchKeyEvent", key).await
    }

    /// Back or forward. Back from the first page of a tab another one opened closes it.
    async fn step(&self, session: Option<&str>, by: i64) -> Result<()> {
        let history = self.board.call(session, "Page.getNavigationHistory", json!({})).await?;
        let to = history["currentIndex"].as_i64().unwrap_or_default() + by;
        let entry = usize::try_from(to).ok().and_then(|to| history["entries"].get(to));
        if let Some(entry) = entry {
            return self.ask(session, "Page.navigateToHistoryEntry", json!({"entryId": entry["id"]})).await;
        }
        if by < 0
            && self.board.tabs(&self.address) > 1
            && let Some((tab, _)) = self.board.front(&self.address)
        {
            self.ask(None, "Target.closeTarget", json!({"targetId": tab})).await?;
        }
        Ok(())
    }

    /// Has the pictures come, or keep coming.
    fn look(self: &Arc<Self>) {
        let mut looked = self.looked.locked();
        if looked.replace(Instant::now()).is_none() {
            tokio::spawn(self.clone().show());
        }
    }

    fn watched(&self) -> bool {
        self.looked.locked().is_some_and(|at| at.elapsed() < REST)
    }

    /// Follows the tab in front until nobody looks.
    async fn show(self: Arc<Self>) {
        let mut changes = self.board.changes();
        loop {
            {
                let mut looked = self.looked.locked();
                if looked.is_none_or(|at| at.elapsed() >= REST) {
                    *looked = None;
                    return;
                }
            }
            let front = self.board.front(&self.address);
            let pause = match front {
                Some((tab, _)) => match self.cast(&tab, &mut changes).await {
                    Ok(()) => continue,
                    Err(error) => {
                        tracing::debug!("browser: the view of a tab ended: {error:#}");
                        Duration::from_millis(500)
                    }
                },
                None => Duration::from_secs(1),
            };
            tokio::select! {
                () = tokio::time::sleep(pause) => {}
                () = self.board.closed() => { *self.looked.locked() = None; return }
            }
        }
    }

    /// Shows `tab` while it is in front and someone looks.
    async fn cast(&self, tab: &str, changes: &mut watch::Receiver<u64>) -> Result<()> {
        if let Some(question) = self.board.question(tab) {
            self.show_question(question, tab, changes).await;
            self.clear();
            return Ok(());
        }
        let mut events = self.board.events();
        let session = attach(&self.board, tab).await?;
        let result = tokio::select! {
            result = self.cast_on(&session, tab, &mut events, changes) => result,
            // Then it never answers this session.
            () = self.asks_first(tab) => Ok(()),
        };
        self.clear();
        // The pictures end with it.
        detach(&self.board, &session).await;
        result
    }

    fn clear(&self) {
        self.change(|shown| {
            shown.on = None;
            shown.dialog = None;
            shown.picture = None;
        });
    }

    /// Shows what `tab` asked before the view came to it: a new session sees nothing of such a page.
    async fn show_question(&self, question: Question, tab: &str, changes: &mut watch::Receiver<u64>) {
        let Question { session, params } = question;
        self.change(|shown| {
            shown.on = Some(On { tab: tab.to_owned(), session: session.clone() });
            shown.dialog = Some(Dialog::of(&params));
        });
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        while self.watched()
            && self.board.question(tab).is_some_and(|now| now.session == session)
            && self.board.front(&self.address).is_some_and(|(front, _)| front == tab)
        {
            tokio::select! {
                _ = changes.changed() => {}
                _ = tick.tick() => {}
                () = self.board.closed() => return,
            }
        }
    }

    /// Resolves when `tab` asks something before its session is there for the user.
    async fn asks_first(&self, tab: &str) {
        let mut changes = self.board.changes();
        while self.shown.borrow().on.is_some() || self.board.question(tab).is_none() {
            // The board lives as long as this view.
            let _ = changes.changed().await;
        }
    }

    async fn cast_on(
        &self,
        session: &str,
        tab: &str,
        events: &mut broadcast::Receiver<Event>,
        changes: &mut watch::Receiver<u64>,
    ) -> Result<()> {
        let on = Some(session);
        self.ask(on, "Page.enable", json!({})).await?;
        self.ask(on, "Page.bringToFront", json!({})).await?;
        self.ask(on, "Emulation.setFocusEmulationEnabled", json!({"enabled": true})).await?;
        let how = json!({"format": "jpeg", "quality": QUALITY, "maxWidth": SIDE, "maxHeight": SIDE});
        self.ask(on, "Page.startScreencast", how.clone()).await?;
        self.change(|shown| shown.on = Some(On { tab: tab.to_owned(), session: session.to_owned() }));
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        // A question stays with the session that heard it, also while nobody looks.
        while self.watched() || self.shown.borrow().dialog.is_some() {
            tokio::select! {
                event = events.recv() => match event {
                    Ok(event) if event.session.as_deref() != on => {}
                    // A page that crashed shows again once it is loaded again.
                    Ok(event) if event.method == "Inspector.targetReloadedAfterCrash" => {
                        self.ask(on, "Page.startScreencast", how.clone()).await?;
                    }
                    Ok(event) => self.heard(event, on).await?,
                    // A picture may be among what was missed, and Chrome waits until it is answered.
                    Err(broadcast::error::RecvError::Lagged(_)) => return Ok(()),
                    Err(broadcast::error::RecvError::Closed) => bail!("the browser has closed"),
                },
                () = self.board.closed() => bail!("the browser has closed"),
                _ = changes.changed() => {
                    if self.board.front(&self.address).is_none_or(|(front, _)| front != tab) {
                        return Ok(());
                    }
                    // Its address, which the picture may not show.
                    self.change(|_| ());
                }
                _ = tick.tick() => {}
            }
        }
        Ok(())
    }

    async fn heard(&self, event: Event, on: Option<&str>) -> Result<()> {
        let mut params = event.params;
        match event.method.as_str() {
            "Page.screencastFrame" => {
                let size = |key: &str| params["metadata"][key].as_f64().unwrap_or(1.0);
                let (width, height) = (size("deviceWidth"), size("deviceHeight"));
                let Value::String(jpeg) = params["data"].take() else { bail!("a picture without data") };
                self.change(|shown| shown.picture = Some(Arc::new(Picture { jpeg, width, height })));
                self.ask(on, "Page.screencastFrameAck", json!({"sessionId": params["sessionId"]})).await?;
            }
            "Page.javascriptDialogOpening" => {
                self.change(|shown| shown.dialog = Some(Dialog::of(&params)));
            }
            "Inspector.targetCrashed" => self.change(|shown| shown.picture = None),
            "Page.javascriptDialogClosed" => self.change(|shown| shown.dialog = None),
            _ => {}
        }
        Ok(())
    }

    fn change(&self, change: impl FnOnce(&mut Shown)) {
        self.shown.send_modify(|shown| {
            change(shown);
            shown.number += 1;
        });
    }
}

/// A session of the host's own on `target`.
async fn attach(board: &Switchboard, target: &str) -> Result<String> {
    let attached = board.call(None, "Target.attachToTarget", json!({"targetId": target, "flatten": true})).await?;
    Ok(attached["sessionId"].as_str().context("no session")?.to_owned())
}

async fn detach(board: &Switchboard, session: &str) {
    // A tab that closed took it along.
    let _ = board.call(None, "Target.detachFromTarget", json!({"sessionId": session})).await;
}

/// How long one page may take to be emptied, or to be gone once it is closed.
const EMPTIED: Duration = Duration::from_secs(3);
/// How long a question may take to go.
const DISMISSED: Duration = Duration::from_secs(1);

/// Empties every password field of the browser, as the bot gets it back: a page keeps what was typed and not sent. The
/// pages before it go from its history, where they are kept as the user left them. A
/// question that holds a page is dismissed, and a page that still can't be emptied is closed; an error says that one
/// may still hold what was typed. `views` are those of the browser's tabs.
pub async fn forget_passwords(board: &Switchboard, views: &[Arc<View>]) -> Result<()> {
    let mut left = pages(board).await?;
    // Twice, as a page may ask something else, or load another, meanwhile.
    for _ in 0..2 {
        dismiss(board, views).await;
        let emptied = left.into_iter().map(|(target, frame)| async move {
            let done = tokio::time::timeout(EMPTIED, forget_on(board, &target, frame)).await;
            (!matches!(done, Ok(Ok(())))).then_some((target, frame))
        });
        left = futures_util::future::join_all(emptied).await.into_iter().flatten().collect();
        if left.is_empty() {
            return Ok(());
        }
    }
    let close = |(id, _): &(String, bool)| {
        let id = id.clone();
        // One that is gone already is what was wanted.
        async move { board.call(None, "Target.closeTarget", json!({"targetId": id})).await.ok() }
    };
    let closed = async {
        futures_util::future::join_all(left.iter().map(close)).await;
        // Chrome answers before a tab is gone.
        while pages(board).await?.iter().any(|page| left.contains(page)) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        anyhow::Ok(())
    };
    tokio::time::timeout(EMPTIED, closed).await.context("a page neither answers nor closes")?
}

/// Every page there is, and whether it is a frame: those of another site are targets of their own.
async fn pages(board: &Switchboard) -> Result<Vec<(String, bool)>> {
    let targets = board.call(None, "Target.getTargets", json!({})).await?;
    let pages = targets["targetInfos"].as_array().context("no list of pages")?.iter();
    let pages = pages.filter(|t| t["type"] == "page" || t["type"] == "iframe");
    Ok(pages.filter_map(|t| Some((t["targetId"].as_str()?.to_owned(), t["type"] == "iframe"))).collect())
}

/// Dismisses the questions pages ask. Chrome takes that only on a session that was there when the page asked.
async fn dismiss(board: &Switchboard, views: &[Arc<View>]) {
    let own = views.iter().filter_map(|view| Some(view.shown.borrow().on.as_ref()?.session.clone()));
    let answers = own.chain(board.sessions()).map(|session| async move {
        let no = board.call(Some(&session), "Page.handleJavaScriptDialog", json!({"accept": false}));
        // Most have no question, which is an error.
        let _ = tokio::time::timeout(DISMISSED, no).await;
    });
    futures_util::future::join_all(answers).await;
}

async fn forget_on(board: &Switchboard, target: &str, frame: bool) -> Result<()> {
    // All emptied before the page hears of any, as it may ask something then.
    const EMPTY: &str = "(() => {
        const passwords = 'input[type=password], input[autocomplete~=current-password], ' +
            'input[autocomplete~=new-password], ' +
            // One the page shows in plain letters keeps its name.
            ['name', 'id'].flatMap(by => ['password', 'passwd', 'pwd'].map(word => `input[${by}*=${word} i]`)).join();
        const roots = [document], filled = [];
        while (roots.length) {
            for (const element of roots.pop().querySelectorAll('*')) {
                if (element.shadowRoot) roots.push(element.shadowRoot);
                if (element.matches(passwords) && element.value) filled.push(element);
            }
        }
        for (const field of filled) field.value = '';
        for (const field of filled) field.dispatchEvent(new Event('input', {bubbles: true, composed: true}));
    })()";
    let session = attach(board, target).await?;
    let on = Some(session.as_str());
    let emptied = async {
        let tree = board.call(on, "Page.getFrameTree", json!({})).await?;
        let mut trees = vec![&tree["frameTree"]];
        while let Some(tree) = trees.pop() {
            trees.extend(tree["childFrames"].as_array().into_iter().flatten());
            // A world of its own, where nothing the page changed is in the way.
            let world = json!({"frameId": tree["frame"]["id"], "worldName": "codync"});
            let world = board.call(on, "Page.createIsolatedWorld", world).await?;
            let run = json!({"expression": EMPTY, "contextId": world["executionContextId"]});
            let ran = board.call(on, "Runtime.evaluate", run).await?;
            ensure!(ran["exceptionDetails"].is_null(), "the page's fields couldn't be emptied");
        }
        if !frame {
            board.call(on, "Page.resetNavigationHistory", json!({})).await?;
        }
        anyhow::Ok(())
    };
    let emptied = emptied.await;
    detach(board, &session).await;
    emptied
}

/// The number of a key that types nothing or a control character, and that character.
fn key_code(key: &str) -> Option<(u32, Option<&'static str>)> {
    Some(match key {
        "Backspace" => (8, None),
        "Tab" => (9, None),
        "Enter" => (13, Some("\r")),
        "Escape" => (27, None),
        "PageUp" => (33, None),
        "PageDown" => (34, None),
        "End" => (35, None),
        "Home" => (36, None),
        "ArrowLeft" => (37, None),
        "ArrowUp" => (38, None),
        "ArrowRight" => (39, None),
        "ArrowDown" => (40, None),
        "Delete" => (46, None),
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
