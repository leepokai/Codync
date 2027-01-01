//! The commands that reach a bot's actor, in the order they came. Its loop takes one after the other
//! ([`Inbox::recv`]). A turn's start waits on the agent inside one of them, so it looks through what comes meanwhile
//! itself: for the answer its agent waits on ([`Inbox::take`]) and for what ends it ([`Inbox::until`]). All the rest
//! keeps its place for the loop.

use super::Cmd;
use crate::LockExt as _;
use futures::FutureExt as _;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::sync::Mutex;
use std::task::{Context, Poll};
use tokio::sync::mpsc;

pub(super) struct Inbox(Mutex<Commands>);

struct Commands {
    rx: mpsc::UnboundedReceiver<Cmd>,
    /// Those that were looked at and still wait, oldest first.
    waiting: VecDeque<Cmd>,
}

impl Commands {
    /// Takes in what came. Whether more can come.
    fn fill(&mut self, cx: &mut Context<'_>) -> bool {
        loop {
            match self.rx.poll_recv(cx) {
                Poll::Ready(Some(cmd)) => self.waiting.push_back(cmd),
                Poll::Ready(None) => return false,
                Poll::Pending => return true,
            }
        }
    }
}

impl Inbox {
    pub(super) fn new(rx: mpsc::UnboundedReceiver<Cmd>) -> Self {
        Self(Mutex::new(Commands { rx, waiting: VecDeque::new() }))
    }

    /// The next command; none once nobody can send another.
    pub(super) async fn recv(&self) -> Option<Cmd> {
        poll_fn(|cx| {
            let mut commands = self.0.locked();
            match commands.waiting.pop_front() {
                Some(cmd) => Poll::Ready(Some(cmd)),
                None => commands.rx.poll_recv(cx),
            }
        })
        .await
    }

    /// The first command `wanted` picks, ahead of those that wait before it.
    pub(super) async fn take(&self, wanted: impl Fn(&Cmd) -> bool) -> Cmd {
        poll_fn(|cx| {
            let mut commands = self.0.locked();
            commands.fill(cx);
            let at = commands.waiting.iter().position(&wanted);
            at.and_then(|at| commands.waiting.remove(at)).map_or(Poll::Pending, Poll::Ready)
        })
        .await
    }

    /// Returns once a command `wanted` picks waits, which stays in its place, or nobody can send another.
    pub(super) async fn until(&self, wanted: impl Fn(&Cmd) -> bool) {
        poll_fn(|cx| {
            let mut commands = self.0.locked();
            let open = commands.fill(cx);
            if !open || commands.waiting.iter().any(&wanted) { Poll::Ready(()) } else { Poll::Pending }
        })
        .await;
    }

    /// Whether [`Self::until`] would return at once.
    pub(super) fn waits(&self, wanted: impl Fn(&Cmd) -> bool) -> bool {
        self.until(wanted).now_or_never().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inbox() -> (mpsc::UnboundedSender<Cmd>, Inbox) {
        let (tx, rx) = mpsc::unbounded_channel();
        (tx, Inbox::new(rx))
    }

    fn unqueue(tx: &mpsc::UnboundedSender<Cmd>, id: &str) {
        tx.send(Cmd::Unqueue { entry_id: id.into() }).expect("the inbox is there");
    }

    fn is(cmd: &Cmd, id: &str) -> bool {
        matches!(cmd, Cmd::Unqueue { entry_id } if entry_id == id)
    }

    #[tokio::test]
    async fn a_command_taken_early_leaves_the_others_in_their_order() {
        let (tx, inbox) = inbox();
        for id in ["a", "b", "c"] {
            unqueue(&tx, id);
        }
        assert!(is(&inbox.take(|cmd| is(cmd, "b")).await, "b"));
        unqueue(&tx, "d");
        for id in ["a", "c", "d"] {
            assert!(inbox.recv().await.is_some_and(|cmd| is(&cmd, id)), "{id} comes next");
        }
        drop(tx);
        assert!(inbox.recv().await.is_none());
    }

    #[tokio::test]
    async fn a_command_waited_for_stays_in_its_place() {
        let (tx, inbox) = inbox();
        unqueue(&tx, "a");
        assert!(!inbox.waits(|cmd| matches!(cmd, Cmd::Shutdown)));
        tx.send(Cmd::Shutdown).expect("the inbox is there");
        inbox.until(|cmd| matches!(cmd, Cmd::Shutdown)).await;
        assert!(inbox.waits(|cmd| matches!(cmd, Cmd::Shutdown)));
        assert!(inbox.recv().await.is_some_and(|cmd| is(&cmd, "a")));
        assert!(matches!(inbox.recv().await, Some(Cmd::Shutdown)));
    }

    /// Both look through the inbox in one task, as a start does: what one of them lets pass still wakes the other.
    #[tokio::test]
    async fn two_that_wait_at_once_both_hear_what_comes() {
        let (tx, inbox) = inbox();
        let send = async {
            tokio::task::yield_now().await;
            unqueue(&tx, "a");
            tokio::task::yield_now().await;
            tx.send(Cmd::Shutdown).expect("the inbox is there");
        };
        let both = async {
            tokio::join!(inbox.until(|cmd| matches!(cmd, Cmd::Shutdown)), inbox.take(|cmd| is(cmd, "a")), send)
        };
        let ((), taken, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), both).await.expect("both heard");
        assert!(is(&taken, "a"));
    }

    #[tokio::test]
    async fn an_inbox_nobody_can_reach_ends_the_wait() {
        let (tx, inbox) = inbox();
        drop(tx);
        assert!(inbox.waits(|_| false));
    }
}
