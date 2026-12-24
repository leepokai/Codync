//! What each provider says of its prompt cache: how long it keeps one, and what reading it, writing it and writing a
//! summary cost. `prompt_caches.json` holds only what was found, where and when, checked again now and then
//! ([how](../../../../docs/reference/prompt-caches.md)); what follows from it (the recommended time,
//! [`crate::compaction::When`], and size, [`Price::pays_from`]) is worked out here, so new facts move it by themselves.
//! A conversation's own turns know better, and go first ([`crate::cache_ttl::Source`]).

use crate::cache_ttl::{CacheTtl, Source};
use crate::compaction::LARGE;
use serde::Deserialize;
use serde::de::IgnoredAny;
use std::sync::LazyLock;

const SCANNED: &str = include_str!("prompt_caches.json");

/// What a summary takes to write, and what a compaction leaves for the next message to write to a new cache (the
/// agent's own opening and the summary), in tokens: a long summary, and the middle of what Codex (some 30k) and Claude
/// Code (some 70k) were seen to go on with.
const SUMMARY: f64 = 8_000.0;
const LEFT: f64 = 50_000.0;

/// How an agent reaches its model, where what it knows of the sign-in tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// The provider's own plan (Claude Pro and Max, ChatGPT).
    Subscription,
    /// The provider's API, with a key.
    Api,
    Bedrock,
    Vertex,
    Foundry,
}

/// One provider's cache, as one way to reach it has it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptCache {
    pub id: String,
    /// Who serves the model and keeps the cache ("Anthropic", "Amazon Bedrock"): its pages say how long.
    pub provider: String,
    /// Kept at least this long after its last use, and at most this long; null where nothing says it.
    at_least_minutes: Option<u32>,
    at_most_minutes: Option<u32>,
    price: Option<Price>,
    pub evidence: Evidence,
    /// The day it was last checked (`2026-12-22`).
    pub checked: String,
}

/// What stands behind a cache's bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Evidence {
    /// The provider's own pages say so.
    Documented,
    /// Read off real sessions, where the provider doesn't say.
    Measured,
    /// Its pages were read, and say neither bound.
    Unstated,
}

/// What a token costs, as a multiple of an uncached input token's price.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Price {
    /// Read from the cache.
    pub read: f64,
    /// Written to it.
    pub write: f64,
    pub output: f64,
}

/// Which cache the requests of some agents get: by their sign-in and model where those decide, the first that fits.
#[derive(Debug, Deserialize)]
struct Route {
    agents: Vec<String>,
    /// None: however it signs in.
    access: Option<Access>,
    /// Patterns of the agents' own model ids, `*` for any text; none: whatever the model, known or not.
    #[serde(default)]
    models: Vec<String>,
    /// The [`PromptCache::id`].
    cache: String,
}

/// An agent some route names.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Agent {
    id: String,
    /// What has it sign in other than on its provider's own plan, in the order it goes by; left out where its sign-in
    /// changes nothing of its cache.
    #[serde(default)]
    sign_ins: Vec<SignIn>,
    /// Which field of what it sends says how long a cache lasts, for whoever reads that ([`reporting`]).
    reports: Option<IgnoredAny>,
}

/// A variable that, set as an agent starts, has it reach its model through `access`.
#[derive(Debug, Deserialize)]
struct SignIn {
    variable: String,
    access: Access,
}

#[derive(Debug, Deserialize)]
struct Scan {
    caches: Vec<PromptCache>,
    routes: Vec<Route>,
    agents: Vec<Agent>,
}

static SCAN: LazyLock<Scan> =
    LazyLock::new(|| serde_json::from_str(SCANNED).expect("prompt_caches.json is checked by this module's tests"));

/// What was found of the cache that agent `agent` gets for `model` (its id as the agent lists it; none: not known),
/// reached through `access` (none: not known). None where nothing says which provider's it is.
pub fn find(agent: &str, access: Option<Access>, model: Option<&str>) -> Option<&'static PromptCache> {
    let model = model.map(str::to_lowercase);
    let route = SCAN.routes.iter().find(|r| {
        r.agents.iter().any(|a| a == agent)
            && r.access.is_none_or(|a| access == Some(a))
            && (r.models.is_empty() || model.as_deref().is_some_and(|m| r.models.iter().any(|p| fits(p, m))))
    })?;
    SCAN.caches.iter().find(|c| c.id == route.cache)
}

/// Every cache the file has, whichever agent gets it.
pub fn all() -> impl Iterator<Item = &'static PromptCache> {
    SCAN.caches.iter()
}

/// The agents the file has a route for, for some model at least.
pub fn agents() -> impl Iterator<Item = &'static str> {
    SCAN.agents.iter().map(|a| a.id.as_str())
}

/// The agents that say themselves how long a cache lasts, which goes before anything found of it: whoever runs one reads
/// the field the file names.
pub fn reporting() -> impl Iterator<Item = &'static str> {
    SCAN.agents.iter().filter(|a| a.reports.is_some()).map(|a| a.id.as_str())
}

fn sign_ins(agent: &str) -> &'static [SignIn] {
    SCAN.agents.iter().find(|a| a.id == agent).map_or(&[], |a| &a.sign_ins)
}

/// The variables that say how `agent` signs in ([`access`]); none where that changes nothing of its cache.
pub fn sign_in_variables(agent: &str) -> impl Iterator<Item = &'static str> {
    sign_ins(agent).iter().map(|s| s.variable.as_str())
}

/// How `agent` signs in, by which of its [`sign_in_variables`] `sets` says it starts with: the first it goes by, and
/// with none of them its provider's own plan. None where that changes nothing of its cache.
pub fn access(agent: &str, sets: impl Fn(&str) -> bool) -> Option<Access> {
    let known = sign_ins(agent);
    let by = known.iter().find(|s| sets(&s.variable)).map_or(Access::Subscription, |s| s.access);
    (!known.is_empty()).then_some(by)
}

/// Whether `id` fits `pattern`, where `*` stands for any text.
fn fits(pattern: &str, id: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == id,
        Some((start, rest)) => id
            .strip_prefix(start)
            .is_some_and(|after| after.char_indices().any(|(i, _)| fits(rest, &after[i..])) || fits(rest, "")),
    }
}

impl PromptCache {
    /// How long it lasts; [`CacheTtl::unknown`] where the provider says neither bound.
    pub fn ttl(&self) -> CacheTtl {
        let ms = |minutes: u32| i64::from(minutes) * 60_000;
        if self.at_least_minutes.is_none() && self.at_most_minutes.is_none() {
            return CacheTtl::unknown();
        }
        let warm_for = self.at_least_minutes.map_or(CacheTtl::unknown().warm_for, ms);
        CacheTtl::between(warm_for, self.at_most_minutes.map(ms), Source::Default)
    }

    /// The recommended size: from how much context on an idle conversation is worth compacting.
    pub fn pays_from(&self) -> u64 {
        self.price.and_then(Price::pays_from).unwrap_or(LARGE)
    }
}

impl Price {
    /// The least context, in steps of 10k from [`LARGE`] up to a million tokens, that costs less to compact while it is
    /// cached than to write to a new cache once it isn't. Compacting reads it from the cache, writes the summary and has
    /// the next message write what is left; not compacting has that message write all of it again. None where that is
    /// never so.
    pub fn pays_from(self) -> Option<u64> {
        let pays = |used: &u32| {
            let used = f64::from(*used);
            used * self.read + SUMMARY * self.output + LEFT * self.write <= used * self.write
        };
        (1..=100_u32).map(|n| n * 10_000).filter(|used| u64::from(*used) >= LARGE).find(pays).map(u64::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compaction::When;
    use std::collections::HashSet;

    /// The whole file as it must be: every field spelled right, every fact with its source and date.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        #[serde(rename = "$comment")]
        _comment: String,
        caches: Vec<Entry>,
        routes: Vec<EntryRoute>,
        agents: Vec<EntryAgent>,
        measured: Vec<Measured>,
    }

    /// A fact not found is written as null, never left out: `deserialize_with` makes a field that isn't there an error.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Entry {
        id: String,
        provider: String,
        reached: Vec<Reached>,
        #[serde(deserialize_with = "Option::deserialize")]
        at_least_minutes: Option<u32>,
        #[serde(deserialize_with = "Option::deserialize")]
        at_most_minutes: Option<u32>,
        #[serde(deserialize_with = "Option::deserialize")]
        read_extends: Option<bool>,
        #[serde(deserialize_with = "Option::deserialize")]
        min_tokens: Option<u32>,
        #[serde(deserialize_with = "Option::deserialize")]
        price: Option<EntryPrice>,
        evidence: Evidence,
        /// The field of its API's answers that says it; none where its reference names no such field.
        #[serde(deserialize_with = "Option::deserialize")]
        reports: Option<Reported>,
        sources: Vec<FactSource>,
        checked: String,
        #[serde(default)]
        note: String,
    }

    /// A field that says how long the cache a request wrote or read lasts, where it is described, and the words.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Reported {
        field: String,
        url: String,
        quote: String,
    }

    /// How a cache is reached: an [`Access`], or a service between the agent and the provider.
    #[derive(Debug, PartialEq, Eq, Hash, Clone, Copy, Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum Reached {
        Subscription,
        Credits,
        Api,
        Bedrock,
        Vertex,
        Foundry,
        Azure,
        Gateway,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct EntryPrice {
        /// The model it was read for: its provider and id on models.dev.
        model: String,
        read: f64,
        write: f64,
        output: f64,
        /// The write price is the documentation's: models.dev lists only the default time's.
        #[serde(default)]
        documented_write: bool,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FactSource {
        url: String,
        /// Its words, as the page has them on one line; left out where the page was read and says nothing.
        #[serde(default)]
        quote: String,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct EntryRoute {
        agents: Vec<String>,
        access: Option<Reached>,
        #[serde(default)]
        models: Vec<String>,
        cache: String,
    }

    /// What one agent asks for by itself and how it signs in, which is why its requests get the caches its routes name.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct EntryAgent {
        id: String,
        asks: String,
        #[serde(default)]
        sign_ins: Vec<EntrySignIn>,
        /// The field of what it sends a client that says it; none where it keeps what it knows, or knows nothing.
        #[serde(deserialize_with = "Option::deserialize")]
        reports: Option<Reported>,
        sources: Vec<FactSource>,
        checked: String,
        #[serde(default)]
        note: String,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct EntrySignIn {
        variable: String,
        access: Reached,
    }

    /// What someone's own use of one cache showed, from one day to another. No provider says it, so no rule reads it:
    /// it is there to hold what the rules recommend against.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Measured {
        cache: String,
        from: String,
        to: String,
        source: String,
        cold_returns: u32,
        tokens_rewritten: u64,
        compacted: Vec<Compacted>,
        note: String,
    }

    /// What compacting the idle chats of at least `tokens` would have come to.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Compacted {
        tokens: u64,
        usd_per_week: f64,
        times: u32,
        unused: u32,
    }

    fn file() -> File {
        serde_json::from_str(SCANNED).expect("prompt_caches.json has only the fields it may")
    }

    /// The year, month and day of a `YYYY-MM-DD` date, to compare two; none for anything else.
    fn date(text: &str) -> Option<(u16, u8, u8)> {
        let parts: Vec<&str> = text.split('-').collect();
        let [year, month, day] = parts[..] else { return None };
        let shaped = [year.len(), month.len(), day.len()] == [4, 2, 2];
        let read = (year.parse().ok()?, month.parse().ok()?, day.parse().ok()?);
        (shaped && (1..=12).contains(&read.1) && (1..=31).contains(&read.2)).then_some(read)
    }

    fn assert_sourced(id: &str, sources: &[FactSource], reports: Option<&Reported>, checked: &str) {
        assert!(date(checked).is_some_and(|d| d >= (2026, 12, 1)), "{id}: checked on {checked}");
        assert!(!sources.is_empty(), "{id}: no source");
        let page = |url: &str| assert!(url.starts_with("https://") && !url.contains(' '), "{id}: {url}");
        let words = |quote: &str| assert!(quote.trim() == quote && !quote.contains('\n'), "{id}: {quote}");
        for source in sources {
            page(&source.url);
            words(&source.quote);
        }
        if let Some(Reported { field, url, quote }) = reports {
            page(url);
            words(quote);
            assert!(!field.trim().is_empty() && !quote.is_empty(), "{id}: which field says it, in the page's words");
        }
    }

    #[test]
    fn every_fact_names_its_source_and_the_day_it_was_checked() {
        let File { caches, routes, agents, .. } = file();
        let asked: HashSet<&str> = agents.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(asked.len(), agents.len(), "an agent is there twice");
        let routed: HashSet<&str> = routes.iter().flat_map(|r| &r.agents).map(String::as_str).collect();
        assert_eq!(asked, routed, "each agent with a route says what it asks for");
        for agent in &agents {
            assert!(!agent.asks.trim().is_empty() && agent.note.trim() == agent.note, "{}", agent.id);
            assert_sourced(&agent.id, &agent.sources, agent.reports.as_ref(), &agent.checked);
        }
        let mut ids = HashSet::new();
        for c in caches {
            let id = c.id.as_str();
            assert!(ids.insert(c.id.clone()), "{id}: twice");
            assert!(!c.provider.trim().is_empty() && !c.reached.is_empty(), "{id}");
            assert_sourced(id, &c.sources, c.reports.as_ref(), &c.checked);
            let bounds = (c.at_least_minutes, c.at_most_minutes);
            match c.evidence {
                Evidence::Unstated => assert_eq!(bounds, (None, None), "{id}: a bound nobody states"),
                Evidence::Documented => {
                    assert!(bounds != (None, None), "{id}: neither bound is there: `unstated`");
                    assert!(!c.sources[0].quote.is_empty(), "{id}: its first source has no quote");
                }
                Evidence::Measured => assert!(!c.note.is_empty(), "{id}: say what was measured in `note`"),
            }
            if let (Some(least), Some(most)) = bounds {
                assert!(least <= most, "{id}: at least {least}, at most {most}");
            }
            assert!(bounds.0.is_none_or(|m| m > 0) && c.min_tokens.is_none_or(|n| n > 0), "{id}");
            // Read for whoever maintains the file, not by the rules.
            let _ = c.read_extends;
        }
    }

    /// Whether `quote` has one of `spelled`, its number whole: "1,024 tokens" and "a 5-minute TTL" have "1024" and
    /// "5 minute", and "15 minutes" hasn't the latter.
    fn says(quote: &str, spelled: &[String]) -> bool {
        let quote = quote.to_lowercase().replace(',', "").replace('-', " ");
        let more = |c: char| c.is_ascii_digit() || c == '.';
        spelled.iter().flat_map(|words| quote.match_indices(words.as_str())).any(|(at, words)| {
            !quote[..at].ends_with(more) && !quote[at + words.len()..].starts_with(|c: char| c.is_ascii_digit())
        })
    }

    /// How a page may write a time: "30 minutes", "30m", "five-minute", "24 hours", "one hour".
    fn time(minutes: u32) -> Vec<String> {
        let (n, unit) = if minutes.is_multiple_of(60) { (minutes / 60, "hour") } else { (minutes, "minute") };
        let in_words = ["zero", "one", "two", "three", "four", "five"].get(n as usize).map(|n| format!("{n} {unit}"));
        [format!("{n} {unit}"), format!("{n}{}", &unit[..1])].into_iter().chain(in_words).collect()
    }

    /// Only a quote shows whoever reads the file next that a number is the provider's: one no page states is null.
    #[test]
    fn every_number_stands_in_the_words_quoted_for_it() {
        let mut unquoted = Vec::new();
        for c in file().caches {
            // A time that was measured is told in `note`.
            let stated = c.evidence == Evidence::Documented;
            // Writing at the input's own price has no number: the page says that it costs nothing more.
            let write = |p: EntryPrice| match p.write {
                1.0 => vec!["no separate cache write charge".to_owned()],
                times => vec![format!("{times}x"), format!("{times} times")],
            };
            let numbers = [
                ("atLeastMinutes", c.at_least_minutes.filter(|_| stated).map(time)),
                ("atMostMinutes", c.at_most_minutes.filter(|_| stated).map(time)),
                ("minTokens", c.min_tokens.map(|n| vec![n.to_string()])),
                ("price.write", c.price.filter(|p| p.documented_write).map(write)),
            ];
            for (field, spelled) in numbers.into_iter().filter_map(|(field, spelled)| Some((field, spelled?))) {
                if !c.sources.iter().any(|s| says(&s.quote, &spelled)) {
                    unquoted.push(format!("{} {field}: {}", c.id, spelled.join(" / ")));
                }
            }
        }
        let missing = unquoted.join("\n");
        assert!(unquoted.is_empty(), "add the page's words to `sources`, or write null, for\n{missing}");
    }

    #[test]
    fn a_number_is_read_whole() {
        let has = |quote: &str, n: &str| says(quote, &[n.to_owned()]);
        assert!(has("A minimum of 1,024 tokens in length.", "1024") && has("range from 512 to 4,096 tokens", "512"));
        assert!(!has("at least 1512 tokens", "512") && !has("5120 tokens", "512") && !has("1.512 tokens", "512"));
        let kept = |quote: &str, minutes: u32| says(quote, &time(minutes));
        assert!(kept("the default 5-minute caching", 5) && kept("a five-minute lifetime", 5) && !kept("15 minutes", 5));
        assert!(kept("within one hour", 60) && kept("the 24-hour expiration", 1440) && kept("The default is 30m;", 30));
    }

    /// Lists them too, for whoever checked the facts again: `cargo test -p codync-mem recommended_time -- --nocapture`.
    #[test]
    fn every_cache_has_a_recommended_time_and_size() {
        for c in file().caches {
            let id = c.id.as_str();
            let cache = SCAN.caches.iter().find(|known| known.id == c.id).expect("the same file");
            let when = When::recommended(cache.ttl());
            println!("{id}: {when:?}, from {} tokens on", cache.pays_from());
            assert_eq!(when == When::Unknown, c.evidence == Evidence::Unstated, "{id}: {:?}", cache.ttl());
            if let Some(price) = c.price {
                assert!(price.model.contains('/'), "{id}: {} is no models.dev provider/model", price.model);
                assert!(price.read > 0.0 && price.read < price.write && price.write <= price.output, "{id}");
                assert!(cache.price.and_then(Price::pays_from).is_some(), "{id}: compacting never pays");
                // Read by tools/prompt-caches.mjs, not by the rules.
                let _ = price.documented_write;
            }
        }
    }

    #[test]
    fn the_recommended_size_is_the_one_that_saved_most_where_it_was_measured() {
        for m in file().measured {
            let id = m.cache.as_str();
            let cache = SCAN.caches.iter().find(|c| c.id == m.cache).unwrap_or_else(|| panic!("no cache {id}"));
            assert!(date(&m.from).is_some() && date(&m.from) < date(&m.to), "{id}: from {} to {}", m.from, m.to);
            assert!(!m.source.trim().is_empty() && !m.note.trim().is_empty(), "{id}: whose use, and what was counted");
            assert!(m.cold_returns > 0 && m.tokens_rewritten > 0, "{id}: nothing to save");
            assert!(m.compacted.iter().all(|c| c.unused <= c.times), "{id}");
            let best = m.compacted.iter().max_by(|a, b| a.usd_per_week.total_cmp(&b.usd_per_week));
            assert_eq!(best.map(|c| c.tokens), Some(cache.pays_from()), "{id}: look at both again");
        }
    }

    #[test]
    fn an_agents_routes_are_for_its_plan_and_for_what_its_variables_lead_to() {
        let File { routes, agents, .. } = file();
        for agent in &agents {
            let id = agent.id.as_str();
            let mut led: HashSet<Reached> = agent.sign_ins.iter().map(|s| s.access).collect();
            if !led.is_empty() {
                led.insert(Reached::Subscription);
            }
            let routed = routes.iter().filter(|r| r.agents.contains(&agent.id)).filter_map(|r| r.access);
            assert_eq!(routed.collect::<HashSet<_>>(), led, "{id}");
            for name in agent.sign_ins.iter().map(|s| &s.variable) {
                assert!(!name.is_empty() && name.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'), "{id}: {name}");
            }
        }
    }

    #[test]
    fn a_sign_in_is_read_off_the_names_an_agent_starts_with() {
        let with = |agent: &str, names: &[&str]| access(agent, |name| names.contains(&name));
        assert_eq!(with("claude", &[]), Some(Access::Subscription));
        assert_eq!(with("claude", &["ANTHROPIC_API_KEY"]), Some(Access::Api));
        assert_eq!(
            with("claude", &["ANTHROPIC_API_KEY", "CLAUDE_CODE_USE_BEDROCK"]),
            Some(Access::Bedrock),
            "the cloud it is told to use, whatever key is there"
        );
        assert_eq!(with("claude", &["GEMINI_API_KEY"]), Some(Access::Subscription), "another agent's");
        assert_eq!(with("gemini", &["GEMINI_API_KEY"]), Some(Access::Api));
        assert_eq!(with("codex", &["OPENAI_API_KEY"]), None, "the same cache either way");
        assert_eq!(with("opencode", &["ANTHROPIC_API_KEY"]), None, "its model says whose cache it is");
    }

    #[test]
    fn every_route_leads_to_a_cache_reached_that_way_and_none_hides_another() {
        let File { caches, routes, .. } = file();
        for (at, route) in routes.iter().enumerate() {
            let label = format!("{:?} {:?} {:?}", route.agents, route.access, route.models);
            assert!(!route.agents.is_empty(), "{label}: whose?");
            let cache = caches.iter().find(|c| c.id == route.cache);
            let cache = cache.unwrap_or_else(|| panic!("{label}: no cache {}", route.cache));
            assert!(route.access.is_none_or(|a| cache.reached.contains(&a)), "{label}: {} isn't", cache.id);
            for model in &route.models {
                assert_eq!(*model, model.to_lowercase(), "{label}: ids are compared in lower case");
            }
            // Every agent and pattern of it is reached: no earlier route takes it whole.
            let whole = [String::from("*")];
            let models = if route.models.is_empty() { &whole[..] } else { &route.models };
            for (agent, model) in route.agents.iter().flat_map(|a| models.iter().map(move |m| (a, m))) {
                let earlier = routes[..at].iter().find(|earlier| {
                    earlier.agents.contains(agent)
                        && (earlier.access.is_none() || earlier.access == route.access)
                        && (earlier.models.is_empty() || earlier.models.iter().any(|e| fits(e, model)))
                });
                assert!(earlier.is_none(), "{label}: {agent} never gets here for {model}");
            }
        }
    }

    #[test]
    fn a_pattern_fits_the_agents_own_ids() {
        assert!(fits("anthropic/*", "anthropic/claude-opus-5-6") && !fits("anthropic/*", "openrouter/anthropic/x"));
        assert!(fits("*claude*", "openrouter/anthropic/claude-sonnet-5-6") && fits("*claude*", "claude"));
        assert!(fits("*/gpt-6*", "openai/gpt-6.3-astra") && !fits("*/gpt-6*", "gpt-6.3-astra"));
        assert!(fits("a*b*c", "a-b-b-c") && !fits("a*b*c", "a-c"));
        assert!(fits("kimi", "kimi") && !fits("kimi", "kimi-k3"));
    }

    #[test]
    fn a_large_conversation_pays_for_its_summary_where_writing_costs_more_than_reading() {
        let hour = Price { read: 0.05, write: 2.0, output: 5.0 };
        assert_eq!(hour.pays_from(), Some(100_000), "less is quick to read again, whatever the price");
        let dear_output = Price { read: 0.1, write: 1.0, output: 8.0 };
        assert_eq!(dear_output.pays_from(), Some(130_000));
        assert_eq!(Price { read: 1.0, write: 1.0, output: 5.0 }.pays_from(), None, "nothing cached to save");
    }

    #[test]
    fn the_two_agents_codync_adapts_are_known_without_their_model() {
        let ttl = |agent: &str, access: Option<Access>| find(agent, access, None).map(PromptCache::ttl);
        let exact = |ms| Some(CacheTtl::exact(ms, Source::Default));
        assert_eq!(ttl("claude", Some(Access::Subscription)), exact(CacheTtl::ONE_HOUR));
        for paid in [Access::Api, Access::Bedrock, Access::Vertex, Access::Foundry] {
            assert_eq!(ttl("claude", Some(paid)), exact(CacheTtl::FIVE_MINUTES), "{paid:?}");
        }
        let half_hour = CacheTtl::between(30 * 60_000, Some(CacheTtl::ONE_DAY), Source::Default);
        assert_eq!(ttl("codex", None), Some(half_hour), "a plan and a key get the same");
        assert_eq!(ttl("no-such-agent", None), None);
    }
}
