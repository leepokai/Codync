//! *Compact while idle*, per bot: whether Codync compacts an idle chat before its prompt cache goes cold
//! ([cold rebase](../../../docs/plans/cold-rebase.md#compact-while-idle)), always through the agent's own compact
//! command (`agent::bot::compaction`), or into a new session with a summary where it has none. On unless the user
//! turns it off, at the time and from the size recommended for its cache unless they choose their own ([`advice`]).
//! The agents' self-triggered idle compaction stays off in Codync's launch (Claude Code's in its session
//! settings, OpenCode's for its process), so no session is compacted twice; what the user set for it in the agent's
//! own config is the switch's value, and the apps show it as coming from their agent config. Which agents have one and
//! how it's read and kept off are the agent crate's (`codync_agent::idle_compaction`).

use crate::agent::bot::KnownCache;
use crate::hub::Hub;
use crate::store::{BotConfig, Store};
use codync_agent::idle_compaction;
use codync_mem::cache_ttl::{CacheTtl, Source};
use codync_mem::compaction::{Idle, IdleCompaction, SizeFrom, Threshold, When};
use codync_mem::prompt_caches::PromptCache;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::ops::RangeInclusive;

const MINUTE_MS: i64 = 60_000;

/// How long a chat may be left idle before it is compacted, in minutes: a request can be up to five minutes long
/// itself, and past a day a chat is no longer idle but done.
pub const MINUTES: RangeInclusive<u32> = 5..=24 * 60;
/// The times a menu lists; any other is the user's to type.
const PRESETS: [u32; 5] = [30, 60, 120, 240, 480];

/// The key a reading of `what` in the user's own agent config is kept under: per bot, agent and login, as a fallback
/// agent (or login) reads its own config, and the apps show the bot's own agent's.
pub(crate) fn reading_key(what: &str, cfg: &BotConfig) -> String {
    format!("{what}.own.{}.{}.{}", cfg.id, cfg.backend, cfg.login_profile.as_deref().unwrap_or_default())
}

fn own_key(cfg: &BotConfig) -> String {
    reading_key("idle", cfg)
}

/// What the user's own agent config sets for idle compaction of `cfg`'s agent and login, as its last start read it.
fn own(store: &Store, cfg: &BotConfig) -> Option<bool> {
    store.kv_get(&own_key(cfg)).and_then(|v| v.parse().ok())
}

/// Whether Codync compacts the bot's idle chats: the user's own agent config, else the bot's switch.
fn on(store: &Store, cfg: &BotConfig) -> bool {
    own(store, cfg).unwrap_or(cfg.idle_compaction)
}

/// The bot's *Compact while idle* as the rules take it ([`Idle`]): the time and size its user chose, where they did.
pub fn setting(store: &Store, cfg: &BotConfig) -> IdleCompaction {
    if !on(store, cfg) {
        return IdleCompaction::Off;
    }
    let after = cfg.idle_compaction_after.map(|minutes| i64::from(minutes) * MINUTE_MS);
    IdleCompaction::On { after, size: cfg.idle_compaction_size }
}

/// What the apps show of it: `idleCompaction` (on or off), `idleCompactionFrom` (`agent` where the user's own agent
/// config decides), `idleCompactionVia` (the agent's own command Codync runs, or null where it lists none and Codync
/// starts a new session with a summary), `idleCompactionAfter` and `idleCompactionSize` (the user's own time in minutes
/// and size in tokens, null for the recommended ones), and `idleCompactionAdvice` ([`advice`]). `session`: the chat's;
/// `window`: its agent's context window, once it told it.
pub fn wire(store: &Store, cfg: &BotConfig, session: Option<&str>, window: Option<u64>) -> [(&'static str, Value); 6] {
    let own = own(store, cfg);
    let via = crate::agent::bot::compact_command(store, cfg);
    // On a fallback the session is another agent's: what it learned says nothing of the bot's own.
    let session = session.filter(|_| !crate::agent::bot::on_fallback(store, &cfg.id));
    let cache = crate::agent::bot::known_cache(store, cfg, session);
    [
        ("idleCompaction", own.unwrap_or(cfg.idle_compaction).into()),
        ("idleCompactionFrom", own.map_or(Value::Null, |_| "agent".into())),
        ("idleCompactionVia", via.into()),
        ("idleCompactionAfter", cfg.idle_compaction_after.into()),
        ("idleCompactionSize", cfg.idle_compaction_size.into()),
        ("idleCompactionAdvice", json!(advice(cfg, cache, window.unwrap_or(0)))),
    ]
}

/// [`wire`]'s fields where the bot shows no switch: all null.
pub fn hidden() -> [(&'static str, Value); 6] {
    [
        "idleCompaction",
        "idleCompactionFrom",
        "idleCompactionVia",
        "idleCompactionAfter",
        "idleCompactionSize",
        "idleCompactionAdvice",
    ]
    .map(|key| (key, Value::Null))
}

/// What the apps say beside the time and the size (`idleCompactionAdvice`), in English: they translate it. What a choice
/// costs is told by bounds, so one not saved yet has its note too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advice {
    pub time: TimeAdvice,
    pub size: SizeAdvice,
    pub minutes: Minutes,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeAdvice {
    /// The recommended time as it reads ("55 minutes", "When you come back"), and why.
    pub text: String,
    pub reason: String,
    /// What later ones cost, soonest first: the last one a time reaches holds.
    pub past: Vec<Past>,
}

/// What waiting `minutes` or longer costs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    pub minutes: u64,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizeAdvice {
    /// The recommended size, and why; `None` while it follows a window its agent hasn't told yet.
    pub tokens: Option<u64>,
    pub reason: String,
    pub under: Under,
}

/// What a size smaller than `tokens` costs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Under {
    pub tokens: u64,
    pub note: String,
}

/// The times the user may pick: the bounds of one they type, and the few a menu lists. A size of their own takes the
/// sizes *Summarize long chats* does (`compactionTokens`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Minutes {
    pub min: u32,
    pub max: u32,
    pub presets: Vec<u32>,
}

/// [`wire`]'s advice for a bot on `cache`, in a context window of `window` tokens (0: not known yet).
fn advice(cfg: &BotConfig, cache: KnownCache, window: u64) -> Advice {
    let (text, reason) = time_advice(cache);
    let pays_from = cache.pays_from();
    let (tokens, from) = Idle::recommended(cfg.compaction, cache.ttl, pays_from).size(window);
    // Near the limit of a window its agent hasn't told yet.
    let follows = window == 0 && cfg.compaction == Threshold::NearLimit;
    let size_reason = if follows || from == SizeFrom::Summarize {
        "The size set for Summarize long chats."
    } else {
        "From this size on, a summary costs less than reading the chat again."
    };
    Advice {
        time: TimeAdvice { text, reason, past: past(cache.ttl) },
        size: SizeAdvice {
            tokens: (!follows).then_some(tokens),
            reason: size_reason.into(),
            under: Under {
                tokens: pays_from,
                note: format!("Below {}K, a summary costs more than it saves.", pays_from / 1000),
            },
        },
        minutes: Minutes { min: *MINUTES.start(), max: *MINUTES.end(), presets: PRESETS.to_vec() },
    }
}

/// The recommended time for a chat on `cache`, and why: whose cache it is and how long it lasts, or what the chat's own
/// turns showed.
fn time_advice(cache: KnownCache) -> (String, String) {
    let KnownCache { ttl, provider } = cache;
    let stated = provider.map(PromptCache::ttl);
    let name = provider.map(|p| p.name.as_str());
    match When::recommended(ttl) {
        When::Idle(after) => {
            let kept = words(ttl.warm_for, Bound::Least);
            let reason = match name {
                _ if ttl.source == Source::Observed && stated.is_none_or(|s| s.warm_for != ttl.warm_for) => {
                    format!("The cache has lasted at least {kept} in this chat.")
                }
                Some(name) if ttl.cold_after == Some(ttl.warm_for) => format!("{name} keeps its cache for {kept}."),
                Some(name) => format!("{name} keeps its cache for at least {kept}."),
                None => format!("The cache is kept for {kept}."),
            };
            (words(after, Bound::Least), reason)
        }
        When::Return(after) => {
            let gone = words(after, Bound::Most);
            let reason = match name {
                _ if ttl.source == Source::Observed && stated.is_none_or(|s| s.cold_after != ttl.cold_after) => {
                    format!("The cache was gone after {gone} in this chat.")
                }
                Some(name) => format!("{name}'s cache lasts {gone} at most."),
                None => format!("The cache lasts {gone} at most."),
            };
            ("When you come back".into(), reason)
        }
        When::Unknown => {
            let reason = "Codync learns how long the cache lasts as you chat. Or pick a time.";
            ("Not known yet".into(), reason.into())
        }
    }
}

/// What a time costs once it is past a cache that lasts `ttl`: from the first minute the cache may be gone, and from
/// the first it surely is.
fn past(ttl: CacheTtl) -> Vec<Past> {
    let from = |ms: i64, note: &str| Past {
        minutes: u64::try_from(whole(ms, MINUTE_MS, Bound::Most)).unwrap_or_default(),
        note: note.into(),
    };
    let unsure = (ttl.cold_after != Some(ttl.warm_for))
        .then(|| from(ttl.warm_for, "The cache may be gone by then, so the summary may cost more."));
    let gone = ttl.cold_after.map(|ms| from(ms, "The cache is gone by then, so the summary costs more."));
    unsure.into_iter().chain(gone).collect()
}

/// Which way a time in words is rounded, so it never says more than is known.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bound {
    Least,
    Most,
}

/// How many whole `unit`s `time` is.
fn whole(time: i64, unit: i64, bound: Bound) -> i64 {
    if bound == Bound::Most { (time + unit - 1) / unit } else { time / unit }
}

/// `ms` in words the apps have translated: whole hours from two hours on, else minutes.
fn words(ms: i64, bound: Bound) -> String {
    let minutes = whole(ms, MINUTE_MS, bound);
    match minutes {
        1 => "1 minute".into(),
        60 => "1 hour".into(),
        120.. => format!("{} hours", whole(minutes, 60, bound)),
        _ => format!("{minutes} minutes"),
    }
}

/// Before a launch: reads what the user's own agent config sets, for [`own`], then keeps the agent's self-triggered
/// idle compaction off for the process (`env`). An agent with no idle compaction of its own clears what an earlier
/// agent of the bot's had set.
pub async fn apply(hub: &Hub, cfg: &BotConfig, env: &mut Vec<(String, String)>) {
    let own = if idle_compaction::has_own(&cfg.backend) {
        let claude = crate::agent::project_settings::claude_home(&hub.store, cfg);
        let (backend, cwd, read_env) = (cfg.backend.clone(), cfg.cwd.clone(), env.clone());
        let read = tokio::task::spawn_blocking(move || {
            idle_compaction::users_own(&backend, &read_env, std::path::Path::new(&cwd), claude.as_ref())
        })
        .await;
        read.ok().flatten()
    } else {
        None
    };
    let saved = match own {
        Some(on) => hub.store.kv_set(&own_key(cfg), &on.to_string()),
        None => hub.store.kv_delete(&own_key(cfg)),
    };
    if let Err(error) = saved {
        tracing::warn!(bot = %cfg.id, error = format!("{error:#}"), "couldn't record the agent's own idle compaction");
    }
    idle_compaction::keep_off(&cfg.backend, env);
}

#[cfg(test)]
mod tests {
    use super::*;
    use codync_mem::prompt_caches::{self, Access};

    fn store() -> Store {
        Store::open(&std::env::temp_dir().join(format!("codync-idle-{}.db", uuid::Uuid::new_v4()))).expect("store")
    }

    fn bot(backend: &str, idle: bool) -> BotConfig {
        serde_json::from_value(json!({"id": format!("i-{backend}"), "name": "B", "backend": backend, "cwd": "/work",
            "idleCompaction": idle}))
        .expect("bot")
    }

    #[test]
    fn the_switch_or_the_users_own_config_decides_and_codync_runs_the_agents_own_command() {
        let store = store();
        let shown = |cfg: &BotConfig| wire(&store, cfg, None, None).map(|(_, v)| v)[..3].to_vec();
        assert_eq!(shown(&bot("claude", true)), [json!(true), Value::Null, json!("/compact")]);
        assert_eq!(shown(&bot("codex", false)), [json!(false), Value::Null, json!("/compact")], "said while off too");
        assert_eq!(shown(&bot("gemini", true)), [json!(true), Value::Null, Value::Null], "a new session instead");

        let claude = bot("claude", false);
        store.kv_set(&own_key(&claude), "true").expect("kv");
        assert!(on(&store, &claude), "the user's own config wins, and Codync runs it");
        assert_eq!(shown(&claude), [json!(true), json!("agent"), json!("/compact")]);

        let opencode = bot("opencode", true);
        store.kv_set(&own_key(&opencode), "true").expect("kv");
        assert!(on(&store, &opencode), "on through Codync's run, never the agent's own");
        store.kv_set(&own_key(&opencode), "false").expect("kv");
        assert!(!on(&store, &opencode), "the user's own off wins");
        assert_eq!(shown(&opencode)[..2], [json!(false), json!("agent")]);
    }

    #[tokio::test]
    async fn an_agent_without_its_own_clears_what_the_last_one_set() {
        let hub = crate::chat::calls::context::tests::hub();
        let codex = bot("codex", true);
        hub.store.kv_set(&own_key(&codex), "false").expect("kv");
        apply(&hub, &codex, &mut Vec::new()).await;
        assert_eq!(own(&hub.store, &codex), None);
        assert!(on(&hub.store, &codex));
    }

    #[tokio::test]
    async fn opencodes_own_is_read_as_the_users_and_kept_off_for_the_process() {
        let hub = crate::chat::calls::context::tests::hub();
        let opencode = bot("opencode", false);
        let mut env = vec![("OPENCODE_FLAGS".to_owned(), "idle_compaction".to_owned())];
        apply(&hub, &opencode, &mut env).await;
        assert_eq!(own(&hub.store, &opencode), Some(true), "the user's value, read before it's kept off");
        assert!(on(&hub.store, &opencode));
        let value = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        assert_eq!(value("OPENCODE_FLAGS").as_deref(), Some(""));
        let config: Value = serde_json::from_str(&value("OPENCODE_CONFIG_CONTENT").expect("config")).expect("json");
        assert_eq!(config["experimental"]["idle_compaction"], json!(false));
    }

    fn cache(agent: &str, access: Access) -> KnownCache {
        let provider = prompt_caches::find(agent, Some(access), None);
        KnownCache { ttl: provider.expect("a scanned cache").ttl(), provider }
    }

    #[test]
    fn the_recommended_time_says_whose_cache_it_is_and_how_long_it_lasts() {
        let said = |cache: KnownCache| {
            let (time, why) = time_advice(cache);
            format!("{time}: {why}")
        };
        let claude = cache("claude", Access::Subscription);
        assert_eq!(said(claude), "55 minutes: Claude keeps its cache for 1 hour.");
        assert_eq!(said(cache("codex", Access::Api)), "25 minutes: GPT keeps its cache for at least 30 minutes.");
        let key = cache("claude", Access::Api);
        assert_eq!(said(key), "When you come back: Claude's cache lasts 5 minutes at most.");
        // On usage credits, whatever its sign-in starts with.
        let credits = KnownCache { ttl: CacheTtl::exact(CacheTtl::FIVE_MINUTES, Source::Usage), ..claude };
        assert_eq!(said(credits), "When you come back: Claude's cache lasts 5 minutes at most.");
        let unknown = KnownCache { ttl: CacheTtl::unknown(), provider: None };
        assert_eq!(said(unknown), "Not known yet: Codync learns how long the cache lasts as you chat. Or pick a time.");
    }

    #[test]
    fn what_the_chats_own_turns_showed_is_said_as_that() {
        let codex = cache("codex", Access::Subscription);
        let learned = |cache: KnownCache, gap: i64, read: u64| KnownCache {
            ttl: cache.ttl.learn(gap * MINUTE_MS, read, 80_000, true),
            ..cache
        };
        let why = |cache: KnownCache| time_advice(cache).1;
        assert_eq!(why(learned(codex, 107, 79_000)), "The cache has lasted at least 107 minutes in this chat.");
        assert_eq!(why(learned(codex, 170, 79_000)), "The cache has lasted at least 2 hours in this chat.");
        assert_eq!(why(learned(codex, 20, 79_000)), "GPT keeps its cache for at least 30 minutes.", "nothing new");
        let nobodys = KnownCache { ttl: CacheTtl::unknown(), provider: None };
        assert_eq!(why(learned(nobodys, 170, 0)), "The cache was gone after 3 hours in this chat.");
        assert_eq!(time_advice(learned(nobodys, 170, 0)).0, "When you come back");
    }

    #[test]
    fn a_time_past_the_cache_and_a_size_too_small_to_pay_say_what_they_cost() {
        let costs = |ttl: CacheTtl| {
            let past = advice(&bot("claude", true), KnownCache { ttl, provider: None }, 0).time.past;
            past.iter().map(|p| (p.minutes, p.note.contains("may be gone"))).collect::<Vec<_>>()
        };
        let (unsure, gone) = (true, false);
        assert_eq!(costs(cache("claude", Access::Subscription).ttl), [(60, gone)]);
        assert_eq!(costs(cache("codex", Access::Subscription).ttl), [(30, unsure), (24 * 60, gone)]);
        assert_eq!(costs(CacheTtl::unknown()), [(5, unsure)], "any time the user can pick may be too late");

        let claude = cache("claude", Access::Subscription);
        let shown = advice(&bot("claude", true), claude, 1_000_000);
        let under = Under { tokens: 100_000, note: "Below 100K, a summary costs more than it saves.".into() };
        assert_eq!(shown.size.under, under);
        assert_eq!(shown.minutes, Minutes { min: 5, max: 1440, presets: vec![30, 60, 120, 240, 480] });
    }

    #[test]
    fn the_recommended_size_follows_summarize_long_chats_where_that_is_larger() {
        let claude = cache("claude", Access::Subscription);
        let size = |compaction: Threshold, window: u64| {
            let shown = advice(&BotConfig { compaction, ..bot("claude", true) }, claude, window).size;
            (shown.tokens, shown.reason.starts_with("The size set for"))
        };
        assert_eq!(size(Threshold::Off, 1_000_000), (Some(100_000), false));
        assert_eq!(size(Threshold::Tokens(400_000), 1_000_000), (Some(400_000), true));
        assert_eq!(size(Threshold::Tokens(60_000), 1_000_000), (Some(100_000), false));
        assert_eq!(size(Threshold::NearLimit, 0), (None, true), "its window isn't known yet");
        assert_eq!(size(Threshold::NearLimit, 1_000_000), (Some(960_000), true));
    }

    #[test]
    fn the_time_and_size_the_user_chose_reach_the_rules() {
        let store = store();
        assert_eq!(setting(&store, &bot("claude", true)), IdleCompaction::RECOMMENDED);
        assert_eq!(setting(&store, &bot("claude", false)), IdleCompaction::Off);
        let own =
            BotConfig { idle_compaction_after: Some(90), idle_compaction_size: Some(150_000), ..bot("claude", true) };
        assert_eq!(setting(&store, &own), IdleCompaction::On { after: Some(90 * MINUTE_MS), size: Some(150_000) });
        let shown = wire(&store, &own, None, None);
        assert_eq!((shown[3].1.clone(), shown[4].1.clone()), (json!(90), json!(150_000)));
        assert!(hidden().iter().zip(&shown).all(|(hid, seen)| hid.0 == seen.0 && hid.1.is_null()));
    }
}
