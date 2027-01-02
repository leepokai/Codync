//! The values an app hands the network and gets back from it.

use crate::roster::Role;
use crate::rules::Access;
use crate::wire::{self, Agent, CloudMember, Envelope};
use anyhow::{Result, anyhow, bail};
use iroh::EndpointId;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::fmt;
use std::str::FromStr;

/// How computers reach each other when they can't connect directly. Written as `public`,
/// `private` or the relay's URL, also in JSON.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Connector {
    /// iroh's public relays and address lookup. Free, rate-limited, meant for trying things out.
    #[default]
    Public,
    /// Your own `iroh-relay`, and nothing of anyone else's.
    Relay(String),
    /// No relay at all: only computers reachable directly (same network, Tailscale, VPN).
    Private,
}

impl FromStr for Connector {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s {
            "public" => Ok(Self::Public),
            "private" => Ok(Self::Private),
            url if url.starts_with("https://") || url.starts_with("http://") => Ok(Self::Relay(url.into())),
            _ => bail!("connector is public, private or a relay URL"),
        }
    }
}

impl fmt::Display for Connector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Public => f.write_str("public"),
            Self::Private => f.write_str("private"),
            Self::Relay(url) => f.write_str(url),
        }
    }
}

impl Serialize for Connector {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Connector {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}

/// `agent@computer`, like ssh's `user@host`. A bare `agent` is looked up with
/// [`Node::resolve`](crate::Node::resolve).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub agent: String,
    pub computer: String,
}

impl FromStr for Address {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        let (agent, computer) = s.trim().rsplit_once('@').ok_or_else(|| anyhow!("an address is agent@computer"))?;
        if agent.is_empty() || computer.is_empty() {
            bail!("an address is agent@computer");
        }
        Ok(Self { agent: agent.into(), computer: computer.into() })
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.agent, self.computer)
    }
}

/// A message on its way out. Ways of working together (requests and replies, rooms, task
/// boards…) are built on letters: `reply_to` links them, `meta` carries the app's own structure,
/// and the network never reads either.
#[derive(Clone, Debug)]
pub struct Letter {
    /// Made here, so the sender knows it before the letter goes (a reply names it in `reply_to`).
    pub id: String,
    /// The sending agent: one of this computer's.
    pub from: String,
    pub to: Address,
    pub body: String,
    /// `false` makes it a notice: it waits for the agent's next turn instead of starting one.
    pub wake: bool,
    pub reply_to: Option<String>,
    /// Handoffs so far in this chain; 0 when a person started it.
    pub hops: u8,
    pub meta: Option<Value>,
    /// The level the sending agent's words carry (`allow`: free): what its turn was held to, and for an answer what
    /// others than whoever asked held that turn to. The receiving computer holds its agent's work on the letter to the
    /// stricter of this and its own rule for the sender, so a level only ever travels stricter.
    pub level: Access,
}

impl Letter {
    pub fn new(from: impl Into<String>, to: Address, body: impl Into<String>) -> Self {
        Self {
            id: wire::random_hex(12),
            from: from.into(),
            to,
            body: body.into(),
            wake: true,
            reply_to: None,
            hops: 0,
            meta: None,
            level: Access::Allow,
        }
    }

    #[must_use]
    pub fn notice(mut self) -> Self {
        self.wake = false;
        self
    }

    #[must_use]
    pub fn reply_to(mut self, id: impl Into<String>) -> Self {
        self.reply_to = Some(id.into());
        self
    }

    #[must_use]
    pub fn hops(mut self, hops: u8) -> Self {
        self.hops = hops;
        self
    }

    #[must_use]
    pub fn level(mut self, level: Access) -> Self {
        self.level = level;
        self
    }

    #[must_use]
    pub fn meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// The letter as it goes on the wire: the receiving computer knows the sender by its key.
    pub(crate) fn seal(self, sent_at: u64) -> Envelope {
        let Self { id, from, to, body, wake, reply_to, hops, meta, level } = self;
        Envelope { id, from, to: to.agent, body, wake, reply_to, hops, meta, sent_at, level }
    }
}

/// A message that reached one of this computer's agents.
#[derive(Clone, Debug)]
pub struct Message {
    pub id: String,
    pub from: Address,
    pub to: String,
    pub body: String,
    pub wake: bool,
    pub reply_to: Option<String>,
    pub hops: u8,
    pub meta: Option<Value>,
    /// What this computer's rules say of its sender: the ceiling the agent works on the letter
    /// under, if any (never `Deny`: such a letter isn't taken).
    pub access: Access,
    /// The level the sender's turn was held to, which it carried ([`Letter::level`]): never `Deny`. The agent works
    /// on the letter under the stricter of this and `access`.
    pub level: Access,
}

impl Envelope {
    /// The level it carries, as this computer takes it: `deny` is no level a sender holds a turn to, so `ask`.
    pub(crate) fn carried(&self) -> Access {
        self.level.min(Access::Ask)
    }

    /// The letter as the agent gets it, from the computer that sent it.
    pub(crate) fn open(self, computer: String, access: Access) -> Message {
        let level = self.carried();
        let Self { id, from, to, body, wake, reply_to, hops, meta, sent_at: _, level: _ } = self;
        Message { id, from: Address { agent: from, computer }, to, body, wake, reply_to, hops, meta, access, level }
    }
}

#[derive(Clone, Debug)]
pub struct Peer {
    pub id: EndpointId,
    pub name: String,
    pub role: Role,
    pub me: bool,
    /// It answered the last time this computer asked, called or wrote.
    pub online: bool,
    pub agents: Vec<Agent>,
    /// It is a cloud computer, as far as this computer knows ([`Node::set_clouds`](crate::Node::set_clouds)).
    pub cloud: Option<CloudMember>,
}

/// What another computer offered when it last said. An app that keeps these ([`Node::peer_offers`](crate::Node::peer_offers))
/// shows them again after a restart ([`Node::set_peer_offers`](crate::Node::set_peer_offers)).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerOffer {
    pub id: EndpointId,
    pub agents: Vec<Agent>,
}

/// The computer a letter was for won't take it ([`Node::send`](crate::Node::send)), now or later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub computer: String,
    pub reason: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} refused it: {}", self.computer, self.reason)
    }
}

impl std::error::Error for Refused {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// It reached the agent: the app took it, or the agent's own harness did.
    Delivered,
    /// The computer is away, or puts the letter off ([`Node::puts_off`](crate::Node::puts_off)); it gets the letter once
    /// it is back or has room (within a day).
    Queued,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn connectors_read_and_write_as_text() {
        for text in ["public", "private", "https://relay.example"] {
            let connector: Connector = serde_json::from_value(json!(text)).unwrap();
            assert_eq!(serde_json::to_value(&connector).unwrap(), text);
        }
        assert!(serde_json::from_value::<Connector>(json!("ftp://relay.example")).is_err());
    }
}
