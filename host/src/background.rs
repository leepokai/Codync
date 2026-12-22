//! Background services started alongside the host API, and whether the host starts agents on its own clock.

use crate::environment::Environment;
use crate::remote::{claim, managed, relay};
use crate::{hub::Hub, market, screen, service, update, usage, voice};
use codync_agent::registry;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;

/// Whether the host starts agents on its own clock, with nobody asking: the lead's check-in, dreaming on a bot gone
/// quiet or once a day, compacting an idle chat. A test's host doesn't, so a test never starts one on the user's own
/// login. What someone asked for runs there too: a routine they made, *Run now*, a new session's dream. A test of the
/// clock itself turns it on (`CODYNC_BUILT_IN_SCHEDULES=on`), its bots on a scripted agent first.
pub fn built_in_schedules() -> bool {
    std::env::var("CODYNC_BUILT_IN_SCHEDULES").is_ok_and(|value| value == "on")
        || !tests_host(Environment::current(), &service::data_dir(), &service::home())
}

/// Whether a host of `environment` on `data` is a test's: a development build on data of its own (a worktree's sandbox,
/// an end-to-end test's), not the installed Codync Dev's.
fn tests_host(environment: Environment, data: &Path, home: &Path) -> bool {
    environment == Environment::Dev && data != home.join(environment.data_folder())
}

/// Starts the host's background work, the host listening on `bind`. Answers the tasks that run the computer's agent CLIs, for [`stop_agent_checks`].
pub fn start(hub: &Arc<Hub>, bind: std::net::IpAddr) -> JoinSet<()> {
    // First: the lists of agents below (the lead bot's default one) wait for its first download.
    tokio::spawn(registry::refresh_loop({
        let hub = hub.clone();
        move |outcome| crate::analytics::agent_registry_missing(&hub, outcome)
    }));
    registry::report_installs({
        let hub = hub.clone();
        move |installed| crate::analytics::agent_build_installed(&hub, &installed)
    });
    if !hub.built_in_schedules() {
        tracing::info!(
            "a test's host: no check-in, dreaming or idle compaction on its own clock (CODYNC_BUILT_IN_SCHEDULES=on runs them)"
        );
    }
    tokio::spawn({
        let hub = hub.clone();
        async move {
            if let Err(error) = crate::chat::lead::ensure(&hub).await {
                tracing::error!(error = format!("{error:#}"), "couldn't make the lead bot");
            }
        }
    });
    tokio::spawn(remark_agent_skills(hub.clone()));
    tokio::spawn(crate::logging::rotate_loop(hub.clone()));
    tokio::spawn(crate::icons::cleanup_loop(hub.clone()));
    tokio::spawn(market::refresh_first_page());
    tokio::spawn(market::automatic_loop(hub.clone()));
    tokio::spawn(voice::refresh_loop(hub.clone()));
    tokio::spawn(crate::chat::calls::sweep_loop(hub.clone()));
    tokio::spawn(crate::chat::team::expire_loop(hub.clone()));
    tokio::spawn(crate::agent::bot::recall_sweep_loop(hub.clone()));
    tokio::spawn(crate::dev_servers::scan_loop(hub.clone()));
    let mut agent_checks = JoinSet::new();
    agent_checks.spawn({
        let hub = hub.clone();
        async move { market::agent_sign_in::refresh(&hub).await }
    });
    agent_checks.spawn(usage::poll(hub.clone()));
    agent_checks.spawn(crate::agent::auth::warm_models(hub.clone()));
    tokio::spawn(update::automatic_loop(hub.clone()));
    tokio::spawn(update::release_watch());
    tokio::spawn(screen::serve_helpers(hub.clone()));
    tokio::spawn(screen::watch_capabilities(hub.clone()));
    tokio::spawn(relay::run(hub.clone()));
    tokio::spawn(claim::run_ticket(hub.clone()));
    tokio::spawn(managed::sleep_loop(hub.clone()));
    tokio::spawn(managed::on_start(hub.clone()));
    // One that listens on this computer alone has no address a phone could dial.
    if !bind.is_loopback() {
        tokio::spawn(crate::remote::discovery::run(hub.clone()));
    }
    #[cfg(target_os = "linux")]
    tokio::spawn(screen::supervise_linux_helper(hub.clone()));
    agent_checks
}

/// Ends the running agent CLI checks: the host leaves with `process::exit`, which never drops a task's child process,
/// and a `claude -p /usage` left behind holds on to its memory for as long as it runs. A sign-in check another task
/// started (an API call's, a bot start's) ends too.
// ponytail: a usage reading an API call started (`usage`) can still outlive the host; track those too if one shows up
// in practice.
pub async fn stop_agent_checks(mut tasks: JoinSet<()>) {
    // A slow shutdown must not hold up the exit.
    let _ = tokio::time::timeout(Duration::from_secs(1), tasks.shutdown()).await;
    codync_agent::backends::end_checks(Duration::from_secs(1)).await;
}

/// Marks the agent skills in saved command lists again, and tells the apps about the chats whose list changed.
async fn remark_agent_skills(hub: Arc<Hub>) {
    let blocking = hub.clone();
    let remarked =
        match tokio::task::spawn_blocking(move || crate::agent::bot::remark_agent_skills(&blocking.store)).await {
            Ok(remarked) => remarked,
            Err(error) => {
                tracing::error!(
                    error = format!("{error:#}"),
                    "couldn't mark the agent skills in saved command lists again"
                );
                return;
            }
        };
    let plugin = &remarked.plugin;
    if plugin.skills + plugin.commands + plugin.unknown > 0 {
        crate::analytics::plugin_skills_checked(&hub, plugin.skills, plugin.commands, plugin.unknown);
    }
    if remarked.bots.is_empty() {
        return;
    }
    tracing::info!(
        bots = remarked.bots.len(),
        marked = remarked.marked,
        unmarked = remarked.unmarked,
        "marked the agent skills in saved command lists again"
    );
    crate::analytics::agent_skills_remarked(&hub, remarked.bots.len(), remarked.marked, remarked.unmarked);
    for id in &remarked.bots {
        hub.emit_bot(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_development_build_on_data_of_its_own_is_a_tests_host() {
        let tests = |environment, data| tests_host(environment, Path::new(data), Path::new("/home/ann"));
        assert!(tests(Environment::Dev, "/home/ann/.codync-dev-fix-login"), "a worktree's sandbox");
        assert!(tests(Environment::Dev, "/tmp/codync-routines-e2e-1"), "an end-to-end test's");
        assert!(!tests(Environment::Dev, "/home/ann/.codync-dev"), "the installed Codync Dev");
        assert!(!tests(Environment::Main, "/home/ann/.codync"));
        assert!(!tests(Environment::Main, "/srv/codync"), "a released Codync the user keeps elsewhere");
    }

    #[tokio::test]
    async fn a_list_an_older_host_saved_reaches_the_apps_with_its_skill_marked() {
        let hub = crate::chat::calls::context::tests::hub();
        let project = std::env::temp_dir().join(format!("codync-remark-{}", uuid::Uuid::new_v4()));
        let file = project.join(".claude/skills/tidy/SKILL.md");
        std::fs::create_dir_all(file.parent().expect("a skill's folder")).unwrap();
        std::fs::write(&file, "---\nname: tidy\n---\n").unwrap();
        let cfg = crate::chat::calls::context::tests::bot("b", "Ann", &project.to_string_lossy());
        hub.store.save_bot(&cfg).unwrap();
        let old = json!({"agent": "claude", "commands": [{"name": "tidy"}]});
        hub.store.kv_set("agent.commands.b", &old.to_string()).unwrap();
        let mut events = hub.events.subscribe();
        remark_agent_skills(hub.clone()).await;
        let event = events.try_recv().expect("the bot goes out");
        assert_eq!((&event["type"], &event["bot"]["id"]), (&json!("bot"), &json!("b")));
        assert_eq!(event["bot"]["agentCommands"][0]["skill"], json!(true), "{event}");
        let _ = std::fs::remove_dir_all(&project);
    }
}
