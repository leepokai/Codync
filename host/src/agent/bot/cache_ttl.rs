//! The live cache TTL of the bot's sessions (`codync_mem::cache_ttl`): what each one starts with, what its turns and
//! its account's state say, kept per session in `kv` as `cache.<bot>.<session>`
//! ([cold rebase, live TTL](../../../../docs/plans/cold-rebase.md#live-ttl)). Idle compaction and the idle stop read
//! its lower bound, the rollover for a cold cache its upper one.

use super::{Actor, Adapter};
use codync_mem::cache_ttl::{CacheTtl, Source};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One session's TTL, and what its last turn was sent with: a turn whose prefix was the same (no compaction since,
/// the same agent process) is the only one whose cold read says the cache expired.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    ttl: CacheTtl,
    compactions: u32,
    process: Option<u32>,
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

impl Actor {
    fn ttl_key(&self, session: &str) -> String {
        format!("cache.{}.{session}", self.cfg.id)
    }

    fn ttl_record(&self, session: &str) -> Option<Record> {
        self.hub.store.kv_get(&self.ttl_key(session)).and_then(|v| serde_json::from_str(&v).ok())
    }

    /// The TTL of the session the bot is in.
    pub(super) fn cache_ttl(&self) -> CacheTtl {
        let recorded = self.session_id.as_deref().and_then(|sid| self.ttl_record(sid)).map(|r| r.ttl);
        recorded.unwrap_or_else(|| self.starting_ttl())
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
        let limits = CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Limits);
        let record = self.ttl_record(&sid);
        let ttl = record.map_or(limits, |r| r.ttl.or_better(limits));
        self.save_ttl(&sid, Record { ttl, ..record.unwrap_or(Record { ttl, compactions: 0, process: None }) });
    }

    /// After a turn of `session`, `gap_ms` after its last call: its usage's TTL where it says one, else what its
    /// cache reads show. `compactions`: the session's count now. Returns the TTL it keeps.
    pub(super) fn learn_ttl(&self, session: &str, answer: &Value, gap_ms: i64, compactions: u32) -> CacheTtl {
        let usage = &answer["usage"];
        let process = self.conn.as_ref().and_then(|c| c.acp.pid());
        let record = self.ttl_record(session);
        let before = record.map_or_else(|| self.starting_ttl(), |r| r.ttl);
        let writes = &usage["_meta"]["cacheWrites"];
        let written = CacheTtl::written(writes["5m"].as_u64().unwrap_or(0), writes["1h"].as_u64().unwrap_or(0));
        let ttl = written.unwrap_or_else(|| {
            let read = usage["cachedReadTokens"].as_u64().unwrap_or(0);
            let input =
                read + usage["cachedWriteTokens"].as_u64().unwrap_or(0) + usage["inputTokens"].as_u64().unwrap_or(0);
            let same_prefix = record.is_some_and(|r| r.compactions == compactions && r.process == process);
            before.learn(gap_ms, read, input, same_prefix)
        });
        self.save_ttl(session, Record { ttl, compactions, process });
        ttl
    }

    fn save_ttl(&self, session: &str, record: Record) {
        let saved = serde_json::to_string(&record)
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
    fn only_a_fixed_provider_has_a_default() {
        let codex = provider_default("codex");
        assert_eq!((codex.warm_for, codex.cold_after), (30 * 60_000, Some(CacheTtl::ONE_DAY)));
        assert_eq!(provider_default("opencode"), CacheTtl::unknown(), "it depends on the model picked");
    }
}
