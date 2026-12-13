//! A bot's limits (`limits` on the wire): the brakes on runaway work the user may turn on, each off by default and
//! holding to a number the user picks ([usage brakes](../../../docs/features/usage-limits.md#usage-brakes)). A row
//! carries every limit the host has, so an app shows only the ones it knows and its host has; `updateBot` merges the
//! ones it sends into the saved ones (`hub::patch`).

use anyhow::{Result, bail};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;

/// One brake on runaway work. A bot's limits apply to the bot (its requests, its box, its follow-ups, its routines,
/// the bots it makes, the watchdog's wake-ups for its threads); a group's to its room turns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LimitKey {
    /// Dreaming, the lead's scheduled check-ins and the watchdog's wake-ups wait while the bot's plan is past `at`
    /// percent.
    BackgroundNearLimit,
    /// The bot's `message_bot` requests waiting for their recipients to start them.
    WaitingRequests,
    /// Tasks waiting in the bot's box (`add_task`).
    WaitingTasks,
    /// Handoffs a chain of messages between bots may go through before the bot's next `message_bot` is refused.
    BotRounds,
    /// Messages one task's thread sends to the bot's other threads (`tell_thread` there).
    ThreadMessages,
    /// Follow-ups set one from another with no word from the user.
    FollowUpChain,
    /// The bot's follow-ups waiting at once.
    WaitingFollowUps,
    /// Runs of one of the bot's routines waiting to start.
    RoutineQueue,
    /// Bots this bot created (`create_bot`) that are still there.
    CreatedBots,
    /// Routines one `create_bot` / `update_bot` of this bot saves.
    CreatedRoutines,
    /// Minutes between two wake-ups by the watchdog for one thread of the bot's.
    WatchdogWakes,
    /// Rounds in one of the group's room turns.
    GroupRounds,
    /// Replies in one of the group's room turns, across its rounds.
    GroupReplies,
}

/// How a limit's number may be set: `min..=max` in steps of `step` (the apps' steppers), and where it starts.
#[derive(Clone, Copy, Debug)]
pub struct Scale {
    pub min: u32,
    pub max: u32,
    pub step: u32,
    pub default: u32,
}

impl LimitKey {
    pub const ALL: [Self; 13] = [
        Self::BackgroundNearLimit,
        Self::WaitingRequests,
        Self::WaitingTasks,
        Self::BotRounds,
        Self::ThreadMessages,
        Self::FollowUpChain,
        Self::WaitingFollowUps,
        Self::RoutineQueue,
        Self::CreatedBots,
        Self::CreatedRoutines,
        Self::WatchdogWakes,
        Self::GroupRounds,
        Self::GroupReplies,
    ];

    pub const fn scale(self) -> Scale {
        let (min, max, step, default) = match self {
            // The usage brakes' percents (`BRAKE_PERCENTS`, `BRAKE_STEP`).
            Self::BackgroundNearLimit => (50, 95, 5, 75),
            Self::WaitingRequests | Self::RoutineQueue => (4, 100, 4, 16),
            Self::WaitingTasks | Self::ThreadMessages => (5, 100, 5, 20),
            Self::FollowUpChain => (4, 100, 4, 24),
            Self::WaitingFollowUps | Self::GroupReplies => (2, 50, 2, 10),
            Self::CreatedBots | Self::CreatedRoutines => (5, 50, 5, 20),
            Self::WatchdogWakes => (15, 240, 15, 60),
            Self::GroupRounds => (1, 10, 1, 3),
            Self::BotRounds => (2, 50, 2, 8),
        };
        Scale { min, max, step, default }
    }

    /// Its name on the wire (`limits.<name>`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BackgroundNearLimit => "backgroundNearLimit",
            Self::WaitingRequests => "waitingRequests",
            Self::WaitingTasks => "waitingTasks",
            Self::ThreadMessages => "threadMessages",
            Self::BotRounds => "botRounds",
            Self::FollowUpChain => "followUpChain",
            Self::WaitingFollowUps => "waitingFollowUps",
            Self::RoutineQueue => "routineQueue",
            Self::CreatedBots => "createdBots",
            Self::CreatedRoutines => "createdRoutines",
            Self::WatchdogWakes => "watchdogWakes",
            Self::GroupRounds => "groupRounds",
            Self::GroupReplies => "groupReplies",
        }
    }

    /// The limit named `name` on the wire; `None` for one this host doesn't have.
    pub fn from_wire(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == name)
    }
}

impl Scale {
    /// `at` is on this scale.
    pub fn holds(self, at: u32) -> bool {
        (self.min..=self.max).contains(&at) && at.is_multiple_of(self.step)
    }
}

/// A limit as the user set it: on or off, and its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    pub on: bool,
    pub at: u32,
}

impl Limit {
    /// The count it holds to while it's on; `None` while it's off.
    pub fn count(self) -> Option<usize> {
        self.on.then(|| usize::try_from(self.at).unwrap_or(usize::MAX))
    }
}

/// A bot's limits; one not saved reads off at its default number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Limits(BTreeMap<LimitKey, Limit>);

impl Limits {
    pub fn get(&self, key: LimitKey) -> Limit {
        self.0.get(&key).copied().unwrap_or(Limit { on: false, at: key.scale().default })
    }

    /// The number `key` holds to while it's on; `None` while it's off.
    pub fn cap(&self, key: LimitKey) -> Option<u32> {
        let limit = self.get(key);
        limit.on.then_some(limit.at)
    }

    /// [`Self::cap`] as a count.
    pub fn count(&self, key: LimitKey) -> Option<usize> {
        self.get(key).count()
    }

    pub fn set(&mut self, key: LimitKey, limit: Limit) {
        self.0.insert(key, limit);
    }

    /// Every number on its scale.
    pub fn check(&self) -> Result<()> {
        for (key, limit) in &self.0 {
            let scale @ Scale { min, max, step, .. } = key.scale();
            if !scale.holds(limit.at) {
                bail!("limits.{} is {min} to {max} in steps of {step}", key.as_str());
            }
        }
        Ok(())
    }
}

impl Serialize for Limits {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(LimitKey::ALL.iter().map(|key| (key, self.get(*key))))
    }
}

/// A limit as sent: a number left out keeps the default.
#[derive(Deserialize)]
struct Sent {
    #[serde(default)]
    on: bool,
    at: Option<u32>,
}

impl<'de> Deserialize<'de> for Limits {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // A limit from a newer host or app that this one doesn't have is left out, not refused.
        let sent = Option::<BTreeMap<String, serde_json::Value>>::deserialize(d)?.unwrap_or_default();
        let mut limits = Self::default();
        for (name, value) in sent {
            let Some(key) = LimitKey::from_wire(&name) else { continue };
            let Ok(Sent { on, at }) = serde_json::from_value::<Sent>(value) else { continue };
            limits.set(key, Limit { on, at: at.unwrap_or(key.scale().default) });
        }
        Ok(limits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_limit_is_off_at_its_default_until_set() {
        let limits: Limits = serde_json::from_value(json!({"waitingTasks": {"on": true, "at": 30}, "newer": {}}))
            .expect("unknown limits are left out");
        assert_eq!(limits.cap(LimitKey::WaitingTasks), Some(30));
        assert_eq!(limits.cap(LimitKey::GroupRounds), None);
        let wire = serde_json::to_value(&limits).unwrap();
        assert_eq!(wire["groupRounds"], json!({"on": false, "at": 3}));
        assert_eq!(wire.as_object().unwrap().len(), LimitKey::ALL.len(), "the row carries every limit");
        assert!(limits.check().is_ok());
        for key in LimitKey::ALL {
            assert_eq!(serde_json::to_value(key).unwrap(), key.as_str(), "the wire name is serde's");
            assert_eq!(LimitKey::from_wire(key.as_str()), Some(key));
        }
    }

    #[test]
    fn a_number_off_its_scale_is_refused() {
        for at in [0, 3, 101] {
            let mut limits = Limits::default();
            limits.set(LimitKey::WaitingTasks, Limit { on: true, at });
            assert!(limits.check().is_err(), "{at}");
        }
        for key in LimitKey::ALL {
            let scale @ Scale { min, step, .. } = key.scale();
            assert!(scale.holds(scale.default) && min.is_multiple_of(step), "{key:?}");
        }
    }
}
