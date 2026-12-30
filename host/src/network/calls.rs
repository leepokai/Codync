//! Calls between this computer and the user's other ones (codync-network's `Call`): the one place that takes each
//! node's incoming calls ([`serve`]) and routes them by `op` to the module that answers it, and the way out
//! ([`call`], [`ask`]). A feature adds its ops to [`Op`] and an arm to [`route`]; it never takes a node's calls
//! itself (a node has one taker).
//!
//! The calling computer is known by its network key (`IncomingCall::peer`), never by its name. `caller.agent` is
//! the bot's address name there, which this computer can't check: each op decides what the caller may.

use super::{Slot, split_computer};
use crate::chat::group::across;
use crate::hub::Hub;
use codync_network::{Call, CallError, Caller, Calling, Frame, IncomingCall, Peer};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What another computer may ask this one to do, as the wire names it. Every op but `grants` and the groups' answers a
/// bot of the calling computer only as far as this computer's grant for it allows (`remote_work`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// What this computer lets the calling bot do here, and whether its screen can be used.
    Grants,
    /// The calling bot gives up its grant here.
    Revoke,
    Read,
    Write,
    Edit,
    Glob,
    Grep,
    /// The folders in a granted folder, to pick one.
    Browse,
    /// The pieces of a copy: what a folder holds, a file sent, a piece of one received.
    List,
    Get,
    Put,
    /// A command, and the background jobs it left.
    Bash,
    Job,
    Jobs,
    /// The calling bot asks for a grant, which someone allows here on a card.
    Request,
    /// A git worktree made here for one of the caller's threads, and looked over when it ends.
    Worktree,
    /// A granted folder's instruction files and skills, for the caller's prompt.
    Instructions,
    /// The calling computer changed what it lets one of this computer's bots do (`bot`: its address name, or `*`):
    /// this computer asks it again, so the bot hears of it at its next turn.
    Granted,
    /// This computer's screen: its computer tools, one of them run, and the caller's turn ended (the lock goes).
    ScreenTools,
    Screen,
    ScreenRelease,
    /// A group with a bot of this computer in it asks for that bot (`chat::group::across`).
    Group(across::Op),
}

impl Op {
    pub const ALL: [Self; 32] = [
        Self::Grants,
        Self::Revoke,
        Self::Read,
        Self::Write,
        Self::Edit,
        Self::Glob,
        Self::Grep,
        Self::Browse,
        Self::List,
        Self::Get,
        Self::Put,
        Self::Bash,
        Self::Job,
        Self::Jobs,
        Self::Request,
        Self::Worktree,
        Self::Instructions,
        Self::Granted,
        Self::ScreenTools,
        Self::Screen,
        Self::ScreenRelease,
        Self::Group(across::Op::Join),
        Self::Group(across::Op::Turn),
        Self::Group(across::Op::Wait),
        Self::Group(across::Op::Stop),
        Self::Group(across::Op::Left),
        Self::Group(across::Op::Follow),
        Self::Group(across::Op::History),
        Self::Group(across::Op::Seen),
        Self::Group(across::Op::Post),
        Self::Group(across::Op::File),
        Self::Group(across::Op::Act),
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Grants => "grants",
            Self::Revoke => "revoke",
            Self::Read => "read",
            Self::Write => "write",
            Self::Edit => "edit",
            Self::Glob => "glob",
            Self::Grep => "grep",
            Self::Browse => "browse",
            Self::List => "list",
            Self::Get => "get",
            Self::Put => "put",
            Self::Bash => "bash",
            Self::Job => "job",
            Self::Jobs => "jobs",
            Self::Request => "request",
            Self::Worktree => "worktree",
            Self::Instructions => "instructions",
            Self::Granted => "granted",
            Self::ScreenTools => "screen_tools",
            Self::Screen => "screen",
            Self::ScreenRelease => "screen_release",
            Self::Group(op) => op.as_str(),
        }
    }

    /// Whether it waits for news and is asked again on end: such calls say nothing of how the feature is used.
    const fn polls(self) -> bool {
        matches!(self, Self::Group(across::Op::Wait | across::Op::Follow | across::Op::File))
    }

    pub(crate) fn parse(op: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.as_str() == op)
    }
}

/// How a call this computer made went wrong, as analytics counts it (`remote_call`'s `outcome`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOutcome {
    Failed,
    Refused,
    Away,
    TooOld,
    Lost,
    TooLarge,
    Timeout,
}

impl CallOutcome {
    pub fn of(error: &CallError) -> Self {
        match error {
            CallError::Away(_) => Self::Away,
            CallError::TooOld(_) => Self::TooOld,
            CallError::Refused(_) => Self::Refused,
            CallError::Failed(_) => Self::Failed,
            CallError::Lost(_) => Self::Lost,
            CallError::TooLarge(_) => Self::TooLarge,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Failed => "failed",
            Self::Refused => "refused",
            Self::Away => "away",
            Self::TooOld => "too_old",
            Self::Lost => "lost",
            Self::TooLarge => "too_large",
            Self::Timeout => "timeout",
        }
    }
}

/// An incoming call, with the network it came through.
pub struct Incoming {
    /// The slot id of the network.
    pub network: String,
    pub call: IncomingCall,
}

/// Takes `slot`'s incoming calls for as long as its node runs.
pub fn serve(hub: &Arc<Hub>, slot: &Slot) {
    let Some(mut calls) = slot.node.calls() else {
        tracing::warn!(network = slot.name, "a network's calls were already taken");
        return;
    };
    crate::remote_work::folder::retry_now_and_then(hub);
    let (hub, network) = (hub.clone(), slot.id.clone());
    tokio::spawn(async move {
        while let Some(call) = calls.recv().await {
            let incoming = Incoming { network: network.clone(), call };
            tokio::spawn(route(hub.clone(), incoming));
        }
    });
}

async fn route(hub: Arc<Hub>, incoming: Incoming) {
    let Some(op) = Op::parse(&incoming.call.op) else {
        // interface-text-ok: the computer that called gets it, which runs an older version
        let reason = format!("this computer doesn't know the op {}; update Codync on it", incoming.call.op);
        if let Err(error) = incoming.call.fail(reason).await {
            tracing::debug!(error = format!("{error:#}"), "couldn't refuse an unknown call");
        }
        return;
    };
    match op {
        Op::Group(op) => across::serve(&hub, op, incoming).await,
        _ => crate::remote_work::serve(&hub, op, incoming).await,
    }
}

/// The other computer called `name` (any case) in `slot`'s network.
pub fn peer_named(slot: &Slot, name: &str) -> Option<Peer> {
    slot.node.directory().into_iter().find(|p| !p.me && p.name.eq_ignore_ascii_case(name))
}

/// The node a computer's name (`vps`, or `vps.home` to name the network) is reached through, and its plain name.
fn reach(hub: &Hub, computer: &str) -> Result<(Slot, String), CallError> {
    let (name, network) = split_computer(computer);
    let slots = match network {
        Some(n) => vec![hub.network.slot(Some(n)).map_err(|e| CallError::Refused(format!("{e:#}")))?],
        None => hub.network.slots(),
    };
    let mut found: Vec<(Slot, String)> = slots
        .into_iter()
        .filter_map(|s| {
            let peer = peer_named(&s, name)?;
            Some((s, peer.name))
        })
        .collect();
    match found.len() {
        0 => Err(CallError::Refused(format!("no computer called {computer} in this computer's networks"))),
        1 => Ok(found.remove(0)),
        _ => Err(CallError::Refused(format!(
            "more than one network has a computer called {name}: name it as {name}.<network>"
        ))),
    }
}

/// A call that is cancelled on the other computer when it is dropped unfinished (the agent stopped waiting for its
/// tool), so what it started there stops; a lost connection alone doesn't stop it.
pub struct Cancelling(pub Option<Calling>);

impl Drop for Cancelling {
    fn drop(&mut self) {
        if let Some(calling) = self.0.take() {
            tokio::spawn(calling.cancel());
        }
    }
}

/// Calls `computer` for `caller`; the answer comes from the returned [`Calling`].
pub async fn call(
    hub: &Hub,
    computer: &str,
    caller: Caller,
    op: Op,
    args: Value,
    id: Option<String>,
) -> Result<Calling, CallError> {
    let (slot, name) = reach(hub, computer)?;
    let mut call = Call::new(caller, op.as_str(), args);
    if let Some(id) = id {
        call.id = id;
    }
    slot.node.call(&name, call).await
}

/// One call to make and wait for: [`ask`].
pub struct Ask {
    pub caller: Caller,
    pub op: Op,
    pub args: Value,
    /// The call's id, when the caller has one to name it by (a job is named by the call that started it).
    pub id: Option<String>,
    /// The most data the answer may bring.
    pub max: usize,
    pub limit: Duration,
}

impl Ask {
    /// An op with no data back, within 30 s.
    pub fn new(caller: Caller, op: Op, args: Value) -> Self {
        Self { caller, op, args, id: None, max: 0, limit: Duration::from_secs(30) }
    }
}

/// Calls `computer` and reads its whole answer (at most `max` bytes of data) within `limit`, reporting it
/// (`remote_call`).
pub async fn ask(hub: &Hub, computer: &str, ask: Ask) -> Result<(Value, Vec<u8>), CallError> {
    let Ask { caller, op, args, id, max, limit } = ask;
    let started = Instant::now();
    let answered = tokio::time::timeout(limit, async {
        let mut held = Cancelling(Some(call(hub, computer, caller, op, args, id).await?));
        let calling = held.0.as_mut().expect("held until it ends");
        let mut data = Vec::new();
        loop {
            match calling.next().await? {
                Frame::Chunk(bytes) if data.len() + bytes.len() > max => return Err(CallError::TooLarge(max)),
                Frame::Chunk(bytes) => data.extend(bytes),
                Frame::Done(result) => {
                    held.0 = None;
                    return Ok((result, data));
                }
            }
        }
    })
    .await;
    let (answer, outcome) = if let Ok(answer) = answered {
        let outcome = answer.as_ref().map(|_| ()).map_err(CallOutcome::of);
        (answer, outcome)
    } else {
        let lost = CallError::Lost(format!("{computer} didn't answer within {} s", limit.as_secs()));
        (Err(lost), Err(CallOutcome::Timeout))
    };
    let size = answer.as_ref().map_or(0, |(_, data)| data.len());
    if !op.polls() {
        crate::analytics::remote_call(hub, op, outcome, started.elapsed(), size);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_network::{Agent, AgentKind, Connector, Node, Reach};
    use serde_json::json;

    /// A host on a node of its own, its network called `home`.
    fn host_on(node: Node) -> Arc<Hub> {
        let hub = crate::chat::calls::context::tests::hub();
        let slot = Slot { id: "home".into(), name: "home".into(), connector: Connector::Private, node: Arc::new(node) };
        crate::LockExt::locked(&hub.network.slots).push(slot.clone());
        serve(&hub, &slot);
        hub
    }

    #[tokio::test]
    async fn a_grant_set_on_another_computer_reaches_its_bots_home_without_asking() {
        let root = std::env::temp_dir().join(format!("codync-calls-{}", uuid::Uuid::new_v4()));
        let start = async |folder: &str| Node::start(&root.join(folder), &Connector::Private).await.expect("starts").0;
        let (desk, laptop) = (start("desk").await, start("laptop").await);
        desk.create("desk").expect("a network");
        let lead = Agent { id: "lead".into(), name: "Lead".into(), about: String::new(), kind: AgentKind::Codync };
        desk.set_agents([(lead, Reach::App)]);
        laptop.set_agents([]);
        laptop.join(&desk.invite().expect("invite"), "laptop").await.expect("joined");
        desk.peers().await.expect("desk hears laptop");
        laptop.peers().await.expect("laptop hears desk");
        let (home, vps) = (host_on(desk), host_on(laptop));
        *crate::LockExt::locked(&home.network.handles) = super::super::handles::Handles::of(
            [("lead-id".to_owned(), "Lead".to_owned())],
            &mut std::collections::HashMap::default(),
        );
        crate::remote_work::computers::refresh(&home, "lead-id").await;
        let allowed = || crate::remote_work::computers::cached(&home, "lead-id").into_iter().find_map(|r| r.allowed);
        assert!(allowed().is_none(), "nothing granted yet");

        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let set = json!({"computer": "desk", "bot": "lead", "files": true, "folders": [folder]});
        crate::remote_work::set(&vps, &set).expect("the laptop's user grants it");
        let deadline = Instant::now() + Duration::from_secs(20);
        while allowed().is_none() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(allowed().is_some_and(|a| a.files), "the laptop told the desk, which asked again");

        for hub in [home, vps] {
            for slot in hub.network.slots() {
                slot.node.shutdown().await;
            }
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn another_computer_reads_the_grant_its_bot_has_here_and_only_its_own() {
        let root = std::env::temp_dir().join(format!("codync-calls-{}", uuid::Uuid::new_v4()));
        let start = async |folder: &str| Node::start(&root.join(folder), &Connector::Private).await.expect("starts").0;
        let (desk, laptop) = (start("desk").await, start("laptop").await);
        desk.create("desk").expect("a network");
        let lead = Agent { id: "lead".into(), name: "Lead".into(), about: String::new(), kind: AgentKind::Codync };
        desk.set_agents([(lead, Reach::App)]);
        laptop.set_agents([]);
        laptop.join(&desk.invite().expect("invite"), "laptop").await.expect("joined");
        desk.peers().await.expect("desk hears laptop");
        laptop.peers().await.expect("laptop hears desk");
        let (home, vps) = (host_on(desk), host_on(laptop));

        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let set = json!({"computer": "desk", "bot": "lead", "files": true, "shell": true, "folders": [folder]});
        crate::remote_work::set(&vps, &set).expect("the laptop's user grants it");

        let grant_of = |bot: &str| {
            let caller = Caller { agent: bot.into(), session: "s".into() };
            ask(&home, "laptop", Ask::new(caller, Op::Grants, json!({})))
        };
        let (answer, _) = grant_of("lead").await.expect("answered");
        assert_eq!(answer["grant"]["shell"], true);
        assert_eq!(answer["grant"]["files"], true, "shell gives files");
        assert_eq!(answer["os"], std::env::consts::OS);
        let (other, _) = grant_of("coder").await.expect("answered");
        assert_eq!(other["grant"], Value::Null, "another bot of the same computer has none");

        let caller = Caller { agent: "lead".into(), session: "s".into() };
        let revoked = ask(&home, "laptop", Ask::new(caller, Op::Revoke, json!({}))).await;
        assert!(revoked.is_ok(), "{revoked:?}");
        assert_eq!(grant_of("lead").await.expect("answered").0["grant"], Value::Null, "a bot may give its grant up");
        let activity = vps.store.remote_activity(None, 10).expect("read");
        assert_eq!(activity.iter().map(|a| a.op.as_str()).collect::<Vec<_>>(), ["revoke"]);
        assert_eq!(activity[0].computer, "desk");

        assert!(matches!(
            ask(
                &home,
                "nowhere",
                Ask { limit: Duration::from_secs(5), ..Ask::new(Caller::default(), Op::Grants, json!({})) }
            )
            .await,
            Err(CallError::Refused(_))
        ));
        for hub in [home, vps] {
            for slot in hub.network.slots() {
                slot.node.shutdown().await;
            }
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
