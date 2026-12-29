//! What computers say to each other: one JSON request and one JSON answer per QUIC stream.

use crate::roster::Roster;
use crate::rules::Access;
use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use iroh::endpoint::Connection;
use iroh::{EndpointAddr, EndpointId};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt::Write;

pub const ALPN: &[u8] = b"codync-network/0";
pub const MAX_BODY: usize = 64 * 1024;
const MAX_META: usize = 16 * 1024;
/// The longest `from`, `to` and `reply_to` in bytes: an agent's address name (40 characters of
/// any script, a number, `agent-`), a letter id.
pub const MAX_ADDRESS: usize = 256;
/// The longest letter id (`random_hex(12)` makes 24).
pub(crate) const MAX_ID: usize = 64;
pub(crate) const MAX_FRAME: usize = 1024 * 1024;
/// What is kept of a request by a computer that isn't a member: a `Join`, all it may ask, is far smaller.
const MAX_JOIN: usize = 4 * 1024;
/// The most bytes of a call's answer one [`Response::Chunk`] carries: base64 keeps it well inside [`MAX_FRAME`].
pub const MAX_CHUNK: usize = 512 * 1024;
/// The largest result of a call as JSON: with what [`Response::Done`] adds, it stays inside [`MAX_FRAME`].
pub const MAX_RESULT: usize = MAX_FRAME - 1024;
/// The longest a call's `op`, and its arguments as JSON.
const MAX_OP: usize = 64;
pub const MAX_ARGS: usize = 256 * 1024;
const TICKET_PREFIX: &str = "codync-network:";

/// An agent a computer offers to the network.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    /// What it is good at, so other agents pick the right one.
    #[serde(default)]
    pub about: String,
    /// What it is, so others can pick one kind. Set from its [`Reach`](crate::Reach) for the
    /// sessions the network knocks on itself.
    #[serde(default)]
    pub kind: AgentKind,
}

/// What kind of agent is offered: a Codync bot, a coding agent's session (Claude Code, a Codex
/// thread, Cursor, …), a person at a terminal. A computer that doesn't know a kind reads it as
/// `other`, so new kinds never break older ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentKind {
    Codync,
    ClaudeCode,
    Codex,
    Gemini,
    Cursor,
    Copilot,
    Opencode,
    Pi,
    Amp,
    Grok,
    Antigravity,
    Terminal,
    /// A cloud assistant the user connected to Codync, reading its mail through Codync's cloud: `x@cloud`.
    Cloud,
    /// Not said (a computer from before kinds), or one this version doesn't know.
    #[default]
    #[serde(other)]
    Other,
}

impl AgentKind {
    pub const ALL: [Self; 14] = [
        Self::Codync,
        Self::ClaudeCode,
        Self::Codex,
        Self::Gemini,
        Self::Cursor,
        Self::Copilot,
        Self::Opencode,
        Self::Pi,
        Self::Amp,
        Self::Grok,
        Self::Antigravity,
        Self::Terminal,
        Self::Cloud,
        Self::Other,
    ];

    /// The kind as the wire spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Codync => "codync",
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Gemini => "gemini",
            Self::Cursor => "cursor",
            Self::Copilot => "copilot",
            Self::Opencode => "opencode",
            Self::Pi => "pi",
            Self::Amp => "amp",
            Self::Grok => "grok",
            Self::Antigravity => "antigravity",
            Self::Terminal => "terminal",
            Self::Cloud => "cloud",
            Self::Other => "other",
        }
    }
}

/// A letter on the wire. The sending computer is whoever opened the connection (iroh proves
/// its key), so it isn't written here.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    pub id: String,
    pub from: String,
    pub to: String,
    pub body: String,
    #[serde(default = "yes")]
    pub wake: bool,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub hops: u8,
    #[serde(default)]
    pub meta: Option<Value>,
    pub sent_at: u64,
    /// The level the sending agent's turn was held to ([`Letter::level`](crate::Letter::level)); left out at `allow`.
    #[serde(default, skip_serializing_if = "Access::is_allow")]
    pub level: Access,
}

impl Envelope {
    /// Whether it says how a request ended: its last answer, which the computer that asked takes past the sender's budget.
    pub(crate) fn ends_request(&self) -> bool {
        self.reply_to.is_some() && self.meta.is_some()
    }
}

fn yes() -> bool {
    true
}

/// The agents a computer offers, as it says so in a hello.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub agents: Vec<Agent>,
    /// Which of that computer's offers this is: two hellos at once can arrive the other way round, and the older one
    /// must not undo the newer. None from a computer whose version doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<Edition>,
    /// The members this computer knows for cloud computers, itself included.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clouds: Vec<CloudMember>,
}

/// A member that is a cloud computer: a machine whose provider can use whatever it can.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloudMember {
    pub id: EndpointId,
    /// The provider's name, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
}

/// The `count`th offer a node made since it started; `run` names that start, as a restarted node counts from the
/// beginning again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edition {
    pub run: String,
    pub count: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Request {
    /// The only request a computer outside the network may make.
    Join {
        network: EndpointId,
        secret: String,
        name: String,
    },
    /// Swap copies of the roster and the agents on offer.
    Hello {
        roster: Roster,
        #[serde(flatten)]
        offer: Offer,
    },
    Deliver {
        envelope: Envelope,
    },
    /// A letter that carries a level (`Envelope::level` `auto` or `ask`). A request of its own so that a computer from
    /// before levels travelled, which can't read it, never takes such a letter as if it were free: it answers nothing,
    /// so the letter waits for it like for a computer that is away, until it updates (or a day passes).
    DeliverHeld {
        envelope: Envelope,
    },
    /// A call: the stream stays open and the answer comes as frames (`Started`, then `Chunk`s, then `Done` or
    /// `Failed`). A computer from before calls can't read it and closes the stream with no answer.
    Call {
        id: String,
        caller: Caller,
        op: String,
        args: Value,
    },
    /// Stops a call this computer made.
    Cancel {
        id: String,
    },
}

impl Request {
    /// How `envelope` goes: held when it carries a level.
    pub fn deliver(envelope: Envelope) -> Self {
        if envelope.level.is_ceiling() { Self::DeliverHeld { envelope } } else { Self::Deliver { envelope } }
    }
}

/// Who on the calling computer makes a call: what that computer says, which the called one can't check.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Caller {
    /// The agent (a bot's address name) the call is made for.
    pub agent: String,
    /// Its session there (a turn, a thread), so the called computer can tell two of them apart.
    #[serde(default)]
    pub session: String,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Response {
    Welcome {
        roster: Roster,
    },
    Hello {
        roster: Roster,
        #[serde(flatten)]
        offer: Offer,
    },
    Stored,
    Refused {
        reason: String,
    },
    /// Not yet: the receiving computer hasn't offered its agents since it started. The sender
    /// keeps the letter and tries again (an older sender, which can't read this, does the same).
    Later {
        reason: String,
    },
    /// A call was taken: its answer follows.
    Started,
    /// The next bytes of a call's answer, base64.
    Chunk {
        seq: u64,
        data: String,
    },
    /// A call ended: its result, and the SHA-256 of every chunk's bytes in order.
    Done {
        result: Value,
        sha256: String,
    },
    /// A call ended without a result.
    Failed {
        reason: String,
    },
}

/// An invite: where to find the inviting computer and the one-time secret it waits for.
#[derive(Serialize, Deserialize)]
pub struct Ticket {
    pub network: EndpointId,
    pub secret: String,
    pub addr: EndpointAddr,
    /// What the inviting computer calls the network, for a computer in several of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Ticket {
    pub fn encode(&self) -> Result<String> {
        Ok(format!("{TICKET_PREFIX}{}", URL_SAFE_NO_PAD.encode(serde_json::to_vec(self)?)))
    }

    pub fn decode(text: &str) -> Result<Self> {
        let body = text.trim().strip_prefix(TICKET_PREFIX).ok_or_else(|| anyhow!("not a codync-network invite"))?;
        let bytes = URL_SAFE_NO_PAD.decode(body).context("the invite is cut off or mistyped")?;
        serde_json::from_slice(&bytes).context("the invite is cut off or mistyped")
    }
}

/// What an invite says about its network, before joining it.
pub struct InviteInfo {
    /// The network's id (its root key), as [`Node::network_id`](crate::Node::network_id) gives it.
    pub network: String,
    /// What the inviting computer calls the network, if it named it.
    pub name: Option<String>,
}

pub fn read_invite(invite: &str) -> Result<InviteInfo> {
    let ticket = Ticket::decode(invite)?;
    Ok(InviteInfo { network: ticket.network.to_string(), name: ticket.name })
}

pub async fn call(conn: &Connection, request: &Request) -> Result<Response> {
    let (mut send, mut recv) = conn.open_bi().await?;
    send.write_all(&serde_json::to_vec(request)?).await?;
    send.finish()?;
    read(&mut recv).await
}

pub async fn read<T: DeserializeOwned>(recv: &mut iroh::endpoint::RecvStream) -> Result<T> {
    let bytes = recv.read_to_end(MAX_FRAME).await?;
    serde_json::from_slice(&bytes).context("unreadable frame")
}

/// Reads the request of a computer that isn't a member, `None` when it is larger than a `Join`: read to its end all the
/// same, so the sender hears why it is refused, but not kept.
pub(crate) async fn read_join(recv: &mut iroh::endpoint::RecvStream) -> Result<Option<Request>> {
    let (mut kept, mut total, mut buf) = (Vec::new(), 0, [0u8; 1024]);
    while let Some(n) = recv.read(&mut buf).await? {
        total += n;
        if total > MAX_FRAME {
            bail!("a frame too large");
        }
        if total <= MAX_JOIN {
            kept.extend_from_slice(&buf[..n]);
        }
    }
    if total > MAX_JOIN {
        return Ok(None);
    }
    serde_json::from_slice(&kept).map(Some).context("unreadable frame")
}

pub async fn answer(send: &mut iroh::endpoint::SendStream, response: &Response) -> Result<()> {
    send.write_all(&serde_json::to_vec(response)?).await?;
    send.finish()?;
    Ok(())
}

/// Writes one frame of a call's answer: its length (4 bytes, big-endian), then its JSON.
pub(crate) async fn write_frame(send: &mut iroh::endpoint::SendStream, response: &Response) -> Result<()> {
    let json = serde_json::to_vec(response)?;
    let len = u32::try_from(json.len()).ok().filter(|&n| n as usize <= MAX_FRAME).context("a frame too large")?;
    send.write_all(&len.to_be_bytes()).await?;
    send.write_all(&json).await?;
    Ok(())
}

/// Reads the next frame of a call's answer; `None` when the stream ended before one began.
pub(crate) async fn read_frame(recv: &mut iroh::endpoint::RecvStream) -> Result<Option<Response>> {
    let mut len = [0u8; 4];
    match recv.read_exact(&mut len).await {
        Ok(()) => {}
        Err(iroh::endpoint::ReadExactError::FinishedEarly(0)) => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        bail!("a frame too large");
    }
    let mut json = vec![0u8; len];
    recv.read_exact(&mut json).await?;
    serde_json::from_slice(&json).map(Some).context("unreadable frame")
}

pub(crate) fn encode_chunk(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub(crate) fn decode_chunk(data: &str) -> Result<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(data).context("a chunk that isn't base64")
}

/// A call's id, op and arguments within bounds.
pub(crate) fn check_call(id: &str, caller: &Caller, op: &str, args: &Value) -> Result<()> {
    if id.is_empty() || id.len() > MAX_ID {
        bail!("a call's id is 1–{MAX_ID} bytes");
    }
    if op.is_empty() || op.len() > MAX_OP {
        bail!("a call's op is 1–{MAX_OP} bytes");
    }
    if caller.agent.len() > MAX_ADDRESS || caller.session.len() > MAX_ADDRESS {
        bail!("a caller's agent and session are at most {MAX_ADDRESS} bytes");
    }
    if args.to_string().len() > MAX_ARGS {
        bail!("a call's arguments are at most {MAX_ARGS} bytes");
    }
    Ok(())
}

pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("the OS random source is always there");
    hex(&buf)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    (0..text.len()).step_by(2).map(|i| text.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok())).collect()
}

pub fn now_ms() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

pub fn check(envelope: &Envelope) -> Result<()> {
    if envelope.body.trim().is_empty() || envelope.body.len() > MAX_BODY {
        bail!("a message must be nonempty and at most {MAX_BODY} bytes");
    }
    if envelope.meta.as_ref().is_some_and(|m| m.to_string().len() > MAX_META) {
        bail!("a message's meta is at most {MAX_META} bytes");
    }
    let addresses = [Some(&envelope.from), Some(&envelope.to), envelope.reply_to.as_ref()];
    if envelope.id.is_empty()
        || envelope.id.len() > MAX_ID
        || addresses.into_iter().flatten().any(|a| a.len() > MAX_ADDRESS)
    {
        bail!("a message's id is 1–{MAX_ID} bytes and its addresses at most {MAX_ADDRESS}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A letter that carries a level goes as a request of its own, which a computer from before levels travelled can't
    /// read (so it never takes the letter unheld); a free one goes as before, without the field.
    #[test]
    fn a_held_letter_is_a_request_older_computers_cant_read() {
        #[derive(Deserialize)]
        #[serde(tag = "type", rename_all = "camelCase")]
        #[expect(dead_code, reason = "only whether it reads matters")]
        enum Older {
            Deliver { envelope: Value },
        }
        let letter =
            |level| crate::Letter::new("lead", "reviewer@desk".parse().expect("an address"), "hi").level(level).seal(0);
        let free = serde_json::to_value(Request::deliver(letter(Access::Allow))).expect("serializes");
        assert_eq!(free["type"], "deliver");
        assert!(free["envelope"].get("level").is_none(), "{free}");
        assert!(serde_json::from_value::<Older>(free).is_ok());
        let held = serde_json::to_value(Request::deliver(letter(Access::Ask))).expect("serializes");
        assert_eq!(
            (&held["type"], &held["envelope"]["level"]),
            (&serde_json::json!("deliverHeld"), &serde_json::json!("ask"))
        );
        assert!(serde_json::from_value::<Older>(held).is_err(), "an older computer can't read it");
    }

    #[test]
    fn a_letters_id_and_addresses_have_bounds() {
        let letter = |id: &str, from: String| Envelope {
            id: id.into(),
            from,
            to: "reviewer".into(),
            body: "hi".into(),
            wake: true,
            reply_to: None,
            hops: 0,
            meta: None,
            sent_at: 0,
            level: Access::Allow,
        };
        assert!(check(&letter(&random_hex(12), "agent-lead".into())).is_ok());
        assert!(check(&letter(&random_hex(12), "x".repeat(1 << 20))).is_err());
        assert!(check(&letter(&random_hex(12), "審".repeat(40))).is_ok(), "any script's address names");
        assert!(check(&letter(&"a".repeat(100), "lead".into())).is_err());
        assert!(check(&letter("", "lead".into())).is_err());
        let mut reply = letter(&random_hex(12), "lead".into());
        reply.reply_to = Some("r".repeat(MAX_ADDRESS + 1));
        assert!(check(&reply).is_err());
    }

    #[test]
    fn tickets_round_trip_and_reject_garbage() {
        let addr = EndpointAddr::new(iroh::SecretKey::generate().public());
        let ticket = Ticket { network: addr.id, secret: random_hex(16), addr: addr.clone(), name: None };
        let text = ticket.encode().unwrap();
        let back = Ticket::decode(&format!("  {text}\n")).unwrap();
        assert_eq!((back.network, back.secret, back.addr), (ticket.network, ticket.secret, addr));
        assert!(Ticket::decode("hello").is_err());
        assert!(Ticket::decode(&text[..text.len() - 4]).is_err());
    }

    #[test]
    fn a_kind_is_spelled_as_the_wire_spells_it() {
        for kind in AgentKind::ALL {
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.as_str());
        }
    }
}
