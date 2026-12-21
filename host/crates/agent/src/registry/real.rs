//! The registry's real npm and Python builds, installed and started the way a host does, against the old `npx -y` /
//! `uvx` start (#762). Ignored: it needs the network, npm and uv, and installs real agents, so it runs only in CI's
//! upstream check (`.github/workflows/agent-upstream.yml`), never on a maintainer's computer.

use super::*;
use crate::acp::Acp;
use serde_json::json;

/// The builds checked: Pi's adapter and every Python-only agent of the registry.
const BUILDS: &[&str] = &["pi-acp", "fast-agent", "minion-code"];

/// How long `cmd` takes from its start to its answer to ACP `initialize` (no model is asked).
async fn initialize(cmd: &str, cwd: &Path, env: &[(String, String)]) -> Result<Duration> {
    let began = std::time::Instant::now();
    let (acp, _rx) = Acp::spawn(cmd, &cwd.to_string_lossy(), env)?;
    let answer = tokio::time::timeout(
        Duration::from_mins(3),
        acp.request("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}})),
    )
    .await;
    let elapsed = began.elapsed();
    acp.kill().await;
    answer.context("no answer to initialize")??;
    Ok(elapsed)
}

/// The command a host started before #762.
fn old_cmd(agent: &Value) -> Cmd {
    let d = &agent["distribution"];
    let (runner, entry) = if d["npx"].is_object() { ("npx -y", &d["npx"]) } else { ("uvx", &d["uvx"]) };
    let package = shell::quote(entry["package"].as_str().unwrap_or_default());
    Cmd { program: format!("{}{runner} {package}", env_prefix(&entry["env"])), args: args_of(entry) }
}

#[tokio::test]
#[ignore = "installs real agents: CI's upstream check runs it"]
async fn real_registry_builds_start_from_their_install() {
    let registry = fetch().await.expect("the ACP registry");
    let cwd = std::env::temp_dir().join(format!("codync-real-builds-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&cwd).expect("a folder to start in");
    let mut failures = Vec::new();
    for id in BUILDS {
        let Some(agent) = registry["agents"].as_array().and_then(|a| a.iter().find(|a| a["id"] == *id)).cloned() else {
            failures.push(format!("{id}: no longer in the registry"));
            continue;
        };
        let kind = launch_kind(&agent);
        let began = std::time::Instant::now();
        let cmd = match command(&agent, |_| {}).await {
            Ok(cmd) => cmd,
            Err(e) => {
                failures.push(format!("{id} ({kind:?}): install failed: {e:#}"));
                continue;
            }
        };
        let installed_in = began.elapsed();
        let installed = cmd.program.contains(&*build_dir(&agent).expect("its folder").to_string_lossy());
        let reused = command(&agent, |_| {}).await.is_ok_and(|again| again == cmd);
        // Each way twice, the second timed: the first run of the old way fills npm's or uv's cache, and the second is a
        // start as a host made it every time.
        let old = old_cmd(&agent).acp();
        let _ = initialize(&old, &cwd, &[]).await;
        let _ = initialize(&cmd.acp(), &cwd, &[]).await;
        let (new, old) = (initialize(&cmd.acp(), &cwd, &[]).await, initialize(&old, &cwd, &[]).await);
        println!(
            "{id} {} ({kind:?}): installed in {:.1} s; initialize from the install {}, through {} {}; started as {}",
            agent["version"],
            installed_in.as_secs_f64(),
            new.as_ref().map_or_else(|e| format!("failed: {e:#}"), |t| format!("{:.2} s", t.as_secs_f64())),
            if kind == Some(Launch::Npx) { "npx" } else { "uvx" },
            old.as_ref().map_or_else(|e| format!("failed: {e:#}"), |t| format!("{:.2} s", t.as_secs_f64())),
            cmd.acp(),
        );
        // An agent that doesn't start the old way either (minion-code 0.1.44 exits at once) fails only its install.
        if !installed || !reused || (new.is_err() && old.is_ok()) {
            failures
                .push(format!("{id}: started from its folder {installed}, the same command again {reused}, {new:?}"));
        }
    }
    let _ = std::fs::remove_dir_all(&cwd);
    assert!(failures.is_empty(), "{failures:#?}");
}
