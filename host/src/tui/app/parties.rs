//! Those a page or a group shows beside a message or its composer: who talks there, whom a message asks, and who is
//! answering.

use crate::tui::l10n::tr;
use serde_json::Value;

/// A side of a conversation, or a member of a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Party {
    pub id: String,
    pub name: String,
    /// The bot on this computer whose mark it has.
    pub bot: Option<String>,
}

impl Party {
    pub fn parse(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_owned(),
            name: v["name"].as_str()?.to_owned(),
            bot: v["bot"].as_str().map(str::to_owned),
        })
    }

    pub fn all(v: &Value) -> Vec<Self> {
        v.as_array().into_iter().flatten().filter_map(Self::parse).collect()
    }
}

/// One that was asked, by a message or by a round a capsule leads to. The host has no name for one that is gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub party: Party,
    /// Where its answer stands, as the host names it; none for one that wasn't asked.
    pub state: Option<String>,
}

impl Asked {
    pub fn all(v: &Value) -> Vec<Self> {
        let state = |v: &Value| v["state"].as_str().map(str::to_owned);
        let gone = |v: &Value| {
            Some(Party { id: v["id"].as_str()?.to_owned(), name: tr("A deleted bot").into_owned(), bot: None })
        };
        let asked = |v: &Value| Some(Self { party: Party::parse(v).or_else(|| gone(v))?, state: state(v) });
        v.as_array().into_iter().flatten().filter_map(asked).collect()
    }
}

/// One with a turn in a group now, or still to answer there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answering {
    pub party: Party,
    /// Its turn runs: what it is doing, since when.
    pub working: bool,
    pub activity: String,
    pub started_at: Option<i64>,
    pub needs_you: bool,
    /// It answers last, once it has read the others.
    pub sums_up: bool,
}

impl Answering {
    pub fn parse(v: &Value) -> Option<Self> {
        Some(Self {
            party: Party::parse(v)?,
            working: v["working"] == true,
            activity: v["activity"].as_str().unwrap_or_default().to_owned(),
            started_at: v["startedAt"].as_i64(),
            needs_you: v["needsYou"] == true,
            sums_up: v["sumsUp"] == true,
        })
    }
}
