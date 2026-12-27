//! What a bot's Computer page holds: its own computer, then **Other computers** (`botComputers`): each of the user's
//! other computers, whether it is on for the bot, what it allows (Files, Shell, Use the computer), its folders and what
//! the bot runs there ([remote computers](../../../../docs/features/remote-computers.md)). The host owns all of it; this
//! only keeps the last answer and builds the `setBotComputer` change a key asks for.

use serde::Deserialize;
use serde_json::{Value, json};

use super::super::app::Editor;
use super::super::l10n::{fill, tr};
use crate::remote_work::computers::{Allowed, Reach, Row, SandboxSupport};
use crate::remote_work::grants::Sandbox;

/// One job the bot runs there (`jobs` of a `botComputers` row).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RemoteJob {
    pub job: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub started: i64,
}

/// One of the user's other computers, as `botComputers` lists it for the bot.
#[derive(Clone, Debug)]
pub struct Other {
    pub row: Row,
    pub jobs: Vec<RemoteJob>,
}

/// Where a computer stands for the bot, which decides what its row offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It answers: its switch and toggles change it.
    Ready,
    /// It was asked for more and waits for someone to allow it there.
    Waiting,
    /// It didn't answer: its row stays, read-only.
    Away,
    /// Its Codync can't serve remote work: the row is disabled with the reason.
    TooOld,
}

impl Other {
    fn parse(v: &Value) -> Option<Self> {
        let row = Row::deserialize(v).ok()?;
        let jobs = v["jobs"].as_array().into_iter().flatten().filter_map(|j| RemoteJob::deserialize(j).ok()).collect();
        Some(Self { row, jobs })
    }

    pub fn name(&self) -> &str {
        &self.row.computer
    }

    /// The switch: on while it allows the bot something or was asked to.
    pub fn on(&self) -> bool {
        self.row.allowed.is_some() || self.row.pending.is_some()
    }

    /// What the toggles show: what the bot asked for while that waits, else what it has.
    pub fn wanted(&self) -> Allowed {
        self.row.pending.as_ref().or(self.row.allowed.as_ref()).cloned().unwrap_or_default()
    }

    pub fn state(&self) -> State {
        match self.row.reach {
            Reach::TooOld => State::TooOld,
            Reach::Away => State::Away,
            Reach::Ready if !self.row.online => State::Away,
            Reach::Ready if self.row.pending.is_some() => State::Waiting,
            Reach::Ready => State::Ready,
        }
    }

    /// Whether its Sandbox switch shows: Shell is on and that computer can run the sandbox and says so (an older one
    /// can't take the switch).
    pub fn sandbox_switch(&self) -> bool {
        self.wanted().shell && matches!(self.row.sandbox_support, Some(SandboxSupport::Full | SandboxSupport::Partial))
    }

    /// Why a key can't change it now; none when it can.
    pub fn read_only(&self) -> Option<String> {
        let name = self.name();
        match self.state() {
            State::TooOld => Some(fill(&tr("Codync on {computer} is too old for this"), &[("computer", name)])),
            State::Away => Some(fill(&tr("{name} is offline. Turn it on to continue."), &[("name", name)])),
            State::Ready | State::Waiting => None,
        }
    }
}

/// The page's Other computers, as the host last listed them.
#[derive(Clone, Debug, Default)]
pub struct Others {
    /// This computer is in a network: without one there is nothing to list.
    pub in_network: bool,
    /// This computer is a cloud computer: its provider could use what its bots get elsewhere.
    pub cloud: bool,
    pub computers: Vec<Other>,
}

impl Others {
    pub fn parse(v: &Value) -> Self {
        let computers = v["computers"].as_array().into_iter().flatten().filter_map(Other::parse).collect();
        Self { in_network: v["inNetwork"] == true, cloud: v["cloud"] == true, computers }
    }
}

/// A line of the page the cursor can be on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// The bot's own computer.
    Own,
    /// Another computer's row, by its place in the list.
    Computer(usize),
    /// One of its folders.
    Folder(usize, usize),
    /// One of the jobs the bot runs there.
    Job(usize, usize),
}

impl Line {
    /// The computer the line belongs to; none for the bot's own.
    pub fn computer(self) -> Option<usize> {
        match self {
            Self::Own => None,
            Self::Computer(i) | Self::Folder(i, _) | Self::Job(i, _) => Some(i),
        }
    }
}

/// "Add folder" on a computer: a typed path, or one of the folders listed there (`remoteBrowse`, which lists only
/// inside what the bot was granted, so a first folder is typed).
#[derive(Clone, Debug)]
pub struct AddFolder {
    pub computer: String,
    pub path: Editor,
    /// The folders listed there; none while they load.
    pub folders: Option<Vec<String>>,
    /// The listed folder picked, none on the typed path.
    pub cursor: Option<usize>,
    pub error: Option<String>,
}

/// A bot's Computer page.
pub struct ComputerPage {
    pub bot: String,
    /// None until the host answers (or on a host without other computers, with `error`).
    pub others: Option<Others>,
    pub error: Option<String>,
    pub cursor: usize,
    /// A call is on its way: its answer is the page's next state.
    pub busy: bool,
    pub add: Option<AddFolder>,
    /// A `botComputers` event came while a call was on its way: the page lists again once it answers.
    pub stale: bool,
}

impl ComputerPage {
    pub fn new(bot: String) -> Self {
        Self { bot, others: None, error: None, cursor: 0, busy: false, add: None, stale: false }
    }

    /// Every line the cursor stops on, in the order they are drawn.
    pub fn lines(&self) -> Vec<Line> {
        let mut lines = vec![Line::Own];
        let Some(others) = &self.others else { return lines };
        for (i, other) in others.computers.iter().enumerate() {
            lines.push(Line::Computer(i));
            if other.on() {
                lines.extend((0..other.wanted().folders.len()).map(|j| Line::Folder(i, j)));
                lines.extend((0..other.jobs.len()).map(|j| Line::Job(i, j)));
            }
        }
        lines
    }

    pub fn line(&self) -> Line {
        self.lines().get(self.cursor).copied().unwrap_or(Line::Own)
    }

    pub fn other(&self, i: usize) -> Option<&Other> {
        self.others.as_ref()?.computers.get(i)
    }

    /// Shows a fresh answer, the cursor kept within the lines.
    pub fn show(&mut self, v: &Value) {
        self.others = Some(Others::parse(v));
        self.busy = false;
        self.error = None;
        self.cursor = self.cursor.min(self.lines().len().saturating_sub(1));
    }
}

/// A grant toggle on a computer's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grant {
    Files,
    Shell,
    Screen,
}

impl Grant {
    pub fn key(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Shell => "shell",
            Self::Screen => "screen",
        }
    }

    fn of(self, a: &Allowed) -> bool {
        match self {
            Self::Files => a.files,
            Self::Shell => a.shell,
            Self::Screen => a.screen,
        }
    }
}

/// Whether the `setBotComputer` change `body` asks that computer for more: a toggle turned on or its sandbox off.
/// (Folders are added in Add folder, which warns itself.)
pub fn asks_more(body: &Value) -> bool {
    [Grant::Files, Grant::Shell, Grant::Screen].iter().any(|g| body[g.key()] == true) || body["sandbox"] == "off"
}

/// `setBotComputer` for one toggle flipped: only the key that changes (the host keeps the rest).
pub fn toggled(bot: &str, other: &Other, toggle: Grant) -> Value {
    json!({"botId": bot, "computer": other.name(), "on": true, toggle.key(): !toggle.of(&other.wanted())})
}

/// `setBotComputer` turning the sandbox of the bot's commands there off (which waits for Allow there) or back on.
pub fn sandbox_flipped(bot: &str, other: &Other) -> Value {
    let now = match other.wanted().sandbox {
        Sandbox::On => Sandbox::Off,
        Sandbox::Off => Sandbox::On,
    };
    json!({"botId": bot, "computer": other.name(), "on": true, "sandbox": now.as_str()})
}

/// `setBotComputer` with `folders` as the whole list; turning the computer on also turns Files on.
pub fn with_folders(bot: &str, other: &Other, folders: &[String]) -> Value {
    let mut body = json!({"botId": bot, "computer": other.name(), "on": true, "folders": folders});
    if !other.on() {
        body["files"] = true.into();
    }
    body
}

/// `setBotComputer` turning the computer off for the bot.
pub fn off(bot: &str, other: &Other) -> Value {
    json!({"botId": bot, "computer": other.name(), "on": false})
}

#[cfg(test)]
pub(in crate::tui) mod tests {
    use super::*;

    /// A `botComputers` row for tests: `name`, online, with what `allowed` and `pending` say.
    pub fn row(name: &str, allowed: Value, pending: Value) -> Value {
        let mut row = json!({"computer": name, "computerId": format!("id-{name}"), "network": "n", "online": true,
            "reach": "ready", "computerUse": false, "os": "linux", "version": "2.65.0", "answeredAt": 1});
        row["allowed"] = allowed;
        row["pending"] = pending;
        row
    }

    fn other(v: &Value) -> Other {
        Other::parse(v).expect("a row")
    }

    #[test]
    fn a_row_reads_its_state_from_reach_online_and_pending() {
        let granted = json!({"files": true, "shell": false, "screen": false, "folders": ["/srv/app"]});
        assert_eq!(other(&row("vps", granted.clone(), Value::Null)).state(), State::Ready);
        assert_eq!(other(&row("vps", Value::Null, granted.clone())).state(), State::Waiting);
        let mut away = row("vps", granted.clone(), Value::Null);
        away["online"] = false.into();
        assert_eq!(other(&away).state(), State::Away);
        assert!(other(&away).on(), "what it allowed stays on while it is away");
        let mut old = row("desk", Value::Null, Value::Null);
        old["reach"] = "tooOld".into();
        let old = other(&old);
        assert_eq!(old.state(), State::TooOld);
        assert!(old.read_only().is_some_and(|why| why.contains("too old")));
        assert!(!old.on());
    }

    #[test]
    fn the_toggles_show_what_waits_over_what_it_has() {
        let had = json!({"files": true, "shell": false, "screen": false, "folders": ["/a"]});
        let asked = json!({"files": true, "shell": true, "screen": false, "folders": ["/a"]});
        let o = other(&row("vps", had, asked));
        assert!(o.wanted().shell, "the shell it asked for shows while it waits");
        assert_eq!(
            toggled("b", &o, Grant::Shell),
            json!({"botId": "b", "computer": "vps", "on": true, "shell": false})
        );
    }

    #[test]
    fn the_sandbox_switch_shows_with_shell_on_a_computer_that_can_run_it() {
        let shell = json!({"files": true, "shell": true, "screen": false, "folders": ["/a"]});
        let mut v = row("vps", shell.clone(), Value::Null);
        assert!(!other(&v).sandbox_switch(), "an older computer doesn't say: no switch");
        v["sandboxSupport"] = "full".into();
        let o = other(&v);
        assert!(o.sandbox_switch());
        assert_eq!(o.wanted().sandbox, Sandbox::On, "on unless turned off");
        assert_eq!(sandbox_flipped("b", &o), json!({"botId": "b", "computer": "vps", "on": true, "sandbox": "off"}));
        v["sandboxSupport"] = "unsupported".into();
        assert!(!other(&v).sandbox_switch(), "nothing to turn off");
        let mut files =
            row("vps", json!({"files": true, "shell": false, "screen": false, "folders": ["/a"]}), Value::Null);
        files["sandboxSupport"] = "full".into();
        assert!(!other(&files).sandbox_switch(), "only beside Shell");
    }

    #[test]
    fn turning_a_computer_on_with_a_folder_turns_files_on() {
        let o = other(&row("vps", Value::Null, Value::Null));
        let body = with_folders("b", &o, &["/srv/app".into()]);
        assert_eq!(body, json!({"botId": "b", "computer": "vps", "on": true, "folders": ["/srv/app"], "files": true}));
        let on =
            other(&row("vps", json!({"files": true, "shell": false, "screen": false, "folders": []}), Value::Null));
        assert!(with_folders("b", &on, &[]).get("files").is_none(), "only the folders change");
        assert_eq!(off("b", &on), json!({"botId": "b", "computer": "vps", "on": false}));
    }

    #[test]
    fn the_lines_list_folders_and_jobs_only_under_a_computer_that_is_on() {
        let mut on =
            row("vps", json!({"files": true, "shell": true, "screen": false, "folders": ["/a", "/b"]}), Value::Null);
        on["jobs"] = json!([{"job": "j1", "command": "npm run dev", "cwd": "/a", "running": true, "started": 1}]);
        let off = row("desk", Value::Null, Value::Null);
        let mut page = ComputerPage::new("b".into());
        assert_eq!(page.lines(), [Line::Own], "loading: only its own computer");
        page.show(&json!({"inNetwork": true, "computers": [on, off]}));
        assert_eq!(
            page.lines(),
            [Line::Own, Line::Computer(0), Line::Folder(0, 0), Line::Folder(0, 1), Line::Job(0, 0), Line::Computer(1)]
        );
        page.cursor = 5;
        page.show(&json!({"inNetwork": true, "computers": []}));
        assert_eq!((page.cursor, page.line()), (0, Line::Own), "the cursor stays within the lines");
    }
}
