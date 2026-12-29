//! What the host sends: transcript entries and the messages that carry them, and the states a bot shows (the bot
//! itself is in `bot`).

use serde_json::Value;

use crate::chat::calls::UNTITLED;
use crate::chat::decision;

use super::super::l10n::tr;
use super::super::manage::Reply;

pub enum Msg {
    Online(bool),
    /// A new events connection asked for everything after `since`; its `hello` starts the catch-up.
    Connected {
        since: i64,
    },
    FileDownload {
        id: String,
        status: Result<String, String>,
        done: bool,
    },
    Event(Value),
    Reply(After, Result<Value, String>),
    /// The stream is starting over from rev 0: drop what we have.
    Rewind,
    /// A setup terminal's output or exit.
    Term(String, Value),
}

/// What to do with a command's reply.
#[derive(Clone)]
pub enum After {
    Nothing,
    BrowserDetails(String),
    /// `markRead` for this chat or thread (its id): failed, it is sent again after a pause.
    Read(String),
    /// A permission card's answer arrived (or couldn't).
    Answered(String),
    Sent(String),
    Connection(String, super::super::connections::Step),
    Hello,
    /// `track`: fire and forget; analytics never surfaces an error.
    Tracked,
    /// `refreshThreadPr` answered for thread `thread`, asked while its task's `pr` was `asked`. An error says
    /// nothing.
    ThreadPr {
        thread: String,
        asked: Option<crate::chat::work::pull::Pull>,
    },
    Analytics,
    /// The host rewound this bot's chat (`rewind`): its message goes back to the box.
    Rewound(String),
    /// A queued message came back for the box (`recallQueued`): the `botId` and, for a thread's, `taskId` it was
    /// asked with.
    Recalled(Value),
    AutoOrder,
    AutoResend,
    ThreadKeep,
    CredentialsReset,
    History(String),
    /// The newest messages of a group another computer has.
    GroupRead(String),
    /// The bots of other computers a group can take in.
    GroupBots,
    Dirs(String),
    WorkspaceSelected(String),
    Pairing,
    /// The pair sheet's `cloudStatus` and `pairingRequests`.
    Cloud,
    PairingRequests,
    /// The pair sheet's answer to a waiting phone.
    PairingDecided,
    Backends,
    Update,
    Saved,
    Connectors,
    Skills,
    Installed,
    /// Memory, routines, marketplace, sign-in (`manage`).
    Sheet(Reply),
    /// The network sheet's calls.
    Network(super::super::manage::NetReply),
    /// The MCP access sheet's calls.
    Mcp(super::super::manage::McpReply),
    /// A move in the Usage chooser, to this row.
    UsageOrder(usize),
    /// A bot's sandbox, changed or read again (`setBotSandbox`, `botSandbox`).
    BotSandbox,
    /// `setBotSandbox`'s answer, which the next change waits for.
    SandboxSaved,
    /// What was typed on this field of a bot's sandbox went out to be added: refused, it comes back to be fixed.
    SandboxItem(super::Field, String),
    /// `setProjectSettings` for bot `bot`, whose answer was `before` until it was shown changed: failed, it is
    /// shown so again (its offer open again).
    ProjectSettings {
        bot: String,
        before: super::project_settings::Answer,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Idle,
    Working,
    NeedsYou,
    Failed,
}

/// What a bot's row shows, highest priority first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mark {
    Need,
    Error,
    Unread,
    Work,
    Idle,
}

impl Mark {
    pub fn priority(self) -> u8 {
        match self {
            Self::Need => 4,
            Self::Error => 3,
            Self::Unread => 2,
            Self::Work => 1,
            Self::Idle => 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    User,
    Agent,
    Thought,
    Tool,
    Plan,
    Permission,
    /// A `request_decision` card: the bot asks the user to pick one of its options.
    Decision,
    Notice,
    Other,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub seq: i64,
    pub turn: i64,
    pub kind: Kind,
    pub data: Value,
    pub created_at: i64,
}

impl Entry {
    pub(in crate::tui) fn parse(v: &Value) -> Option<(String, Self)> {
        let kind = match v["kind"].as_str()? {
            "user" => Kind::User,
            "agent" => Kind::Agent,
            "thought" => Kind::Thought,
            "tool" => Kind::Tool,
            "plan" => Kind::Plan,
            "permission" => Kind::Permission,
            "notice" if v["data"]["decision"] == true => Kind::Decision,
            "notice" => Kind::Notice,
            _ => Kind::Other,
        };
        Some((
            v["botId"].as_str()?.to_owned(),
            Self {
                id: v["id"].as_str()?.to_owned(),
                seq: v["seq"].as_i64()?,
                turn: v["turn"].as_i64().unwrap_or(0),
                kind,
                data: v["data"].clone(),
                created_at: v["createdAt"].as_i64().unwrap_or(0),
            },
        ))
    }

    pub fn text(&self) -> &str {
        self.data["text"].as_str().unwrap_or_default()
    }

    /// Files sent with a user message: `(name, size)`.
    pub fn attachments(&self) -> Vec<(&str, u64)> {
        self.data["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| Some((a["name"].as_str()?, a["size"].as_u64().unwrap_or(0))))
            .collect()
    }

    /// A notice's line; a voice call gets its length ("Voice chat · 00:16"), and its title stays as its bot wrote it.
    pub fn notice_text(&self) -> String {
        let text = self.text();
        match self.data["callSeconds"].as_u64() {
            Some(s) => {
                let title = if text == UNTITLED { tr(UNTITLED) } else { text.into() };
                format!("{title} · {:02}:{:02}", s / 60, s % 60)
            }
            None => tr(text).into_owned(),
        }
    }

    /// Of memory and context, only a fresh conversation gets a line: memory lives in the bot's memory settings, a
    /// summary keeps the same conversation going, and a kept handoff changed nothing.
    pub fn is_silent_notice(&self) -> bool {
        self.kind == Kind::Notice
            && (self.data["memory"].is_object()
                || self.data["memoryFile"].is_object()
                || self.data["compaction"].is_object()
                || self.data["handoff"]["status"] == "kept")
    }

    /// The routine whose run this line announces. The failure notices (`retry`; `error` style from hosts before 2.21)
    /// and "Created routine" (no `runId`) name a routine too.
    pub fn routine_run(&self) -> Option<&str> {
        let announces = self.kind == Kind::Notice
            && self.data["runId"].is_string()
            && self.data.get("retry").is_none()
            && self.data["style"] != "error";
        announces.then(|| self.data["routineId"].as_str()).flatten()
    }

    /// A routine run's status line: its "Routine · <name>" or an automatic "Trying again" after a failure, which
    /// Show routine runs off hides. A failure that waits on the user (`error` style), "Created routine" (no `runId`)
    /// and a workflow's lines (a `runId`, no `routineId`) aren't.
    pub fn is_routine_status(&self) -> bool {
        self.kind == Kind::Notice
            && self.data["routineId"].is_string()
            && self.data["runId"].is_string()
            && self.data["style"] != "error"
    }

    pub fn is_final(&self) -> bool {
        self.kind == Kind::Agent && self.data["final"].as_bool().unwrap_or(false)
    }

    /// A step the working line unfolds: thinking, narration, a tool call or a plan, never the bot's bookkeeping
    /// (nor a call an older host didn't flag either way).
    pub fn is_working_step(&self) -> bool {
        match self.kind {
            Kind::Thought => !self.text().trim().is_empty(),
            Kind::Agent => !self.is_final() && !crate::chat::group::is_pass(self.text()),
            Kind::Tool => self.data["bookkeeping"] == false,
            Kind::Plan => true,
            _ => false,
        }
    }

    /// A message the user can answer with a reply: theirs, or a final reply (the host checks too).
    pub fn takes_reply(&self) -> bool {
        self.kind == Kind::User || self.is_final()
    }

    /// The text a reply quotes: the message's, or its files' names.
    pub fn quoted(&self) -> String {
        crate::store::message_text(&self.data)
    }

    /// What the chat shows as a message: the user's, and each turn's final reply.
    pub fn is_message(&self) -> bool {
        self.kind == Kind::User || self.is_final() || self.data["connectionRequest"].is_object()
    }

    /// The id of the message this one quotes (`replyTo`): `q` shows it.
    pub fn quotes(&self) -> Option<&str> {
        self.data["replyTo"]["id"].as_str()
    }

    /// An artifact card's artifact id (`docs/features/artifacts.md`): `o` opens it, `f` saves it.
    pub fn artifact(&self) -> Option<&str> {
        if self.is_final() { self.data["artifact"]["id"].as_str() } else { None }
    }

    /// A line that folds away a longer text: a handoff, a long message or conclusion, an answered request, or a voice
    /// call's conversation (`o` shows it).
    pub fn unfolds(&self) -> bool {
        crate::tui::view::unfoldable(self).is_some()
            || self.settled_request()
            || (self.kind == Kind::Notice && (self.call().is_some() || self.data["conclusion"]["foldable"] == true))
    }

    /// An approval that no longer waits: neighbours of these are one line.
    pub fn settled_request(&self) -> bool {
        self.kind == Kind::Permission && !self.pending()
    }

    /// The voice call this was said in, or that this line ends (`chat::calls`).
    pub fn call(&self) -> Option<&str> {
        self.data["call"].as_str()
    }

    /// A failure notice that offers adding a fallback agent (`A`).
    pub fn adds_fallback(&self) -> bool {
        self.kind == Kind::Notice && self.data["addFallback"] == true
    }

    /// A failed routine run's notice that offers running it again (`F`).
    pub fn retries(&self) -> bool {
        self.kind == Kind::Notice && self.data["retry"] == true && self.data["runId"].is_string()
    }

    /// A chain paused near its usage limit, whose notice lets it go on (`F`, `continueChain`).
    pub fn continues(&self) -> bool {
        self.kind == Kind::Notice && self.data["continueChain"] == true
    }

    /// The plan thread a chat's notice tells of (`planThread`: a plan opened, or work started from it), which `↵`
    /// opens: its task's id.
    pub fn plan_thread(&self) -> Option<&str> {
        (self.kind == Kind::Notice).then(|| self.data["planThread"]["id"].as_str()).flatten()
    }

    /// The bot a manager's `Created bot …` notice tells of, by its id.
    pub(super) fn created_bot(&self) -> Option<&str> {
        (self.kind == Kind::Notice).then(|| self.data["createdBotId"].as_str()).flatten()
    }

    /// Whether it is a capsule (docs/design/ui-conventions.md#conversation-capsule): one round of a conversation, or
    /// work handed out.
    pub fn capsule(&self) -> bool {
        (self.kind == Kind::Notice || (self.kind == Kind::User && self.data["from"] == "host"))
            && self.data["conversation"].is_object()
    }

    /// The page a capsule leads to; none when what came of it is all there is.
    pub fn conversation(&self) -> Option<&str> {
        self.capsule().then(|| self.data["conversation"]["id"].as_str()).flatten()
    }

    /// Whether a capsule's talk is over and brought nothing here, so it folds away with those beside it.
    pub(super) fn folds_away(&self) -> bool {
        let link = &self.data["conversation"];
        link["work"] != true && link["brought"] != true && link["state"] != "waiting"
    }

    /// Whether it is the divider a round of a page begins with.
    pub fn is_round(&self) -> bool {
        self.kind == Kind::Notice && self.data["round"].is_object()
    }

    /// How many earlier rounds' records a round began with, which its divider's line opens to.
    pub fn carries(&self) -> usize {
        self.data["round"]["carries"].as_array().map_or(0, Vec::len)
    }

    pub fn pending(&self) -> bool {
        match self.kind {
            Kind::Permission => self.data["status"] == "pending",
            Kind::Decision => decision::Status::of(&self.data) == Some(decision::Status::Pending),
            _ => false,
        }
    }

    /// A choice card's options, in the order the bot offered them.
    pub fn choices(&self) -> Vec<String> {
        self.data["choices"].as_array().into_iter().flatten().filter_map(|o| o.as_str().map(str::to_owned)).collect()
    }

    /// A choice card's question: the computer's own part (`ours`, a plan's card), up to the first blank line, in the
    /// terminal's language, a bot's words as it wrote them.
    pub fn question(&self) -> String {
        let question = self.data["question"].as_str().unwrap_or_default();
        if self.data["ours"] != true {
            return question.to_owned();
        }
        let (asks, rest) = question.split_at(question.find("\n\n").unwrap_or(question.len()));
        format!("{}{rest}", tr(asks))
    }

    /// A message in the user's place as its bubble shows it: the computer's own sentence (`ours`, a connection's setup is
    /// done) in the terminal's language, what someone wrote as it is.
    pub fn sent_text(&self) -> std::borrow::Cow<'_, str> {
        if self.data["ours"] == true { tr(self.text()) } else { self.text().into() }
    }

    /// A choice as its card shows it.
    pub fn choice_label(&self, choice: &str) -> String {
        if self.data["ours"] == true { tr(choice).into_owned() } else { choice.to_owned() }
    }

    /// Labels sent by numbered/function keys: decisions use their text; permissions keep their option ids.
    pub fn answer_options(&self) -> Vec<String> {
        if self.kind == Kind::Decision { self.choices() } else { self.options().into_iter().map(|o| o.0).collect() }
    }

    /// What a thread was told: the host's words, another thread's or an outside app's (`mcp`), never typed by the user.
    pub fn told(&self) -> bool {
        self.kind == Kind::User && (self.data["from"] == "host" || self.data["mcp"].is_object())
    }

    /// In a conversation between bots, the author's thread that asked, which `↵` opens: its bot's and its task's ids;
    /// none where the host hides which it is.
    pub fn asking_thread(&self) -> Option<(&str, &str)> {
        let from = &self.data["fromThread"];
        (self.kind == Kind::Agent && from["titleHidden"] != true)
            .then(|| Some((from["botId"].as_str()?, from["taskId"].as_str()?)))
            .flatten()
    }

    /// A message waiting for its turn, the user's or one that waits for the computer that has its group: it shows above
    /// the composer, not in the chat.
    pub fn queued(&self) -> bool {
        (self.kind == Kind::User && self.data["status"] == "queued") || self.undelivered()
    }

    /// Whether no list shows it: a queued message the user took back (`unqueue`), or an option pressed on a choice card
    /// that the agent hasn't read yet, which only its card shows (`answer_waits`).
    pub fn hidden(&self) -> bool {
        self.data["removed"] == true || (self.queued() && self.data["from"] == "decision")
    }

    /// A choice card whose answer the agent hasn't read yet.
    pub fn answer_waits(&self) -> bool {
        self.kind == Kind::Decision && !self.data[decision::ANSWER_WAITS].is_null()
    }

    /// Something that lasts between computers (a stored action's card, `actionKind`): another one's bot using this
    /// computer, or a bot here taking part in another one's group. It reads Allow / Decline, answered with `a` / `d`.
    pub fn is_grant_request(&self) -> bool {
        use crate::actions::Kind as Action;
        self.kind == Kind::Permission
            && self.data["actionKind"].as_str().and_then(Action::parse).is_some_and(Action::is_elsewheres)
    }

    /// Approval options in the apps' order: allow once, allow always, reject once, reject always.
    pub fn options(&self) -> Vec<(String, String, String)> {
        let rank = |k: &str| match k {
            "allow_once" => 0,
            "allow_conversation" => 1,
            "allow_always" => 2,
            "reject_once" => 3,
            "reject_always" => 4,
            _ => 9,
        };
        let mut o: Vec<(String, String, String)> = self.data["options"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| {
                let s = |k: &str| o[k].as_str().unwrap_or_default().to_owned();
                (s("optionId"), s("name"), s("kind"))
            })
            .collect();
        o.sort_by_key(|(_, _, k)| rank(k));
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn permission_options_follow_app_order() {
        let e = Entry {
            id: "p".into(),
            seq: 1,
            turn: 1,
            kind: Kind::Permission,
            data: json!({"status": "pending", "options": [
                {"optionId": "r", "name": "Reject", "kind": "reject_once"},
                {"optionId": "a", "name": "Allow", "kind": "allow_once"},
            ]}),
            created_at: 0,
        };
        assert!(e.pending());
        let kinds: Vec<String> = e.options().into_iter().map(|o| o.2).collect();
        assert_eq!(kinds, ["allow_once", "reject_once"]);
    }

    #[test]
    fn decision_notice_keys_keep_all_twelve_labels_in_order() {
        let choices: Vec<_> = (1..=12).map(|i| format!("Choice {i}")).collect();
        let (_, entry) = Entry::parse(&json!({"id":"c","botId":"b","seq":1,"kind":"notice",
            "data":{"decision":true,"choices":choices,"status":"pending"}}))
        .unwrap();
        assert_eq!(entry.kind, Kind::Decision);
        assert!(entry.pending());
        assert_eq!(entry.answer_options(), choices);
        assert!(entry.options().is_empty(), "choice labels never become permission option ids");
    }

    #[test]
    fn what_the_computer_writes_in_a_chat_is_translated_and_what_a_bot_or_a_person_writes_stays() {
        crate::tui::l10n::set_language("zh-Hant");
        let read = |kind: &str, data: Value| {
            Entry::parse(&json!({"id": "e", "botId": "b", "seq": 1, "kind": kind, "data": data})).unwrap().1
        };
        let asks = "Open a plan thread for “Login”?\n\nOpen plan thread";
        let plan =
            read("notice", json!({"decision": true, "question": asks, "choices": ["Open plan thread"], "ours": true}));
        assert_eq!(plan.question(), "要為「Login」開啟計劃 thread 嗎？\n\nOpen plan thread", "the bot's words follow");
        assert_eq!(plan.choice_label("Open plan thread"), "開啟計劃 thread");
        let bots = read("notice", json!({"decision": true, "question": asks, "choices": ["Open plan thread"]}));
        assert_eq!(bots.question(), asks);
        assert_eq!(bots.choice_label("Open plan thread"), "Open plan thread");
        assert_eq!(read("user", json!({"text": "Settings", "ours": true})).sent_text(), "設定");
        assert_eq!(read("user", json!({"text": "Settings"})).sent_text(), "Settings", "what someone wrote stays");
        let call = |title: &str| read("notice", json!({"text": title, "callSeconds": 16, "call": "c"})).notice_text();
        assert_eq!(call("Voice chat"), "語音 · 00:16", "until its bot gives it a title");
        assert_eq!(call("Settings"), "Settings · 00:16");
    }
}
