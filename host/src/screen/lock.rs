//! The computer lock: one session (a bot's turn, or a thread's) uses the computer at a time, from its first computer
//! call until its turn ends or stops (`Hub::end_turn`) or starts waiting on the user (`Hub::set_runtime`), when it
//! takes it again at its next computer call; the others wait for it, then are refused naming it.

use super::Screen;
use crate::LockExt;
use crate::hub::{BotStatus, Hub};
use crate::store::BotConfig;
use anyhow::{Result, bail};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long after its last computer call a session without a live turn (its actor died, or the call came between
/// turns) still holds the computer.
const AGENT_HOLD: Duration = Duration::from_secs(20);
/// How long a computer call waits for another session's turn to give the computer back: less than Codex's MCP tool
/// timeout (300 s, see `manage::APPROVAL_TIMEOUT`).
pub const WAIT: Duration = Duration::from_mins(2);
/// How often a waiting call, and the watch on a holder, look at the lock again.
const RECHECK: Duration = Duration::from_secs(2);

/// The session that holds the computer lock: from its first computer call until its turn ends or stops.
#[derive(Clone)]
pub(super) struct Holder {
    /// Whose turn holds it: a bot's id, or a thread's own.
    session: String,
    /// The bot that is to the user (a thread's bot): the one clients show using the computer.
    pub(super) bot: String,
    /// What the others waiting are told is using the computer.
    name: String,
    /// Its last computer call.
    at: Instant,
}

impl Holder {
    /// Whether its hold is over: its turn isn't `live` and its last call was [`AGENT_HOLD`] ago (its actor died:
    /// nothing deadlocks).
    fn lapsed(&self, live: bool) -> bool {
        !live && self.at.elapsed() >= AGENT_HOLD
    }
}

/// What a computer call found of the lock.
#[derive(Debug, PartialEq, Eq)]
enum Claim {
    /// It took the computer.
    Fresh,
    /// It already held it.
    Held,
    /// Another session holds it: what it is called.
    Busy(String),
}

impl Screen {
    /// `me` takes the computer unless another session holds it, which it does until its hold lapses.
    fn claim(&self, me: Holder, read_only: bool, live: impl Fn(&str) -> bool) -> Result<Claim> {
        let mut c = self.control.locked();
        if c.user.is_some() && !read_only {
            bail!(
                "The user has taken over the screen from their phone. Wait until they hand it back, or ask them what to do."
            );
        }
        if let Some(other) = &c.agent
            && other.session != me.session
            && !other.lapsed(live(&other.session))
        {
            return Ok(Claim::Busy(other.name.clone()));
        }
        let fresh = c.agent.as_ref().is_none_or(|h| h.session != me.session);
        c.agent = Some(me);
        Ok(if fresh { Claim::Fresh } else { Claim::Held })
    }

    /// `session`'s turn ended or stopped: it gives the computer back.
    pub fn release(&self, session: &str) {
        let released = {
            let mut c = self.control.locked();
            let held = c.agent.as_ref().is_some_and(|h| h.session == session);
            if held {
                c.agent = None;
            }
            held
        };
        if released {
            self.emit();
        }
    }

    /// Gives the computer back once `session`'s hold lapsed: its actor died without ending its turn. Whether
    /// `session` no longer holds it.
    fn drop_if_dead(&self, session: &str, live: bool) -> bool {
        let mut c = self.control.locked();
        match &c.agent {
            Some(h) if h.session == session => {
                let dead = h.lapsed(live);
                if dead {
                    c.agent = None;
                }
                dead
            }
            _ => true,
        }
    }
}

/// Whether `session`'s turn runs: the computer lock is its until it ends or waits on the user.
fn live(hub: &Hub, session: &str) -> bool {
    hub.has_actor(session) && hub.runtime(session).status == BotStatus::Working
}

/// `cfg`'s turns as the computer lock holds them.
fn holder(hub: &Hub, cfg: &BotConfig) -> Holder {
    Holder {
        session: cfg.id.clone(),
        bot: cfg.owner().to_owned(),
        name: crate::chat::work::session_name(&hub.store, cfg),
        at: Instant::now(),
    }
}

/// Takes the computer for `cfg`'s turn, waiting up to [`WAIT`] while another session's turn holds it; its chat
/// says who it waits for meanwhile.
pub(super) async fn take(hub: &Arc<Hub>, cfg: &BotConfig, read_only: bool) -> Result<()> {
    let mut before = None;
    let claim = wait_for(
        &hub.screen,
        &holder(hub, cfg),
        read_only,
        |s| live(hub, s),
        |name| {
            before = Some(hub.runtime(&cfg.id).activity);
            hub.set_runtime(&cfg.id, |r| r.activity = format!("Waiting: {name} is using this computer"));
        },
    )
    .await;
    if let Some(activity) = before {
        hub.set_runtime(&cfg.id, |r| r.activity = activity);
        report_wait(hub, cfg, &claim);
    }
    match claim? {
        Claim::Busy(name) => bail!(
            "{name} is using this computer until its turn ends. Do other work first and try again later, or tell \
             the user."
        ),
        Claim::Held => Ok(()),
        Claim::Fresh => {
            hub.screen.emit();
            watch_holder(hub.clone(), cfg.id.clone());
            Ok(())
        }
    }
}

/// Claims the computer for `me`, again every [`RECHECK`] while another session holds it, for up to [`WAIT`] and
/// while `me`'s own turn is `live`; `waiting` hears who holds it when it first has to wait.
async fn wait_for(
    screen: &Screen,
    me: &Holder,
    read_only: bool,
    live: impl Fn(&str) -> bool,
    waiting: impl FnOnce(&str),
) -> Result<Claim> {
    let deadline = Instant::now() + WAIT;
    let mut waiting = Some(waiting);
    loop {
        match screen.claim(Holder { at: Instant::now(), ..me.clone() }, read_only, &live) {
            Ok(Claim::Busy(name)) if Instant::now() < deadline && live(&me.session) => {
                if let Some(waiting) = waiting.take() {
                    waiting(&name);
                }
                tokio::time::sleep(RECHECK).await;
            }
            claim => return claim,
        }
    }
}

/// How a computer call that had to wait ended: `computer_lock_waited`.
fn report_wait(hub: &Hub, cfg: &BotConfig, claim: &Result<Claim>) {
    let outcome = match claim {
        Ok(Claim::Busy(_)) => "busy",
        Ok(_) => "taken",
        Err(_) => "refused",
    };
    let properties = json!({"outcome": outcome, "thread": cfg.is_thread()});
    crate::analytics::capture(
        hub,
        crate::analytics::Event::ComputerLockWaited,
        properties.as_object().cloned().unwrap_or_default(),
    );
}

/// Gives back the computer of a holder that died mid-turn, and tells phones it's free.
fn watch_holder(hub: Arc<Hub>, session: String) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(RECHECK).await;
            if hub.screen.drop_if_dead(&session, live(&hub, &session)) {
                hub.screen.emit();
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::broadcast;

    fn me(session: &str) -> Holder {
        Holder { session: session.into(), bot: "bot".into(), name: format!("Bot {session}"), at: Instant::now() }
    }

    fn screen() -> Screen {
        let (tx, _) = broadcast::channel(8);
        Screen::new(Some(true), tx)
    }

    #[test]
    fn user_takeover_blocks_bot_actions_but_not_looking() {
        let s = screen();
        let live = |_: &str| true;
        assert_eq!(s.claim(me("a"), false, live).unwrap(), Claim::Fresh);
        assert_eq!(s.claim(me("a"), false, live).unwrap(), Claim::Held);
        assert_eq!(s.claim(me("b"), true, live).unwrap(), Claim::Busy("Bot a".into()), "one session at a time");
        s.takeover("phone", true);
        assert!(s.claim(me("a"), false, live).is_err());
        assert!(s.claim(me("a"), true, live).is_ok());
    }

    #[test]
    fn the_computer_lock_holds_for_the_turn_and_frees_when_it_ends_or_its_holder_dies() {
        let s = screen();
        let (live, dead) = (|_: &str| true, |_: &str| false);
        assert_eq!(s.claim(me("t1"), false, live).unwrap(), Claim::Fresh);
        // Long after its last call, a live turn still holds it.
        s.control.locked().agent.as_mut().expect("held").at -= AGENT_HOLD * 3;
        assert_eq!(s.claim(me("b"), false, live).unwrap(), Claim::Busy("Bot t1".into()));
        assert_eq!(s.state()["agentBot"], "bot", "clients show the holder's bot");
        // Its actor died: the lock lapses, nothing deadlocks.
        assert_eq!(s.claim(me("b"), false, dead).unwrap(), Claim::Fresh);
        // A turn that ends gives it back; another session's end doesn't.
        s.release("t1");
        assert_eq!(s.claim(me("t1"), false, live).unwrap(), Claim::Busy("Bot b".into()));
        s.release("b");
        assert!(s.state()["agentBot"].is_null());
        assert_eq!(s.claim(me("t1"), false, live).unwrap(), Claim::Fresh);
        // One just dead within its hold still keeps it a moment, then the watch drops it.
        assert!(!s.drop_if_dead("t1", false), "within its hold");
        s.control.locked().agent.as_mut().expect("held").at -= AGENT_HOLD;
        assert!(s.drop_if_dead("t1", false));
        assert!(s.state()["agentBot"].is_null());
    }

    #[tokio::test]
    async fn a_waiting_call_takes_the_computer_once_the_holders_turn_ends_and_is_refused_when_its_own_isnt_live() {
        let s = screen();
        let live = |_: &str| true;
        assert_eq!(s.claim(me("chat"), false, live).unwrap(), Claim::Fresh);
        let (thread, mut heard) = (me("thread"), None);
        let release = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            s.release("chat");
        };
        let (claim, ()) =
            tokio::join!(wait_for(&s, &thread, false, live, |name| heard = Some(name.to_owned())), release);
        assert_eq!(claim.unwrap(), Claim::Fresh, "it waited for the chat's turn to end");
        assert_eq!(heard.as_deref(), Some("Bot chat"), "and said whom it waited for");
        // A caller whose own turn isn't live doesn't wait: it hears who holds the computer at once.
        let claim = wait_for(&s, &me("other"), false, |session: &str| session == "thread", |_| {}).await;
        assert_eq!(claim.unwrap(), Claim::Busy("Bot thread".into()));
    }

    #[tokio::test]
    async fn a_turn_that_ends_through_the_hub_gives_the_computer_back() {
        let dir = std::env::temp_dir().join(format!("codync-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "lock-test".into(), identity, "t".into(), 0);
        assert_eq!(hub.screen.claim(me("chat"), false, |_| true).unwrap(), Claim::Fresh);
        hub.end_turn("thread");
        assert_eq!(hub.screen.claim(me("thread"), false, |_| true).unwrap(), Claim::Busy("Bot chat".into()));
        hub.end_turn("chat");
        assert_eq!(hub.screen.claim(me("thread"), false, |_| true).unwrap(), Claim::Fresh);
        // A turn that starts waiting on the user gives it back too, and takes it again at its next call.
        hub.set_runtime("thread", |r| r.status = BotStatus::Working);
        hub.set_runtime("thread", |r| r.status = BotStatus::NeedsInput);
        assert_eq!(hub.screen.claim(me("chat"), false, |_| true).unwrap(), Claim::Fresh);
        assert_eq!(hub.screen.claim(me("thread"), false, |_| true).unwrap(), Claim::Busy("Bot chat".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
