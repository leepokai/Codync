//! The live cache TTL of the bot's sessions (`codync_mem::cache_ttl`): what each one starts with, what its turns and
//! its account's state say, kept per session in `kv` as `cache.<bot>.<session>`
//! ([cold rebase, live TTL](../../../../docs/plans/cold-rebase.md#live-ttl)). The rebase condition and the idle stop
//! read its lower bound, the rollover for a cold cache and a cold rebase its upper one; the rebase forgets it.

use super::{Actor, Adapter, opened_servers};
use crate::chat::context;
use crate::store::{BotConfig, Store};
use codync_mem::cache_ttl::{CacheTtl, Source};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One session's TTL, and a fingerprint of what its last turn sent ahead of the conversation (its instructions, model
/// and options, the settings that pick its tools, its compactions): a turn whose prefix was the same is the only one whose cold read
/// says the cache expired.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    ttl: CacheTtl,
    prefix: String,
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

/// The provider's documented TTL for agent `backend`'s fixed provider; unknown where it depends on the model the user
/// picked (learned from turns there).
fn provider_default(backend: &str) -> CacheTtl {
    match backend {
        // OpenAI keeps GPT-5.6+ at least 30 minutes and anything at most a day; Codex sends no TTL of its own.
        "codex" => CacheTtl::between(30 * 60_000, Some(CacheTtl::ONE_DAY), Source::Default),
        // Kimi's own models: five minutes.
        "kimi" => CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Default),
        _ => CacheTtl::unknown(),
    }
}

/// Fingerprint the opening sent to the agent, not the warm patches or skills appended to its messages.
fn prefix(store: &Store, cfg: &BotConfig, session: &str, compactions: u32) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let snapshot = context::load(store, cfg.owner(), session);
    let system = snapshot.as_ref().map_or("", |s| s.system.as_str());
    let tools = opened_servers::load(store, &cfg.id, session).map_or_else(
        || serde_json::json!({"configured": cfg.connectors, "computer": cfg.computer, "manage": cfg.manage_team}),
        |opened| serde_json::json!(opened),
    );
    let picked = serde_json::json!([
        cfg.model,
        cfg.model_options,
        cfg.fast_mode,
        tools,
        context::epoch(store, cfg.owner(), session),
        snapshot.as_ref().and_then(context::Snapshot::opening_skills_for_cache),
        compactions
    ]);
    let digest = Sha256::digest(format!("{system}\n{picked}"));
    digest.iter().take(12).fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}");
        hex
    })
}

fn ttl_key(bot: &str, session: &str) -> String {
    format!("cache.{bot}.{session}")
}

impl Actor {
    fn ttl_key(&self, session: &str) -> String {
        ttl_key(&self.cfg.id, session)
    }

    fn ttl_record(&self, session: &str) -> Option<Record> {
        self.ttl_record_in(&self.cfg.id, session)
    }

    fn ttl_record_in(&self, chat: &str, session: &str) -> Option<Record> {
        self.hub.store.kv_get(&ttl_key(chat, session)).and_then(|v| serde_json::from_str(&v).ok())
    }

    /// The TTL of the session the bot is in.
    pub(super) fn cache_ttl(&self) -> CacheTtl {
        let recorded = self.session_id.as_deref().and_then(|sid| self.ttl_record(sid)).map(|r| r.ttl);
        recorded.unwrap_or_else(|| self.starting_ttl())
    }

    /// Whether session `session`'s cache is certainly gone: past its TTL's upper bound since its last turn. An unknown
    /// bound, or a session with no turn recorded, is never cold.
    pub(super) fn session_cold(&self, session: &str) -> bool {
        self.cold_in(&self.cfg.id, session)
    }

    /// [`Self::session_cold`] of a session of `chat`, another chat of the same bot's on the same agent (a fork's source).
    pub(super) fn cold_in(&self, chat: &str, session: &str) -> bool {
        let last = super::compaction::conversation(&self.hub.store, chat, session).last_turn;
        let ttl = self.ttl_record_in(chat, session).map_or_else(|| self.starting_ttl(), |r| r.ttl);
        last > 0 && ttl.cold(crate::store::now_ms() - last)
    }

    /// The TTL the idle stop and idle compaction time themselves by: a bound past an hour (up to a day for Codex) holds no
    /// agent process and puts off no compaction that long.
    pub(super) fn held_ttl(&self) -> CacheTtl {
        held(self.cache_ttl())
    }

    /// What a session starts with before its turns say: Claude Code's setting, else its sign-in (an hour on a
    /// subscription, five minutes on an API key), else the provider's default.
    fn starting_ttl(&self) -> CacheTtl {
        if self.adapter() != Adapter::Claude {
            return provider_default(&self.cfg.backend);
        }
        // The variables its process starts with (saved for the agent, or its login profile's), or the host's own it
        // inherits: on the default login only, a login profile's process starts without those.
        let (store, backend) = (&self.hub.store, self.cfg.backend.as_str());
        let profile = crate::agent::login_profiles::of_bot(store, backend, &self.cfg);
        // Read from the saved names first: a value is read only for a name the user saved, and never a key's.
        let names = ["FORCE_PROMPT_CACHING_5M", "CLAUDE_CODE_PROMPT_CACHE_TTL", "ENABLE_PROMPT_CACHING_1H"];
        let saved = crate::agent::auth::launch_sets_of(store, backend, profile, &names);
        let value = |name: &str| {
            let own = saved.contains(&name).then(|| crate::agent::auth::launch_value(store, backend, profile, name));
            own.and_then(|v| v.ok().flatten()).or_else(|| profile.is_none().then(|| std::env::var(name).ok()).flatten())
        };
        claude_setting(value).unwrap_or_else(|| {
            let api_key = crate::agent::auth::launch_sets(store, backend, profile, "ANTHROPIC_API_KEY")
                || (profile.is_none() && std::env::var_os("ANTHROPIC_API_KEY").is_some());
            CacheTtl::exact(if api_key { CacheTtl::FIVE_MINUTES } else { CacheTtl::ONE_HOUR }, Source::Default)
        })
    }

    /// The account went onto usage credits (Claude Code's `isUsingOverage`), where the main conversation's TTL is five
    /// minutes: the session's TTL says so at once, before its turn's usage confirms it.
    pub(super) fn note_overage(&self, info: &Value) {
        let Some(sid) = self.session_id.clone() else { return };
        if info["isUsingOverage"] != true || self.starting_ttl().source == Source::Setting {
            return;
        }
        // On credits now: what any earlier turn wrote no longer holds for the next one.
        let prefix = self.ttl_record(&sid).map(|r| r.prefix).unwrap_or_default();
        self.save_ttl(&sid, &Record { ttl: CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Limits), prefix });
    }

    /// After a turn of `session` that started `pause_ms` after its last one ended (none on its first turn): its
    /// usage's TTL where it says one, else what its cache reads show. `compactions`: the session's count now. Returns
    /// the TTL it keeps.
    pub(super) fn learn_ttl(&self, session: &str, answer: &Value, pause_ms: Option<i64>, compactions: u32) -> CacheTtl {
        let prefix = prefix(&self.hub.store, &self.cfg, session, compactions);
        let record = self.ttl_record(session);
        let before = record.as_ref().map_or_else(|| self.starting_ttl(), |r| r.ttl);
        let same_prefix = record.is_some_and(|r| r.prefix == prefix);
        let ttl = learned(before, &answer["usage"], pause_ms, same_prefix);
        self.save_ttl(session, &Record { ttl, prefix });
        ttl
    }

    /// Forgets session `session`'s TTL record: after the rebase its prefix is new, so its cache is learned anew.
    pub(super) fn forget_ttl(&self, session: &str) {
        if let Err(error) = self.hub.store.kv_delete(&self.ttl_key(session)) {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't forget a session's cache TTL");
        }
    }

    fn save_ttl(&self, session: &str, record: &Record) {
        let saved = serde_json::to_string(record)
            .map_err(anyhow::Error::from)
            .and_then(|v| self.hub.store.kv_set(&self.ttl_key(session), &v));
        if let Err(error) = saved {
            tracing::warn!(bot = %self.cfg.id, error = format!("{error:#}"), "couldn't record the cache's TTL");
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
    fn warm_updates_keep_the_cache_prefix_but_reopening_with_new_skills_or_tools_changes_it() {
        let store = Store::open(std::path::Path::new(":memory:")).expect("store");
        let mut cfg = crate::chat::calls::context::tests::bot("b1", "Mika", "/tmp");
        let sid = "s1";
        let identity = context::Identity { skills_brief: "Old skill".into(), ..Default::default() };
        let sent = context::adopt(&store, &cfg, sid, "Frozen opening".into(), identity, String::new()).expect("adopt");
        opened_servers::save(&store, &cfg.id, sid, &[]);
        let original = prefix(&store, &cfg, sid, 0);

        cfg.connectors.push("new-connector".into());
        cfg.description = "New description".into();
        let (patch, identity) = context::profile_update(&store, &sent, &cfg, false).expect("profile patch");
        assert!(patch.is_some());
        let mut received = sent.clone();
        context::mark_announcement_pending(&store, &cfg.id, &mut received, &identity, true, false).expect("pending");
        context::acknowledge_announcement(&store, &cfg.id, &received, identity).expect("receipt");
        assert_eq!(prefix(&store, &cfg, sid, 0), original, "message updates do not change the opening");

        context::system_skills_reopened(&store, &cfg.id, &sent, context::SystemSkillsDelivery::MayDefer(Some("")))
            .expect("record reopened skill list");
        let repaired = prefix(&store, &cfg, sid, 0);
        assert_ne!(original, repaired, "a wire-only skill repair can change the cache prefix");
        let opened = opened_servers::of(&serde_json::json!([{"name": "new-connector"}]), "host");
        opened_servers::save(&store, &cfg.id, sid, &opened);
        assert_ne!(prefix(&store, &cfg, sid, 0), repaired, "the connector was actually installed in the session");
    }

    #[test]
    fn a_sessions_first_turn_learns_only_what_its_usage_says() {
        let codex = provider_default("codex");
        let warm = serde_json::json!({"inputTokens": 1_000, "cachedReadTokens": 79_000, "cachedWriteTokens": 0});
        assert_eq!(learned(codex, &warm, None, false), codex, "no pause before it to learn from");
        let cold = serde_json::json!({"inputTokens": 2, "cachedReadTokens": 0, "cachedWriteTokens": 80_000});
        assert_eq!(learned(codex, &cold, None, true), codex);
        let pause = 2 * CacheTtl::ONE_HOUR;
        assert_eq!(learned(codex, &warm, Some(pause), false).warm_for, pause, "a read after a pause raises it");
    }

    #[test]
    fn only_a_fixed_provider_has_a_default() {
        let codex = provider_default("codex");
        assert_eq!((codex.warm_for, codex.cold_after), (30 * 60_000, Some(CacheTtl::ONE_DAY)));
        assert_eq!(provider_default("opencode"), CacheTtl::unknown(), "it depends on the model picked");
    }
}
