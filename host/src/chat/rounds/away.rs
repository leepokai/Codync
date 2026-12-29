//! The turn of a side that is a bot of another of the user's computers (`chat::group::across::members`). What it reads
//! goes there as data, its computer makes the prompt and runs it, and this host waits for what it comes to: the same
//! round, limits and Stop as for a side here. The turn has the same id whenever it is asked for, so a lost answer or a
//! restart asks for it again instead of twice.

use super::turn::{self, Ready};
use super::{Due, Heard, Turn, settle};
use crate::access::stricter;
use crate::analytics::{self, GroupTurned};
use crate::chat::group::across::{Op, members};
use crate::chat::group::{self, GroupTurn, chats};
use crate::chat::work::level;
use crate::hub::{BotStatus, Hub, Runtime};
use crate::store::rounds::Levels;
use crate::store::{EntryKind, Lane, RemoteMember, now_ms};
use anyhow::{Result, anyhow, ensure};
use codync_network::{Access, CallError};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// How long a computer that went away during a turn is asked again before the turn failed, and how often.
const GRACE: Duration = Duration::from_mins(2);
const AGAIN: Duration = Duration::from_secs(5);
/// The most of another computer's words on why its bot failed that the group shows.
const WHY_BYTES: usize = 500;

/// How the turn is, as the other computer says.
#[derive(Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
enum Stands {
    #[serde(rename_all = "camelCase")]
    Working {
        activity: String,
        needs_you: bool,
    },
    /// Only work the bot handed out is left: what it said so far is its answer, and the rest a later message.
    UnderWay {
        text: Option<String>,
        unsaid: Option<String>,
        level: Access,
    },
    Ended {
        how: How,
        text: Option<String>,
        unsaid: Option<String>,
        level: Access,
    },
    /// That computer has no such turn: it started again before the turn began, or couldn't begin it.
    Unknown,
}

/// What a turn came to.
struct Came {
    how: How,
    text: String,
    /// What of `text` the group doesn't have yet from the files the bot shared, where that isn't all of it.
    unsaid: Option<String>,
    level: Access,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum How {
    Answered,
    Passed,
    Failed,
    Stopped,
}

/// Why a turn there came to nothing.
#[derive(Debug)]
enum Nothing {
    /// It never began: this computer didn't answer.
    Away(String),
    /// This computer had the group's turns for now.
    Limited(String),
    /// This computer went away during the turn.
    Lost(String),
    Refused(String),
    Failed(String),
    /// Stop, or the user took it out.
    Stopped,
}

impl fmt::Display for Nothing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Away(computer) => write!(f, "{computer} is away"),
            Self::Limited(computer) => write!(f, "{computer} takes no more turns of this group this hour"),
            Self::Lost(computer) => write!(f, "{computer} went away during its turn"),
            Self::Refused(why) | Self::Failed(why) => f.write_str(why),
            Self::Stopped => f.write_str("it was stopped"),
        }
    }
}

impl std::error::Error for Nothing {}

impl Nothing {
    const fn outcome(&self) -> GroupTurned {
        match self {
            Self::Away(_) => GroupTurned::Away,
            Self::Limited(_) => GroupTurned::Limited,
            Self::Lost(_) | Self::Failed(_) => GroupTurned::Failed,
            Self::Refused(_) => GroupTurned::Refused,
            Self::Stopped => GroupTurned::Stopped,
        }
    }
}

/// One turn on its way.
struct Asked<'a> {
    hub: &'a Arc<Hub>,
    page: &'a str,
    member: &'a RemoteMember,
    id: String,
    stopped: Arc<Notify>,
}

/// Has `member` take the turn `token` on `page` that `due` stood for, to its end. An error: it never ran.
pub(super) async fn take(hub: &Arc<Hub>, page: &str, member: &RemoteMember, token: u64, due: &Due) -> Result<()> {
    let (mut turn, _) = Turn::of(due, token, false).on(page, due.hops);
    if turn::ready(hub, &mut turn, &member.id, false)? == Ready::Over {
        return Ok(());
    }
    let stopped = Arc::new(Notify::new());
    if let Some(speaks) = hub.rounds.locked().page(page).speaking.iter_mut().find(|s| s.token == token) {
        speaks.stop = Some(stopped.clone());
    }
    let asked = Asked { hub, page, member, id: id(page, &member.id, due), stopped };
    if let Err(nothing) = asked.starts(&turn, due.left.is_some()).await {
        // The next host asks for it again.
        ensure!(!hub.routines.stopping(), "the host stops");
        asked.never(&nothing);
        return Err(nothing.into());
    }
    turn::started(hub, &mut turn, &member.id);
    let came = asked.comes_to(&mut turn).await;
    ensure!(!hub.routines.stopping(), "the host stops");
    asked.shows(|r| *r = Runtime::default());
    let result = asked.over(came);
    turn::ended(hub, &member.id, &turn, &result, false);
    Ok(())
}

/// What names a turn for `side` on `page`, the same after a restart.
fn id(page: &str, side: &str, due: &Due) -> String {
    let mut of = Sha256::new();
    let words = due.question.iter().chain(&due.words).map(String::as_str);
    for part in [page, side, due.why.word()].into_iter().chain(words) {
        of.update(part);
        of.update([0]);
    }
    let digest = of.finalize();
    let half = std::array::from_fn(|at| digest[at]);
    uuid::Uuid::from_bytes(half).to_string()
}

impl Asked<'_> {
    /// `args` with what names the turn.
    fn named(&self, mut args: Value) -> Value {
        (args["group"], args["bot"]) = (self.page.into(), self.member.bot.as_str().into());
        args["id"] = self.id.as_str().into();
        args
    }

    /// Asks that computer `op` with `more` beside what names the turn, again for a while where it is away and `held`:
    /// it has the turn already. One whose answer got lost may have it.
    async fn call(&self, op: Op, more: Value, held: bool) -> Result<Value, Nothing> {
        let args = self.named(more);
        let until = Instant::now() + GRACE;
        loop {
            let error = tokio::select! {
                answer = members::call(self.hub, self.member, op, args.clone()) => match answer {
                    Ok(answer) => return Ok(answer),
                    Err(error) => error,
                },
                () = self.stopped.notified() => return Err(Nothing::Stopped),
            };
            let computer = || self.member.computer.clone();
            match error {
                CallError::Away(_) if !held => return Err(Nothing::Away(computer())),
                CallError::Away(_) | CallError::Lost(_) if Instant::now() < until => tokio::time::sleep(AGAIN).await,
                CallError::Away(_) | CallError::Lost(_) => return Err(Nothing::Lost(computer())),
                other => return Err(Nothing::Refused(cut(&other.to_string()))),
            }
        }
    }

    /// Hands it `turn`, whose prompt is what it reads there. `again`: a restart cut it off, so that computer likely has it.
    async fn starts(&self, turn: &GroupTurn, again: bool) -> Result<(), Nothing> {
        let mut told: Value = serde_json::from_str(&turn.prompt).map_err(|error| Nothing::Failed(error.to_string()))?;
        (told["level"], told["hops"]) = (json!(turn.asked.hold.access()), turn.asked.hops.into());
        self.shows(|r| r.activity = String::new());
        match self.call(Op::Turn, told, again).await {
            Ok(answer) if answer["limited"] == true => Err(Nothing::Limited(self.member.computer.clone())),
            Ok(_) => Ok(()),
            Err(nothing) => Err(nothing),
        }
    }

    /// Waits for what `turn` comes to, and shows on the way what the bot does.
    async fn waits(&self, turn: &GroupTurn) -> Result<Came, Nothing> {
        let mut seen = Value::Null;
        let mut lost = false;
        loop {
            let now = self.call(Op::Wait, json!({"seen": seen}), true).await?;
            let stands = Stands::deserialize(&now).map_err(|error| Nothing::Failed(error.to_string()))?;
            match stands {
                Stands::Working { activity, needs_you } => self.shows(|r| {
                    r.status = if needs_you { BotStatus::NeedsYou } else { BotStatus::Working };
                    r.activity = if needs_you {
                        format!("Waiting for your approval on {}", self.member.computer)
                    } else {
                        cut(&activity)
                    };
                }),
                Stands::UnderWay { text, unsaid, level } => {
                    return Ok(Came { how: How::Answered, text: text.unwrap_or_default(), unsaid, level });
                }
                Stands::Ended { how, text, unsaid, level } => {
                    return Ok(Came { how, text: text.unwrap_or_default(), unsaid, level });
                }
                Stands::Unknown if lost => return Err(Nothing::Lost(self.member.computer.clone())),
                Stands::Unknown => {
                    lost = true;
                    self.starts(turn, true).await?;
                }
            }
            if now == seen {
                // It waits by itself before it says the same again; one that doesn't isn't asked on end.
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            seen = now;
        }
    }

    /// The end of `turn`: what the bot said, written on the page.
    async fn comes_to(&self, turn: &mut GroupTurn) -> Result<Option<String>, Nothing> {
        let Came { how, text, unsaid, level } = self.waits(turn).await?;
        match how {
            How::Failed => Err(Nothing::Failed(cut(&text))),
            How::Stopped => Err(Nothing::Stopped),
            How::Passed => {
                turn.page.passes();
                Ok(None)
            }
            How::Answered if text.trim().is_empty() => {
                // It handed out work and said nothing of it: that is no pass.
                turn.page.reacts();
                Ok(None)
            }
            How::Answered => {
                let says = unsaid.as_deref().unwrap_or(&text);
                if !says.is_empty() {
                    self.says(turn, says, level).map_err(|error| Nothing::Failed(format!("{error:#}")))?;
                }
                Ok(Some(text))
            }
        }
    }

    /// Writes `text`, held as its computer says (`level`), on the page as the bot's message, unless a Stop closed the
    /// round meanwhile.
    fn says(&self, turn: &GroupTurn, text: &str, level: Access) -> Result<()> {
        let side = &self.member.id;
        // Denied is no level words can have.
        let level = level.min(Access::Ask);
        let held = stricter(level, Heard::on(self.hub, self.page, side).level());
        // By its turn's id, so what comes of it late and again isn't said twice (`across::writing::late`).
        let mut data = json!({"text": text, "final": true, "author": side, "clientNonce": self.id});
        if held.is_ceiling() {
            level::stamp(&mut data, held);
        }
        if let Some(call) = crate::chat::calls::of_turn(&self.hub.store, &turn.answers) {
            data["call"] = call.into();
        }
        if self.hub.store.with_nonce(self.page, &self.id)?.is_some() {
            return Ok(());
        }
        let _pages = self.hub.rounds.locked();
        self.hub.change_rounds(|c| {
            let round = c.open_round(self.page)?.filter(|round| round.n == turn.page.round());
            let round = round.ok_or_else(|| anyhow!(settle::STOPPED))?;
            if level.is_ceiling() {
                c.hold(round, &Levels::of_others(level))?;
            }
            c.add(&Lane::main(self.page), EntryKind::Agent, c.max_turn(self.page)?, &data)?;
            Ok(())
        })
    }

    /// How the side stands in the group's row.
    fn shows(&self, change: impl FnOnce(&mut Runtime)) {
        self.hub.set_runtime(&chats::id(self.page, &self.member.id), |r| {
            (r.status, r.lane) = (BotStatus::Working, Some(Lane::main(self.page)));
            r.started_at = r.started_at.or_else(|| Some(now_ms()));
            change(r);
        });
    }

    /// The turn never began for `nothing`: the group says so.
    fn never(&self, nothing: &Nothing) {
        self.shows(|r| *r = Runtime::default());
        analytics::group_remote_turn(self.hub, nothing.outcome());
        match nothing {
            Nothing::Stopped => self.stops(),
            Nothing::Away(computer) => {
                members::say(self.hub, self.page, &format!("{} got no turn: {computer} is away.", self.member.name));
            }
            _ => self.couldnt(nothing),
        }
        if matches!(nothing, Nothing::Refused(_)) {
            // It may have been taken out there.
            let (hub, page, side) = (self.hub.clone(), self.page.to_owned(), self.member.id.clone());
            tokio::spawn(async move { members::invited(&hub, &page, &side).await });
        }
    }

    /// The end of a turn that began.
    fn over(&self, came: Result<Option<String>, Nothing>) -> Result<Option<String>> {
        let outcome = match &came {
            Ok(Some(_)) => GroupTurned::Answered,
            Ok(None) => GroupTurned::Passed,
            Err(nothing) => nothing.outcome(),
        };
        analytics::group_remote_turn(self.hub, outcome);
        match &came {
            Ok(_) => {}
            Err(Nothing::Stopped) => self.stops(),
            Err(nothing) => self.couldnt(nothing),
        }
        came.map_err(Into::into)
    }

    fn couldnt(&self, nothing: &Nothing) {
        let error = anyhow!("{nothing}");
        group::couldnt_answer(self.hub, &Lane::main(self.page), &self.member.name, &error);
    }

    /// The bot works on for nobody: its computer ends that too.
    fn stops(&self) {
        let (hub, member, args) = (self.hub.clone(), self.member.clone(), self.named(json!({})));
        tokio::spawn(async move {
            if let Err(error) = members::call(&hub, &member, Op::Stop, args).await {
                tracing::info!(error = format!("{error:#}"), "couldn't stop a turn on another computer");
            }
        });
    }
}

fn cut(words: &str) -> String {
    codync_agent::acp::truncate(&crate::remote_work::requests::visible(words), WHY_BYTES)
}

/// The turns of other computers' bots on `page` end now, or `side`'s alone.
pub(super) fn stop(pages: &super::Pages, page: &str, side: Option<&str>) {
    let speaking = pages.all.get(page).into_iter().flat_map(|page| &page.speaking);
    for turn in speaking.filter(|turn| side.is_none_or(|side| turn.side == side)) {
        if let Some(stop) = &turn.stop {
            stop.notify_one();
        }
    }
}

/// `side`, a bot of another computer, is no longer in the group `page`: its running turn ends, and what waits for it
/// finds it gone.
pub fn let_side_go(hub: &Hub, page: &str, side: &str) {
    stop(&hub.rounds.locked(), page, Some(side));
}
