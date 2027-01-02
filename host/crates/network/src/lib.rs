//! **codync-network** — Agent Tailscale.
//!
//! The agents on your computers find and message each other, peer to peer. It comes in layers,
//! so new ways of working together don't change the ones below:
//!
//! - **Computers** ([`Node`]): each has a key that is also its address, a copy of the network's
//!   roster, and joins with a one-time invite. Letters go straight from one computer to the other
//!   over QUIC ([iroh](https://iroh.computer)), through a relay that sees only ciphertext when no
//!   direct path exists ([`Connector`]), and wait in the sender's outbox while the other is away.
//!   Two computers keep one connection open and use it both ways, so one whose firewall lets in
//!   only what it started is still reached.
//! - **Letters** ([`Letter`], [`Message`]): text from one agent to another, which wakes it or, as a
//!   notice, waits for its next turn. `reply_to` links letters and `meta` carries an app's own
//!   structure, so requests and replies, rooms or task boards are built on letters, and the
//!   network never reads them.
//! - **Reach** ([`Reach`]): how a letter gets into the agent. The app delivers to its own agents
//!   and keeps mail for sessions that read it themselves; the network knocks on Claude Code
//!   sessions and Codex threads itself. [`sessions`] says which session an MCP server serves.
//! - **Calls** ([`Call`], [`IncomingCall`]): beside letters, one computer can ask another to do something and wait
//!   for the answer, of any size, on a stream of its own. The network checks only that the caller is a member; the
//!   app decides what each `op` does and who may.
//! - **Budgets** ([`guard`]): nothing reaches an agent unless an agent sends a letter or someone
//!   asks who is around, and the receiving computer refuses long chains, bursts and repeats.
//! - **Rules** ([`rules`]): the receiving computer decides which agents elsewhere may write to
//!   which of its own; with none, every member may.

pub mod guard;
pub mod hooks;
mod node;
mod reach;
mod roster;
pub mod rules;
pub mod sessions;
mod types;
mod wire;

pub use node::{
    AWAY_WITHIN, Call, CallError, Calling, Frame, INVITE_FOR, IncomingCall, LETTER_WAITS, Node, SILENCE, Went, Woke,
    is_unseen,
};
pub use reach::{Reach, post_to_own_claude_session};
pub use roster::Role;
pub use rules::{Access, Rule};
pub use types::{Address, Connector, Letter, Message, Peer, PeerOffer, Refused, Sent};
pub use wire::{
    Agent, AgentKind, Caller, CloudMember, InviteInfo, MAX_ADDRESS, MAX_ARGS, MAX_BODY, MAX_CHUNK, MAX_RESULT,
    read_invite,
};
