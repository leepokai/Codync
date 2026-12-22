//! The live cache TTL of the bot's sessions (`codync_mem::cache_ttl`): what each one starts with (its agent's own
//! setting, else what its provider documents, `codync_mem::prompt_caches`), what its turns and its account's state say,
//! kept per session in `kv` as `cache.<bot>.<session>`
//! ([cold rebase, live TTL](../../../../docs/plans/cold-rebase.md#live-ttl)). The rebase condition and the idle stop
//! read its lower bound, the rollover for a cold cache and a cold rebase its upper one; the rebase forgets it.

use super::{Actor, Adapter};
use crate::store::{BotConfig, Store};
use codync_mem::cache_ttl::{CacheTtl, Source};
use codync_mem::compaction::LARGE;
use codync_mem::prompt_caches::{self, Access, PromptCache};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What is known of the prompt cache behind a bot's chat.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KnownCache {
    pub(crate) ttl: CacheTtl,
    /// What its provider says of it; none where nothing tells whose it is.
    pub(crate) provider: Option<&'static PromptCache>,
}

impl KnownCache {
    /// From how much context on compacting the chat while idle is worth it.
    pub(crate) fn pays_from(self) -> u64 {
        self.provider.map_or(LARGE, PromptCache::pays_from)
    }
}

/// One session's TTL, and a fingerprint of what its last turn sent ahead of the conversation (its instructions, model
/// and options, the settings that pick its tools, its compactions): a turn whose prefix was the same is the only one whose cold read
/// says the cache expired.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    ttl: CacheTtl,
    prefix: String,
    /// The model that turn ran on, as its agent lists it: whose cache it is, for a bot on its agent's default model
    /// (one the user picks starts a new session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
}

/// Claude Code's TTL from its settings, in the order it applies them (code.claude.com/docs/en/prompt-caching#choose-the-ttl-yourself):
/// `FORCE_PROMPT_CACHING_5M`, then `CLAUDE_CODE_PROMPT_CACHE_TTL`, then `ENABLE_PROMPT_CACHING_1H`. `value` reads one
/// variable of its process. The `promptCacheTtl` of a settings file is read from its usage instead, a turn later.
fn claude_setting(value: impl Fn(&str) -> Option<String>) -> Option<CacheTtl> {
    let set = |name: &str| value(name).is_some_and(|v| !v.is_empty() && v != "0");
    if set("FORCE_PROMPT_CACHING_5M") {
        return Some(CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Setting));
    }
    match value("CLAUDE_CODE_PROMPT_CACHE_TTL").as_deref() {
        Some("5m") => return Some(CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Setting)),
        Some("1h") => return Some(CacheTtl::exact(CacheTtl::ONE_HOUR, Source::Setting)),
        _ => {}
    }
    set("ENABLE_PROMPT_CACHING_1H").then(|| CacheTtl::exact(CacheTtl::ONE_HOUR, Source::Setting))
}

/// What a turn's `usage` says of the TTL the session had (`before`), `pause_ms` after its last call (none on the
/// session's first turn): what it wrote by TTL where the usage says (Claude), else what its cache reads show after
/// that pause, where it reports them at all (no figure is no cold read, no pause no reading).
fn learned(before: CacheTtl, usage: &Value, pause_ms: Option<i64>, same_prefix: bool) -> CacheTtl {
    let writes = &usage["_meta"]["cacheWrites"];
    if let Some(written) = CacheTtl::written(writes["5m"].as_u64().unwrap_or(0), writes["1h"].as_u64().unwrap_or(0)) {
        return written;
    }
    let (Some(read), Some(pause_ms)) = (usage["cachedReadTokens"].as_u64(), pause_ms) else { return before };
    let input = read + usage["cachedWriteTokens"].as_u64().unwrap_or(0) + usage["inputTokens"].as_u64().unwrap_or(0);
    before.learn(pause_ms, read, input, same_prefix)
}

/// `ttl` as the idle stop and idle compaction time themselves by ([`Actor::held_ttl`]).
pub(super) fn held(ttl: CacheTtl) -> CacheTtl {
    CacheTtl { warm_for: ttl.warm_for.min(CacheTtl::ONE_HOUR), ..ttl }
}

/// Claude Code's own settings of its cache's TTL ([`claude_setting`]).
const CLAUDE_SETTINGS: [&str; 3] =
    ["FORCE_PROMPT_CACHING_5M", "CLAUDE_CODE_PROMPT_CACHE_TTL", "ENABLE_PROMPT_CACHING_1H"];

/// How an agent whose cache depends on its sign-in signs in, by the variables its process starts with, in the order
/// it takes them; with none of them, on its provider's own plan.
const SIGN_INS: [(&str, &str, Access); 8] = [
    ("claude", "CLAUDE_CODE_USE_BEDROCK", Access::Bedrock),
    ("claude", "CLAUDE_CODE_USE_VERTEX", Access::Vertex),
    ("claude", "CLAUDE_CODE_USE_FOUNDRY", Access::Foundry),
    ("claude", "ANTHROPIC_API_KEY", Access::Api),
    ("codex", "CODEX_API_KEY", Access::Api),
    ("codex", "OPENAI_API_KEY", Access::Api),
    ("gemini", "GOOGLE_GENAI_USE_VERTEXAI", Access::Vertex),
    ("gemini", "GEMINI_API_KEY", Access::Api),
];

/// How `agent` signs in, by which variables `sets` says it starts with (their names alone); none for an agent whose
/// sign-in says nothing of its cache.
fn access(agent: &str, sets: impl Fn(&str) -> bool) -> Option<Access> {
    let mut known = SIGN_INS.iter().filter(|(of, ..)| *of == agent).peekable();
    known.peek()?;
    Some(known.find(|(_, name, _)| sets(name)).map_or(Access::Subscription, |(.., access)| *access))
}

/// What is known of a session on `model` before its turns say: Claude Code's own setting, else what the provider
/// documents for the agent (`adapter`'s, or `cfg`'s own), its sign-in and its model.
fn starting(store: &Store, cfg: &BotConfig, adapter: Adapter, model: Option<&str>) -> KnownCache {
    let agent = match adapter {
        Adapter::Claude => "claude",
        Adapter::Codex => "codex",
        Adapter::Other => codync_agent::backends::agent_id(&cfg.backend),
    };
    // The variables its process starts with (saved for the agent, or its login profile's), or the host's own it
    // inherits: on the default login only, a login profile's process starts without those.
    let backend = cfg.backend.as_str();
    let profile = crate::agent::login_profiles::of_bot(store, backend, cfg);
    let names: Vec<&str> = SIGN_INS.iter().map(|(_, name, _)| *name).chain(CLAUDE_SETTINGS).collect();
    // Read from the saved names first: a value is read only for a name the user saved, and never a key's.
    let saved = crate::agent::auth::launch_sets(store, backend, profile, &names);
    let sets = |name: &str| saved.contains(&name) || (profile.is_none() && std::env::var_os(name).is_some());
    let value = |name: &str| {
        let own = saved.contains(&name).then(|| crate::agent::auth::launch_value(store, backend, profile, name));
        own.and_then(|v| v.ok().flatten()).or_else(|| profile.is_none().then(|| std::env::var(name).ok()).flatten())
    };
    let provider = prompt_caches::find(agent, access(agent, sets), model);
    let set = (adapter == Adapter::Claude).then(|| claude_setting(value)).flatten();
    let mut ttl = set.or_else(|| provider.map(PromptCache::ttl)).unwrap_or_else(CacheTtl::unknown);
    if crate::agent::warming::pings(store, cfg) {
        // Its own requests keep the cache past the provider's time: only its turns tell how long.
        ttl.cold_after = None;
    }
    KnownCache { ttl, provider }
}

/// What is known of the cache of one session, by its chat and its id (none: before the bot has one), of `cfg`'s agent
/// running `adapter`: what its turns or the account's state said of it, else what it starts with, else nothing.
fn known(store: &Store, cfg: &BotConfig, adapter: Adapter, session: Option<(&str, &str)>) -> KnownCache {
    let record = session.and_then(|(chat, sid)| record(store, chat, sid));
    let model = cfg.model.as_deref().or_else(|| record.as_ref()?.model.as_deref());
    let start = starting(store, cfg, adapter, model);
    match record {
        // What it starts with is read anew each time, as the facts and the user's settings may have changed since; one
        // recorded stands only where nothing says it now (a command of the user's that runs Claude Code's adapter).
        Some(r) if r.ttl.learned() || start.ttl.source == Source::Unknown => KnownCache { ttl: r.ttl, ..start },
        _ => start,
    }
}

/// What is known of the cache of the bot's own chat, in session `session` (none: not started, or not on its own
/// agent), as the apps show it.
pub(crate) fn known_cache(store: &Store, cfg: &BotConfig, session: Option<&str>) -> KnownCache {
    known(store, cfg, super::compaction::harness_adapter(&cfg.backend), session.map(|sid| (cfg.id.as_str(), sid)))
}

fn record(store: &Store, chat: &str, session: &str) -> Option<Record> {
    store.kv_get(&ttl_key(chat, session)).and_then(|v| serde_json::from_str(&v).ok())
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

    /// Whether session `session`'s cache is certainly gone: past its TTL's upper bound since its last turn. An unknown
    /// bound, or a session with no turn recorded, is never cold.
    pub(super) fn session_cold(&self, session: &str) -> bool {
        self.cold_in(&self.cfg.id, session)
    }

    /// [`Self::session_cold`] of a session of `chat`, another chat of the same bot's on the same agent (a fork's source).
    pub(super) fn cold_in(&self, chat: &str, session: &str) -> bool {
        let last = super::compaction::conversation(&self.hub.store, chat, session).last_turn;
        last > 0 && self.cache_in(chat, session).ttl.cold(crate::store::now_ms() - last)
    }

    /// The TTL the idle stop and idle compaction time themselves by: a bound past an hour (up to a day for Codex) holds no
    /// agent process and puts off no compaction that long.
    pub(super) fn held_ttl(&self) -> CacheTtl {
        held(self.cache_ttl())
    }

    /// The account went onto usage credits (Claude Code's `isUsingOverage`), where the main conversation's TTL is five
    /// minutes: the session's TTL says so at once, before its turn's usage confirms it.
    pub(super) fn note_overage(&self, info: &Value) {
        let Some(sid) = self.session_id.clone() else { return };
        let start = known(&self.hub.store, &self.cfg, self.adapter(), None);
        if info["isUsingOverage"] != true || start.ttl.source == Source::Setting {
            return;
        }
        // On credits now: what any earlier turn wrote no longer holds for the next one.
        let (prefix, model) = self.ttl_record(&sid).map(|r| (r.prefix, r.model)).unwrap_or_default();
        self.save_ttl(&sid, &Record { ttl: CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Limits), prefix, model });
    }

    /// After a turn of `session` that started `pause_ms` after its last one ended (none on its first turn): its
    /// usage's TTL where it says one, else what its cache reads show. `compactions`: the session's count now. Returns
    /// the TTL it keeps.
    pub(super) fn learn_ttl(&self, session: &str, answer: &Value, pause_ms: Option<i64>, compactions: u32) -> CacheTtl {
        let prefix = self.prefix(session, compactions);
        let model = self.session_model().map(str::to_owned);
        let before = self.cache_in(&self.cfg.id, session).ttl;
        let same_prefix = self.ttl_record(session).is_some_and(|r| r.prefix == prefix);
        let ttl = learned(before, &answer["usage"], pause_ms, same_prefix);
        self.save_ttl(session, &Record { ttl, prefix, model });
        ttl
    }

    /// Forgets what session `session`'s turns said of its TTL: after the rebase its prefix is new, so its cache is
    /// learned anew.
    pub(super) fn forget_ttl(&self, session: &str) {
        let Some(was) = self.ttl_record(session) else { return };
        if let Err(error) = self.hub.store.kv_delete(&self.ttl_key(session)) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't forget a session's cache TTL");
        } else if was.ttl.learned() {
            self.ttl_changed();
        }
    }

    fn save_ttl(&self, session: &str, record: &Record) {
        let was = self.ttl_record(session);
        let saved = serde_json::to_string(record)
            .map_err(anyhow::Error::from)
            .and_then(|v| self.hub.store.kv_set(&self.ttl_key(session), &v));
        if let Err(error) = saved {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the cache's TTL");
        } else if was.is_none_or(|was| was.ttl != record.ttl || was.model != record.model) {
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

    fn vars(set: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let set: Vec<(String, String)> = set.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        move |name| set.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
    }

    #[test]
    fn claude_codes_own_setting_in_its_order() {
        assert_eq!(claude_setting(vars(&[])), None);
        let hour = Some(CacheTtl::exact(CacheTtl::ONE_HOUR, Source::Setting));
        let five = Some(CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Setting));
        assert_eq!(claude_setting(vars(&[("CLAUDE_CODE_PROMPT_CACHE_TTL", "1h")])), hour);
        assert_eq!(claude_setting(vars(&[("ENABLE_PROMPT_CACHING_1H", "1")])), hour);
        let both = [("FORCE_PROMPT_CACHING_5M", "1"), ("CLAUDE_CODE_PROMPT_CACHE_TTL", "1h")];
        assert_eq!(claude_setting(vars(&both)), five, "forcing five minutes comes first");
        assert_eq!(claude_setting(vars(&[("CLAUDE_CODE_PROMPT_CACHE_TTL", "2h")])), None, "ignored");
    }

    #[test]
    fn a_turn_without_cache_figures_says_nothing_and_usage_says_it_exactly() {
        let unknown = CacheTtl::unknown();
        let hours = 3 * CacheTtl::ONE_HOUR;
        let silent = serde_json::json!({"inputTokens": 80_000});
        assert_eq!(learned(unknown, &silent, Some(hours), true), unknown, "no figure is no cold read");
        let cold = serde_json::json!({"inputTokens": 2, "cachedReadTokens": 0, "cachedWriteTokens": 80_000});
        assert_eq!(learned(unknown, &cold, Some(hours), true).cold_after, Some(hours));
        assert_eq!(learned(unknown, &cold, Some(hours), false), unknown, "another prefix proves nothing");
        let claude = serde_json::json!({"cachedReadTokens": 0, "_meta": {"cacheWrites": {"5m": 0, "1h": 900}}});
        assert_eq!(learned(unknown, &claude, None, false), CacheTtl::exact(CacheTtl::ONE_HOUR, Source::Usage));
    }

    #[test]
    fn a_sessions_first_turn_learns_only_what_its_usage_says() {
        let codex = CacheTtl::between(30 * 60_000, Some(CacheTtl::ONE_DAY), Source::Default);
        let warm = serde_json::json!({"inputTokens": 1_000, "cachedReadTokens": 79_000, "cachedWriteTokens": 0});
        assert_eq!(learned(codex, &warm, None, false), codex, "no pause before it to learn from");
        let cold = serde_json::json!({"inputTokens": 2, "cachedReadTokens": 0, "cachedWriteTokens": 80_000});
        assert_eq!(learned(codex, &cold, None, true), codex);
        let pause = 2 * CacheTtl::ONE_HOUR;
        assert_eq!(learned(codex, &warm, Some(pause), false).warm_for, pause, "a read after a pause raises it");
    }

    fn store() -> Store {
        Store::open(&std::env::temp_dir().join(format!("codync-cache-ttl-{}.db", uuid::Uuid::new_v4()))).expect("store")
    }

    fn bot(backend: &str, model: Option<&str>) -> BotConfig {
        serde_json::from_value(serde_json::json!({"id": "b", "name": "B", "backend": backend, "model": model}))
            .expect("a bot")
    }

    fn save(store: &Store, ttl: CacheTtl, model: Option<&str>) {
        let record = Record { ttl, prefix: String::new(), model: model.map(str::to_owned) };
        store.kv_set(&ttl_key("b", "s1"), &serde_json::to_string(&record).expect("json")).expect("kv");
    }

    #[test]
    fn a_sign_in_is_read_off_the_names_its_process_starts_with() {
        let with = |agent: &str, names: &[&str]| access(agent, |name| names.contains(&name));
        assert_eq!(with("claude", &[]), Some(Access::Subscription));
        assert_eq!(with("claude", &["ANTHROPIC_API_KEY"]), Some(Access::Api));
        assert_eq!(
            with("claude", &["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK"]),
            Some(Access::Bedrock),
            "the cloud it is told to use, whatever key is there"
        );
        assert_eq!(with("codex", &["OPENAI_API_KEY"]), Some(Access::Api));
        assert_eq!(with("codex", &["ANTHROPIC_API_KEY"]), Some(Access::Subscription), "another agent's");
        assert_eq!(with("gemini", &["GEMINI_API_KEY"]), Some(Access::Api));
        assert_eq!(with("opencode", &["ANTHROPIC_API_KEY"]), None, "its model says whose cache it is");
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
    fn what_turns_said_goes_before_the_scanned_facts_and_those_before_nothing() {
        crate::agent::init_runtime();
        let (store, codex) = (store(), bot("codex", None));
        let ttl = |cfg: &BotConfig| known_cache(&store, cfg, Some("s1")).ttl;
        let documented = CacheTtl::between(30 * 60_000, Some(CacheTtl::ONE_DAY), Source::Default);
        assert_eq!(ttl(&codex), documented, "no turn yet");
        // A record that learned nothing keeps what the session started with then: the facts may be newer.
        save(&store, CacheTtl::between(1, Some(2), Source::Default), None);
        assert_eq!(ttl(&codex), documented);
        let seen = CacheTtl::between(2 * CacheTtl::ONE_HOUR, Some(CacheTtl::ONE_DAY), Source::Observed);
        save(&store, seen, None);
        assert_eq!(ttl(&codex), seen);
        let nobodys = bot("custom", None);
        assert_eq!(ttl(&nobodys), seen, "learned with no facts to start from");
        save(&store, CacheTtl::exact(CacheTtl::ONE_HOUR, Source::Setting), None);
        assert_eq!(ttl(&nobodys).source, Source::Setting, "a custom command on Claude Code's adapter");
        assert_eq!(known_cache(&store, &nobodys, None).ttl, CacheTtl::unknown());
        assert!(known_cache(&store, &nobodys, None).provider.is_none());
    }
}
