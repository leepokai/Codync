//! A bot's fallback chain: when its agent can't answer (out of usage, rate limited, signed out, won't start), the
//! next agent in its list carries on in the same chat, and the bot goes back once its own agent rests enough.
//! Step 0 is the bot's own agent; step `n` is `fallbacks[n - 1]`. What tells the steps apart is their login (`login`)
//! and model (`step_key`): one login comes again with another model. Which failures move on is `reason`; how long a
//! login, or one model on it, rests is `rest`, shared by every bot on the computer; what the next agent is told is
//! `carry`. The actor's side is `agent::bot::fallback`. Design: `docs/features/agent-fallback.md`.

pub mod carry;
pub mod chain;
pub mod failed;
pub mod jobs;
pub mod login;
pub mod network;
pub mod reason;
pub mod resend;
pub mod rest;

pub use reason::Reason;

use crate::LockExt;
use crate::agent::login_profiles::Login;
use crate::hub::Hub;
use crate::store::{BotConfig, Fallback, Store};
use anyhow::{Result, bail};
use codync_agent::models_chain::Family;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashSet;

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
/// step on that agent runs, with the threads' own mode, Fast mode and compaction where set (`thread_mode`,
/// `thread_fast_mode`, `thread_compaction`), everything else the bot's; otherwise the bot as it is. The picked mode
/// carries as it is (an agent without it runs its stand-in, `Modes::stand_in`), and the chat's Fast mode (a model
/// option) stays with it on the chat's agent only.
pub fn threads(cfg: &BotConfig) -> BotConfig {
    let Some(agent) = &cfg.thread_agent else { return cfg.clone() };
    let other = agent.backend != cfg.backend;
    BotConfig {
        fast_mode: cfg.thread_fast_mode.unwrap_or(cfg.fast_mode && !other),
        mode: cfg.thread_mode.clone().or_else(|| cfg.mode.clone()),
        compaction: cfg.thread_compaction.unwrap_or(cfg.compaction),
        fallbacks: cfg.thread_fallbacks.clone(),
        ..on(cfg, agent)
    }
}

/// The rest of the agent heading `cfg`'s chain at `now`: its login's, else its own model's on it. None: it can answer
/// again, so a conversation on a fallback goes back to it on its next turn (`headBack` on the wire).
pub fn head_rest(store: &Store, cfg: &BotConfig, now: i64) -> Option<rest::Rest> {
    let (login, model) = (login(cfg, 0), rest::model_key(&cfg.backend, cfg.model.as_deref()));
    rest::get(store, &login, now).or_else(|| rest::model_resting(store, &login, &model, now))
}

/// The model step `step` runs at `now`: its own, unless its own limit is used up on its login (`rest::model_resting`)
/// while no other step of the chain is on that login, then the first of the agent's next models that isn't
/// (`Family::next`, Claude Code's). With another step on that login the user's chain says what comes next.
pub fn model_for(store: &Store, cfg: &BotConfig, step: usize, now: i64) -> Option<String> {
    let (login, backend, own) = (login(cfg, step), backend(cfg, step), model(cfg, step));
    let resting = |m: Option<&str>| rest::model_resting(store, &login, &rest::model_key(backend, m), now).is_some();
    if !resting(own) || shares_login(cfg, step) {
        return own.map(str::to_owned);
    }
    let next = Family::of(backend, own).and_then(|f| f.next().iter().find(|n| !resting(Some(n.as_str()))).copied());
    next.map_or_else(|| own.map(str::to_owned), |n| Some(n.as_str().to_owned()))
}

/// Whether another step of `cfg`'s chain runs on step `step`'s login.
pub fn shares_login(cfg: &BotConfig, step: usize) -> bool {
    let on = login(cfg, step);
    (0..steps(cfg)).any(|s| s != step && login(cfg, s) == on)
}

/// Step `step`'s rest at `now`: its login's, else the one of the model it runs (`model_for`) on that login.
pub fn step_rest(store: &Store, cfg: &BotConfig, step: usize, now: i64) -> Option<rest::Rest> {
    let on = login(cfg, step);
    rest::get(store, &on, now).or_else(|| {
        let model = rest::model_key(backend(cfg, step), model_for(store, cfg, step, now).as_deref());
        rest::model_resting(store, &on, &model, now)
    })
}

/// Whether what `key` names rests at `now`: a login, or the model of a `step_key` on it.
pub fn rests(store: &Store, key: &str, now: i64) -> bool {
    let Some((login, model)) = key.split_once('\n') else { return rest::get(store, key, now).is_some() };
    let model = rest::model_key(login::backend_of(login), Some(model));
    rest::model_resting(store, login, &model, now).is_some()
}

/// The steps, in order, that `passed` doesn't pass over: by their login, or their `step_key` on the model they run at
/// `now`.
fn remaining(store: &Store, cfg: &BotConfig, now: i64, passed: impl Fn(&str) -> bool) -> impl Iterator<Item = usize> {
    (0..steps(cfg)).filter(move |&s| {
        let on = login(cfg, s);
        !passed(&on) && !passed(&step_key(&on, model_for(store, cfg, s, now).as_deref()))
    })
}

/// The steps, in order, that `passed` doesn't pass over (`remaining`) and that aren't resting at `now` (`step_rest`).
fn free_steps(store: &Store, cfg: &BotConfig, now: i64, passed: impl Fn(&str) -> bool) -> impl Iterator<Item = usize> {
    remaining(store, cfg, now, passed).filter(move |&s| step_rest(store, cfg, s, now).is_none())
}

/// The first of the steps that are free at `now` (`free_steps`).
pub fn first_step(store: &Store, cfg: &BotConfig, now: i64, passed: impl Fn(&str) -> bool) -> Option<usize> {
    free_steps(store, cfg, now, passed).next()
}

/// Of the steps `passed` doesn't pass over (`remaining`), the one whose rest ends first: where what the user asked for
/// goes when every one rests.
pub fn earliest_step(store: &Store, cfg: &BotConfig, now: i64, passed: impl Fn(&str) -> bool) -> Option<usize> {
    remaining(store, cfg, now, passed).min_by_key(|&s| step_rest(store, cfg, s, now).map_or(i64::MAX, |r| r.until))
}

/// The bot as a new turn of its starts at `now`: on the first step that isn't resting (its own agent when every one
/// is).
pub fn starting(store: &Store, cfg: &BotConfig, now: i64) -> BotConfig {
    effective(cfg, first_step(store, cfg, now, |_| false).unwrap_or(0))
}

/// The step `key` names (a `step_key`, or a login alone): the one on its login and model, else the first on its login
/// (a model `model_for` put it on, or a key kept before steps had models).
pub fn step_of(cfg: &BotConfig, key: &str) -> Option<usize> {
    let on = key.split_once('\n').map_or(key, |(login, _)| login);
    (0..steps(cfg)).find(|&s| self::key(cfg, s) == key).or_else(|| (0..steps(cfg)).find(|&s| login(cfg, s) == on))
}

/// What tells a step apart: its login (`login`) and its model, the agent's default (none, empty or `default`) one
/// model. A login alone, without the line break, is the whole login: what a turn passes over when the login failed.
pub fn step_key(login: &str, model: Option<&str>) -> String {
    format!("{login}\n{}", same_model(model).unwrap_or_default())
}

/// A model as the chain compares it: none, empty and `default` are all the agent's default.
fn same_model(model: Option<&str>) -> Option<&str> {
    model.filter(|m| !m.is_empty() && *m != "default")
}

/// The `step_key` of the bot as it runs (`cfg`, on its agent and model now).
pub fn key_of(cfg: &BotConfig) -> String {
    step_key(&login::of(cfg), cfg.model.as_deref())
}

/// The `step_key` of step `step`.
pub fn key(cfg: &BotConfig, step: usize) -> String {
    step_key(&login(cfg, step), model(cfg, step))
}

/// The `step_key` of fallback `f`.
fn fallback_key(f: &Fallback) -> String {
    step_key(&step_login(f), f.model.as_deref())
}

/// The model of step `step`, as set up.
pub fn model(cfg: &BotConfig, step: usize) -> Option<&str> {
    fallback_at(cfg, step).map_or(cfg.model.as_deref(), |f| f.model.as_deref())
}

/// Drops fallbacks that repeat an earlier step, the bot's own included: the same login on the same model (as when the
/// user makes a fallback the bot's own agent). The same agent on another of its login profiles is another login, and
/// one login on another model another step.
pub fn tidy(cfg: &mut BotConfig) {
    let mut seen = HashSet::from([key(cfg, 0)]);
    cfg.fallbacks.retain(|f| seen.insert(fallback_key(f)));
    // Thread settings: the threads' chain starts at their own agent, and there is none without it.
    let Some(threads) = cfg.thread_agent.as_ref().map(fallback_key) else {
        cfg.thread_fallbacks.clear();
        (cfg.thread_mode, cfg.thread_fast_mode, cfg.thread_compaction) = (None, None, None);
        return;
    };
    let mut seen = HashSet::from([threads]);
    cfg.thread_fallbacks.retain(|f| seen.insert(fallback_key(f)));
}

/// The login step `f` runs on (`login`).
pub fn step_login(f: &Fallback) -> String {
    login::key(&f.backend, f.command.as_deref(), f.login_profile.as_deref())
}

/// The login step `step` runs on (`login`): whose usage a rest is about, and where its session is parked.
pub fn login(cfg: &BotConfig, step: usize) -> String {
    fallback_at(cfg, step).map_or_else(|| login::of(cfg), step_login)
}

/// What the user signs in to for each step of `cfg`'s chain, in order (`login` tells commands apart too).
pub fn sign_ins(store: &Store, cfg: &BotConfig) -> impl Iterator<Item = Login> {
    (0..steps(cfg)).map(move |step| Login::of(store, &effective(cfg, step)))
}

/// For each agent of a list that came in order without what it can't show (a bot's own tools), the saved step it stands for: the n-th step of an agent is the n-th saved one of it.
pub fn saved_steps<'a>(saved: &'a [Fallback], agents: &[&str]) -> Vec<Option<&'a Fallback>> {
    let nth = |i: usize| agents[..i].iter().filter(|a| **a == agents[i]).count();
    (0..agents.len()).map(|i| saved.iter().filter(|f| f.backend == agents[i]).nth(nth(i))).collect()
}

/// The agents of `cfg`'s chain that are resting at `now` (`resting` on the bot's wire shape), and the models resting
/// on their logins (with `model`: Claude Code's model family, or the model's id, see `rest::model_key`).
pub fn resting(store: &Store, cfg: &BotConfig, now: i64) -> Vec<Value> {
    let mut out = Vec::new();
    // Thread settings' threads' chain as well, so its rows say so too.
    for cfg in chains(cfg) {
        for s in 0..steps(&cfg) {
            let on = login(&cfg, s);
            let profile = fallback_at(&cfg, s).map_or(cfg.login_profile.as_ref(), |f| f.login_profile.as_ref());
            let agent = backend(&cfg, s);
            let whole = rest::get(store, &on, now).map(|r| (None, r));
            let models = rest::model_rests(store, &on, now).into_iter().map(|(model, r)| (Some(model), r));
            for (model, r) in whole.into_iter().chain(models) {
                let mut rests = json!({"agent": agent, "loginProfile": profile, "until": r.until, "reason": r.reason});
                if let Some(model) = model {
                    rests["model"] = model.into();
                }
                if !out.contains(&rests) {
                    out.push(rests);
                }
            }
        }
    }
    out
}

/// `cfg`'s chain, with Thread settings on its threads' too, and with an agent picked for dreaming its own (for its
/// logins: a gateway changes only the models it runs).
fn chains(cfg: &BotConfig) -> impl Iterator<Item = Cow<'_, BotConfig>> {
    let dreaming = || jobs::Jobs::dreaming(cfg, &jobs::Gateways::default()).chain().clone();
    std::iter::once(Cow::Borrowed(cfg))
        .chain(cfg.thread_agent.is_some().then(|| Cow::Owned(threads(cfg))))
        .chain(cfg.dream_agent.is_some().then(|| Cow::Owned(dreaming())))
}

/// Whether a login `is` picks out is a step of one of `cfg`'s chains.
fn uses(cfg: &BotConfig, is: impl Fn(&str) -> bool) -> bool {
    logins(cfg).any(|on| is(&on))
}

/// The login of every step of `cfg`'s chains.
fn logins(cfg: &BotConfig) -> impl Iterator<Item = String> {
    chains(cfg).flat_map(|c| (0..steps(&c)).map(|s| login(&c, s)).collect::<Vec<_>>())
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

/// A check of a login's usage landed: a limit it shows was reset early no longer rests the login, which its bots show,
/// and turns that waited for it go out.
pub fn usage_checked(hub: &Hub, check: &rest::Check) {
    for login in check.end_rests(&hub.store, crate::store::now_ms()) {
        tell_bots(hub, &login);
        let resent = resend::limit_reset(hub, &login);
        crate::analytics::limit_reset_early(hub, check.agent, resent);
    }
}

/// Whether the agent heading `cfg`'s chain rests for a usage limit though its login had room when it was last read: a
/// limit reset early that still holds it, unless no window shows that limit.
pub fn rests_with_room(hub: &Hub, cfg: &BotConfig) -> bool {
    let limited = head_rest(&hub.store, cfg, crate::store::now_ms()).is_some_and(|r| r.reason == Reason::UsageLimit);
    let family = Family::of(&cfg.backend, cfg.model.as_deref());
    limited && rest::has_room(&hub.usage.locked(), &cfg.backend, cfg.login_profile.as_deref(), family)
}

/// The agent `on` runs answered, or the user asked for it again: its login's rest is over, and its model's there. Bots
/// that use it show it.
pub fn end_rest(hub: &Hub, on: &BotConfig) {
    let (login, model) = (login::of(on), rest::model_key(&on.backend, on.model.as_deref()));
    let model_rested = rest::clear_model(&hub.store, &login, &model);
    if rest::clear(&hub.store, &login) || model_rested {
        tell_bots(hub, &login);
    }
}

/// Agent `backend` is signed in now on `login_profile`, or on the computer's own login: that login's rests for
/// being signed out are over (one for usage stays), so bots that moved on to a fallback come back on their next
/// message. A waiting turn that login refused as signed out goes out now (also one that stopped there while an agent above
/// it rests for a limit, `go_back_to_top_when_ready`), as does one that waited while the user signed in again
/// (`given_keys`); one that only waits for a limit doesn't (`resend::signed_in`).
pub fn signed_in(hub: &Hub, backend: &str, login_profile: Option<&str>) {
    for login in rest::signed_out(&hub.store, backend, login_profile) {
        rest::clear(&hub.store, &login);
        tell_bots(hub, &login);
    }
    let on_login = |l: &str| login::backend_of(l) == backend && login::login_profile(l) == login_profile;
    resend::signed_in(hub, on_login);
}

/// The user just gave agent `backend` a key or signed in to it on `login_profile`, or on the computer's own login: the
/// models a provider refused there may answer now, and turns waiting for a limit go out once it's found signed in, maybe
/// on another account. A look at its sign-in (`signed_in`) alone says nothing of either.
pub fn given_keys(hub: &Hub, backend: &str, login_profile: Option<&str>) {
    let on_login = |l: &str| login::backend_of(l) == backend && login::login_profile(l) == login_profile;
    for login in rest::clear_refused(&hub.store, on_login) {
        tell_bots(hub, &login);
    }
    resend::given_keys(hub, on_login);
}

/// Saved fallbacks, as many as the user likes, are each a known agent or a custom command, and no step twice (the
/// bot's own included): an agent appears again on another of its login profiles, or on the same one with another model.
pub fn check(cfg: &BotConfig) -> Result<()> {
    let mut seen = HashSet::from([key(cfg, 0)]);
    for f in &cfg.fallbacks {
        let custom = f.command.as_deref().is_some_and(|c| !c.trim().is_empty());
        if !custom && !codync_agent::backends::is_known(&f.backend) {
            bail!("unknown fallback agent {}", f.backend);
        }
        if !seen.insert(fallback_key(f)) {
            bail!(
                "{} is already in this bot's agents on that model: an agent appears again on another login profile or \
                 with another model",
                name(&f.backend)
            );
        }
    }
    Ok(())
}

/// What the chat calls agent `backend` on `login_profile` (the computer's own login: none): its name, with the login
/// profile ("Claude Code (Work)").
// interface-text-ok: the names of an agent and a login
pub(crate) fn named(store: &Store, backend: &str, login_profile: Option<&str>) -> String {
    let agent = name(backend);
    match crate::agent::login_profiles::name_of(store, backend, login_profile) {
        Some(profile) => format!("{agent} ({profile})"),
        None => agent,
    }
}

/// Whether `chain` has another step on the login that `on`, the bot as it runs a step of it, is on.
fn on_shared_login(chain: &BotConfig, on: &BotConfig) -> bool {
    step_of(chain, &key_of(on)).is_some_and(|s| shares_login(chain, s))
}

/// What the chat calls the agent `cfg` runs, a step of `chain`: its name, with the login profile it runs on ("Claude
/// Code (Work)"), and its model when the chain has another step on that login ("Claude Code · Opus"): what tells two
/// steps on one agent apart.
pub(crate) fn called(store: &Store, chain: &BotConfig, cfg: &BotConfig) -> String {
    let name = named(store, &cfg.backend, cfg.login_profile.as_deref());
    match cfg.model.as_deref().filter(|_| on_shared_login(chain, cfg)) {
        Some(model) => format!("{name} · {}", Family::of(&cfg.backend, Some(model)).map_or(model, |f| f.name())),
        None => name,
    }
}

/// What the user calls agent `backend`.
pub fn name(backend: &str) -> String {
    if backend == "custom" {
        // interface-text-ok: what an agent of the user's own is called, among the agents' names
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
    fn a_step_rests_with_its_model_and_a_login_by_itself() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        rest::record_model(&store, "claude", "opus", Reason::UsageLimit, 0, Some(10));
        assert!(rests(&store, &step_key("claude", Some("opus")), 5) && rests(&store, &step_key("claude", None), 5));
        assert!(!rests(&store, &step_key("claude", Some("sonnet")), 5) && !rests(&store, "claude", 5));
        rest::record(&store, "codex", Reason::SignedOut, 0, None);
        assert!(rests(&store, "codex", 5));
        assert!(!rests(&store, &step_key("claude", Some("opus")), 10), "its limit reset");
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
        assert_eq!(cfg.fallbacks.len(), 3, "the bot's own login profile on another model stays");
        cfg.fallbacks[0].model = Some("opus".into());
        tidy(&mut cfg);
        assert_eq!(cfg.fallbacks.len(), 2, "the bot's own step goes");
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
    fn dreamings_own_agent_counts_as_one_the_bot_uses() {
        let mut cfg = bot(&[]);
        let on = |cfg: &BotConfig| uses(cfg, |l| l == "codex");
        assert!(!on(&cfg));
        cfg.dream_agent = Some(Fallback { backend: "codex".into(), ..Fallback::default() });
        assert!(on(&cfg), "its rest shows under Dreaming's agent and reaches the bot");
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
    fn the_chain_names_each_step_once() {
        crate::agent::init_runtime();
        assert!(check(&bot(&[("codex", None), ("gemini", None)])).is_ok());
        assert!(check(&bot(&[("claude", Some("sonnet"))])).is_ok(), "the bot's own login on another model");
        assert!(check(&bot(&[("claude", Some("opus"))])).is_err(), "the bot's own step again");
        assert!(check(&bot(&[("codex", None), ("codex", Some("o3"))])).is_ok());
        assert!(check(&bot(&[("codex", None), ("codex", Some("default"))])).is_err(), "default is no model");
        assert!(check(&bot(&[("no-such-agent", None)])).is_err());
        let five = [("codex", None), ("gemini", None), ("cursor", None), ("qwen", None), ("codex", Some("o3"))];
        assert!(check(&bot(&five)).is_ok(), "no limit on how many");
    }

    #[test]
    fn making_a_fallback_the_bots_own_step_drops_it_from_the_list() {
        let mut cfg = bot(&[("codex", None), ("gemini", Some("opus")), ("codex", Some("o3")), ("codex", Some(""))]);
        cfg.backend = "gemini".into();
        tidy(&mut cfg);
        let steps: Vec<_> = cfg.fallbacks.iter().map(|f| (f.backend.as_str(), f.model.as_deref())).collect();
        assert_eq!(steps, [("codex", None), ("codex", Some("o3"))], "its own step, and codex's default again, go");
    }

    #[test]
    fn steps_on_one_login_are_told_apart_by_their_model() {
        let cfg = bot(&[("claude", Some("sonnet")), ("codex", None), ("claude", Some("haiku"))]);
        assert_eq!(step_of(&cfg, &key(&cfg, 2)), Some(2));
        assert_eq!(step_of(&cfg, &key(&cfg, 3)), Some(3));
        assert_eq!(step_of(&cfg, &key_of(&effective(&cfg, 3))), Some(3), "the bot as it runs a step");
        assert_eq!(step_of(&cfg, "claude"), Some(0), "a login alone, kept before steps had models: its first step");
        assert_eq!(
            step_of(&cfg, &step_key("claude", Some("fable"))),
            Some(0),
            "a model no step has: the login's first"
        );
        assert!(shares_login(&cfg, 0) && !shares_login(&cfg, 2));
        assert_eq!(step_key("codex", None), step_key("codex", Some("default")));
    }

    #[test]
    fn a_resting_model_passes_over_its_step_and_a_resting_login_every_step_on_it() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("a store");
        let cfg = bot(&[("claude", Some("sonnet")), ("codex", None)]);
        let now = crate::store::now_ms();
        assert_eq!(first_step(&store, &cfg, now, |_| false), Some(0));
        // Opus's own limit: the chain's next step on the login, Sonnet, not Claude Code's own next model.
        rest::record_model(&store, "claude", "opus", Reason::UsageLimit, now, None);
        assert_eq!(model_for(&store, &cfg, 0, now).as_deref(), Some("opus"), "the user's chain says what's next");
        assert_eq!(first_step(&store, &cfg, now, |_| false), Some(1));
        assert_eq!(step_rest(&store, &cfg, 0, now).map(|r| r.reason), Some(Reason::UsageLimit));
        assert!(head_rest(&store, &cfg, now).is_some());
        // A turn that passed over Sonnet's step goes on to Codex.
        let sonnet = step_key("claude", Some("sonnet"));
        assert_eq!(first_step(&store, &cfg, now, |k| k == sonnet), Some(2));
        // The whole login rests: both its steps.
        rest::clear_model(&store, "claude", "opus");
        rest::record(&store, "claude", Reason::OutOfCredits, now, None);
        assert_eq!(first_step(&store, &cfg, now, |_| false), Some(2));
        assert_eq!(first_step(&store, &cfg, now, |k| k == "codex"), None);

        // With one step on the login, Claude Code's own next model takes it on, on the same step.
        let lone = bot(&[("codex", None)]);
        rest::clear(&store, "claude");
        rest::record_model(&store, "claude", "opus", Reason::UsageLimit, now, None);
        assert_eq!(model_for(&store, &lone, 0, now).as_deref(), Some("sonnet"));
        assert_eq!(first_step(&store, &lone, now, |_| false), Some(0));
        assert!(head_rest(&store, &lone, now).is_some(), "its own model still rests");
    }

    #[tokio::test]
    async fn a_look_at_the_sign_in_keeps_a_providers_refusal_and_a_key_ends_it() {
        let hub = crate::chat::calls::context::tests::hub();
        let resting = || rest::model_resting(&hub.store, "opencode", "gateway/glm", 1).map(|r| r.reason);
        rest::record_model(&hub.store, "opencode", "gateway/glm", Reason::ProviderAuth, 0, None);
        signed_in(&hub, "opencode", None);
        assert_eq!(resting(), Some(Reason::ProviderAuth), "its provider's key is as it was");
        given_keys(&hub, "opencode", Some("a1"));
        assert_eq!(resting(), Some(Reason::ProviderAuth), "another login got the key");
        given_keys(&hub, "opencode", None);
        assert_eq!(resting(), None);
    }
}
