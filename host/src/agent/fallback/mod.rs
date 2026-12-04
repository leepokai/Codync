//! A bot's fallback chain: when its agent can't answer (out of usage, rate limited, signed out, won't start), the
//! next agent in its list carries on in the same chat, and the bot goes back once its own agent rests enough.
//! Step 0 is the bot's own agent; step `n` is `fallbacks[n - 1]`. What tells the steps apart is `login`; which
//! failures move on is `reason`; how long a login rests is `rest`, shared by every bot on the computer; what the
//! next agent is told is `carry`. The actor's side is `agent::bot::fallback`. Design: `docs/features/agent-fallback.md`.

pub mod carry;
pub mod chain;
pub mod login;
pub mod network;
pub mod reason;
pub mod resend;
pub mod rest;

pub use reason::Reason;

use crate::hub::Hub;
use crate::store::{BotConfig, Fallback, Store};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashSet;

/// Most fallbacks a bot has.
pub const MAX_FALLBACKS: usize = 3;

/// How many steps the bot's chain has, its own agent included.
pub fn steps(cfg: &BotConfig) -> usize {
    1 + cfg.fallbacks.len()
}

/// Step `step`'s fallback; `None` for the bot's own agent (and a step past the end).
fn fallback_at(cfg: &BotConfig, step: usize) -> Option<&Fallback> {
    step.checked_sub(1).and_then(|i| cfg.fallbacks.get(i))
}

/// The agent of step `step`.
pub fn backend(cfg: &BotConfig, step: usize) -> &str {
    fallback_at(cfg, step).map_or(&cfg.backend, |f| &f.backend)
}

/// The bot as step `step` runs it: that step's agent and model, everything else the bot's.
pub fn effective(cfg: &BotConfig, step: usize) -> BotConfig {
    fallback_at(cfg, step).map_or_else(|| cfg.clone(), |f| on(cfg, f))
}

/// The bot on step `f`: its agent, login and model, everything else the bot's.
pub fn on(cfg: &BotConfig, f: &Fallback) -> BotConfig {
    BotConfig {
        backend: f.backend.clone(),
        command: f.command.clone(),
        login_profile: f.login_profile.clone(),
        model: f.model.clone(),
        model_options: f.model_options.clone(),
        ..cfg.clone()
    }
}

/// The bot as its threads run it: with Thread settings on on its threads' agent (`thread_agent`) and their fallbacks, as a
/// step on that agent runs, everything else the bot's; otherwise the bot as it is. The picked mode carries as it is (an
/// agent without it runs its stand-in, `Modes::stand_in`), and the chat's Fast mode (a model option) stays with it.
pub fn threads(cfg: &BotConfig) -> BotConfig {
    let Some(agent) = &cfg.thread_agent else { return cfg.clone() };
    let other = agent.backend != cfg.backend;
    BotConfig { fast_mode: cfg.fast_mode && !other, fallbacks: cfg.thread_fallbacks.clone(), ..on(cfg, agent) }
}

/// Whether the agent heading `cfg`'s chain can answer again: its login and its model aren't resting, so a
/// conversation on a fallback goes back to it on its next turn (`headBack` on the wire).
pub fn head_back(store: &Store, cfg: &BotConfig) -> bool {
    let (login, now) = (login(cfg, 0), crate::store::now_ms());
    let model = codync_agent::models_chain::Family::of(&cfg.backend, cfg.model.as_deref());
    rest::get(store, &login, now).is_none()
        && model.is_none_or(|m| rest::model_resting(store, &login, m, now).is_none())
}

/// The first step, in order, whose login `passed` doesn't pass over and that isn't resting at `now`.
pub fn first_step(store: &Store, cfg: &BotConfig, now: i64, passed: impl Fn(&str) -> bool) -> Option<usize> {
    (0..steps(cfg)).find(|&s| {
        let login = login(cfg, s);
        !passed(&login) && rest::get(store, &login, now).is_none()
    })
}

/// The bot as a new turn of its starts at `now`: on the first step whose login isn't resting (its own agent when
/// every one is).
pub fn starting(store: &Store, cfg: &BotConfig, now: i64) -> BotConfig {
    effective(cfg, first_step(store, cfg, now, |_| false).unwrap_or(0))
}

/// The step that runs on login `login`, if the chain has it.
pub fn step_of(cfg: &BotConfig, login: &str) -> Option<usize> {
    (0..steps(cfg)).find(|&s| self::login(cfg, s) == login)
}

/// Drops fallbacks that repeat an earlier login (the bot's own included), as when the user makes a fallback the
/// bot's own agent. The same agent on another of its login profiles is another login.
pub fn tidy(cfg: &mut BotConfig) {
    let mut seen = HashSet::from([login::of(cfg)]);
    cfg.fallbacks.retain(|f| seen.insert(step_login(f)));
    // Thread settings: the threads' chain starts at their own agent, and there is none without it.
    let Some(threads) = cfg.thread_agent.as_ref().map(step_login) else {
        cfg.thread_fallbacks.clear();
        return;
    };
    let mut seen = HashSet::from([threads]);
    cfg.thread_fallbacks.retain(|f| seen.insert(step_login(f)));
}

/// The login step `f` runs on (`login`).
pub fn step_login(f: &Fallback) -> String {
    login::key(&f.backend, f.command.as_deref(), f.login_profile.as_deref())
}

/// The login step `step` runs on (`login`): what tells the chain's steps apart, and whose usage a rest is about.
pub fn login(cfg: &BotConfig, step: usize) -> String {
    fallback_at(cfg, step).map_or_else(|| login::of(cfg), step_login)
}

/// For each agent of a list that came in order without what it can't show (a bot's own tools), the saved step it stands for: the n-th step of an agent is the n-th saved one of it.
pub fn saved_steps<'a>(saved: &'a [Fallback], agents: &[&str]) -> Vec<Option<&'a Fallback>> {
    let nth = |i: usize| agents[..i].iter().filter(|a| **a == agents[i]).count();
    (0..agents.len()).map(|i| saved.iter().filter(|f| f.backend == agents[i]).nth(nth(i))).collect()
}

/// The agents of `cfg`'s chain that are resting at `now` (`resting` on the bot's wire shape), and the models resting
/// on their logins (with `model`: the family, see `rest::record_model`).
pub fn resting(store: &Store, cfg: &BotConfig, now: i64) -> Vec<Value> {
    let mut out = Vec::new();
    // Thread settings' threads' chain as well, so its rows say so too.
    for cfg in chains(cfg) {
        for s in 0..steps(&cfg) {
            let on = login(&cfg, s);
            let profile = fallback_at(&cfg, s).map_or(cfg.login_profile.as_ref(), |f| f.login_profile.as_ref());
            let agent = backend(&cfg, s);
            let whole = rest::get(store, &on, now).map(|r| (None, r));
            let models = rest::model_rests(store, &on, now).into_iter().map(|(family, r)| (Some(family), r));
            for (model, r) in whole.into_iter().chain(models) {
                let mut rests = json!({"agent": agent, "loginProfile": profile, "until": r.until, "reason": r.reason});
                if let Some(model) = model {
                    rests["model"] = model.as_str().into();
                }
                if !out.contains(&rests) {
                    out.push(rests);
                }
            }
        }
    }
    out
}

/// `cfg`'s chain, and with Thread settings on its threads' too.
fn chains(cfg: &BotConfig) -> impl Iterator<Item = Cow<'_, BotConfig>> {
    std::iter::once(Cow::Borrowed(cfg)).chain(cfg.thread_agent.is_some().then(|| Cow::Owned(threads(cfg))))
}

/// Whether a login `is` picks out is a step of one of `cfg`'s chains.
fn uses(cfg: &BotConfig, is: impl Fn(&str) -> bool) -> bool {
    chains(cfg).any(|c| (0..steps(&c)).any(|s| is(&login(&c, s))))
}

/// Login `rested` started or stopped resting: every bot that uses it shows it.
pub fn tell_bots(hub: &Hub, rested: &str) {
    let Ok(rows) = hub.store.bots() else { return };
    for row in rows.iter().filter(|r| !r.deleted && !r.config.is_group()) {
        if uses(&row.config, |l| l == rested) {
            hub.emit_bot(&row.config.id);
            // A thread's row, which says how its head rests, is its bot's.
            if let Some(owner) = &row.config.thread_of {
                hub.emit_bot(owner);
            }
        }
    }
}

/// Every minute, the bots whose agents' rests ended meanwhile show it: the apps mark a conversation on a fallback
/// whose head is back (`headBack`), and nothing moves until its next turn.
pub fn watch_rests(hub: &std::sync::Arc<Hub>) {
    let hub = std::sync::Arc::clone(hub);
    tokio::spawn(async move {
        let mut last = crate::store::now_ms();
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            tick.tick().await;
            let now = crate::store::now_ms();
            for login in rest::ended_between(&hub.store, last, now) {
                tell_bots(&hub, &login);
            }
            last = now;
        }
    });
}

/// `login`'s rest is over (it answered, the user asked for it again, it's signed in): bots that use it show it.
pub fn end_rest(hub: &Hub, login: &str) {
    if rest::clear(&hub.store, login) {
        tell_bots(hub, login);
    }
}

/// Agent `backend` is signed in now on `login_profile`, or on the computer's own login: that login's rests for
/// being signed out are over (one for usage stays), so bots that moved on to a fallback come back on their next
/// message. A turn waiting on a chain with that login goes out now, rested for it or not (one that stopped there while
/// an agent above it rests for a limit, `go_back_to_top_when_ready`).
pub fn signed_in(hub: &Hub, backend: &str, login_profile: Option<&str>) {
    for login in rest::signed_out(&hub.store, backend, login_profile) {
        end_rest(hub, &login);
    }
    resend::signed_in(hub, |l| login::backend_of(l) == backend && login::login_profile(l) == login_profile);
}

/// Saved fallbacks are at most `MAX_FALLBACKS`, each a known agent or a custom command, and no login twice
/// (the bot's own included): an agent appears again only on another of its login profiles. Falling back between one
/// agent's models is that agent's own setting.
pub fn check(cfg: &BotConfig) -> Result<()> {
    // A thread's head may be a login its bot's chain doesn't have: every step of that chain is behind it (`chain`).
    let max = MAX_FALLBACKS + usize::from(cfg.thread_of.is_some());
    if cfg.fallbacks.len() > max {
        bail!("a bot has at most {MAX_FALLBACKS} fallbacks");
    }
    let mut seen = HashSet::from([login::of(cfg)]);
    for f in &cfg.fallbacks {
        let custom = f.command.as_deref().is_some_and(|c| !c.trim().is_empty());
        if !custom && !codync_agent::backends::is_known(&f.backend) {
            bail!("unknown fallback agent {}", f.backend);
        }
        if !seen.insert(step_login(f)) {
            bail!("{} is already in this bot's agents: each agent appears once per login profile", name(&f.backend));
        }
    }
    Ok(())
}

/// What the chat calls agent `backend` on `login_profile` (the computer's own login: none): its name, with the login
/// profile ("Claude Code (Work)").
pub(crate) fn named(store: &Store, backend: &str, login_profile: Option<&str>) -> String {
    let agent = name(backend);
    match crate::agent::login_profiles::name_of(store, backend, login_profile) {
        Some(profile) => format!("{agent} ({profile})"),
        None => agent,
    }
}

/// What the user calls agent `backend`.
pub fn name(backend: &str) -> String {
    if backend == "custom" {
        return "Custom command".into();
    }
    if let Some(h) = codync_agent::backends::harness(backend) {
        return h.name.into();
    }
    codync_agent::registry::agent(backend)
        .and_then(|a| a["name"].as_str().map(str::to_owned))
        .unwrap_or_else(|| backend.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bot(fallbacks: &[(&str, Option<&str>)]) -> BotConfig {
        let mut cfg: BotConfig =
            serde_json::from_value(serde_json::json!({"id": "b", "name": "B", "backend": "claude", "model": "opus"}))
                .expect("a bot");
        cfg.fallbacks = fallbacks
            .iter()
            .map(|(backend, model)| Fallback {
                backend: (*backend).into(),
                model: model.map(Into::into),
                ..Fallback::default()
            })
            .collect();
        cfg
    }

    #[test]
    fn an_agent_appears_again_on_another_of_its_login_profiles() {
        let mut cfg = bot(&[("claude", None), ("claude", None), ("codex", None), ("claude", None)]);
        cfg.fallbacks[0].login_profile = Some("a1".into());
        cfg.fallbacks[1].login_profile = Some("a1".into());
        cfg.fallbacks[3].login_profile = Some("a2".into());
        assert!(check(&cfg).is_err(), "the same login profile twice");
        tidy(&mut cfg);
        let steps: Vec<_> = cfg.fallbacks.iter().map(|f| (f.backend.as_str(), f.login_profile.as_deref())).collect();
        assert_eq!(steps, [("claude", Some("a1")), ("codex", None), ("claude", Some("a2"))]);
        check(&cfg).expect("each login once");
        assert_eq!(effective(&cfg, 1).login_profile.as_deref(), Some("a1"), "the step runs on its login profile");
        assert_eq!(effective(&cfg, 2).login_profile, None, "another agent runs on the computer's own login");
        assert_eq!(step_of(&cfg, &login(&cfg, 3)), Some(3));
        assert_eq!(step_of(&cfg, "claude"), Some(0), "the bot's own agent, on the computer's own login");
        // The bot's own agent on a login profile leaves the computer's own login free for a fallback.
        cfg.login_profile = Some("a1".into());
        tidy(&mut cfg);
        assert_eq!(cfg.fallbacks.len(), 2, "the step on the bot's own login profile goes");
    }

    #[test]
    fn with_thread_settings_threads_run_on_their_own_agent_and_fallbacks() {
        let step = |backend: &str, model: &str| Fallback {
            backend: backend.into(),
            model: Some(model.into()),
            ..Fallback::default()
        };
        let base = BotConfig { mode: Some("acceptEdits".into()), fast_mode: true, ..bot(&[("codex", None)]) };
        assert_eq!(threads(&base).backend, "claude", "off: the chat's own agent");
        let thread_settings = BotConfig {
            thread_agent: Some(step("codex", "gpt-5")),
            thread_fallbacks: vec![step("gemini", "pro")],
            ..base.clone()
        };
        let on = threads(&thread_settings);
        assert_eq!(
            (on.backend.as_str(), on.model.as_deref(), on.mode.as_deref(), on.fast_mode),
            ("codex", Some("gpt-5"), Some("acceptEdits"), false),
            "another agent: its own model, the chat's picked mode (its stand-in there), no fast mode"
        );
        assert_eq!(on.fallbacks, [step("gemini", "pro")], "the threads' fallbacks, not the chat's");
        let lighter = BotConfig { thread_agent: Some(step("claude", "haiku")), ..base };
        assert_eq!(threads(&lighter).mode.as_deref(), Some("acceptEdits"), "the same agent keeps the mode");
    }

    #[test]
    fn thread_settings_chain_starts_at_the_threads_agent_and_goes_with_it() {
        let mut cfg = bot(&[]);
        cfg.thread_agent = Some(Fallback { backend: "codex".into(), ..Fallback::default() });
        cfg.thread_fallbacks = bot(&[("claude", None), ("codex", None), ("gemini", None), ("gemini", None)]).fallbacks;
        tidy(&mut cfg);
        let steps: Vec<_> = cfg.thread_fallbacks.iter().map(|f| f.backend.as_str()).collect();
        assert_eq!(
            steps,
            ["claude", "gemini"],
            "the chat's agent may carry the threads on; the threads' own is theirs"
        );
        cfg.thread_agent = None;
        tidy(&mut cfg);
        assert!(cfg.thread_fallbacks.is_empty(), "off: no threads' chain is kept");
    }

    #[test]
    fn a_new_turn_starts_on_the_first_agent_that_isnt_resting() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let cfg = bot(&[("codex", Some("gpt")), ("gemini", None)]);
        let now = crate::store::now_ms();
        assert_eq!(starting(&store, &cfg, now).backend, "claude");
        rest::record(&store, "claude", Reason::UsageLimit, now, None);
        let next = starting(&store, &cfg, now);
        assert_eq!((next.backend.as_str(), next.model.as_deref()), ("codex", Some("gpt")));
        rest::record(&store, "codex", Reason::RateLimited, now, None);
        rest::record(&store, "gemini", Reason::SignedOut, now, None);
        assert_eq!(starting(&store, &cfg, now).backend, "claude", "every one rests: its own");
    }

    #[test]
    fn a_list_sent_by_agent_alone_stands_for_the_saved_steps_in_order() {
        let mut cfg = bot(&[("claude", None), ("codex", None), ("claude", None)]);
        cfg.fallbacks[0].login_profile = Some("a1".into());
        cfg.fallbacks[2].login_profile = Some("a2".into());
        let profiles = |agents: &[&str]| -> Vec<Option<&str>> {
            let saved = saved_steps(&cfg.fallbacks, agents);
            saved.into_iter().map(|f| f.and_then(|f| f.login_profile.as_deref())).collect()
        };
        assert_eq!(profiles(&["claude", "claude", "codex"]), [Some("a1"), Some("a2"), None]);
        assert_eq!(profiles(&["gemini", "claude", "claude", "claude"]), [None, Some("a1"), Some("a2"), None]);
    }

    #[test]
    fn a_step_runs_its_own_agent_and_model_with_the_bots_settings() {
        let cfg = bot(&[("codex", Some("gpt-5.5")), ("gemini", None)]);
        assert_eq!(steps(&cfg), 3);
        assert_eq!(effective(&cfg, 0).model.as_deref(), Some("opus"));
        let codex = effective(&cfg, 1);
        assert_eq!((codex.backend.as_str(), codex.model.as_deref()), ("codex", Some("gpt-5.5")));
        assert_eq!(codex.id, "b");
        assert_eq!(effective(&cfg, 2).model, None);
        assert_eq!(step_of(&cfg, "gemini"), Some(2));
        assert_eq!(backend(&cfg, 9), "claude", "a step past the end is the bot's own");
    }

    #[test]
    fn the_chain_names_each_agent_once() {
        crate::agent::init_runtime();
        assert!(check(&bot(&[("codex", None), ("gemini", None)])).is_ok());
        assert!(check(&bot(&[("claude", Some("sonnet"))])).is_err(), "the bot's own agent again");
        assert!(check(&bot(&[("codex", None), ("codex", Some("o3"))])).is_err());
        assert!(check(&bot(&[("no-such-agent", None)])).is_err());
        assert!(check(&bot(&[("codex", None), ("gemini", None), ("cursor", None), ("qwen", None)])).is_err());
    }

    #[test]
    fn making_a_fallback_the_bots_own_agent_drops_it_from_the_list() {
        let mut cfg = bot(&[("codex", None), ("gemini", None), ("codex", Some("o3"))]);
        cfg.backend = "gemini".into();
        tidy(&mut cfg);
        assert_eq!(cfg.fallbacks.iter().map(|f| f.backend.as_str()).collect::<Vec<_>>(), ["codex"]);
    }
}
