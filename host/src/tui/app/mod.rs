//! TUI state and everything that changes it: host events, keys, mouse, replies.

mod analytics;
mod apply_mode;
mod auto_order;
mod auto_resend;
mod bot;
mod chat_items;
mod computer_name;
mod credentials;
mod double_esc;
mod editor;
mod events;
mod fallbacks;
mod find;
mod folder_trust;
mod forms;
mod group_form;
mod groups_across;
mod idle;
mod input;
mod kofi;
mod login_profiles;
mod model;
mod navigate;
mod new_bot;
mod notify_level;
mod on_fallback;
mod overlay_keys;
mod pair;
mod parties;
mod permissions;
mod project_files;
mod project_groups;
mod project_settings;
mod projects;
mod queue;
mod rewind;
mod roster;
mod runs;
mod sandbox;
mod section_order;
pub mod setups;
mod slash;
mod steps;
mod thread_items;
mod thread_keep;
mod thread_options;
mod ui;
mod usage_chooser;
mod whats_new;
mod work;

pub use bot::{AgentModel, AgentSwitch, Bot, Brake, ModelOption, OwnMemory, pressed};
pub use chat_items::{Item, Lead, Shows, Steps, Talks, group};
pub use editor::Editor;
pub use find::{Find, match_ranges};
pub use groups_across::{OwnedBy, Reach, RemoteBot};
pub use idle::{IdleChoices, IdlePart};
pub use kofi::KofiSheet;
pub(in crate::tui) use kofi::URL as KOFI_URL;
pub use model::{After, Entry, Kind, Mark, Msg, Status};
pub(super) use notify_level::bot_level_name;
pub use parties::{Answering, Asked, Party};
pub use permissions::parse_modes;
pub use project_files::{ProjectFilesSheet, Row as ProjectFilesRow};
pub use project_groups::{Group, agent_summary};
pub use project_settings::{Answer, FileStatus, ProjectFile, ProjectSettings};
pub use queue::Queued;
pub(in crate::tui) use queue::{refilled, upload_ids};
pub use roster::{RosterLine, cursor_line, rename_fold, roster_lines, stops};
pub use sandbox::{Folder as SandboxFolder, network_label};
pub use slash::SlashAction;
pub(super) use steps::{nested, running_turn, subagent_line, working_steps};
pub use thread_items::ThreadItem;
pub use thread_keep::palette_label;
pub use ui::{
    ACTIONS, Action, BothOn, COLOR_NAMES, COLORS, Click, Confirm, ConfirmAct, Dir, FIELDS, FILTERS, Field, Focus,
    FolderMode, FolderPicker, Form, Goto, GotoItem, GroupField, GroupForm, HelpSheet, Hits, NewBot, NewBotField,
    Overlay, PairCode, Runs, SHAPES, Scope, Toast, Toggle, Width,
};
pub use whats_new::WhatsNew;
pub use work::{
    Background, BotWork, Folder, GroupChat, MAX_THREADS, Origin, PLAN_HOLD, Permissions, PlanDoc, Sections, Source,
    Threads, WorkStatus, WorkTask, can_cut_in, counts, is_shared, threads_at_once, waiting_card, word,
};

use crate::tui::l10n::{fill, tr};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write as _;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedSender;

use super::manage::Shell;
use super::net::Client;

/// How long a failed read receipt waits before it is sent again.
const READ_RETRY: Duration = Duration::from_secs(5);

/// Where a chat's or thread's read receipt stands.
#[derive(Clone, Copy)]
enum Receipt {
    Sent,
    /// It failed; sent again from this time.
    RetryAt(Instant),
}

#[derive(Clone)]
struct PendingSend {
    text: String,
    files: Vec<std::path::PathBuf>,
    nonce: String,
    busy: bool,
}

/// Whose model list it is: the agent and its login profile (`None`: the default login).
pub type ModelKey = (String, Option<String>);
/// Whose scoped permission modes it is: the bot or thread id, the agent, and its login profile.
pub type ScopedModeKey = (String, String, Option<String>);

pub struct App {
    pub client: Client,
    pub(super) tx: UnboundedSender<Msg>,
    pub url: String,
    /// Whether the host is this computer's. Attached with `--url` nothing tells: a tunnel's address looks local.
    pub on_this_computer: bool,
    /// Signing in can end in a browser on this computer's own screen, which is where this terminal is.
    pub browser_sign_in: bool,
    /// This computer's host port (`--port`), which `I` installs the host on.
    pub port: u16,
    pub host: String,
    pub home: String,
    /// The host's version (`hello`): features newer than `MIN_HOST` check it.
    pub host_version: String,
    pub online: bool,
    pub error: Option<String>,
    /// This client and the host can't work together until one of them updates.
    pub mismatch: Option<crate::compat::Mismatch>,
    pub bots: HashMap<String, Bot>,
    pub entries: HashMap<String, BTreeMap<i64, Entry>>,
    pub usage: Value,
    pub screen: Value,
    /// The browser its bots can get; null from an older host.
    pub browser: Value,
    /// This computer's network (`networkView`'s shape); null on hosts without one.
    pub network: Value,
    /// The computer's installs, running on their own or just ended (`agentSetups`).
    pub agent_setups: Vec<Value>,
    /// The host's account and relay (`cloudStatus`, `cloud` events): null until the pair sheet asks.
    pub cloud: Value,
    /// Phones waiting for this computer to let them in (`pairingRequests`), oldest first.
    pub pairing_requests: Vec<Value>,
    pub backends: Vec<Value>,
    /// What this computer's sandbox can't enforce (`hello.sandbox.gaps`).
    pub sandbox_gaps: Vec<String>,
    pub custom_icons: bool,
    pub selected: Option<String>,
    pub focus: Focus,
    pub typing: bool,
    /// Narrow layout: showing the chat page (else the roster page).
    pub chat_page: bool,
    /// The composer's draft in each chat (bot id).
    pub drafts: HashMap<String, Editor>,
    /// The `/` list's highlighted row and the draft it was picked for.
    pub slash_pick: (String, usize),
    /// The chat and draft Esc closed the `/` list on: it stays closed until that draft changes.
    pub slash_closed: Option<(String, String)>,
    /// Files dropped on the composer (pasted paths), per draft like the text.
    pub files: HashMap<String, Vec<std::path::PathBuf>>,
    /// Files already on the computer, per draft: those of a queued message brought back (`recallQueued`), sent again
    /// by their upload ids. ponytail: kept only while the TUI runs (the saved drafts keep paths); save them with the
    /// drafts if a recalled file lost to a restart shows.
    pub uploaded: HashMap<String, Vec<Value>>,
    /// Each draft's text as the last recall left it: ↑ there brings back the message before (`recallQueued`).
    pub recalled_text: HashMap<String, String>,
    /// A thread's recalled message whose page closed before the host answered, by task: its box gets it on opening.
    pub thread_recalls: HashMap<String, (String, Vec<Value>)>,
    /// What was pasted into each draft, sent along so memory never takes it as the user's own words.
    pub pasted: HashMap<String, Vec<String>>,
    pub download: Option<super::net::files::Download>,
    /// Each artifact's newest title, for its cards.
    pub artifact_titles: super::manage::ArtifactTitles,
    sends: HashMap<String, PendingSend>,
    /// Lines scrolled up from the bottom of the chat (0 = follow new messages).
    pub chat_scroll: usize,
    /// The bot and turn whose working steps are unfolded.
    pub steps_open: Option<(String, i64)>,
    pub compact: bool,
    pub overlays: Vec<Overlay>,
    pub toasts: Vec<Toast>,
    pub frame: u64,
    pub term_focused: bool,
    pub quit: bool,
    pub hits: Hits,
    pub width: Width,
    /// The chat's viewport height from the last draw, for page scrolling.
    pub chat_height: usize,
    pub chat_top: bool,
    /// The message the next one sent replies to (`r` on a picked message; esc cancels).
    pub reply: Option<String>,
    /// When Esc was last pressed outside every overlay: a second one soon after stops the running turn (`double_esc`).
    pub esc_at: Option<Instant>,
    /// A bot's Sandbox change the host hasn't answered yet: another waits for it.
    pub sandbox_saving: bool,
    /// A message picked to act on: reply, react, copy, save its files (`r`, then j/k and ↵).
    pub pick: Option<String>,
    /// The pick the chat last drew: another one, or none here, is brought on screen from its start.
    pub pick_drawn: Option<String>,
    /// The chat the conversation of two bots on screen was opened from: where `esc` goes back to.
    pub came_from: Option<String>,
    /// Find in the open conversation (`/` or ^f).
    pub find: Option<Find>,
    /// Chat lines showing their full text: a handoff (`o` on the picked line).
    pub unfolded: HashSet<String>,
    /// Lines opened in place: folded talks (`Talks::id`), a round's records, and what came of a talk with no page.
    pub opened: HashSet<String>,
    /// The capsule whose conversation was just opened, until the round it leads to is loaded and picked.
    pub led_to: Option<Lead>,
    /// Roster sections showing their label alone (`z`); this run only.
    pub folded: HashSet<String>,
    /// The roster's Hidden section shows its bots (`z` on it, a click on its label); folded by default, this run only.
    pub hidden_open: bool,
    /// Agents folded on the project files sheet (`foldedProjectAgents` on the other clients); this run only.
    pub folded_project_agents: HashSet<String>,
    /// Section order for this terminal session; the empty name is the unsectioned Bots group.
    pub section_order: Vec<String>,
    /// Voice calls' own messages, by call id (`callEntries`): the chat loaded here may not reach back to them.
    pub call_entries: HashMap<String, Vec<Entry>>,
    /// Background threads' own transcripts, by thread id (`threadEntry` events, `threadEntries`): never part of a chat.
    pub thread_entries: super::manage::ThreadEntries,
    pub market: (Vec<Toggle>, Vec<Toggle>),
    /// Installed connectors and skills as the host lists them.
    pub plugins: (Vec<Value>, Vec<Value>),
    /// Models each agent (and login profile) offers (`None` while loading).
    pub models: HashMap<ModelKey, Option<Vec<AgentModel>>>,
    /// Agent/login-profile pairs whose model list came with Fast mode.
    pub fast_mode: HashSet<ModelKey>,
    /// The modes each agent's (and login profile's) model list came with.
    pub modes: HashMap<ModelKey, Vec<codync_agent::modes::Mode>>,
    /// Per-bot / per-thread permission modes (`botId`-scoped `agentModels`), kept apart from shared `modes`
    /// (`None` while loading).
    pub scoped_modes: HashMap<ScopedModeKey, Option<Vec<codync_agent::modes::Mode>>>,
    /// A setup terminal holding the screen.
    pub shell: Option<Shell>,
    /// Chats marked read since their bot's unread count last changed, and threads since their dot last changed.
    reading: HashMap<String, Receipt>,
    history_busy: HashSet<String>,
    /// Permission cards whose answer is on its way, with the chosen option.
    pub answering: HashMap<String, String>,
    history_done: HashSet<String>,
    /// Groups another computer has whose newest messages are to be read.
    to_read: HashSet<String>,
    /// Those being read, with the places of the messages that came or changed since they were asked for.
    news: HashMap<String, HashSet<i64>>,
    /// A group here can take in bots of the user's other computers (`hello.groupsAcross`), and those it can.
    groups_across: bool,
    elsewhere: Vec<RemoteBot>,
    /// The `since` the current events connection requested.
    stream_since: i64,
    /// Per bot, the lowest seq of its loaded main chat when this connection's catch-up began
    /// (empty when it asked for everything): unknown entries below it are rewrites of old ones.
    floors: HashMap<String, i64>,
    pub hint: Option<(String, Instant)>,
    /// Whether this computer shares usage analytics (`None`: before the first `hello`).
    pub analytics: Option<bool>,
    /// Whether a bot with a new message moves to the top of the roster (`None`: before `hello`, or an older host).
    pub auto_order: Option<bool>,
    /// Whether a turn every agent rested for goes out again when a limit resets (`None`: before `hello`, or an older
    /// host).
    pub auto_resend: Option<bool>,
    /// How many days after it last ended a thread is deleted, 0 never (`None`: before `hello`, or an older host, which
    /// lists no older threads either).
    pub thread_keep_days: Option<u32>,
    /// Older threads opened from a chat, past their bot's `work` (by bot): what their pages read.
    pub found_threads: Vec<(String, WorkTask)>,
    /// How much this terminal toasts (`notify_level`).
    pub notification_level: crate::analytics::reported::LevelPick,
    /// The host filters by level and takes a bot's own.
    pub notification_levels: bool,
    /// `hello.workflows`: this host serves the workflow list.
    pub workflows: bool,
    /// Whether `resetCredentials` can be used here (`hello`): not on a Codync Cloud computer or an older host.
    pub credentials_reset: bool,
    /// `hello.routineFolder`: a routine can name the folder its runs work in.
    pub routine_folder: bool,
    /// `hello.projects`: bots have a list of projects and a worktree mode, and `cwd` is always the bot's home.
    pub projects: bool,
    /// `hello.worktreeFill`: a git project's shared folders are linked into each new worktree (`sharedFolders`).
    pub worktree_fill: bool,
    /// `hello.unlimitedThreads`: a bot's threads at once may be Unlimited (`maxThreads` null).
    pub unlimited_threads: bool,
    /// `hello.maxThreadsLimit`: the most a bot's threads at once may be set to; 6 on a host without it.
    pub threads_limit: u8,
    /// `hello.renameThreads`: the user may rename a thread (`renameWork`).
    pub rename_threads: bool,
    /// `hello.routineRunsTalk`: a routine's run takes messages, and can be renamed, like any thread.
    pub routine_runs_talk: bool,
    /// `hello.planThreads`: `/plan` opens a plan thread, and `readPlan` reads its plan.
    pub plan_threads: bool,
    /// `hello.threadOptions`: a thread's permissions, Fast mode and compaction change (`setThreadOptions`), and
    /// Thread settings have their own.
    pub thread_options: bool,
    /// `hello.keepsWork`: bots' agents outlive the host, so an update doesn't interrupt them.
    pub keeps_work: bool,
    /// What usage analytics has reported this run (`app_opened`, `screen_viewed`).
    seen: analytics::Seen,
}

impl App {
    pub fn new(client: Client, tx: UnboundedSender<Msg>, url: String) -> Self {
        Self {
            download: None,
            artifact_titles: super::manage::ArtifactTitles::default(),
            client,
            tx,
            url,
            on_this_computer: true,
            browser_sign_in: false,
            port: crate::service::DEFAULT_PORT,
            host: String::new(),
            home: String::new(),
            host_version: String::new(),
            online: false,
            error: None,
            mismatch: None,
            bots: HashMap::new(),
            sandbox_saving: false,
            entries: HashMap::new(),
            usage: Value::Null,
            screen: Value::Null,
            browser: Value::Null,
            network: Value::Null,
            agent_setups: vec![],
            cloud: Value::Null,
            pairing_requests: vec![],
            backends: vec![],
            sandbox_gaps: Vec::new(),
            custom_icons: false,
            selected: None,
            focus: Focus::Roster,
            typing: false,
            chat_page: false,
            drafts: HashMap::new(),
            slash_pick: (String::new(), 0),
            slash_closed: None,
            files: HashMap::new(),
            uploaded: HashMap::new(),
            recalled_text: HashMap::new(),
            thread_recalls: HashMap::new(),
            pasted: HashMap::new(),
            sends: HashMap::new(),
            chat_scroll: 0,
            steps_open: None,
            esc_at: None,
            compact: false,
            overlays: vec![],
            toasts: vec![],
            frame: 0,
            term_focused: true,
            quit: false,
            hits: Hits::default(),
            width: Width::Wide,
            chat_height: 20,
            chat_top: false,
            reply: None,
            pick: None,
            pick_drawn: None,
            came_from: None,
            find: None,
            unfolded: HashSet::new(),
            opened: HashSet::new(),
            led_to: None,
            folded: HashSet::new(),
            hidden_open: false,
            folded_project_agents: HashSet::new(),
            section_order: Vec::new(),
            call_entries: HashMap::new(),
            thread_entries: super::manage::ThreadEntries::default(),
            market: (vec![], vec![]),
            plugins: (vec![], vec![]),
            models: HashMap::new(),
            fast_mode: HashSet::new(),
            modes: HashMap::new(),
            scoped_modes: HashMap::new(),
            shell: None,
            reading: HashMap::new(),
            history_busy: HashSet::new(),
            answering: HashMap::new(),
            history_done: HashSet::new(),
            to_read: HashSet::new(),
            news: HashMap::new(),
            groups_across: false,
            elsewhere: vec![],
            stream_since: 0,
            floors: HashMap::new(),
            hint: None,
            analytics: None,
            auto_order: None,
            auto_resend: None,
            thread_keep_days: None,
            found_threads: vec![],
            notification_level: notify_level::saved(),
            notification_levels: false,
            workflows: false,
            credentials_reset: false,
            routine_folder: false,
            projects: false,
            worktree_fill: false,
            unlimited_threads: false,
            threads_limit: 6,
            rename_threads: false,
            routine_runs_talk: false,
            plan_threads: false,
            thread_options: false,
            keeps_work: false,
            seen: analytics::Seen::default(),
        }
    }

    pub fn call(&self, method: &'static str, body: Value, after: After) {
        // Hosts before 2.51.0: goes when MIN_HOST reaches 2.51.0.
        let (method, body) = super::net::old_host::outgoing(&self.host_version, method, body);
        self.client.spawn_call(method, body, after, self.tx.clone());
    }

    /// `send` `body`, with `files` uploaded first when there are any; to an older host as `call` maps it.
    pub(in crate::tui) fn send_message(&self, body: Value, files: Vec<std::path::PathBuf>, after: After) {
        if files.is_empty() {
            return self.call("send", body, after);
        }
        let (_, body) = super::net::old_host::outgoing(&self.host_version, "send", body);
        self.client.spawn_send_files(body, files, after, self.tx.clone());
    }

    // ---------- derived ----------

    pub fn bot(&self) -> Option<&Bot> {
        self.selected.as_ref().and_then(|id| self.bots.get(id))
    }

    pub fn counts(&self) -> [usize; 4] {
        let mut c = [0; 4];
        // A conversation of two bots isn't listed: only a card waiting in it counts.
        for b in self.bots.values().filter(|b| !b.hidden && (!b.conversation || b.roster_mark() == Mark::Need)) {
            match b.roster_mark() {
                Mark::Need => c[0] += 1,
                Mark::Work => c[1] += 1,
                Mark::Unread => c[2] += 1,
                Mark::Error => c[3] += 1,
                Mark::Idle => {}
            }
        }
        c
    }

    /// A chat's entries, in display order.
    pub fn lane(&self, bot: &str) -> Vec<&Entry> {
        let mut v: Vec<&Entry> = self.entries.get(bot).map(|m| m.values().collect()).unwrap_or_default();
        // What a voice call carries shows behind its line (`o`), on whichever device the call is: the host writes the
        // line when the call ends, or when its app went away. A file or an artifact the bot sent stays, to be opened.
        let opens = |e: &Entry| e.artifact().is_some() || e.data["files"].as_array().is_some_and(|f| !f.is_empty());
        v.retain(|e| e.kind == Kind::Notice || e.call().is_none() || opens(e));
        v.retain(|e| !e.hidden());
        // A message sent mid-turn belongs after that turn's reply.
        v.sort_by_key(|e| (e.turn, e.seq));
        v
    }

    pub fn pending(&self) -> Option<&Entry> {
        self.to_answer(|_| true)
    }

    /// The newest pending card of one kind: F-keys answer the choice card and y/a/n/N the approval, even when a
    /// card of the other kind came after it.
    pub fn pending_of(&self, kind: Kind) -> Option<&Entry> {
        self.to_answer(|e| e.kind == kind)
    }

    /// The selected chat's pending card that `wanted` takes and the keys answer: the picked one (Work's `↵` on an
    /// task that needs you picks its card), else the newest.
    fn to_answer(&self, wanted: impl Fn(&Entry) -> bool) -> Option<&Entry> {
        let id = self.selected.as_ref()?;
        card_to_answer(self.lane(id).into_iter().filter(|e| e.pending() && wanted(e)), self.pick.as_ref())
    }

    /// The card `task` waits on in `bot`'s chat (`work[].card`), once loaded.
    pub fn card_of(&self, bot: &str, task: &WorkTask) -> Option<&Entry> {
        let id = &task.card.as_ref()?.id;
        self.lane(bot).into_iter().find(|e| &e.id == id)
    }

    /// The message the composer replies to, in the selected chat.
    pub fn replying_to(&self) -> Option<&Entry> {
        let (id, reply) = (self.selected.as_ref()?, self.reply.as_ref()?);
        self.entries.get(id)?.values().find(|e| &e.id == reply)
    }

    pub fn draft(&self) -> Editor {
        self.selected.as_ref().and_then(|id| self.drafts.get(id).cloned()).unwrap_or_default()
    }

    pub fn draft_files(&self) -> &[std::path::PathBuf] {
        self.selected.as_ref().and_then(|id| self.files.get(id)).map_or(&[], Vec::as_slice)
    }

    /// The selected draft's files already on the computer (`uploaded`).
    pub fn draft_uploaded(&self) -> &[Value] {
        self.selected.as_ref().and_then(|id| self.uploaded.get(id)).map_or(&[], Vec::as_slice)
    }

    /// Name of an entry's author (a group reply's bot), as the apps show it.
    pub fn author_name(&self, id: Option<&str>) -> String {
        id.and_then(|id| {
            let peer = || self.bots.values().filter_map(|b| b.peer.as_ref()).find(|(p, _)| p == id);
            self.face(id)
                .map(|b| b.name.clone())
                .or_else(|| peer().map(|(_, name)| name.clone()))
                // One of another computer that left the group: its address says who it was.
                .or_else(|| id.contains('@').then(|| id.to_owned()))
        })
        .unwrap_or_else(|| tr("A deleted bot").into_owned())
    }

    /// Whether every older entry of this bot is loaded.
    pub fn history_complete(&self, id: &str) -> bool {
        self.history_done.contains(id)
            || self.entries.get(id).is_none_or(BTreeMap::is_empty)
            || self.oldest(id).is_some_and(|s| s <= 1)
    }

    fn oldest(&self, id: &str) -> Option<i64> {
        self.entries.get(id)?.values().next().map(|e| e.seq)
    }

    pub fn chat_visible(&self) -> bool {
        self.selected.is_some() && (self.width != Width::Narrow || self.chat_page)
    }

    pub fn animating(&self) -> bool {
        !self.toasts.is_empty()
            || self.hint.is_some()
            || !self.online
            || !self.answering.is_empty()
            // A working task's time runs while its bot's chat is idle.
            || self.bots.values().any(|b| b.status == Status::Working || b.work.iter().any(|i| i.status.live()))
    }

    pub(in crate::tui) fn select(&mut self, id: &str) {
        if self.selected.as_deref() != Some(id) {
            self.close_find();
            self.selected = Some(id.to_owned());
            self.reply = None;
            self.pick = None;
            self.chat_scroll = 0;
        }
    }

    /// Next bot (after the selected one, wrapping) whose mark matches.
    fn jump(&mut self, want: Mark) {
        // A bot busy in a group needs you there, and the group is marked too: skip the bot. A conversation isn't in
        // the roster but may hold the card: only `!` goes there.
        let ids: Vec<(String, bool)> = self
            .roster()
            .into_iter()
            .chain(self.bots.values().filter(|b| b.conversation && want == Mark::Need))
            .map(|b| (b.id.clone(), b.roster_mark() == want && (want != Mark::Need || b.away().is_none())))
            .collect();
        let start = self.selected.as_ref().and_then(|s| ids.iter().position(|(x, _)| x == s)).map_or(0, |i| i + 1);
        let found = (0..ids.len()).map(|k| &ids[(start + k) % ids.len()]).find(|(_, hit)| *hit).cloned();
        match found {
            Some((id, _)) => {
                self.select(&id);
                self.chat_page = true;
                self.focus = Focus::Chat;
            }
            None => self.flash(match want {
                Mark::Need => "No bot needs you",
                Mark::Unread => "Nothing unread",
                _ => "No matches",
            }),
        }
    }

    pub fn flash(&mut self, s: &str) {
        self.hint = Some((tr(s).into_owned(), Instant::now() + Duration::from_secs(3)));
    }

    fn toast(&mut self, text: String, need: bool) {
        if !self.term_focused {
            // OSC 9 desktop notification (iTerm2, Ghostty, kitty, WezTerm…) plus a bell.
            let mut out = std::io::stdout();
            let _ = write!(out, "\x1b]9;{}\x07\x07", text.replace(['\x07', '\x1b'], ""));
            let _ = out.flush();
        }
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast { text, need, until: Instant::now() + Duration::from_secs(4) });
        if self.toasts.len() > 2 {
            self.toasts.remove(0);
        }
    }

    /// Drops expired toasts, keeps the viewed bot marked read and the shown thread's pull request fresh.
    pub fn tick(&mut self) {
        if self.selected.is_none()
            && let Some(id) = self.roster().first().map(|b| b.id.clone())
        {
            self.selected = Some(id);
        }
        let now = Instant::now();
        self.toasts.retain(|t| t.until > now);
        if self.hint.as_ref().is_some_and(|(_, until)| *until <= now) {
            self.hint = None;
        }
        if let Some(id) = self.chat_to_mark() {
            self.mark_read(id);
        }
        if let Some(id) = self.thread_to_mark() {
            self.mark_read(id);
        }
        if self.chat_top && self.chat_visible() {
            self.load_history();
        }
        self.read_group();
        self.refresh_shown_thread_pr();
    }

    /// The chat on screen, when it has replies the user hasn't seen.
    fn chat_to_mark(&self) -> Option<String> {
        let b = self.bot().filter(|b| self.chat_visible() && self.term_focused && b.unseen() > 0)?;
        self.read_due(&b.id).then(|| b.id.clone())
    }

    /// The thread open on screen, when its row's dot is white or red: it is seen now (amber waits for the answer).
    fn thread_to_mark(&self) -> Option<String> {
        let Some(Overlay::Thread(sheet)) = self.overlays.last() else { return None };
        let task = self.bots.get(&sheet.bot)?.work.iter().find(|t| t.id == sheet.task)?;
        let news = task.dot.is_some_and(crate::hub::Dot::clears_on_open);
        (self.term_focused && news && self.read_due(&sheet.thread)).then(|| sheet.thread.clone())
    }

    /// Whether `id` needs a receipt now: connected, and not sent already or failed too recently.
    fn read_due(&self, id: &str) -> bool {
        self.online
            && match self.reading.get(id) {
                None => true,
                Some(Receipt::Sent) => false,
                Some(Receipt::RetryAt(at)) => *at <= Instant::now(),
            }
    }

    fn mark_read(&mut self, id: String) {
        self.reading.insert(id.clone(), Receipt::Sent);
        self.call("markRead", json!({"botId": id.clone()}), After::Read(id));
    }

    /// A receipt that failed is sent again after a pause, not on the next tick.
    fn read_failed(&mut self, id: String) {
        self.reading.insert(id, Receipt::RetryAt(Instant::now() + READ_RETRY));
    }

    fn load_history(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        if self.history_busy.contains(&id) || self.history_done.contains(&id) {
            return;
        }
        let oldest = self.oldest(&id).unwrap_or(i64::MAX);
        if oldest <= 1 {
            self.history_done.insert(id);
            return;
        }
        self.history_busy.insert(id.clone());
        self.call("history", json!({"botId": id, "beforeSeq": oldest, "limit": 200}), After::History(id));
    }
}

/// What to update, in the words every client uses (docs/reference/compatibility.md).
pub fn mismatch_text(m: &crate::compat::Mismatch, host: &str) -> String {
    let unnamed = tr("Your computer");
    let host = if host.is_empty() { &unnamed } else { host };
    match m {
        crate::compat::Mismatch::UpdateApp { minimum } => format!(
            "{}: {}",
            tr("Update this app"),
            fill(
                &tr("The app on this computer needs to be {minimum} or newer ({host} requires it)."),
                &[("minimum", minimum), ("host", host)],
            )
        ),
        crate::compat::Mismatch::UpdateHost { version, minimum } => format!(
            "{}: {} ^k → {}",
            tr("Update Codync"),
            fill(
                &tr("Codync on {host} is {version}; that computer needs Codync {minimum} or newer."),
                &[("host", host), ("version", version), ("minimum", minimum)],
            ),
            tr("Check for updates")
        ),
    }
}

/// OSC 52: the terminal puts it on the clipboard, over SSH too.
pub fn copy(text: &str) {
    // Tests run in the developer's terminal: leave its clipboard alone.
    if cfg!(test) {
        return;
    }
    let mut out = std::io::stdout();
    let _ = write!(out, "\x1b]52;c;{}\x07", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, text));
    let _ = out.flush();
}

/// The card among `cards` (oldest first) that the chat's keys answer: the picked one, else the newest.
pub(in crate::tui) fn card_to_answer<'a>(
    cards: impl IntoIterator<Item = &'a Entry>,
    pick: Option<&String>,
) -> Option<&'a Entry> {
    let mut newest = None;
    for e in cards {
        if pick == Some(&e.id) {
            return Some(e);
        }
        newest = Some(e);
    }
    newest
}

fn page(h: usize) -> isize {
    isize::try_from(h.max(4)).unwrap_or(20) - 2
}

pub(super) fn cycle(i: usize, d: isize, n: usize) -> usize {
    let n = isize::try_from(n).unwrap_or(1).max(1);
    usize::try_from((isize::try_from(i).unwrap_or(0) + d).rem_euclid(n)).unwrap_or(0)
}

/// Names the bot's connectors / skills, and lists the installed ones it doesn't use, off.
fn merge_toggles(have: &mut Vec<Toggle>, all: &[Toggle]) {
    for t in all {
        match have.iter_mut().find(|h| h.id == t.id) {
            Some(h) => h.name.clone_from(&t.name),
            None => have.push(Toggle { id: t.id.clone(), name: t.name.clone(), on: false }),
        }
    }
}

/// Case-insensitive substring match: for long fields where a subsequence matches almost anything.
fn contains(query: &str, fields: &[&str]) -> bool {
    let q = query.to_lowercase();
    fields.iter().any(|f| f.to_lowercase().contains(&q))
}

/// Subsequence match, case-insensitive, over any of the fields.
pub fn fuzzy(query: &str, fields: &[&str]) -> bool {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return true;
    }
    fields.iter().any(|f| {
        let mut it = q.iter().peekable();
        for c in f.to_lowercase().chars() {
            if it.peek() == Some(&&c) {
                it.next();
            }
        }
        it.peek().is_none()
    })
}

/// `path` with the computer's `home` folder as `~`, on either kind of separator; unchanged outside the home folder
/// (`/Users/me2` isn't in `/Users/me`) or without one.
pub fn tilde(path: &str, home: &str) -> String {
    let home = home.trim_end_matches(['/', '\\']);
    match path.strip_prefix(home) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with(['/', '\\'])) => format!("~{rest}"),
        _ => path.to_owned(),
    }
}

#[cfg(test)]
pub(in crate::tui) fn test_app() -> App {
    let (tx, _) = tokio::sync::mpsc::unbounded_channel();
    App::new(Client::new("http://127.0.0.1:1", None), tx, String::new())
}

/// Hears every answer still on its way to `app`: a played host (`Client::played`) answers as soon as its task runs.
#[cfg(test)]
pub(in crate::tui) async fn settle(app: &mut App, rx: &mut tokio::sync::mpsc::UnboundedReceiver<Msg>) {
    let mut quiet = 0;
    while quiet < 3 {
        tokio::task::yield_now().await;
        match rx.try_recv() {
            Ok(m) => {
                app.on_msg(m);
                quiet = 0;
            }
            Err(_) => quiet += 1,
        }
    }
}

/// A host that hands each request it gets to `requests`, answering them all alike: its address and `requests`.
#[cfg(test)]
pub(in crate::tui) async fn recording_host() -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a free port");
    let base = format!("http://{}", listener.local_addr().expect("its address"));
    let (seen, requests) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = Vec::new();
            while !request.ends_with(b"}") {
                let mut chunk = [0; 4096];
                let read = socket.read(&mut chunk).await.expect("a request");
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
            }
            let _ = seen.send(String::from_utf8_lossy(&request).into_owned());
            let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}";
            let _ = socket.write_all(answer).await;
        }
    });
    (base, requests)
}

/// The next request [`recording_host`] got.
#[cfg(test)]
pub(in crate::tui) async fn next_request(requests: &mut tokio::sync::mpsc::UnboundedReceiver<String>) -> String {
    tokio::time::timeout(Duration::from_secs(10), requests.recv())
        .await
        .expect("the host hears of it in time")
        .expect("the host is up")
}

/// What `draw` leaves in `area`, line by line.
#[cfg(test)]
pub(in crate::tui) fn screen(
    area: ratatui::layout::Rect,
    draw: impl FnOnce(&mut ratatui::buffer::Buffer),
) -> Vec<String> {
    let mut buf = ratatui::buffer::Buffer::empty(area);
    draw(&mut buf);
    (0..area.height).map(|y| (0..area.width).map(|x| buf[(x, y)].symbol()).collect()).collect()
}

#[cfg(test)]
mod tests;
