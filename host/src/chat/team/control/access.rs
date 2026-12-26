//! Who may do what through the `codync` MCP tools ([MCP access](../../../../../docs/features/mcp-access.md)): the
//! class every tool is declared under (in [`class`], the one table), and the check every call passes before its
//! handler runs ([`admit`]), at the level the access rules give the caller (`crate::access`).

use crate::chat::send::thread_named;
use crate::chat::work::SEND;
use codync_network::Access;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use crate::access::Level;

impl Level {
    /// The network ceiling a thread this level started works under (`work::access_of`): its agent's mode is no
    /// freer than it, nothing is approved for it, and it calls only the host tools that read or answer.
    pub fn ceiling(self) -> Access {
        match self {
            Self::Deny | Self::Read | Self::Ask => Access::Ask,
            Self::Auto => Access::Auto,
            Self::Allow => Access::Allow,
        }
    }
}

/// What a tool does, declared once per tool in [`class`]: what its caller must be allowed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    /// The messaging tools (`list_bots`, `send_message`, `read_replies`, the mailbox), which `assistant` checks against
    /// each bot's row: reading at Read, writing to a bot at Ask or more. `send_message` to a thread is
    /// [`Self::WritesThreads`].
    Messages,
    /// Reads only.
    Reads,
    /// Starts a thread, at a level no higher than the caller's.
    StartsThreads,
    /// Writes to, steers or answers a thread the caller sees, whose own level is no higher than the caller's.
    WritesThreads,
    /// Starts the owner's own work, which picks its own approvals (a routine's or a workflow's run): Allow only.
    WritesOwnerWork,
}

impl Class {
    pub fn word(self) -> &'static str {
        match self {
            Self::Messages => "messages",
            Self::Reads => "reads",
            Self::StartsThreads => "startsThreads",
            Self::WritesThreads => "writesThreads",
            Self::WritesOwnerWork => "writesOwnerWork",
        }
    }
}

/// The class of every tool on the `codync` server and the scope it needs; `None` for a name it doesn't have. A tool
/// that isn't here can't be called (the test below checks every listed tool is).
pub fn declared(tool: &str, args: &Value) -> Option<(Class, Option<Scope>)> {
    use {Class as C, Scope as S};
    Some(match tool {
        // By whom it goes to, never by the tool's name: an app let message bots may not write to threads for that.
        SEND if args["to"].as_str().is_some_and(|to| thread_named(to).is_some()) => {
            (C::WritesThreads, Some(S::Threads))
        }
        "list_bots" | SEND | "read_replies" | "whoami" | "set_name" | "check_inbox" => (C::Messages, None),
        // The Tasks extension's methods, never listed as tools: each checks the scope of its task's kind itself.
        "worker_capabilities" | "tasks_get" | "tasks_watch" | "tasks_listen" => (C::Reads, None),
        // Listing and reading what waits on the user only reads; answering a choice writes to the thread.
        "thread_pending" if args["action"] == "answer" => (C::WritesThreads, Some(S::Threads)),
        "thread_list" | "thread_wait" | "thread_read" | "thread_pending" => (C::Reads, Some(S::Threads)),
        "thread_launch" => (C::StartsThreads, Some(S::Threads)),
        "thread_update" | "thread_steer" | "thread_interrupt" => (C::WritesThreads, Some(S::Threads)),
        "routine_list" => (C::Reads, Some(S::Routines)),
        "routine_run" => (C::WritesOwnerWork, Some(S::Routines)),
        "workflow_list" => (C::Reads, Some(S::Workflows)),
        "workflow_run" => (C::WritesOwnerWork, Some(S::Workflows)),
        "tasks_update" | "tasks_cancel" => (C::WritesThreads, None),
        _ => return None,
    })
}

/// The Tasks extension's reads, which poll and follow: their calls count apart from the others'.
pub fn follows_tasks(tool: &str) -> bool {
    matches!(tool, "tasks_get" | "tasks_watch" | "tasks_listen")
}

/// A tool's class ([`declared`]).
pub fn class(tool: &str, args: &Value) -> Option<Class> {
    declared(tool, args).map(|(class, _)| class)
}

/// What a caller may reach besides its level.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    /// Start threads and act on the ones it started.
    Threads,
    /// Also see and act on the other threads of the bots it may reach (never another app's or the user's threads
    /// without a bot).
    AllThreads,
    Routines,
    Workflows,
}

/// Why a call was refused, with the code the caller reads (`code` in the tool's error).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    CapabilityDenied,
    ModeEscalationDenied,
    NotFound,
    InvalidRequest,
    RateLimited,
    Revoked,
    Expired,
}

#[derive(Debug)]
pub struct Refusal {
    pub code: Code,
    message: String,
}

impl Refusal {
    pub fn err(code: Code, message: impl Into<String>) -> anyhow::Error {
        Self { code, message: message.into() }.into()
    }
}

/// The tool error an app reads: the words, then the code it can act on.
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (code: {})", self.message, json!(self.code).as_str().unwrap_or_default())
    }
}

impl std::error::Error for Refusal {}

/// What is never done for an app: approving a request. Said in every refusal of a write, so the app tells the user.
pub const ACT_DIRECTLY: &str = "This call does not create an approval request; have the user act directly in Codync.";

/// A call that passed [`admit`]: its handler runs only with one (the field keeps it from being made elsewhere).
pub struct Admitted {
    /// The level it acts under: what the rules give the caller and its own limit, the lesser.
    pub ceiling: Level,
    _made_here: (),
}

/// The level a caller the rules give `approved` acts under: the `limit` it asks for itself narrows it, never widens.
pub fn ceiling(approved: Level, limit: Option<Level>) -> Level {
    approved.min(limit.unwrap_or(Level::Allow))
}

/// Lets `tool` through for a caller acting under `ceiling` with `scopes`, or says why not. What each handler checks
/// further (the thread's own level, a requested level, the bots and folders it may reach) is its own.
pub fn admit(tool: &str, args: &Value, ceiling: Level, scopes: &[Scope]) -> anyhow::Result<Admitted> {
    let (class, needs) =
        declared(tool, args).ok_or_else(|| Refusal::err(Code::NotFound, format!("unknown tool: {tool}")))?;
    let denied = |why: String| Err(Refusal::err(Code::CapabilityDenied, why));
    if ceiling == Level::Deny {
        return denied(
            "this computer's access rules don't let this app in. Have the user change them in Codync.".into(),
        );
    }
    if ceiling == Level::Read && !matches!(class, Class::Messages | Class::Reads) {
        return denied(format!("{tool} changes things, and this app may only read here. {ACT_DIRECTLY}"));
    }
    if class == Class::WritesOwnerWork {
        owner_work(tool, ceiling)?;
    }
    if let Some(scope) = needs.filter(|s| !scopes.contains(s)) {
        return denied(format!("this app wasn't given {} access here", json!(scope).as_str().unwrap_or_default()));
    }
    Ok(Admitted { ceiling, _made_here: () })
}

/// Refuses the owner's own work (a routine's or a workflow's run, which picks its own approvals) to a caller under
/// `ceiling` below Allow: checked on the way in, and again against the bot's own row, or the rows naming any agent.
pub fn owner_work(tool: &str, ceiling: Level) -> anyhow::Result<()> {
    if ceiling < Level::Allow {
        return Err(Refusal::err(
            Code::CapabilityDenied,
            format!(
                "{tool} starts the user's own work, which picks its own approvals: only an app at Allow may. {ACT_DIRECTLY}"
            ),
        ));
    }
    Ok(())
}

/// Refuses a thread at `level` to a caller under `ceiling`: it could make the thread work more freely than it may.
pub fn within(level: Level, ceiling: Level, what: &str) -> anyhow::Result<()> {
    if level > ceiling {
        return Err(Refusal::err(
            Code::ModeEscalationDenied,
            format!(
                "{what} runs at {}, above the {} this app may use here. {ACT_DIRECTLY}",
                level.word(),
                ceiling.word()
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_on_the_codync_server_has_a_class() {
        let tools = crate::chat::team::assistant::tools();
        for tool in tools.as_array().expect("a list") {
            let name = tool["name"].as_str().expect("a name");
            assert!(class(name, &json!({})).is_some(), "{name} has no access class");
        }
        assert_eq!(class("thread_pending", &json!({"action": "answer"})), Some(Class::WritesThreads));
        assert_eq!(class("thread_pending", &json!({"action": "list"})), Some(Class::Reads));
        assert_eq!(class("a_tool_added_later", &json!({})), None);
    }

    #[test]
    fn a_ceiling_only_narrows() {
        assert_eq!(ceiling(Level::Ask, Some(Level::Allow)), Level::Ask, "a limit never widens");
        assert_eq!(ceiling(Level::Allow, Some(Level::Read)), Level::Read);
        assert_eq!(ceiling(Level::Auto, None), Level::Auto);
        assert!(
            Level::Deny < Level::Read
                && Level::Read < Level::Ask
                && Level::Ask < Level::Auto
                && Level::Auto < Level::Allow
        );
    }

    #[test]
    fn a_denied_app_is_refused_everything() {
        let refused = admit("thread_list", &json!({}), Level::Deny, &[Scope::Threads]).err().expect("refused");
        assert_eq!(refused.downcast_ref::<Refusal>().map(|r| r.code), Some(Code::CapabilityDenied));
    }

    #[test]
    fn a_read_only_app_is_refused_every_write_before_anything_else() {
        let all = [Scope::Threads, Scope::Routines, Scope::Workflows];
        for tool in
            ["thread_launch", "thread_update", "thread_steer", "thread_interrupt", "routine_run", "workflow_run"]
        {
            let refused = admit(tool, &json!({}), Level::Read, &all).err().expect("refused");
            let code = refused.downcast_ref::<Refusal>().expect("a refusal").code;
            assert_eq!(code, Code::CapabilityDenied, "{tool}");
            assert!(refused.to_string().contains(ACT_DIRECTLY), "{refused}");
        }
        assert!(admit("thread_pending", &json!({"action": "answer"}), Level::Read, &all).is_err());
        assert!(admit(SEND, &json!({"to": "thread:t"}), Level::Read, &all).is_err());
        for tool in ["thread_list", "thread_read", "thread_wait", "worker_capabilities", "send_message"] {
            assert!(admit(tool, &json!({}), Level::Read, &all).is_ok(), "{tool}");
        }
    }

    #[test]
    fn a_message_goes_by_the_rules_of_whom_it_is_to() {
        let to = |to: &str| json!({"to": to, "text": "hi"});
        assert!(admit(SEND, &to("bot:b1"), Level::Ask, &[]).is_ok(), "a bot needs no scope");
        assert!(admit(SEND, &to("thread:t"), Level::Ask, &[]).is_err(), "a thread needs the threads scope");
        assert!(admit(SEND, &to("thread:t"), Level::Ask, &[Scope::Threads]).is_ok());
        assert_eq!(class(SEND, &to("bot:thread:t")), Some(Class::Messages), "only the recipient's own prefix counts");
    }

    #[test]
    fn owner_work_needs_full_and_each_area_its_scope() {
        let all = [Scope::Threads, Scope::Routines, Scope::Workflows];
        assert!(admit("routine_run", &json!({}), Level::Auto, &all).is_err());
        assert!(admit("workflow_run", &json!({}), Level::Allow, &all).is_ok());
        assert!(admit("routine_list", &json!({}), Level::Allow, &[Scope::Threads]).is_err(), "no routines scope");
        assert!(admit("thread_launch", &json!({}), Level::Ask, &[Scope::Routines]).is_err(), "no threads scope");
    }

    #[test]
    fn a_thread_above_the_ceiling_is_an_escalation() {
        let refused = within(Level::Allow, Level::Auto, "That thread").expect_err("refused");
        assert_eq!(refused.downcast_ref::<Refusal>().map(|r| r.code), Some(Code::ModeEscalationDenied));
        assert!(within(Level::Ask, Level::Auto, "x").is_ok());
        assert_eq!(
            (Level::Ask.ceiling(), Level::Auto.ceiling(), Level::Allow.ceiling()),
            (Access::Ask, Access::Auto, Access::Allow)
        );
    }
}
