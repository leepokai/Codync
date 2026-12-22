//! `turbo_launch`: Antigravity's Turbo, the launch flag its official CLI takes (`codync_agent::turbo`), as a bot's chat
//! and its side questions start with it; never a path or an error's text.

use super::turns::failure_kind;
use super::{Event, capture};
use crate::hub::Hub;
use serde_json::json;

/// What the launch was for.
#[derive(Clone, Copy, Debug)]
pub enum TurboWork {
    /// The bot's own turns, its threads' included.
    Bot,
    /// A `/side` question (`chat::side`).
    Side,
}

/// How it went.
#[derive(Clone, Copy, Debug)]
pub enum TurboLaunch<'a> {
    /// The agent finished its ACP handshake with the flag.
    Started,
    /// It didn't start.
    Failed(&'a anyhow::Error),
    /// The work wants Turbo and may not, or can't, run in it.
    Refused(TurboRefusal),
}

/// Why work that wants Turbo got no prompt in it.
#[derive(Clone, Copy, Debug)]
pub enum TurboRefusal {
    /// A ceiling holds the bot's chat now, and its process has the flag: the work stops, since a flag can't be taken
    /// back.
    CeilingBoundary,
    /// No official CLI carries the flag, so the work runs in the agent's stand-in mode instead.
    CliUnavailable,
}

/// Reports how a Turbo launch for `work` went, or that it was refused before a prompt.
pub fn turbo_launch(hub: &Hub, work: TurboWork, outcome: TurboLaunch<'_>) {
    let work = match work {
        TurboWork::Bot => "bot",
        TurboWork::Side => "side",
    };
    let mut p = json!({"agent": codync_agent::turbo::BACKEND, "work": work});
    match outcome {
        TurboLaunch::Started => p["outcome"] = "started".into(),
        TurboLaunch::Failed(error) => {
            p["outcome"] = "failed".into();
            p["error"] = failure_kind(error).0.into();
        }
        TurboLaunch::Refused(why) => {
            p["outcome"] = "refused".into();
            p["reason"] = match why {
                TurboRefusal::CeilingBoundary => "ceiling_boundary",
                TurboRefusal::CliUnavailable => "cli_unavailable",
            }
            .into();
        }
    }
    capture(hub, Event::TurboLaunch, p.as_object().cloned().unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_says_what_it_was_for_and_how_it_went_never_the_errors_text() {
        let hub = crate::chat::calls::context::tests::hub();
        turbo_launch(&hub, TurboWork::Bot, TurboLaunch::Started);
        turbo_launch(&hub, TurboWork::Side, TurboLaunch::Failed(&anyhow::anyhow!("/Users/secret/agy crashed")));
        turbo_launch(&hub, TurboWork::Bot, TurboLaunch::Refused(TurboRefusal::CliUnavailable));
        turbo_launch(&hub, TurboWork::Side, TurboLaunch::Refused(TurboRefusal::CeilingBoundary));

        let events = hub.analytics.take_events();
        assert!(events.iter().all(|e| e["event"] == "turbo_launch" && e["properties"]["agent"] == "antigravity"));
        let told: Vec<_> = events
            .iter()
            .map(|e| ["work", "outcome", "error", "reason"].map(|key| e["properties"][key].as_str().unwrap_or("-")))
            .collect();
        assert_eq!(
            told,
            [
                ["bot", "started", "-", "-"],
                ["side", "failed", "other", "-"],
                ["bot", "refused", "-", "cli_unavailable"],
                ["side", "refused", "-", "ceiling_boundary"],
            ]
        );
        assert!(!events[1].to_string().contains("/Users/secret"));
    }
}
