//! Which agents' usage this computer reads and shows.
//!
//! An agent shows when a bot here runs it, as its own agent or a fallback, unless the user said
//! otherwise in the Usage screen. Reading follows the same list: an agent nobody runs or asked
//! for is never started and its saved login never read. One hidden while a bot still runs it keeps
//! being read, because background work and fallbacks go by its limits.

use super::Window;
use super::reading::ProfileApp;
use crate::LockExt;
use crate::agent::CODEX_CLIENT;
use crate::agent::login_profiles;
use crate::hub::Hub;
use crate::store::Store;
use anyhow::{Context, Result};
use codync_agent::backends;
use codync_agent::usage::{
    Outcome, amp, antigravity, auggie, claude, codex, copilot, cursor, grok, hermes, junie, kilo, kimi, kiro, omp,
    opencode, vibe,
};
use futures::FutureExt;
use futures::future::BoxFuture;
use serde::Serialize;
use std::collections::HashSet;

/// An agent the apps can list in the Usage screen's chooser.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    /// The agent's ACP registry id, which its logo goes by. Without one, its `id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub registry: Option<&'static str>,
    pub shown: bool,
}

type ReadFromCli = fn(Vec<(String, String)>) -> BoxFuture<'static, Option<Vec<Window>>>;
type ReadFromApp = for<'a> fn(&'a Hub, &'a str, Vec<(String, String)>) -> BoxFuture<'a, Option<Vec<Window>>>;

#[derive(Clone, Copy)]
pub(super) enum ProfileRead {
    Cli(ReadFromCli),
    App(ReadFromApp),
}

pub(super) struct Reader {
    /// The agent's harness id (`backends::HARNESSES`), which also names it.
    pub(super) id: &'static str,
    pub(super) source: &'static str,
    /// Something to read without the agent's CLI: an app's saved login or quota file.
    pub(super) found_without_cli: Option<fn() -> bool>,
    pub(super) read: for<'a> fn(&'a Hub) -> BoxFuture<'a, Outcome>,
    /// The same reading for a login profile, given the variables that point the agent's CLI at the profile's
    /// folder. Without one, the agent's login profiles list with no reading.
    pub(super) read_profile: Option<ProfileRead>,
}

fn blocking(read: fn() -> Option<Vec<Window>>) -> BoxFuture<'static, Outcome> {
    Box::pin(async move { tokio::task::spawn_blocking(read).await.ok().flatten().into() })
}

/// Every agent the host can read, in the order the chooser lists them.
pub(super) const READERS: &[Reader] = &[
    Reader {
        id: "claude",
        source: "claude",
        found_without_cli: None,
        read: |_| Box::pin(claude::collect(Vec::new()).map(Outcome::from)),
        read_profile: Some(ProfileRead::Cli(|env| Box::pin(claude::collect(env)))),
    },
    Reader {
        id: "codex",
        source: "Codex CLI",
        found_without_cli: None,
        read: |_| Box::pin(codex::collect(Vec::new(), CODEX_CLIENT).map(Outcome::from)),
        read_profile: Some(ProfileRead::Cli(|env| Box::pin(codex::collect(env, CODEX_CLIENT)))),
    },
    Reader {
        id: "antigravity",
        source: "antigravity",
        found_without_cli: None,
        read: |hub| {
            let gemini_home = antigravity_gemini_home(hub);
            Box::pin(async move { antigravity::collect(hub, gemini_home.as_deref()).await.into() })
        },
        read_profile: Some(ProfileRead::App(|hub, profile, env| Box::pin(antigravity_profile(hub, profile, env)))),
    },
    Reader {
        id: "cursor",
        source: "Cursor",
        found_without_cli: Some(cursor::login_saved),
        read: |_| Box::pin(cursor::collect().map(Outcome::from)),
        read_profile: None,
    },
    Reader {
        id: "copilot",
        source: "Copilot CLI",
        found_without_cli: None,
        read: |hub| Box::pin(copilot::collect(hub, || copilot_held(hub))),
        read_profile: None,
    },
    Reader {
        id: "grok",
        source: "Grok CLI",
        found_without_cli: None,
        read: |hub| Box::pin(grok::collect(hub).map(Outcome::from)),
        read_profile: None,
    },
    Reader {
        id: "amp",
        source: "amp usage",
        found_without_cli: None,
        read: |_| Box::pin(amp::collect().map(Outcome::from)),
        read_profile: None,
    },
    Reader {
        id: "auggie",
        source: "auggie account status",
        found_without_cli: None,
        read: |hub| Box::pin(auggie::collect(hub).map(Outcome::from)),
        read_profile: None,
    },
    Reader {
        id: "hermes",
        source: "hermes usage",
        found_without_cli: None,
        read: |hub| Box::pin(hermes::collect(hub).map(Outcome::from)),
        read_profile: None,
    },
    Reader {
        id: "junie",
        source: "JetBrains IDE",
        found_without_cli: Some(junie::quota_saved),
        read: |_| blocking(junie::collect),
        read_profile: None,
    },
    Reader {
        id: "kilo",
        source: "kilo profile",
        found_without_cli: None,
        read: |hub| Box::pin(kilo::collect(hub).map(Outcome::from)),
        read_profile: None,
    },
    Reader {
        id: "kimi",
        source: "kimi",
        found_without_cli: None,
        read: |_| blocking(kimi::collect),
        read_profile: None,
    },
    Reader {
        id: "kiro",
        source: "kiro-cli",
        found_without_cli: None,
        read: |_| Box::pin(kiro::collect().map(Outcome::from)),
        read_profile: None,
    },
    Reader {
        id: "vibe",
        source: "vibe logs",
        found_without_cli: None,
        read: |_| blocking(vibe::collect),
        read_profile: None,
    },
    Reader {
        id: "omp",
        source: "omp usage",
        found_without_cli: None,
        read: |_| Box::pin(omp::collect().map(Outcome::from)),
        read_profile: None,
    },
    Reader {
        id: "opencode",
        source: "opencode database",
        found_without_cli: None,
        read: |_| blocking(opencode::collect),
        read_profile: None,
    },
];

impl Reader {
    /// The agent's name, as every screen calls it.
    pub(super) fn name(&self) -> &'static str {
        backends::harness(self.id).expect("every usage reader is a known harness").name
    }
}

/// `profile`'s quota, read with the agent started on that profile; `env` points the agent at the profile's folder.
async fn antigravity_profile(hub: &Hub, profile: &str, env: Vec<(String, String)>) -> Option<Vec<Window>> {
    let slot =
        env.into_iter().find(|(name, _)| name == "GEMINI_HOME").map(|(_, value)| std::path::PathBuf::from(value));
    antigravity::collect_profile(&ProfileApp::new(hub, profile), profile, slot.as_deref()).await
}

/// The `GEMINI_HOME` saved for the agent, if any.
fn antigravity_gemini_home(hub: &Hub) -> Option<std::path::PathBuf> {
    crate::agent::auth::saved_value(&hub.store, "antigravity", "GEMINI_HOME")
        .inspect_err(|e| tracing::warn!(error = format!("{e:#}"), "couldn't read Antigravity's saved GEMINI_HOME"))
        .ok()
        .flatten()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
}

/// Whether Copilot's last reading is still held: its reader skips between server starts.
fn copilot_held(hub: &Hub) -> bool {
    hub.usage.locked().providers.iter().any(|provider| provider.id == "copilot")
}

/// The order the user arranged the agents in, as ids.
const ORDER_KEY: &str = "usage.order";

fn arranged(store: &Store) -> Vec<String> {
    let Some(saved) = store.kv_get(ORDER_KEY) else { return Vec::new() };
    serde_json::from_str(&saved).unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't read the usage order");
        Vec::new()
    })
}

pub(super) fn reader(id: &str) -> Result<&'static Reader> {
    READERS.iter().find(|reader| reader.id == id).context("unknown usage service")
}

fn choice_key(id: &str) -> String {
    format!("usage.shown.{id}")
}

/// What the user chose for `id`, when they did.
fn chosen(store: &Store, id: &str) -> Option<bool> {
    store.kv_get(&choice_key(id)).map(|value| value == "1")
}

/// `id`'s ACP registry entry, when it has one.
pub(super) fn registry(id: &str) -> Option<&'static str> {
    backends::harness(id).and_then(|harness| harness.registry)
}

/// The agents this computer's bots run, by their readers' ids.
fn used_agents(store: &Store) -> HashSet<&'static str> {
    let bots = store.bots().unwrap_or_else(|error| {
        tracing::warn!(error = format!("{error:#}"), "couldn't list the bots for their usage");
        Vec::new()
    });
    bots.iter()
        .filter(|bot| !bot.deleted)
        .flat_map(|bot| {
            let c = &bot.config;
            std::iter::once(c.backend.as_str()).chain(c.fallback_steps().map(|step| step.backend.as_str()))
        })
        .filter_map(|backend| backends::harness_of(backend).map(|harness| harness.id))
        .collect()
}

/// Whether the agent gets read: a bot runs it, or the user asked for it.
fn wanted(id: &str, used: &HashSet<&str>, store: &Store) -> bool {
    used.contains(id) || chosen(store, id) == Some(true)
}

/// Whether the chooser lists it: there is something on this computer to read it from.
fn listed(reader: &Reader, used: &HashSet<&str>, store: &Store, held: &HashSet<&str>) -> bool {
    wanted(reader.id, used, store)
        || held.contains(reader.id)
        || backends::installed(reader.id)
        || reader.found_without_cli.is_some_and(|found| found())
}

/// Every reader this computer should run.
pub(super) fn wanted_readers(store: &Store) -> Vec<&'static Reader> {
    let used = used_agents(store);
    READERS.iter().filter(|reader| wanted(reader.id, &used, store)).collect()
}

/// The wanted readers with no reading yet, of the default login or of a login profile they can read. An agent
/// listed only for its login profiles hasn't had its default login read.
pub(super) fn unread_readers(hub: &Hub) -> Vec<&'static Reader> {
    let wanted = wanted_readers(&hub.store);
    let usage = hub.usage.locked();
    let read = |reader: &Reader| {
        usage.providers.iter().find(|provider| provider.id == reader.id).is_some_and(|provider| {
            provider.checked.asked()
                && (reader.read_profile.is_none() || provider.login_profiles.iter().all(|row| row.checked.asked()))
        })
    };
    wanted.into_iter().filter(|reader| !read(reader)).collect()
}

fn held_readings(hub: &Hub) -> HashSet<&'static str> {
    hub.usage.locked().providers.iter().map(|provider| provider.id).collect()
}

/// Brings the chooser's list up to date and drops readings nobody wants any more. One at a time: a sync that read the
/// settings before a change can't land after the sync that change made.
pub(super) fn sync(hub: &Hub) {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = ONE_AT_A_TIME.locked();
    let store = &hub.store;
    let used = used_agents(store);
    // The database and the disk stay outside the usage lock: a reading landing meanwhile is kept.
    let held = held_readings(hub);
    let mut services: Vec<Service> = READERS
        .iter()
        .filter(|reader| listed(reader, &used, store, &held))
        .map(|reader| Service {
            id: reader.id,
            name: reader.name(),
            registry: registry(reader.id),
            shown: chosen(store, reader.id).unwrap_or_else(|| used.contains(reader.id)),
        })
        .collect();
    // Stable: an agent the order doesn't name follows the others, in the readers' order.
    let order = arranged(store);
    services.sort_by_key(|service| order.iter().position(|id| id == service.id).unwrap_or(usize::MAX));
    let keep: Vec<&Reader> = READERS.iter().filter(|reader| wanted(reader.id, &used, store)).collect();
    let logins: Vec<_> = keep.iter().map(|reader| (*reader, login_profiles::usage_rows(store, reader.id))).collect();
    hub.update_usage(|usage| {
        usage.services = services;
        usage.providers.retain(|provider| keep.iter().any(|reader| reader.id == provider.id));
        for (reader, (default, rows)) in logins {
            usage.list_login_profiles(reader, default, rows);
        }
    });
}

fn changed(hub: &Hub) {
    sync(hub);
    if !unread_readers(hub).is_empty() {
        hub.usage_wake.notify_one();
    }
}

/// A bot was added, removed or moved to other agents.
pub fn bots_changed(hub: &Hub) {
    changed(hub);
}

/// A login profile was removed, renamed, signed in or out, or the default logins' names were looked up again: the
/// rows under its agent follow, and a new one is read right away.
pub fn login_profiles_changed(hub: &Hub) {
    changed(hub);
}

/// The user's choice for one agent.
pub fn set_shown(hub: &Hub, id: &str, shown: bool) -> Result<()> {
    hub.store.kv_set(&choice_key(reader(id)?.id), if shown { "1" } else { "0" })?;
    changed(hub);
    Ok(())
}

/// The user's order for the agents, which every Usage screen follows.
pub fn set_order(hub: &Hub, ids: &[String]) -> Result<()> {
    for id in ids {
        reader(id)?;
    }
    hub.store.kv_set(ORDER_KEY, &serde_json::to_string(ids)?)?;
    sync(hub);
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{Provider, above};
    use super::*;
    use crate::remote::identity::Identity;
    use crate::store::{BotConfig, Fallback};

    fn near_limit(hub: &Hub, cfg: &BotConfig) -> bool {
        above(hub, cfg, 75.0)
    }

    pub(in crate::usage) fn hub() -> std::sync::Arc<Hub> {
        let dir = std::env::temp_dir().join(format!("codync-usage-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let identity = Identity::load_or_create(&dir).unwrap();
        Hub::new(store, "h".into(), identity, "t".into(), 0)
    }

    fn bot(id: &str, backend: &str, fallback: Option<&str>) -> BotConfig {
        let fallbacks = fallback.map(|backend| Fallback { backend: backend.into(), ..Fallback::default() });
        BotConfig {
            id: id.into(),
            backend: backend.into(),
            fallbacks: fallbacks.into_iter().collect(),
            ..serde_json::from_value(serde_json::json!({"id": id, "name": id})).unwrap()
        }
    }

    fn reading(id: &'static str, percent: f64) -> Provider {
        Provider::new(id, id, "test", vec![Window::new("weekly", "Weekly", percent, None)])
    }

    fn shown(hub: &Hub, id: &str) -> Option<bool> {
        hub.usage.locked().services.iter().find(|service| service.id == id).map(|service| service.shown)
    }

    #[test]
    fn the_users_order_leads_the_list_and_the_readings() {
        let hub = hub();
        hub.store.save_bot(&bot("a", "claude", Some("codex"))).unwrap();
        hub.update_usage(|usage| usage.providers = vec![reading("claude", 1.0), reading("codex", 2.0)]);
        sync(&hub);
        let ids = |usage: &super::super::Usage| usage.services.iter().map(|s| s.id).take(2).collect::<Vec<_>>();
        let providers = |usage: &super::super::Usage| usage.providers.iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(ids(&hub.usage.locked().visible()), ["claude", "codex"]);

        set_order(&hub, &["codex".to_owned()]).unwrap();
        let visible = hub.usage.locked().visible();
        assert_eq!(ids(&visible), ["codex", "claude"], "one it doesn't name follows");
        assert_eq!(providers(&visible), ["codex", "claude"]);

        assert!(set_order(&hub, &["not-an-agent".to_owned()]).is_err());
        assert_eq!(ids(&hub.usage.locked().visible()), ["codex", "claude"], "a refused order changes nothing");
    }

    #[test]
    fn only_the_agents_bots_run_are_shown_and_read_by_default() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "antigravity", Some("codex"))).unwrap();
        // A registry id is the same agent.
        hub.store.save_bot(&bot("b2", "claude-acp", None)).unwrap();
        hub.store.save_bot(&bot("gone", "cursor", None)).unwrap();
        hub.store.delete_bot("gone").unwrap();
        sync(&hub);
        assert_eq!(shown(&hub, "antigravity"), Some(true));
        assert_eq!(shown(&hub, "codex"), Some(true), "a fallback counts");
        assert_eq!(shown(&hub, "claude"), Some(true));
        assert_ne!(shown(&hub, "cursor"), Some(true), "no bot runs Cursor");
        let read: Vec<_> = wanted_readers(&hub.store).iter().map(|reader| reader.id).collect();
        assert_eq!(read, ["claude", "codex", "antigravity"], "Cursor's saved login is left alone");
    }

    #[test]
    fn hiding_an_agent_a_bot_runs_keeps_reading_it_for_its_limits() {
        let hub = hub();
        hub.store.save_bot(&bot("b1", "codex", None)).unwrap();
        hub.update_usage(|usage| usage.providers = vec![reading("codex", 90.0)]);
        set_shown(&hub, "codex", false).unwrap();
        assert_eq!(shown(&hub, "codex"), Some(false));
        assert_eq!(hub.usage.locked().visible().providers, []);
        assert!(near_limit(&hub, &bot("b1", "codex", None)), "background work still goes by its limits");
        assert_eq!(wanted_readers(&hub.store).len(), 1);
    }

    #[test]
    fn turning_an_agent_on_reads_it_without_a_bot_and_off_drops_its_reading() {
        let hub = hub();
        set_shown(&hub, "cursor", true).unwrap();
        assert_eq!(shown(&hub, "cursor"), Some(true));
        assert_eq!(unread_readers(&hub).len(), 1, "it gets read right away");
        hub.update_usage(|usage| usage.providers.push(reading("cursor", 10.0)));
        assert_eq!(hub.usage.locked().visible().providers.len(), 1);
        set_shown(&hub, "cursor", false).unwrap();
        assert_eq!(hub.usage.locked().providers, [], "no stale reading stays behind");
        assert!(wanted_readers(&hub.store).is_empty());
    }

    #[test]
    fn a_signed_in_account_login_profile_is_listed_under_its_agent_and_read_right_away() {
        use super::super::Reading;
        let hub = hub();
        hub.store.save_bot(&bot("b1", "claude", None)).unwrap();
        login_profiles::tests::insert(&hub.store, &[("a1", "claude"), ("c1", "codex")]);
        sync(&hub);
        assert_eq!(hub.usage.locked().providers, [], "a signed-out one has nothing to ask");
        login_profiles::note_signed_in(&hub.store, "a1", true);
        login_profiles::note_signed_in(&hub.store, "c1", true);
        sync(&hub);
        let rows = |hub: &Hub| {
            let usage = hub.usage.locked().visible();
            usage.providers.iter().flat_map(|p| p.login_profiles.iter().map(|row| row.id.clone())).collect::<Vec<_>>()
        };
        assert_eq!(rows(&hub), ["a1"], "Codex isn't wanted here, so its profile isn't read");
        let claude = reader("claude").unwrap();
        hub.update_usage(|usage| usage.land(claude, "claude", Some("a1"), Reading::Unknown));
        assert_eq!(unread_readers(&hub).len(), 1, "listed for its profile, the default login is still unread");
        hub.update_usage(|usage| usage.providers[0].login_profiles[0].checked.failed_at = None);
        hub.update_usage(|usage| {
            usage.land(claude, "claude", None, Reading::All(vec![Window::new("w", "W", 1.0, None)]));
        });
        assert_eq!(unread_readers(&hub).len(), 1, "the profile is still unread");
        hub.update_usage(|usage| usage.land(claude, "claude", Some("a1"), Reading::Unknown));
        assert!(unread_readers(&hub).is_empty());
        login_profiles::note_signed_in(&hub.store, "a1", false);
        sync(&hub);
        assert_eq!(rows(&hub), Vec::<String>::new());
    }

    #[test]
    fn background_work_and_rests_go_by_the_login_the_bot_runs_on() {
        use crate::agent::fallback::rest::reset_time;
        let hub = hub();
        hub.store.save_bot(&bot("b1", "claude", None)).unwrap();
        login_profiles::tests::insert(&hub.store, &[("a1", "claude")]);
        login_profiles::note_signed_in(&hub.store, "a1", true);
        sync(&hub);
        let now = crate::store::now_ms();
        let resets = now / 1000 + 3600;
        let statusline = |profile, percent| {
            let five_hour = serde_json::json!({"used_percentage": percent, "resets_at": resets});
            super::super::ingest_statusline(
                &hub,
                profile,
                &serde_json::json!({"rate_limits": {"five_hour": five_hour}}),
            );
        };
        statusline(None, 10);
        statusline(Some("a1"), 91);
        let on_profile = BotConfig { login_profile: Some("a1".into()), ..bot("b2", "claude", None) };
        assert!(near_limit(&hub, &on_profile));
        assert!(!near_limit(&hub, &bot("b1", "claude", None)), "the default login has room");
        let reset = |profile| reset_time(&hub.usage.locked(), "claude", profile, None, now);
        assert_eq!(reset(Some("a1")), None, "not used up yet");
        statusline(Some("a1"), 100);
        assert_eq!(reset(Some("a1")), Some(resets * 1000));
        assert_eq!(reset(None), None);
        let own = hub.usage.locked().windows("claude", None).map(|windows| windows[0].percent);
        assert_eq!(own, Some(10.0), "the default login's own numbers stay");
    }

    /// Greptile on #516: between reads Copilot's reader skips on purpose, which mustn't land as a failure and mark
    /// its numbers out of date.
    #[tokio::test]
    async fn waiting_between_reads_isnt_a_failure() {
        static SKIPS: Reader = Reader {
            id: "copilot",
            source: "Copilot CLI",
            found_without_cli: None,
            read: |_| Box::pin(async { Outcome::Skipped }),
            read_profile: None,
        };
        let hub = hub();
        let windows = vec![Window::new("premium_interactions", "Premium requests", 10.0, None)];
        hub.usage.locked().providers.push(Provider::new("copilot", "Copilot", "copilot", windows.clone()));
        super::super::read(&hub, vec![&SKIPS], super::super::Asked::ByTimer).await;
        let usage = hub.usage.locked();
        let copilot = usage.providers.iter().find(|provider| provider.id == "copilot").unwrap();
        assert_eq!(copilot.checked.failed_at, None, "a skip, not a failure");
        assert_eq!(copilot.windows, windows, "what it read stands");
    }

    /// #1873: Codex named a reset days away, then gave the usage back the next day.
    #[tokio::test]
    async fn a_limit_reset_early_brings_the_agent_and_the_turn_that_waited_for_it_back() {
        use crate::agent::fallback::{Reason, resend, rest};
        const HOUR: i64 = 3_600_000;
        fn weekly(percent: f64, resets_in: i64) -> BoxFuture<'static, Outcome> {
            let resets = crate::store::now_ms() + resets_in;
            Box::pin(async move { Outcome::Read(vec![Window::new("primary", "Weekly", percent, Some(resets))]) })
        }
        const fn codex(read: for<'a> fn(&'a Hub) -> BoxFuture<'a, Outcome>) -> Reader {
            Reader { id: "codex", source: "Codex CLI", found_without_cli: None, read, read_profile: None }
        }
        static USED_UP: Reader = codex(|_| weekly(100.0, 120 * HOUR));
        static GIVEN_BACK: Reader = codex(|_| weekly(10.0, 167 * HOUR));
        // As the poll does.
        async fn checked(hub: &std::sync::Arc<Hub>, reader: &'static Reader) {
            super::super::read(hub, vec![reader], super::super::Asked::ByTimer).await;
            rest::retime(&hub.store, &hub.usage.locked(), crate::store::now_ms());
        }

        let hub = hub();
        hub.store.save_bot(&bot("b1", "codex", None)).unwrap();
        let (hit, named) = (crate::store::now_ms() - 60_000, crate::store::now_ms() + 120 * HOUR);
        rest::record(&hub.store, "codex", Reason::UsageLimit, hit, Some(named)).expect("it rests");
        let turn = serde_json::json!({"at": named, "entries": ["e1"], "notices": []});
        hub.store.kv_set_json("fallback.resend.b1", &turn).expect("it waits");

        checked(&hub, &USED_UP).await;
        let rests = || rest::get(&hub.store, "codex", crate::store::now_ms()).is_some();
        assert!(rests() && resend::waits(&hub.store, "b1"), "the limit still holds");
        checked(&hub, &GIVEN_BACK).await;
        assert!(!rests(), "the bot stays on its fallback until the reset Codex had named");
        assert!(!resend::waits(&hub.store, "b1"), "the turn that waited for it goes out now");
    }

    /// A reader whose id is no harness's is unreachable: no bot's `backend` finds it, and its CLI is never seen.
    #[test]
    fn every_reader_is_a_harness() {
        assert_eq!(READERS.iter().map(|reader| reader.id).find(|id| backends::harness(id).is_none()), None);
    }

    #[test]
    fn antigravity_reads_each_login_profile_with_its_own_app() {
        let reader = reader("antigravity").expect("a reader");
        assert!(reader.read_profile.is_some(), "multi-slot Antigravity has no reading yet");
        assert!(matches!(reader.read_profile, Some(ProfileRead::App(_))));
    }

    #[test]
    fn only_a_known_agent_can_be_chosen() {
        let hub = hub();
        assert!(set_shown(&hub, "not-an-agent", true).is_err());
        assert_eq!(hub.store.kv_get(&choice_key("not-an-agent")), None);
    }

    #[test]
    fn antigravity_reads_custom_gemini_home_from_agent_env_vault() {
        let hub = hub();
        assert_eq!(antigravity_gemini_home(&hub), None);
        crate::agent::auth::save_env(
            &hub.store,
            "agent-env:antigravity",
            &[("GEMINI_HOME".to_owned(), Some("  /tmp/custom-gemini  ".to_owned()))],
        )
        .unwrap();
        assert_eq!(antigravity_gemini_home(&hub), Some(std::path::PathBuf::from("/tmp/custom-gemini")));
        crate::agent::auth::save_env(
            &hub.store,
            "agent-env:antigravity",
            &[("GEMINI_HOME".to_owned(), Some("   ".to_owned()))],
        )
        .unwrap();
        assert_eq!(antigravity_gemini_home(&hub), None);
    }
}
