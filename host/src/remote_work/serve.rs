//! Answers another computer's calls here: checks the calling bot's grant for the op, runs it (file work off the async
//! workers), sends its data, keeps what it did in the activity list and counts it. A retry of a call that changed
//! something gets the first answer back instead of doing it twice.

use super::files::{self, Answer, Data, Fence, OpError};
use super::grants::Grant;
use super::jobs::{self, Owner, Ran};
use super::{Served, record, revoke_own, state_for};
use crate::LockExt;
use crate::hub::Hub;
use crate::network::calls::{Incoming, Op};
use codync_network::IncomingCall;
use futures::FutureExt as _;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

/// How long the answer of a call that changed something is kept for a retry of it.
const KEEP_ANSWER: Duration = Duration::from_mins(10);

/// What the calling agent reads when an op's result is too large to send.
// interface-text-ok: the agent that called gets it
const TOO_LARGE: &str = "it ran, but its answer is too large to send: ask for less (a smaller folder, fewer matches)";

/// The grant an op needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Needs {
    Nothing,
    /// Any grant at all.
    Some,
    Files,
    Shell,
    Screen,
}

fn needs(op: Op) -> Needs {
    match op {
        // A group's never get here: `network::calls` hands them to `chat::group::across`.
        Op::Grants | Op::Revoke | Op::Request | Op::Granted | Op::ScreenRelease | Op::Group(_) => Needs::Nothing,
        Op::ScreenTools | Op::Screen => Needs::Screen,
        Op::Jobs => Needs::Some,
        Op::Read
        | Op::Write
        | Op::Edit
        | Op::Glob
        | Op::Grep
        | Op::Browse
        | Op::List
        | Op::Get
        | Op::Put
        | Op::Worktree
        | Op::Instructions => Needs::Files,
        Op::Bash | Op::Job => Needs::Shell,
    }
}

/// Whether a retry of `op` must not do it again.
fn changes(op: Op) -> bool {
    matches!(op, Op::Write | Op::Edit | Op::Put | Op::Bash | Op::Revoke | Op::Worktree)
}

/// How an op ended here, before it is sent.
enum Outcome {
    Done(Answer),
    Refused(&'static str, String),
    Failed(String),
    /// It ran, and its result is larger than an answer carries.
    TooLarge,
    /// The caller went away (a `bash` it cancelled or lost): nothing to send.
    Gone,
}

impl Outcome {
    /// This, or `TooLarge` when the network would drop the call instead of carrying its result.
    fn sendable(self) -> Self {
        match self {
            Self::Done(answer) if answer.result.to_string().len() > codync_network::MAX_RESULT => Self::TooLarge,
            other => other,
        }
    }
}

impl From<OpError> for Outcome {
    fn from(error: OpError) -> Self {
        match error {
            OpError::Refused(refusal, why) => Self::Refused(refusal.as_str(), why),
            OpError::Failed(error) => Self::Failed(format!("{error:#}")),
        }
    }
}

/// A kept answer: the result, or the reason it failed.
type Kept = (Instant, Result<Value, String>);

static ANSWERS: LazyLock<Mutex<HashMap<(String, String), Kept>>> = LazyLock::new(Mutex::default);

fn kept(key: &(String, String)) -> Option<Result<Value, String>> {
    let mut answers = ANSWERS.locked();
    answers.retain(|_, (at, _)| at.elapsed() < KEEP_ANSWER);
    answers.get(key).map(|(_, answer)| answer.clone())
}

/// Answers one call of `op`.
pub async fn serve(hub: &Arc<Hub>, op: Op, incoming: Incoming) {
    let Incoming { network, mut call } = incoming;
    let computer_id = call.peer.to_string();
    let key = (computer_id.clone(), call.id.clone());
    if let Some(answer) = kept(&key) {
        send(call, Data::None, answer).await;
        return;
    }
    let owner = Owner { computer_id, bot: call.caller.agent.clone() };
    let grant = super::grant_of(hub, &owner);
    let sandboxed =
        op == Op::Bash && grant.as_ref().is_some_and(|g| jobs::isolation(g.sandbox) == jobs::Isolation::Sandboxed);
    let outcome = match refusal(op, grant.as_ref(), &owner.bot) {
        Some(outcome) => outcome,
        None => run(hub, op, &network, &owner, grant.unwrap_or_default(), &mut call).await.sendable(),
    };
    let quiet = op == Op::Grants
        || op == Op::Granted
        || op == Op::Jobs
        || op == Op::ScreenTools
        || op == Op::ScreenRelease
        || (op == Op::Job && call.args["action"] != "stop")
        || (op == Op::Put && call.args["last"] != true && call.args["abort"] != true);
    let (served, failure, target) = match &outcome {
        Outcome::Done(answer) => (Served::Ok, None, answer.target.as_str()),
        Outcome::Refused(failure, _) => (Served::Refused, Some(*failure), ""),
        Outcome::TooLarge => (Served::Failed, Some("answer_too_large"), ""),
        Outcome::Failed(_) | Outcome::Gone => (Served::Failed, None, ""),
    };
    if !quiet {
        let target = if target.is_empty() { call.args["path"].as_str().unwrap_or_default() } else { target };
        record(hub, &network, &call.computer, &owner.computer_id, &owner.bot, op.as_str(), target, served);
        crate::analytics::remote_call_served(hub, op, served, failure, sandboxed);
    }
    let (data, answer) = match outcome {
        Outcome::Done(Answer { result, data, .. }) => (data, Ok(result)),
        Outcome::Refused(_, why) | Outcome::Failed(why) => (Data::None, Err(why)),
        Outcome::TooLarge => (Data::None, Err(TOO_LARGE.to_owned())),
        Outcome::Gone => return,
    };
    if changes(op) {
        ANSWERS.locked().insert(key, (Instant::now(), answer.clone()));
    }
    send(call, data, answer).await;
}

/// Why `bot` may not run `op` here, as the outcome it gets.
fn refusal(op: Op, grant: Option<&Grant>, bot: &str) -> Option<Outcome> {
    let lacks = match (needs(op), grant) {
        (Needs::Nothing, _) => return None,
        (_, None) => "any grant",
        (Needs::Files, Some(g)) if !g.files => "the files grant",
        (Needs::Shell, Some(g)) if !g.shell => "the shell grant",
        (Needs::Screen, Some(g)) if !g.screen => "the screen grant",
        _ => return None,
    };
    let why = format!(
        "this computer hasn't given {bot} {lacks}: the user turns it on in {bot}'s Computer tab (remote_computers \
         lists what each computer allows)"
    );
    Some(Outcome::Refused("no_grant", why))
}

async fn run(hub: &Arc<Hub>, op: Op, network: &str, owner: &Owner, grant: Grant, call: &mut IncomingCall) -> Outcome {
    let args = call.args.clone();
    match op {
        Op::Grants => Outcome::Done(Answer::of(state_for(hub, &owner.computer_id, &owner.bot), "")),
        Op::Revoke => answered(revoke_own(hub, network, &owner.computer_id, &call.computer, &owner.bot).map(|()| {
            super::recheck(hub, &owner.computer_id);
            json!({})
        })),
        Op::Bash => {
            let command = args["command"].as_str().unwrap_or_default().to_owned();
            match jobs::bash(&grant, owner.clone(), &call.id, &args, jobs::caller_gone(call)).await {
                Ok(Ran::Answered(result)) => Outcome::Done(Answer::of(result, command)),
                Ok(Ran::Gone) => Outcome::Gone,
                Err(error) => error.into(),
            }
        }
        Op::Job => answered(jobs::job(owner, &args).await),
        Op::Request if !super::requests::is_address_name(&owner.bot) => {
            Outcome::Refused("bad_name", "a request names the bot it is for by its address name".to_owned())
        }
        Op::Request => {
            answered(super::requests::request(hub, network, &owner.computer_id, &call.computer, &owner.bot, &args))
        }
        Op::Jobs => Outcome::Done(Answer::of(jobs::jobs(owner), "")),
        Op::Granted => {
            let (hub, computer_id) = (Arc::clone(hub), owner.computer_id.clone());
            let bot = args["bot"].as_str().unwrap_or_default().to_owned();
            tokio::spawn(async move { super::computers::asked_again(&hub, &computer_id, &bot).await });
            Outcome::Done(Answer::of(json!({}), ""))
        }
        Op::ScreenTools => Outcome::Done(super::screen::tools(hub, &args).await),
        Op::Screen => {
            // A call its caller cancelled (or stopped waiting for) before or while it waited for the screen never acts:
            // one already gone is seen here, as the watcher may not have run before the screen is taken.
            let gone = Arc::new(AtomicBool::new(call.cancelled().now_or_never().is_some()));
            let watch = tokio::spawn({
                let (cancelled, gone) = (call.cancelled(), Arc::clone(&gone));
                async move {
                    cancelled.await;
                    gone.store(true, Ordering::SeqCst);
                }
            });
            let still = || !gone.load(Ordering::SeqCst) && !call.cancel_asked();
            let ran = super::screen::run(hub, owner, &call.computer, &args, &still).await;
            watch.abort();
            match ran {
                Ok(answer) => Outcome::Done(answer),
                Err(error) => Outcome::Failed(format!("{error:#}")),
            }
        }
        // interface-text-ok: nobody reads it, as no such call gets here
        Op::Group(_) => Outcome::Failed("a group's call isn't answered here".to_owned()),
        Op::ScreenRelease => answered(super::screen::release(hub, owner, &args).map(|()| json!({}))),
        Op::Worktree => {
            let inside = if args["action"] == "add" {
                match Fence::new(&grant).place(&args, "path") {
                    Ok(at) => Some(at.path.to_string_lossy().into_owned()),
                    Err(error) => return error.into(),
                }
            } else {
                None
            };
            answered(super::worktrees::op(hub, owner, inside, &args).await)
        }
        Op::Read
        | Op::Write
        | Op::Edit
        | Op::Glob
        | Op::Grep
        | Op::Browse
        | Op::List
        | Op::Get
        | Op::Put
        | Op::Instructions => {
            let file_op = match op {
                Op::Instructions => super::instructions::read,
                Op::Read => files::read,
                Op::Write => files::write,
                Op::Edit => files::edit,
                Op::Glob => files::glob,
                Op::Grep => files::grep,
                Op::Browse => files::browse,
                Op::List => files::list,
                Op::Get => files::get,
                _ => files::put,
            };
            let done = tokio::task::spawn_blocking(move || file_op(&Fence::new(&grant), &args)).await;
            match done {
                Ok(Ok(answer)) => Outcome::Done(answer),
                Ok(Err(error)) => error.into(),
                // interface-text-ok: the agent that called gets it
                Err(error) => Outcome::Failed(format!("the op stopped: {error}")),
            }
        }
    }
}

/// An op's result with no data or target, or why it failed.
fn answered(result: anyhow::Result<Value>) -> Outcome {
    match result {
        Ok(result) => Outcome::Done(Answer::of(result, "")),
        Err(error) => Outcome::Failed(format!("{error:#}")),
    }
}

/// Sends `data`, then the answer.
async fn send(mut call: IncomingCall, data: Data, answer: Result<Value, String>) {
    let sent = async {
        match data {
            Data::None => {}
            Data::Bytes(bytes) => call.chunk(&bytes).await?,
            Data::File(path) => {
                let mut file = crate::opened::stream(path).await?;
                let mut buf = vec![0; codync_network::MAX_CHUNK];
                loop {
                    let n = file.read(&mut buf).await?;
                    if n == 0 {
                        break;
                    }
                    call.chunk(&buf[..n]).await?;
                }
            }
        }
        match answer {
            Ok(result) => call.done(result).await,
            Err(reason) => call.fail(reason).await,
        }
    };
    if let Err(error) = sent.await {
        tracing::debug!(error = format!("{error:#}"), "couldn't answer a remote call");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_too_large_to_send_is_told_apart() {
        let done = |size: usize| Outcome::Done(Answer::of(json!({"found": "x".repeat(size)}), "")).sendable();
        assert!(matches!(done(100 * 1024), Outcome::Done(_)));
        assert!(matches!(done(codync_network::MAX_RESULT), Outcome::TooLarge));
    }

    #[test]
    fn an_op_needs_its_own_grant() {
        let files = Grant { files: true, ..Grant::default() };
        assert!(refusal(Op::Read, Some(&files), "lead").is_none());
        assert!(matches!(refusal(Op::Bash, Some(&files), "lead"), Some(Outcome::Refused("no_grant", _))));
        assert!(matches!(refusal(Op::Read, None, "lead"), Some(Outcome::Refused("no_grant", _))));
        assert!(refusal(Op::Grants, None, "lead").is_none(), "anyone may ask what it may do");
        let shell = Grant { files: true, shell: true, ..Grant::default() };
        assert!(refusal(Op::Job, Some(&shell), "lead").is_none());
        let screen = Grant { screen: true, ..Grant::default() };
        assert!(refusal(Op::Jobs, Some(&screen), "lead").is_none());
        assert!(refusal(Op::Get, Some(&screen), "lead").is_some(), "a screen grant gives no files");
    }
}
