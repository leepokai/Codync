//! The row of a running turn in the bot's own chat (`Durable` kind `turn`, keyed by the bot), which a restarted host
//! resumes. Its own row, not a field of the actor row: entry writes save it in their transaction (`Put`), and an agent
//! without a shim has a turn but no actor row.

use crate::access::{Level, local_level, stricter};
use crate::chat::team::Hold;
use crate::store::{Durable, Put, Store, now_ms};
use anyhow::{Result, anyhow};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What the row holds: when the turn started, for a follow-up's turn its place in its chain, for a held turn its
/// ceiling so a restart resumes it under the same hold (`docs/architecture/permissions.md#message-levels`), and how far
/// into its chain it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "Stored", try_from = "Stored")]
pub(super) struct Inflight {
    pub(super) started: i64,
    /// A follow-up's turn: how many follow-ups led to it.
    pub(super) follow_up: Option<u32>,
    /// One the agent began by itself in its bot's chat (`HostTurn::Own`).
    pub(super) own: bool,
    /// The hold of a turn held by its thread's level or a message's (`None` when unheld): its messages' part, since
    /// the thread's own level is worked out again (`hold_turn`).
    pub(super) hold: Option<Hold>,
    /// It handles a message between this computer's own bots and threads, so its own row holds it (`Hold::row`), at
    /// Allow too: the user may have lowered the row by the time the turn resumes ([`Self::under_row_now`]).
    pub(super) own_row: bool,
    /// How far into its chain of bot work it is (`team::limit::hops`).
    pub(super) hops: u8,
}

/// [`Inflight`] as stored: levels by their words, so a word this host doesn't know fails the read (never resumed freer).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Stored {
    started: i64,
    follow_up: Option<u32>,
    own: bool,
    hold: Option<Held>,
    own_row: bool,
    hops: u8,
}

/// A [`Hold`] as stored; a thread's own level isn't, since it is worked out again (`hold_turn`).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Held {
    said: String,
    carried: String,
    row: String,
}

impl From<Hold> for Held {
    fn from(hold: Hold) -> Self {
        let word = |access| Level::of(access).word().to_owned();
        Self { said: word(hold.said), carried: word(hold.carried), row: word(hold.row) }
    }
}

impl TryFrom<Held> for Hold {
    type Error = anyhow::Error;

    fn try_from(held: Held) -> Result<Self> {
        let level = |word: &str| Level::parse(word).map(Level::ceiling).ok_or_else(|| anyhow!("no level {word}"));
        Ok(Self::thread(level(&held.said)?, level(&held.carried)?).with_row(level(&held.row)?))
    }
}

fn background_key(bot: &str) -> String {
    format!("background.hold.{bot}")
}

/// What holds the work `bot`'s turns left running in the background, for the turn its agent begins with it: also after
/// a host restart its agent outlived. A row that doesn't read holds it to Ask.
pub(super) fn background_hold(store: &Store, bot: &str) -> Hold {
    let Some(kept) = store.kv_get(&background_key(bot)) else { return Hold::FREE };
    let held = serde_json::from_str::<Held>(&kept).map_err(anyhow::Error::from).and_then(Hold::try_from);
    held.unwrap_or(Hold::message(codync_network::Access::Ask))
}

/// Keeps `hold` as [`background_hold`]; [`Hold::FREE`] lets it go.
pub(super) fn keep_background_hold(store: &Store, bot: &str, hold: Hold) -> Result<()> {
    if hold == background_hold(store, bot) {
        return Ok(());
    }
    let key = background_key(bot);
    if hold == Hold::FREE { store.kv_delete(&key) } else { store.kv_set_json(&key, &Held::from(hold)) }
}

impl From<Inflight> for Stored {
    fn from(turn: Inflight) -> Self {
        let hold = turn.hold.filter(|hold| *hold != Hold::FREE).map(Held::from);
        let Inflight { started, follow_up, own, own_row, hops, .. } = turn;
        Self { started, follow_up, own, hold, own_row, hops }
    }
}

impl TryFrom<Stored> for Inflight {
    type Error = anyhow::Error;

    fn try_from(row: Stored) -> Result<Self> {
        let hold = row.hold.map(Hold::try_from).transpose()?;
        let Stored { started, follow_up, own, own_row, hops, .. } = row;
        Ok(Self { started, follow_up, own, hold, own_row, hops })
    }
}

impl Durable for Inflight {
    const KIND: &'static str = "turn";
    const VERSION: u32 = 4;

    fn upgrade(from: u32, value: Value) -> Result<Value> {
        match (from, value) {
            // An older host's `turn.inflight.<bot>` mark.
            (0, Value::String(mark)) => {
                let turn = Self::parse(&mark).ok_or_else(|| anyhow!("unreadable turn mark"))?;
                Ok(serde_json::to_value(turn)?)
            }
            // Version 1 also said whether words from another computer held the turn (`away`).
            (1, mut row) => {
                if let Some(hold) = row["hold"].as_object_mut() {
                    hold.remove("away");
                }
                Ok(row)
            }
            // Version 2 didn't say how far into its chain the turn was.
            (2, mut row) => {
                row["hops"] = 0.into();
                Ok(row)
            }
            // Version 3 marked no turn the agent began by itself.
            (3, mut row) => {
                row["own"] = false.into();
                Ok(row)
            }
            (from, _) => crate::store::no_upgrade(Self::KIND, from),
        }
    }
}

impl Inflight {
    const FOLLOW_UP: &str = "follow_up";
    const HOLD: &str = "hold";
    const ROW: &str = "row";

    /// A turn running since `started` with nothing else to say of it.
    pub(super) fn plain(started: i64) -> Self {
        Self { started, follow_up: None, own: false, hold: None, own_row: false, hops: 0 }
    }

    /// The turn of `bot` that is marked as running, if one is and its row reads: one that doesn't isn't resumed.
    pub(super) fn load(store: &Store, bot: &str) -> Option<Self> {
        store
            .get::<Self>(bot)
            .inspect_err(|failed| {
                tracing::warn!(bot, reason = failed.reason.name(), "a running turn's row didn't read");
            })
            .ok()
            .flatten()
    }

    /// The turn as the next host resumes it: held as strictly as when it was cut off, and as this computer's own row is
    /// now where that row holds it.
    pub(super) fn under_row_now(self, store: &Store) -> Self {
        if !self.own_row {
            return self;
        }
        let hold = self.hold.unwrap_or(Hold::FREE);
        let hold = hold.with_row(stricter(hold.row, local_level(store).ceiling()));
        Self { hold: hold.access().is_ceiling().then_some(hold), ..self }
    }

    /// The write that marks `turn` as the one `bot` is running; that unmarks it when `None`.
    pub(super) fn put(bot: &str, turn: Option<Self>) -> Put {
        Put::of(bot, turn.as_ref()).expect("a turn's row is plain JSON")
    }

    /// An older host's mark (`<started> [follow_up N] [hold said carried] [row level]`).
    fn parse(mark: &str) -> Option<Self> {
        let mut parts = mark.split(' ');
        let started = parts.next()?.parse().ok()?;
        let mut follow_up = None;
        let mut hold = None;
        let mut own_row = false;
        while let Some(tag) = parts.next() {
            match tag {
                Self::FOLLOW_UP if follow_up.is_none() => {
                    follow_up = Some(parts.next()?.parse().ok()?);
                }
                Self::HOLD if hold.is_none() => {
                    let said = Level::parse(parts.next()?)?.ceiling();
                    let carried = Level::parse(parts.next()?)?.ceiling();
                    hold = Some(Hold::thread(said, carried));
                }
                Self::ROW if !own_row => {
                    own_row = true;
                    let row = Level::parse(parts.next()?)?.ceiling();
                    if row.is_ceiling() {
                        hold = Some(hold.unwrap_or(Hold::FREE).with_row(row));
                    }
                }
                _ => return None,
            }
        }
        Some(Self { follow_up, hold, own_row, ..Self::plain(started) })
    }
}

/// Reports `bot`'s running turn's row when it doesn't read, and lets it go (a newer host's stays for it): the turn
/// isn't resumed.
pub(super) fn check_restored(hub: &crate::hub::Hub, bot: &str) {
    let Err(failed) = hub.store.get::<Inflight>(bot) else { return };
    crate::analytics::handoff_restore_failed(hub, &failed);
    if failed.reason != crate::store::Reason::Newer
        && let Err(error) = forget_running_turn(&hub.store, bot)
    {
        tracing::warn!(bot, error = format!("{error:#}"), "couldn't let an unreadable turn go");
    }
}

/// Whether `bot`'s actor resumes a turn when it starts: the previous host process never finished one (crash, update,
/// restart), and it isn't stale: an hour-old turn is more likely unwanted than awaited (gawkbot's rule), unless its
/// agent is still working on it (`agent::shim`), or never heard it: that one waits as a queued message does.
pub(crate) fn resumable(store: &Store, bot: &str) -> bool {
    Inflight::load(store, bot).is_some_and(|turn| {
        now_ms() - turn.started < STALE_RESUME_MS
            || super::fallback::unsent(store, bot)
            || crate::agent::shim::left_running(store, bot)
    })
}

/// Unmarks `bot`'s running turn: the next actor doesn't resume it.
pub(crate) fn forget_running_turn(store: &Store, bot: &str) -> Result<()> {
    store.put::<Inflight>(bot, None)
}

/// The row that marks a plain turn of `bot`'s as running since `started`, for tests elsewhere.
#[cfg(test)]
pub(crate) fn running_row(bot: &str, started: i64) -> Put {
    Inflight::put(bot, Some(Inflight::plain(started)))
}

/// When `bot`'s turn marked running started, for tests elsewhere.
#[cfg(test)]
pub(crate) fn running_since(store: &Store, bot: &str) -> Option<i64> {
    Inflight::load(store, bot).map(|turn| turn.started)
}

/// A cut-off turn older than this isn't resumed.
const STALE_RESUME_MS: i64 = 60 * 60 * 1000;

#[cfg(test)]
mod tests {
    use super::*;
    use codync_network::Access;

    /// A turn as stored and read back, through an older host's mark too.
    fn round_trip(mark: &str) -> Inflight {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let turn = Inflight::parse(mark).expect("the mark reads");
        store.put("b", Some(&turn)).expect("saved");
        assert_eq!(Inflight::load(&store, "b"), Some(turn), "{mark} reads back");
        let old = serde_json::to_string(&Value::String(mark.to_owned())).expect("json");
        store
            .with_immediate(|tx| {
                tx.execute("UPDATE durable SET version = 0, value = ?1 WHERE kind = 'turn' AND key = 'b'", [old])?;
                Ok(())
            })
            .expect("an older host's row");
        assert_eq!(Inflight::load(&store, "b"), Some(turn), "{mark} upgrades");
        turn
    }

    #[test]
    fn a_follow_ups_turn_and_a_held_turn_keep_their_state_across_a_restart() {
        let plain = Inflight::plain(42);
        let chain = round_trip("1794650400000 follow_up 7");
        assert_eq!(chain, Inflight { started: 1_794_650_400_000, follow_up: Some(7), ..plain });
        assert_eq!(round_trip("42"), plain);
        let held = round_trip("42 hold auto ask");
        assert_eq!(held.hold, Some(Hold::thread(Access::Auto, Access::Ask)));
        let row = round_trip("42 row ask");
        assert_eq!((row.hold, row.own_row), (Some(Hold::FREE.with_row(Access::Ask)), true));
        assert_eq!(Inflight::parse("42 row sometimes"), None, "not resumed freer than it was");
        let both = round_trip("42 follow_up 2 hold allow ask");
        assert_eq!((both.follow_up, both.hold), (Some(2), Some(Hold::message(Access::Ask))));
    }

    #[test]
    fn the_stored_sample_of_every_version_reads_back_whole() {
        let v1: Value = serde_json::from_str(include_str!("../../../tests/fixtures/durable/turn/v1.json")).unwrap();
        let v2: Value = serde_json::from_str(include_str!("../../../tests/fixtures/durable/turn/v2.json")).unwrap();
        let v3: Value = serde_json::from_str(include_str!("../../../tests/fixtures/durable/turn/v3.json")).unwrap();
        assert_eq!(Inflight::upgrade(1, v1).unwrap(), v2);
        let upgraded = Inflight::upgrade(2, v2).unwrap();
        assert_eq!(upgraded["hops"], 0, "an older row doesn't say");
        let v4: Value = serde_json::from_str(include_str!("../../../tests/fixtures/durable/turn/v4.json")).unwrap();
        let upgraded: Inflight = serde_json::from_value(Inflight::upgrade(3, v3).unwrap()).unwrap();
        assert!(!upgraded.own, "an older host marked none the agent began by itself");
        let read: Inflight = serde_json::from_value(v4.clone()).unwrap();
        assert_eq!(serde_json::to_value(read).unwrap(), v4);
        assert_eq!(read.hold.map(Hold::access), Some(Access::Ask));
    }

    #[test]
    fn a_level_this_host_doesnt_know_resumes_nothing() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let row = r#"{"started":42,"follow_up":null,"own":false,"hold":{"said":"allow","carried":"sometimes","row":"allow"},"own_row":false,"hops":0}"#;
        store
            .with_immediate(|tx| {
                tx.execute("INSERT INTO durable VALUES('turn', 'b', 4, ?1)", [row])?;
                Ok(())
            })
            .expect("a row");
        assert_eq!(Inflight::load(&store, "b"), None);
        assert!(!resumable(&store, "b"));
    }

    /// The user changes this computer's own row between the cut-off turn and the host that resumes it.
    #[test]
    fn a_turn_under_this_computers_own_row_resumes_no_freer_than_the_row_is_now() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let resumed = |mark: &str, row: Level| {
            crate::access::set_local(&store, row).expect("the row is saved");
            store.put("b", Inflight::parse(mark).as_ref()).expect("the turn is marked");
            let turn = Inflight::load(&store, "b").expect("a turn is marked").under_row_now(&store);
            turn.hold.map_or(Access::Allow, Hold::access)
        };
        assert_eq!(resumed("42 row auto", Level::Ask), Access::Ask, "lowered since");
        assert_eq!(resumed("42 row allow", Level::Ask), Access::Ask, "lowered since from Allow, the default");
        assert_eq!(resumed("42 row allow", Level::Deny), Access::Ask, "closed since: never unheld");
        assert_eq!(resumed("42 row ask", Level::Allow), Access::Ask, "raised since: not freer than it was");
        assert_eq!(resumed("42 row allow", Level::Allow), Access::Allow);
        assert_eq!(resumed("42", Level::Ask), Access::Allow, "the user's own turn isn't the row's");
        assert_eq!(resumed("42 hold auto allow", Level::Ask), Access::Auto, "nor an outside app's");
    }

    #[test]
    fn what_is_no_mark_resumes_nothing() {
        assert_eq!(Inflight::parse(""), None, "no turn is running");
        assert_eq!(Inflight::parse("42 something"), None);
        assert_eq!(Inflight::parse("42 follow_up"), None, "a follow-up's mark says its place in the chain");
        assert_eq!(Inflight::parse("42 follow_up soon"), None);
        assert_eq!(Inflight::parse("42 hold ask"), None, "hold needs both own and carried levels");
        assert_eq!(Inflight::parse("42 hold ask bogus"), None);
    }
}
