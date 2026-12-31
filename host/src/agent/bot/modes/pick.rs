//! Which mode a session works in for its bot: the one choice the bot's own turns (`Actor::sync_mode`) and its side
//! questions (`chat::oneshot`) both make, so a side question is never freer than the bot's chat.

use super::turbo_allowed_under;
use crate::chat::team::ceiling_of;
use crate::store::BotConfig;
use codync_agent::modes::{Mode, Modes, Switch, switch};
use codync_network::Access;

/// Where a session works, as [`pick`] says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pick<'a> {
    /// Its process carries Turbo's launch flag and may: there is no ACP mode to switch to.
    Turbo,
    /// Its process carries Turbo's flag, but the bot's setup or a ceiling no longer allows it: a permission boundary, so
    /// it must take no prompt.
    TurboRefused,
    /// A ceiling holds it: in this mode, no freer than the ceiling or the bot's own.
    Under(&'a Mode),
    /// A ceiling holds it and the agent has no mode careful enough: it doesn't work.
    NoneCareful,
    /// No ceiling: the bot's own mode, as [`switch`] says. `turbo_unflagged`: the bot wants Turbo and its process lacks
    /// the flag (no official CLI carries it), so that is the agent's stand-in for it, never freer.
    Own { switch: Switch<'a>, turbo_unflagged: bool },
}

/// The mode a session listing `modes` (none: the agent lists none) works in for `cfg`'s bot under ceiling `access`, in a
/// process started with Turbo's launch flag (`flagged`, `Conn::turbo`) or not. Turbo is never an ACP mode, and a plan
/// thread never inherits it from its bot; under a ceiling it names none of the agent's modes, so the session works in the
/// one it opened in, or where that is freer than the ceiling in the freest that isn't.
pub(crate) fn pick<'a>(cfg: &BotConfig, access: Access, flagged: bool, modes: Option<&'a Modes>) -> Pick<'a> {
    let wanted = cfg.mode.as_deref();
    let turbo = codync_agent::turbo::is_mode(&cfg.backend, wanted);
    let wants_flag = turbo && !cfg.plan;
    if wants_flag && flagged {
        return if turbo_allowed_under(cfg, access) { Pick::Turbo } else { Pick::TurboRefused };
    }
    let Some(ceiling) = ceiling_of(access) else {
        return Pick::Own { switch: switch(modes, wanted), turbo_unflagged: wants_flag };
    };
    modes.and_then(|m| m.under(wanted.filter(|_| !turbo), ceiling)).map_or(Pick::NoneCareful, Pick::Under)
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_agent::modes::{APPROVE, AUTO, BYPASS};
    use serde_json::{Value, json};

    /// A bot on `backend` in `mode`.
    fn bot(backend: &str, mode: Option<&str>) -> BotConfig {
        serde_json::from_value(json!({"id": "a", "name": "A", "backend": backend, "cwd": "/nowhere", "mode": mode}))
            .expect("a bot")
    }

    /// The modes a session of `backend` opened in `opening` lists.
    fn listed(backend: &str, ids: &[&str], opening: &str) -> Modes {
        let list: Vec<Value> = ids.iter().map(|id| json!({"id": id, "name": id})).collect();
        let session = json!({"modes": {"currentModeId": opening, "availableModes": list}});
        Modes::from_session(&session, backend).expect("modes")
    }

    /// An Antigravity bot in Turbo, and what `agy` lists as it opens a session in `opening`.
    fn turbo(opening: &str) -> (BotConfig, Modes) {
        (bot("antigravity", Some(BYPASS)), listed("antigravity", &["default", "auto", "plan"], opening))
    }

    /// The id of the mode a session switches to or stays held in; `None` for no switch.
    fn mode_id<'a>(picked: &Pick<'a>) -> Option<&'a str> {
        match picked {
            Pick::Under(mode) | Pick::Own { switch: Switch::To(mode) | Switch::StandIn(mode), .. } => Some(&mode.id),
            _ => None,
        }
    }

    #[test]
    fn a_process_with_turbos_flag_runs_as_turbo_only_while_it_may() {
        let (cfg, modes) = turbo("default");
        assert_eq!(pick(&cfg, Access::Allow, true, Some(&modes)), Pick::Turbo);
        assert_eq!(pick(&cfg, Access::Allow, true, None), Pick::Turbo, "whatever the session lists");
        // The flag can't be taken back, so under a ceiling it takes no prompt, even where the agent has a mode careful
        // enough; nor once the bot runs a command of the user's own.
        for access in [Access::Auto, Access::Ask] {
            assert_eq!(pick(&cfg, access, true, Some(&modes)), Pick::TurboRefused, "{access:?}");
        }
        let own = BotConfig { command: Some("agy acp".into()), ..cfg };
        assert_eq!(pick(&own, Access::Allow, true, Some(&modes)), Pick::TurboRefused);
    }

    #[test]
    fn turbo_without_the_flag_works_in_the_agents_stand_in_and_says_so() {
        let (cfg, modes) = turbo("default");
        let picked = pick(&cfg, Access::Allow, false, Some(&modes));
        assert!(matches!(picked, Pick::Own { switch: Switch::StandIn(_), turbo_unflagged: true }), "{picked:?}");
        assert_eq!(mode_id(&picked), Some("auto"), "the freest it has");
        let none = pick(&cfg, Access::Allow, false, None);
        assert_eq!(none, Pick::Own { switch: Switch::Stay, turbo_unflagged: true }, "an agent that lists no modes");
    }

    #[test]
    fn a_plan_thread_never_inherits_turbos_flag() {
        let (cfg, modes) = turbo("default");
        let plan = BotConfig { plan: true, ..cfg };
        let picked = pick(&plan, Access::Allow, true, Some(&modes));
        assert!(matches!(picked, Pick::Own { turbo_unflagged: false, .. }), "no launch was refused: {picked:?}");
        assert_eq!(mode_id(&picked), Some("auto"));
    }

    /// The ceiling picks the mode, never Turbo's stand-in: the one the session opened in, unless that is freer.
    #[test]
    fn a_ceiling_holds_turbo_to_a_mode_as_careful() {
        for (opening, access, expected) in [
            ("default", Access::Ask, "default"),
            ("default", Access::Auto, "default"),
            ("auto", Access::Ask, "default"),
            ("auto", Access::Auto, "auto"),
        ] {
            let (cfg, modes) = turbo(opening);
            let picked = pick(&cfg, access, false, Some(&modes));
            assert!(matches!(picked, Pick::Under(_)), "opened in {opening}, under {access:?}: {picked:?}");
            assert_eq!(mode_id(&picked), Some(expected), "opened in {opening}, under {access:?}");
        }
    }

    #[test]
    fn a_ceiling_never_frees_a_bot_and_refuses_an_agent_that_cant_be_held() {
        let claude = listed("claude", &["default", "auto", "plan", BYPASS], BYPASS);
        for (mode, access, expected) in [
            (BYPASS, Access::Ask, "default"),
            (BYPASS, Access::Auto, "auto"),
            ("plan", Access::Auto, "plan"),
            ("default", Access::Auto, "default"),
        ] {
            let cfg = bot("claude", Some(mode));
            let picked = pick(&cfg, access, false, Some(&claude));
            assert_eq!(mode_id(&picked), Some(expected), "{mode} under {access:?}: {picked:?}");
        }
        let free = bot("claude", Some(BYPASS));
        // No Auto mode: its asking one, never the one it is in.
        let no_auto = listed("claude", &["default", BYPASS], BYPASS);
        assert_eq!(mode_id(&pick(&free, Access::Auto, false, Some(&no_auto))), Some("default"));
        // Nothing careful enough, or no telling how freely it works.
        let only_free = listed("claude", &[BYPASS], BYPASS);
        for access in [Access::Ask, Access::Auto] {
            assert_eq!(pick(&free, access, false, Some(&only_free)), Pick::NoneCareful, "{access:?}");
            assert_eq!(pick(&free, access, false, None), Pick::NoneCareful, "{access:?}, no modes");
        }
    }

    #[test]
    fn without_a_ceiling_a_session_works_in_the_bots_own_mode() {
        let modes = listed("claude", &["default", "auto", BYPASS], "default");
        let own = |mode| pick(&bot("claude", mode), Access::Allow, false, Some(&modes));
        let picked = own(Some(BYPASS));
        assert!(
            matches!(picked, Pick::Own { switch: Switch::To(mode), turbo_unflagged: false } if mode.id == BYPASS),
            "Claude's bypass is a mode of its own, not Turbo: {picked:?}"
        );
        assert_eq!(mode_id(&own(Some(AUTO))), Some("auto"));
        for stays in [None, Some("default"), Some(APPROVE)] {
            assert_eq!(own(stays), Pick::Own { switch: Switch::Stay, turbo_unflagged: false }, "{stays:?}");
        }
        let lacked = own(Some("some-other-agents-mode"));
        assert_eq!(lacked, Pick::Own { switch: Switch::Missing, turbo_unflagged: false });
    }
}
