//! The one mark every client shows for what is new ([notification dots](../../../docs/design/notification-dots.md)):
//! amber when something waits on the user, red when a thread failed or was stopped and isn't seen yet, white when there
//! is something unread. Never a count, and only one at a time, in that order.

use crate::store::Badge;
use serde::{Deserialize, Serialize};

/// A chat's or a thread's dot (wire `dot`, absent for none). Ordered as they win: the first one that applies shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Dot {
    /// A card (a permission, a question) waits on the user: it goes only once answered.
    NeedsYou,
    /// A thread the user started failed or was stopped, and they haven't looked since: it goes once they open it.
    Failed,
    /// A new reply, or a thread the user started finished, not yet seen: it goes once they open it.
    Unread,
}

impl Dot {
    /// It goes once the user opens what it is on (white and red); amber waits for an answer.
    pub fn clears_on_open(self) -> bool {
        matches!(self, Self::Failed | Self::Unread)
    }

    /// A bot's chat: amber while a card in it waits on the user, else white while it has unread messages.
    pub fn of_chat(badge: Badge) -> Option<Self> {
        if badge.waiting > 0 {
            Some(Self::NeedsYou)
        } else if badge.unseen() > 0 {
            Some(Self::Unread)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Dot;
    use crate::store::Badge;

    #[test]
    fn a_chat_is_amber_over_white_and_has_no_dot_once_read() {
        assert_eq!(Dot::of_chat(Badge { unread: 3, waiting: 1 }), Some(Dot::NeedsYou));
        assert_eq!(Dot::of_chat(Badge { unread: 2, waiting: 0 }), Some(Dot::Unread));
        assert_eq!(Dot::of_chat(Badge::default()), None);
        assert!(Dot::NeedsYou < Dot::Failed && Dot::Failed < Dot::Unread, "the first one wins");
        assert!(!Dot::NeedsYou.clears_on_open() && Dot::Failed.clears_on_open() && Dot::Unread.clears_on_open());
    }
}
