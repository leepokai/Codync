//! The computer lock: one session (a bot's turn, or a thread's) uses the computer at a time, from its first computer
//! call until its turn ends or stops (`Hub::end_turn`) or starts waiting on the user (`Hub::set_runtime`), when it
//! takes it again at its next computer call (a call still running keeps it until it ends); the others wait for it, then are refused naming it.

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
/// timeout (300 s, see `own_action::APPROVAL_TIMEOUT`).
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
    pub(super) name: String,
    /// Its last computer call.
    at: Instant,
    /// Its computer calls still running, which keep the computer its until they end (an approval card or a stop
    /// meanwhile doesn't free it). On a claim: how many that claim adds.
    calls: usize,
    /// Its turn gave the computer back while a call still ran: the last of them to end frees it.
    released: bool,
}

impl Holder {
    /// Whether its hold is over: its turn isn't `live` and its last call was [`AGENT_HOLD`] ago (its actor died:
    /// nothing deadlocks).
    fn lapsed(&self, live: bool) -> bool {
        !live && self.calls == 0 && self.at.elapsed() >= AGENT_HOLD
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
        let mine = c.agent.as_ref().filter(|h| h.session == me.session);
        let (fresh, calls) = (mine.is_none(), mine.map_or(0, |h| h.calls) + me.calls);
        c.agent = Some(Holder { calls, ..me });
        Ok(if fresh { Claim::Fresh } else { Claim::Held })
    }

    /// The session holding the computer now, if any.
    pub fn holding(&self) -> Option<String> {
        self.control.locked().agent.as_ref().map(|h| h.session.clone())
    }

    /// `session`'s turn ended or stopped: it gives the computer back, now or, while its calls still run, when the last
    /// of them ends (`Holder::released`).
    pub fn release(&self, session: &str) {
        let freed = {
            let mut c = self.control.locked();
            match c.agent.as_mut().filter(|h| h.session == session) {
                Some(h) if h.calls > 0 => {
                    h.released = true;
                    false
                }
                Some(_) => {
                    c.agent = None;
                    true
                }
                None => false,
            }
        };
        if freed {
            self.emit();
        }
    }

    /// One of `session`'s computer calls ended: its hold runs from now, or ends with it when its turn already gave
    /// the computer back.
    fn call_ended(&self, session: &str) {
        let freed = {
            let mut c = self.control.locked();
            let Some(h) = c.agent.as_mut().filter(|h| h.session == session) else { return };
            h.calls = h.calls.saturating_sub(1);
            h.at = Instant::now();
            let freed = h.calls == 0 && h.released;
            if freed {
                c.agent = None;
            }
            freed
        };
        if freed {
            self.emit();
        }
    }

    /// Gives the computer back once `session`'s hold lapsed: its actor died without ending its turn.
    fn drop_if_dead(&self, session: &str, live: bool) -> Hold {
        let mut c = self.control.locked();
        match &c.agent {
            Some(h) if h.session == session && h.lapsed(live) => {
                c.agent = None;
                Hold::Dropped
            }
            Some(h) if h.session == session => Hold::Held,
            _ => Hold::Gone,
        }
    }
}

/// What the watch on a holder found.
#[derive(Debug, PartialEq, Eq)]
enum Hold {
    /// It still holds the computer.
    Held,
    /// Its hold lapsed: the watch took the computer back.
    Dropped,
    /// It no longer holds it (it gave it back, or another took it after it lapsed).
    Gone,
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
        calls: 1,
        released: false,
    }
}

/// A computer call running: the computer stays its session's until it ends (dropped).
pub(super) struct Call<'a> {
    screen: &'a Screen,
    session: String,
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        self.screen.call_ended(&self.session);
    }
}

/// Takes the computer for `cfg`'s turn, waiting up to [`WAIT`] while another session's turn holds it; its chat
/// says who it waits for meanwhile. The computer stays the turn's while the call it returns runs.
pub(super) async fn take<'a>(hub: &'a Arc<Hub>, cfg: &BotConfig, read_only: bool) -> Result<Call<'a>> {
    let mut waited = None;
    // The turn this call is part of: once it ends (Stop), the call waits no more and never takes the computer.
    let turn = hub.runtime(&cfg.id).started_at;
    let claim = wait_for(
        &hub.screen,
        &holder(hub, cfg),
        read_only,
        |s| live(hub, s),
        || live(hub, &cfg.id) && hub.runtime(&cfg.id).started_at == turn,
        |name| {
            let waiting = format!("Waiting: {name} is using this computer");
            waited = Some((hub.runtime(&cfg.id).activity, waiting.clone()));
            hub.set_runtime(&cfg.id, |r| r.activity = waiting);
        },
    )
    .await;
    if let Some((before, waiting)) = waited {
        // Unless its turn ended or another call said something meanwhile.
        hub.set_runtime(&cfg.id, |r| {
            if r.activity == waiting {
                r.activity = before;
            }
        });
        report_wait(hub, cfg, &claim);
    }
    match claim? {
        Claim::Busy(name) => bail!(
            "{name} is using this computer until its turn ends. Do other work first and try again later, or tell \
             the user."
        ),
        Claim::Held => {}
        Claim::Fresh => {
            hub.screen.emit();
            watch_holder(hub.clone(), cfg.id.clone());
        }
    }
    Ok(Call { screen: &hub.screen, session: cfg.id.clone() })
}

/// Why another computer's call that was cancelled, or lost its `screen` grant, while it waited never ran.
const STOPPED_ELSEWHERE: &str =
    "This call was stopped, or its access to the screen was taken away, while it waited: it wasn't made.";

/// Takes the computer for a bot of another computer (`session`, `<bot>/<chat>@<its network key>`, shown as `name`), as
/// [`take`] does for a local turn. Its turn runs elsewhere, so here it is never live: its hold lapses
/// [`AGENT_HOLD`] after its last call, or ends sooner when its home computer says its turn ended (`release`).
pub(super) async fn take_from_elsewhere<'a>(
    hub: &'a Arc<Hub>,
    session: &str,
    name: &str,
    read_only: bool,
    still: &(dyn Fn() -> bool + Sync),
) -> Result<Call<'a>> {
    let me = Holder {
        session: session.to_owned(),
        bot: session.to_owned(),
        name: name.to_owned(),
        at: Instant::now(),
        calls: 1,
        released: false,
    };
    // A call stopped while it waited is told why in its own words, not as a turn that ended here.
    let claim = match wait_for(&hub.screen, &me, read_only, |s| live(hub, s), still, |_| {}).await {
        Err(_) if !still() => bail!(STOPPED_ELSEWHERE),
        claim => claim?,
    };
    if let Claim::Busy(name) = claim {
        bail!("{name} is using that computer until its turn ends. Try again later, or tell the user.");
    }
    let call = Call { screen: &hub.screen, session: session.to_owned() };
    // Cancelled, or its grant lost `screen`, while it waited: nothing runs, and a hold it just took goes back.
    if !still() {
        drop(call);
        if claim == Claim::Fresh {
            hub.screen.release(session);
        }
        bail!(STOPPED_ELSEWHERE);
    }
    if claim == Claim::Fresh {
        hub.screen.emit();
        watch_holder(hub.clone(), session.to_owned());
    }
    Ok(call)
}

/// Claims the computer for `me`, again every [`RECHECK`] while another session holds it, for up to [`WAIT`] and
/// while `me`'s own turn (`mine`) still runs: one that ended meanwhile is refused, and never takes the computer.
/// `live` says whether another session's turn runs; `waiting` hears who holds it when it first has to wait.
async fn wait_for(
    screen: &Screen,
    me: &Holder,
    read_only: bool,
    live: impl Fn(&str) -> bool,
    mine: impl Fn() -> bool,
    waiting: impl FnOnce(&str),
) -> Result<Claim> {
    let deadline = Instant::now() + WAIT;
    let mut waiting = Some(waiting);
    loop {
        match screen.claim(Holder { at: Instant::now(), ..me.clone() }, read_only, &live) {
            Ok(Claim::Busy(name)) if Instant::now() < deadline && mine() => {
                if let Some(waiting) = waiting.take() {
                    waiting(&name);
                }
                tokio::time::sleep(RECHECK).await;
                if !mine() {
                    bail!("Your turn ended while this call waited for the computer, so it wasn't made.");
                }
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
            match hub.screen.drop_if_dead(&session, live(&hub, &session)) {
                Hold::Held => {}
                Hold::Dropped => return hub.screen.emit(),
                Hold::Gone => return,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::broadcast;

    fn me(session: &str) -> Holder {
        Holder {
            session: session.into(),
            bot: "bot".into(),
            name: format!("Bot {session}"),
            at: Instant::now(),
            calls: 0,
            released: false,
        }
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
        assert_eq!(s.drop_if_dead("t1", false), Hold::Held, "within its hold");
        s.control.locked().agent.as_mut().expect("held").at -= AGENT_HOLD;
        assert_eq!(s.drop_if_dead("t1", false), Hold::Dropped);
        assert!(s.state()["agentBot"].is_null());
        assert_eq!(s.drop_if_dead("t1", false), Hold::Gone, "the watch ends without saying it again");
    }

    #[test]
    fn a_running_call_keeps_the_computer_through_a_card_or_a_stop() {
        let s = screen();
        let dead = |_: &str| false;
        assert_eq!(s.claim(Holder { calls: 1, ..me("a") }, false, |_| true).unwrap(), Claim::Fresh);
        s.release("a");
        s.control.locked().agent.as_mut().expect("held").at -= AGENT_HOLD;
        assert_eq!(s.claim(me("b"), false, dead).unwrap(), Claim::Busy("Bot a".into()), "its long call still runs");
        drop(Call { screen: &s, session: "a".into() });
        assert!(s.state()["agentBot"].is_null(), "the release asked for meanwhile frees it when the call ends");
        // Without a release meanwhile, a live turn keeps it after its call ends; a new call takes back a pending one.
        assert_eq!(s.claim(Holder { calls: 2, ..me("a") }, false, |_| true).unwrap(), Claim::Fresh);
        s.release("a");
        assert_eq!(s.claim(Holder { calls: 1, ..me("a") }, false, |_| true).unwrap(), Claim::Held);
        for _ in 0..3 {
            drop(Call { screen: &s, session: "a".into() });
        }
        assert_eq!(s.claim(me("b"), false, |_| true).unwrap(), Claim::Busy("Bot a".into()), "held by its live turn");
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
            tokio::join!(wait_for(&s, &thread, false, live, || true, |name| heard = Some(name.to_owned())), release);
        assert_eq!(claim.unwrap(), Claim::Fresh, "it waited for the chat's turn to end");
        assert_eq!(heard.as_deref(), Some("Bot chat"), "and said whom it waited for");
        // A caller whose own turn isn't live doesn't wait: it hears who holds the computer at once.
        let claim = wait_for(&s, &me("other"), false, |session: &str| session == "thread", || false, |_| {}).await;
        assert_eq!(claim.unwrap(), Claim::Busy("Bot thread".into()));
    }

    #[tokio::test]
    async fn a_call_whose_turn_stops_while_it_waits_never_takes_the_computer() {
        let s = screen();
        assert_eq!(s.claim(me("chat"), false, |_| true).unwrap(), Claim::Fresh);
        let stopped = std::sync::atomic::AtomicBool::new(false);
        let stop_then_release = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            stopped.store(true, std::sync::atomic::Ordering::SeqCst);
            s.release("chat");
        };
        let (mine, thread) = (|| !stopped.load(std::sync::atomic::Ordering::SeqCst), me("thread"));
        let (claim, ()) = tokio::join!(wait_for(&s, &thread, false, |_| true, mine, |_| {}), stop_then_release);
        assert!(claim.is_err(), "refused once its turn stopped, though the computer came free");
        assert!(s.state()["agentBot"].is_null(), "and it didn't take it");
    }

    #[test]
    fn a_new_call_after_its_last_turns_release_keeps_the_computer() {
        let s = screen();
        let dead = |_: &str| false;
        assert_eq!(s.claim(Holder { calls: 1, ..me("a") }, false, dead).unwrap(), Claim::Fresh);
        s.release("a");
        assert_eq!(s.claim(Holder { calls: 1, ..me("a") }, false, dead).unwrap(), Claim::Held, "its next turn's call");
        s.call_ended("a");
        s.call_ended("a");
        assert_eq!(s.claim(me("b"), false, dead).unwrap(), Claim::Busy("Bot a".into()), "the new hold stays");
    }

    #[tokio::test]
    async fn turning_remote_screen_off_ends_the_takeover_but_keeps_a_running_bots_hold() {
        let s = screen();
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        assert_eq!(s.claim(Holder { calls: 1, ..me("a") }, false, |_| true).unwrap(), Claim::Fresh);
        s.takeover("phone", true);
        s.set_enabled(&store, false).await.unwrap();
        assert_eq!(s.state()["userControl"], false, "the takeover ends with the viewers");
        assert_eq!(s.claim(me("b"), false, |_| true).unwrap(), Claim::Busy("Bot a".into()), "its call still holds it");
        assert_eq!(s.state()["agentBot"], "bot");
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
        hub.set_runtime("thread", |r| r.status = BotStatus::NeedsYou);
        assert_eq!(hub.screen.claim(me("chat"), false, |_| true).unwrap(), Claim::Fresh);
        assert_eq!(hub.screen.claim(me("thread"), false, |_| true).unwrap(), Claim::Busy("Bot chat".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_threads_computer_call_is_refused_naming_the_chat_that_holds_it_then_takes_it_for_its_bot() {
        let dir = std::env::temp_dir().join(format!("codync-lock-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        let hub = Hub::new(store, "lock-test".into(), identity, "t".into(), 0);
        let row = |v: serde_json::Value| serde_json::from_value::<BotConfig>(v).unwrap();
        let mika = row(json!({"id": "mika", "name": "Mika", "backend": "claude", "cwd": "/nowhere"}));
        let thread =
            row(json!({"id": "thread-1", "name": "Fix", "backend": "claude", "cwd": "/nowhere", "threadOf": "mika"}));
        hub.store.save_bot(&mika).unwrap();
        hub.store.save_bot(&thread).unwrap();
        assert_eq!(crate::chat::work::session_name(&hub.store, &thread), "A thread of Mika");
        assert_eq!(
            hub.screen.claim(Holder { calls: 0, ..holder(&hub, &mika) }, false, |_| true).unwrap(),
            Claim::Fresh
        );
        hub.set_runtime("thread-1", |r| r.activity = "Clicking".into());
        // Its own turn isn't live here, so it doesn't wait: it is told at once who has the computer.
        let refused = take(&hub, &thread, false).await.err().expect("refused").to_string();
        assert!(refused.starts_with("Mika is using this computer"), "{refused}");
        assert_eq!(hub.runtime("thread-1").activity, "Clicking");
        hub.end_turn("mika");
        take(&hub, &thread, false).await.unwrap();
        assert_eq!(hub.screen.state()["agentBot"], "mika", "clients show the thread's bot using the computer");
        let refused = take(&hub, &mika, false).await.err().expect("refused").to_string();
        assert!(refused.starts_with("A thread of Mika is using this computer"), "{refused}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn another_computers_bot_holds_the_screen_under_its_name_until_released_or_lapsed() {
        let hub = crate::chat::calls::context::tests::hub();
        let call = take_from_elsewhere(&hub, "lead@k1", "lead on laptop", false, &|| true).await.expect("taken");
        drop(call);
        assert_eq!(hub.screen.holding().as_deref(), Some("lead@k1"));
        assert_eq!(hub.screen.state()["agentName"], "lead on laptop", "the user there sees who");
        let local = |_: &str| true;
        assert_eq!(hub.screen.claim(me("chat"), false, local).unwrap(), Claim::Busy("lead on laptop".into()));
        // Its turn runs elsewhere: here it is never live, so its hold lapses after its last call.
        hub.screen.control.locked().agent.as_mut().expect("held").at -= AGENT_HOLD;
        assert_eq!(hub.screen.claim(me("chat"), false, |s| s == "chat").unwrap(), Claim::Fresh);
        hub.screen.release("chat");
        drop(take_from_elsewhere(&hub, "lead@k1", "lead on laptop", true, &|| true).await.expect("taken"));
        hub.screen.release("lead@k1");
        assert_eq!(hub.screen.holding(), None, "its home computer said its turn ended");
    }

    #[tokio::test(start_paused = true)]
    async fn a_waiting_call_from_another_computer_stopped_meanwhile_never_takes_the_screen_and_says_why() {
        let hub = crate::chat::calls::context::tests::hub();
        hub.screen.claim(Holder { calls: 1, ..me("chat") }, false, |_| true).unwrap();
        let still = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let waiting = {
            let (hub, still) = (Arc::clone(&hub), Arc::clone(&still));
            tokio::spawn(async move {
                let still = move || still.load(std::sync::atomic::Ordering::SeqCst);
                take_from_elsewhere(&hub, "lead@k1", "lead on laptop", false, &still).await.map(drop)
            })
        };
        tokio::time::sleep(RECHECK / 2).await;
        // Its caller cancels it (or its grant loses `screen`), then the screen comes free.
        still.store(false, std::sync::atomic::Ordering::SeqCst);
        hub.screen.call_ended("chat");
        hub.screen.release("chat");
        let refused = waiting.await.expect("ran").expect_err("refused").to_string();
        assert_eq!(refused, STOPPED_ELSEWHERE, "told it was stopped or lost the screen, not that its turn ended");
        assert_eq!(hub.screen.holding(), None, "it never took the screen");
    }

    #[tokio::test]
    async fn a_call_stopped_just_as_it_takes_the_screen_gives_it_back() {
        let hub = crate::chat::calls::context::tests::hub();
        let refused = take_from_elsewhere(&hub, "lead@k1", "lead on laptop", false, &|| false).await;
        assert!(refused.err().expect("refused").to_string().contains("wasn't made"));
        assert_eq!(hub.screen.holding(), None);
    }
}
