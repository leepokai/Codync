//! Hellos: swapping rosters and agent lists with the other members, so changes and offers spread.

use super::{Inner, locked};
use crate::roster::Roster;
use crate::wire::{Agent, Request, Response};
use anyhow::{Result, bail};
use iroh::EndpointId;
use std::sync::Arc;
use tokio::task::JoinSet;

impl Inner {
    /// Swaps rosters and agent lists with one member.
    pub(super) async fn hello(self: &Arc<Self>, id: EndpointId) -> Result<Vec<Agent>> {
        let request = Request::Hello { roster: self.roster()?, agents: self.offered() };
        let answer = self.call(id, &request).await;
        let agents = match answer {
            Ok(Response::Hello { roster, agents }) => {
                self.merge(&roster)?;
                self.backoff_reset(id);
                self.clone().flush(id);
                agents
            }
            Ok(Response::Refused { reason }) => {
                self.saw(id, None);
                self.backoff_record_failure(id);
                bail!("{reason}")
            }
            Ok(_) => {
                self.backoff_record_failure(id);
                bail!("unexpected answer")
            }
            Err(e) => {
                self.saw(id, None);
                return Err(e);
            }
        };
        self.saw(id, Some(agents.clone()));
        Ok(agents)
    }

    /// Says hello to every other member in the background, so a change reaches them.
    pub(super) fn hello_all(self: Arc<Self>) {
        tokio::spawn(async move { self.hello_each(self.others()).await });
    }

    /// Says hello to each of `ids` at once and waits for every answer.
    pub(super) async fn hello_each(self: &Arc<Self>, ids: impl IntoIterator<Item = EndpointId>) {
        let mut asks = JoinSet::new();
        for id in ids {
            let inner = self.clone();
            asks.spawn(async move {
                if let Err(e) = inner.hello(id).await {
                    tracing::debug!(peer = %id.fmt_short(), error = format!("{e:#}"), "hello didn't get through");
                }
            });
        }
        while asks.join_next().await.is_some() {}
    }

    /// Every member but this computer.
    pub(super) fn others(&self) -> Vec<EndpointId> {
        let me = self.me();
        locked(&self.roster)
            .as_ref()
            .map(|r| r.members().keys().copied().filter(|id| *id != me).collect())
            .unwrap_or_default()
    }

    pub(super) fn merge(&self, theirs: &Roster) -> Result<()> {
        let mut guard = locked(&self.roster);
        let Some(mine) = guard.as_mut() else { return Ok(()) };
        if mine.merge(theirs) {
            self.save(mine)?;
            drop(guard);
            self.notify_retry();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::Node;
    use super::locked;
    use crate::types::Connector;
    use crate::wire;

    #[tokio::test]
    async fn hello_dial_failure_records_single_backoff_failure() {
        let root = std::env::temp_dir().join(format!("codync-network-hello-backoff-{}", wire::random_hex(8)));
        let (desk, _) = Node::start(&root.join("desk"), &Connector::Private).await.expect("desk starts");
        desk.create("desk").expect("network");
        let unreachable = iroh::SecretKey::generate().public();

        let err = desk.inner.hello(unreachable).await.expect_err("unreachable peer fails");
        let _ = err;
        let state =
            locked(&desk.inner.peer_backoff).get(&unreachable).copied().expect("backoff recorded once on dial failure");
        let inspect = format!("{state:?}");
        assert!(
            inspect.contains("failures: 1"),
            "single failed hello must increment backoff once (not twice): {inspect}"
        );

        desk.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
