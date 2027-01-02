//! The live cache TTL of the bot's sessions (`codync_mem::cache_ttl`), kept per session in `kv` as
//! `cache.<bot>.<session>` ([cache lifetime](../../../../docs/features/context-and-memory/cache-lifetime.md)).
//!
//! Each source of it is a module of its own that answers with the same `Option<CacheTtl>`, and the most exact one that
//! says something counts (`Source`'s order):
//!
//! 1. [`reported`]: the provider's API or the account says it, and the agent passes it on;
//! 2. [`setting`]: what the agent was started with;
//! 3. [`observed`]: what a turn after a pause surely showed;
//! 4. `codync_mem::prompt_caches`: what was found of the provider's cache, for the agent, its sign-in and its model.
//!
//! Who goes by it reads the answer alone ([`known_cache`], `Actor::prompt_cache`), never where it came from; only the
//! apps' words name that (`crate::agent::idle_compaction`). The idle stop reads its lower bound, the rollover for a cold
//! cache its upper one, the rebase condition and a change that waits for the cache to go (`Actor::takes_changes`) both;
//! the rebase forgets it.

use super::{Actor, Adapter};
use crate::store::{BotConfig, Store};
use codync_agent::events::ModelCall;
use codync_mem::cache_ttl::{CacheTtl, Source};
use codync_mem::compaction::LARGE;
use codync_mem::prompt_caches::{self, PromptCache};
use serde::{Deserialize, Serialize};
use serde_json::Value;

mod observed;
mod reported;
mod setting;

pub(super) use observed::Turn;

/// What is known of the prompt cache behind a bot's chat.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KnownCache {
    pub(crate) ttl: CacheTtl,
    /// What was found of it; none where nothing tells whose it is.
    pub(crate) provider: Option<&'static PromptCache>,
    /// The agent whose session it is, as people know it.
    pub(crate) agent: &'static str,
}

impl KnownCache {
    /// From how much context on compacting the chat while idle is worth it.
    pub(crate) fn pays_from(self) -> u64 {
        self.provider.map_or(LARGE, PromptCache::pays_from)
    }
}

/// One session's TTL, and what tells whether a turn's cold read says it expired.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    /// Counts where the session said it ([`Record::said`]): what it started with is read anew each time, as the facts
    /// and the user's settings may have changed since.
    ttl: CacheTtl,
    /// A fingerprint of what its last turn sent ahead of the conversation (its instructions, model and options, the
    /// settings that pick its tools, its compactions): only a turn that sent the same can say by a cold read that the
    /// pause was too long. None of a turn that told nothing of what it sent (stopped before its first answer, or
    /// failed): when the model was last called isn't known then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prefix: Option<String>,
    /// The model that turn ran on, as its agent lists it: whose cache it is, for a bot on its agent's default model
    /// (one the user picks starts a new session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    /// The agent it ran on: which one a command of the user's starts shows only once it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    /// Whether its turns told what the cache gave or took: what they showed of its TTL counts for nothing without.
    #[serde(default)]
    counted: bool,
}

impl Record {
    fn new() -> Self {
        Self { ttl: CacheTtl::unknown(), prefix: None, model: None, agent: None, counted: false }
    }

    /// What the session's own turns or its account's state said of its TTL, if anything: what it started with doesn't
    /// stand beside that.
    fn said(&self) -> Option<CacheTtl> {
        let counts = match self.ttl.source {
            Source::Usage | Source::Limits => true,
            Source::Observed => self.counted,
            Source::Setting | Source::Default | Source::Unknown => false,
        };
        counts.then_some(self.ttl)
    }
}

/// The agent whose cache it is: the one the adapter is made for, else the one the session was last seen to run on,
/// else the bot's own.
fn agent_of<'a>(cfg: &'a BotConfig, adapter: Adapter, record: Option<&'a Record>) -> &'a str {
    match adapter {
        Adapter::Claude => "claude",
        Adapter::Codex => "codex",
        Adapter::Other => {
            let seen = record.and_then(|r| r.agent.as_deref());
            seen.unwrap_or_else(|| codync_agent::backends::agent_id(&cfg.backend))
        }
    }
}

/// What is known of a session of `agent`'s on `model` before the session says it: what the agent was started with,
/// else what was found for the agent, its sign-in and its model.
fn starting(store: &Store, cfg: &BotConfig, agent: &str, model: Option<&str>) -> KnownCache {
    // The variables its process starts with (saved for the agent, or its login profile's), or the host's own it
    // inherits: on the default login only, a login profile's process starts without those.
    let backend = cfg.backend.as_str();
    let names: Vec<&str> =
        prompt_caches::sign_in_variables(agent).chain(setting::variables(agent).iter().copied()).collect();
    // Read from the saved names first: a value is read only for a name the user saved, and never a key's. Nothing is
    // read for an agent whose model alone says whose cache it is.
    let (profile, saved) = if names.is_empty() {
        (None, Vec::new())
    } else {
        let profile = crate::agent::login_profiles::of_bot(store, backend, cfg);
        (profile, crate::agent::auth::launch_sets(store, backend, profile, &names))
    };
    let sets = |name: &str| saved.contains(&name) || (profile.is_none() && std::env::var_os(name).is_some());
    let value = |name: &str| {
        let own = saved.contains(&name).then(|| crate::agent::auth::launch_value(store, backend, profile, name));
        own.and_then(|v| v.ok().flatten()).or_else(|| profile.is_none().then(|| std::env::var(name).ok()).flatten())
    };
    let provider = prompt_caches::find(agent, prompt_caches::access(agent, sets), model);
    let said = setting::ttl(agent, value).or_else(|| provider.map(PromptCache::ttl));
    let mut ttl = said.unwrap_or_else(CacheTtl::unknown);
    if crate::agent::warming::pings(store, cfg) {
        // Its own requests keep the cache past the provider's time: only its turns tell how long.
        ttl.cold_after = None;
    }
    let agent = codync_agent::backends::harness(agent).map_or("The agent", |h| h.name);
    KnownCache { ttl, provider, agent }
}

/// What is known of the cache of one session, by its chat and its id (none: before the bot has one), of `cfg`'s agent
/// running `adapter`: the best of what the session said of it and what it starts with.
fn known(store: &Store, cfg: &BotConfig, adapter: Adapter, session: Option<(&str, &str)>) -> KnownCache {
    let record = session.and_then(|(chat, sid)| record(store, chat, sid));
    let model = cfg.model.as_deref().or_else(|| record.as_ref()?.model.as_deref());
    let start = starting(store, cfg, agent_of(cfg, adapter, record.as_ref()), model);
    let said = record.as_ref().and_then(Record::said);
    KnownCache { ttl: said.map_or(start.ttl, |ttl| ttl.or_better(start.ttl)), ..start }
}

/// What is known of the cache of the bot's own chat, in session `session` (none: not started, or not on its own
/// agent), as the apps show it.
pub(crate) fn known_cache(store: &Store, cfg: &BotConfig, session: Option<&str>) -> KnownCache {
    known(store, cfg, super::compaction::harness_adapter(&cfg.backend), session.map(|sid| (cfg.id.as_str(), sid)))
}

fn record(store: &Store, chat: &str, session: &str) -> Option<Record> {
    store.kv_get_json(&ttl_key(chat, session))
}

fn ttl_key(bot: &str, session: &str) -> String {
    format!("cache.{bot}.{session}")
}

impl Actor {
    fn ttl_key(&self, session: &str) -> String {
        ttl_key(&self.cfg.id, session)
    }

    /// What the session sends ahead of its conversation, and how often it compacted the conversation since it started
    /// (`compactions`), as a fingerprint (never the text itself).
    fn prefix(&self, session: &str, compactions: u32) -> String {
        use sha2::{Digest, Sha256};
        use std::fmt::Write as _;
        let (store, cfg) = (&self.hub.store, &self.cfg);
        let system = crate::chat::context::load(store, cfg.owner(), session).map(|s| s.system).unwrap_or_default();
        let picked = serde_json::json!([
            cfg.model,
            cfg.model_options,
            cfg.fast_mode,
            cfg.connectors,
            cfg.computer,
            cfg.browser,
            cfg.manage_team,
            crate::chat::context::epoch(store, cfg.owner(), session),
            compactions
        ]);
        let digest = Sha256::digest(format!("{system}\n{picked}"));
        digest.iter().take(12).fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
    }

    fn ttl_record(&self, session: &str) -> Option<Record> {
        record(&self.hub.store, &self.cfg.id, session)
    }

    /// What is known of the cache of session `session` of chat `chat` of this bot's, on the agent it runs.
    fn cache_in(&self, chat: &str, session: &str) -> KnownCache {
        known(&self.hub.store, &self.cfg, self.adapter(), Some((chat, session)))
    }

    /// What is known of the cache of the session the bot is in.
    pub(super) fn prompt_cache(&self) -> KnownCache {
        let session = self.session_id.as_deref().map(|sid| (self.cfg.id.as_str(), sid));
        known(&self.hub.store, &self.cfg, self.adapter(), session)
    }

    /// The TTL of the session the bot is in.
    pub(super) fn cache_ttl(&self) -> CacheTtl {
        self.prompt_cache().ttl
    }

    /// Whether session `session` takes what changed since it opened (a tool given, a setting its agent reads as it
    /// starts) the next time its agent starts: once its cache is certainly gone, and in the bot's own chat once the
    /// change has waited long enough for that ([`CacheTtl::lets_changes_in`]). One with no turn recorded doesn't.
    pub(super) fn takes_changes(&self, session: &str) -> bool {
        let chat = &self.cfg.id;
        if !self.rebases() {
            return self.cold_in(chat, session);
        }
        let last = super::compaction::conversation(&self.hub.store, chat, session).last_turn;
        last > 0 && self.cache_in(chat, session).ttl.lets_changes_in(crate::store::now_ms() - last)
    }

    /// Whether the cache of session `session` of `chat`, a chat of this bot's on the agent it runs, is certainly gone:
    /// past its TTL's upper bound since its last turn. An unknown bound, or a session with no turn recorded, is never
    /// cold.
    pub(super) fn cold_in(&self, chat: &str, session: &str) -> bool {
        let last = super::compaction::conversation(&self.hub.store, chat, session).last_turn;
        last > 0 && self.cache_in(chat, session).ttl.cold(crate::store::now_ms() - last)
    }

    /// The TTL the idle stop times itself by: a bound past an hour (up to a day for Codex) holds no agent process that
    /// long.
    pub(super) fn held_ttl(&self) -> CacheTtl {
        let ttl = self.cache_ttl();
        CacheTtl { warm_for: ttl.warm_for.min(CacheTtl::ONE_HOUR), ..ttl }
    }

    /// The account's state came (`limits`, as the agent reports it): where it says the TTL, the session's says so at
    /// once, before its turn's usage confirms it. A time the agent was started with holds whatever the account's state.
    pub(super) fn note_account(&self, limits: &Value) {
        let (Some(sid), Some(ttl)) = (self.session_id.clone(), reported::by_account(limits)) else { return };
        if known(&self.hub.store, &self.cfg, self.adapter(), None).ttl.source != Source::Setting {
            self.note_ttl(&sid, ttl);
        }
    }

    /// The agent told of a model call of its session `sid`: how long the call's cache lasts, where it said so, is the
    /// session's from now on. What a turn's first call read of it counts as the turn ends (`learn_ttl`).
    pub(super) fn note_call(&mut self, sid: &str, call: ModelCall) {
        if self.session_id.as_deref() != Some(sid) {
            return;
        }
        if let Some(ttl) = reported::by_call(call) {
            self.note_ttl(sid, ttl);
        }
        // Of a turn this host took over (`prompt_sent`), it doesn't know which call was the first.
        if self.prompt_sent.is_some() {
            self.first_call.get_or_insert(call);
        }
    }

    /// The session's TTL is `ttl`, whatever an earlier turn's was, said before the turn's end tells the rest of it.
    fn note_ttl(&self, session: &str, ttl: CacheTtl) {
        let was = self.ttl_record(session).unwrap_or_else(Record::new);
        if was.ttl != ttl {
            self.save_ttl(session, Record { ttl, ..was });
        }
    }

    /// After a turn of `session`: the TTL its usage reports, else what its cache reads show. Returns the TTL it keeps.
    pub(super) fn learn_ttl(&self, session: &str, turn: &Turn) -> CacheTtl {
        let was = self.ttl_record(session);
        let before = self.cache_in(&self.cfg.id, session).ttl;
        let counts = observed::Counts::of(turn);
        let counted = was.as_ref().is_some_and(|r| r.counted) || counts.is_some_and(observed::Counts::cached);
        let prefix = counts.map(|_| self.prefix(session, turn.compactions));
        let said = reported::by_usage(turn.usage).or_else(|| {
            let same_prefix = was.is_some_and(|r| r.prefix == prefix);
            before.observed(turn.pause_ms?, counts?.show(turn, same_prefix, counted)?)
        });
        let ttl = said.unwrap_or(before);
        let model = self.session_model().map(str::to_owned);
        self.save_ttl(session, Record { ttl, prefix, model, agent: None, counted });
        ttl
    }

    /// Forgets what session `session`'s turns said of its TTL: after the rebase its prefix is new, so its cache is
    /// learned anew.
    pub(super) fn forget_ttl(&self, session: &str) {
        let Some(was) = self.ttl_record(session) else { return };
        if let Err(error) = self.hub.store.kv_delete(&self.ttl_key(session)) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't forget a session's cache TTL");
        } else if was.said().is_some() {
            self.ttl_changed();
        }
    }

    /// Saves `record` of `session`, on the agent it runs.
    fn save_ttl(&self, session: &str, record: Record) {
        let was = self.ttl_record(session);
        let agent = Some(agent_of(&self.cfg, self.adapter(), was.as_ref()).to_owned());
        let changed = was.is_none_or(|was| was.said() != record.said() || was.model != record.model);
        if let Err(error) = self.hub.store.kv_set_json(&self.ttl_key(session), &Record { agent, ..record }) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the cache's TTL");
        } else if changed {
            self.ttl_changed();
        }
    }

    /// What is known of the chat's cache changed, and with it the time and size the apps recommend for *Compact while
    /// idle* (`idle_compaction::advice`): a thread shows none.
    fn ttl_changed(&self) {
        if self.rebases() {
            self.hub.emit_bot(&self.cfg.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open(&std::env::temp_dir().join(format!("codync-cache-ttl-{}.db", uuid::Uuid::new_v4()))).expect("store")
    }

    fn bot(backend: &str, model: Option<&str>) -> BotConfig {
        serde_json::from_value(serde_json::json!({"id": "b", "name": "B", "backend": backend, "model": model}))
            .expect("a bot")
    }

    /// Session `s1` last ran on `agent`, which counts its cache, and its record says `ttl`.
    fn save(store: &Store, ttl: CacheTtl, agent: Option<&str>) {
        save_record(store, &Record { ttl, agent: agent.map(str::to_owned), counted: true, ..Record::new() });
    }

    fn save_record(store: &Store, record: &Record) {
        store.kv_set_json(&ttl_key("b", "s1"), record).expect("kv");
    }

    #[test]
    fn an_agent_of_many_makers_gets_the_cache_its_model_names() {
        crate::agent::init_runtime();
        let store = store();
        let known = |backend: &str, model: &str| known_cache(&store, &bot(backend, Some(model)), None);
        let five = CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Default);
        assert_eq!(known("opencode", "anthropic/claude-opus-5-6").ttl, five);
        assert_eq!(known("kilo", "openrouter/anthropic/claude-sonnet-5.6").ttl, five);
        let gpt = known("opencode", "openai/gpt-6.3-astra");
        assert_eq!((gpt.ttl.warm_for, gpt.ttl.cold_after), (30 * 60_000, Some(CacheTtl::ONE_DAY)));
        let pinging = known("hermes", "openai:gpt-6.3-astra").ttl;
        assert_eq!((pinging.warm_for, pinging.cold_after), (30 * 60_000, None), "its pings keep it past the day");
        // Nothing says it: a model of a provider the user added, and an open one anybody may serve.
        for model in ["mine/claude-opus-5-6", "openrouter/z-ai/glm-5.4", "claude-agent/claude-opus-5-6"] {
            let unknown = known("opencode", model);
            assert_eq!(unknown.ttl, CacheTtl::unknown(), "{model}");
            assert!(unknown.provider.is_none(), "{model}");
        }
        assert_eq!(known_cache(&store, &bot("opencode", None), None).ttl, CacheTtl::unknown(), "no model known yet");
    }

    #[test]
    fn a_sign_in_whose_time_nobody_states_is_learned_from_its_turns() {
        crate::agent::init_runtime();
        let store = store();
        let ttl = |model: &str| known_cache(&store, &bot("kimi", Some(model)), None).ttl;
        assert_eq!(ttl("kimi-code/k3"), CacheTtl::unknown(), "Kimi's own sign-in");
        assert_eq!(ttl("moonshot/kimi-k3"), CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Default), "with a key");
    }

    #[test]
    fn every_agent_in_the_scan_is_one_codync_has() {
        for id in prompt_caches::agents() {
            assert!(codync_agent::backends::harness(id).is_some_and(|h| h.id == id), "{id}");
        }
    }

    #[test]
    fn what_a_session_said_goes_before_the_scanned_facts_and_those_before_nothing() {
        crate::agent::init_runtime();
        let (store, codex) = (store(), bot("codex", None));
        let ttl = |cfg: &BotConfig| known_cache(&store, cfg, Some("s1")).ttl;
        let found = CacheTtl::between(30 * 60_000, Some(CacheTtl::ONE_DAY), Source::Default);
        assert_eq!(ttl(&codex), found, "no turn yet");
        // A record that learned nothing keeps what the session started with then: the facts may be newer.
        save(&store, CacheTtl::between(1, Some(2), Source::Default), Some("codex"));
        assert_eq!(ttl(&codex), found);
        let seen = CacheTtl::between(2 * CacheTtl::ONE_HOUR, Some(CacheTtl::ONE_DAY), Source::Observed);
        save_record(&store, &Record { ttl: seen, ..Record::new() });
        assert_eq!(ttl(&codex), found, "shown by turns that told nothing of the cache");
        save(&store, seen, None);
        assert_eq!(ttl(&codex), seen);
        assert_eq!(ttl(&bot("custom", None)), seen, "learned with no facts to start from");
    }

    #[test]
    fn what_claude_code_reports_goes_before_its_setting_and_that_before_what_turns_showed() {
        crate::agent::init_runtime();
        let (hub, claude) = (crate::chat::calls::context::tests::hub(), bot("claude", None));
        let store = &hub.store;
        let ttl = || known_cache(store, &claude, Some("s1")).ttl;
        let hours = |n: i64, source| CacheTtl::between(n * CacheTtl::ONE_HOUR, None, source);
        save(store, hours(3, Source::Observed), None);
        assert_eq!(ttl(), hours(3, Source::Observed));
        let set = [("FORCE_PROMPT_CACHING_5M".to_owned(), Some("1".to_owned()))];
        crate::agent::auth::save_env(store, "agent-env:claude", &set).expect("saved for the agent");
        let forced = CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Setting);
        assert_eq!(ttl(), forced);
        for reported in [Source::Limits, Source::Usage] {
            save(store, hours(1, reported), None);
            assert_eq!(ttl(), hours(1, reported));
        }
        assert_eq!(known_cache(store, &claude, None).ttl, forced, "before the chat has a session");
    }

    #[test]
    fn a_command_of_the_users_goes_by_the_agent_it_turned_out_to_run() {
        crate::agent::init_runtime();
        let (store, own) = (store(), bot("custom", None));
        let known = || known_cache(&store, &own, Some("s1"));
        assert_eq!((known().ttl, known().provider.is_none()), (CacheTtl::unknown(), true), "not run yet");
        save(&store, CacheTtl::unknown(), Some("codex"));
        assert_eq!(known().ttl, known_cache(&store, &bot("codex", None), None).ttl);
        assert_eq!((known().agent, known().provider.map(|p| p.provider.as_str())), ("Codex", Some("OpenAI")));
    }
}
