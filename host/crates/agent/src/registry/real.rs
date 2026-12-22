//! The registry's real npm and Python builds, installed and started the way a host does, against the old `npx -y` /
//! `uvx` start (#762). Ignored: it needs the network, npm and uv, and installs real agents, so it runs only in CI's
//! upstream check (`.github/workflows/agent-upstream.yml`), never on a maintainer's computer.

use super::*;
use crate::acp::{Acp, exit_tail};
use serde_json::json;

/// The builds checked: Pi's adapter and every Python-only agent of the registry.
const BUILDS: &[&str] = &["pi-acp", "fast-agent", "minion-code"];

/// Only fixed labels may reach CI. Agent errors can include credentials, paths and prompt text.
fn exit_category(tail: &str) -> &'static str {
    const CAUSES: &[(&str, &str)] = &[
        ("WinError 32]", "sharing violation"),
        ("WinError 5]", "access denied"),
        ("WinError 206]", "path too long"),
        ("WinError 10048]", "address in use"),
        ("database is locked", "database locked"),
        ("PermissionError", "permission denied"),
        ("FileNotFoundError", "file missing"),
        ("FileExistsError", "file exists"),
        ("UnicodeEncodeError", "encoding"),
        ("UnicodeDecodeError", "decoding"),
        ("ImportError", "import"),
        ("ModuleNotFoundError", "missing module"),
        ("ValidationError", "validation"),
        ("OperationalError", "database operation"),
        ("OSError", "OS error"),
        ("RuntimeError", "runtime"),
        ("Traceback (most recent call last)", "other traceback"),
    ];
    // A package, its console shim and its dependencies each point at a different installation failure.
    // Do not echo the missing name: a diagnostic may contain arbitrary agent-controlled text.
    if let Some((_, missing)) = tail.rsplit_once("ModuleNotFoundError: No module named '") {
        return match missing.split(['.', '\'']).next() {
            Some("fast_agent_acp") => "missing ACP entry point",
            Some("fast_agent") => "missing fast-agent implementation",
            Some("acp") => "missing ACP SDK",
            Some("mcp" | "fastmcp" | "mcp_types") => "missing MCP SDK",
            Some("opentelemetry") => "missing OpenTelemetry dependency",
            Some("google") => "missing Google dependency",
            Some("win32api" | "win32com" | "pywintypes" | "win32ctypes" | "win32con" | "win32cred") => {
                "missing Windows bindings"
            }
            Some("setuptools" | "pkg_resources" | "distutils") => "missing packaging tools",
            Some("pydantic" | "pydantic_core" | "pydantic_monty") => "missing Pydantic dependency",
            Some("openai" | "anthropic" | "huggingface_hub") => "missing model SDK",
            Some("yaml" | "ruamel") => "missing YAML dependency",
            Some("rich" | "typer" | "click" | "prompt_toolkit" | "textual") => "missing terminal dependency",
            Some("httpx" | "aiohttp" | "anyio" | "websockets" | "requests") => "missing HTTP dependency",
            Some(name) if name.starts_with('_') => "missing internal module",
            _ => "missing other module",
        };
    }
    if tail.trim().is_empty() {
        return "empty stderr";
    }
    CAUSES.iter().find(|(pattern, _)| tail.contains(pattern)).map_or("other stderr", |(_, label)| label)
}

/// How long `cmd` takes from its start to its answer to ACP `initialize` (no model is asked).
async fn initialize(cmd: &str, cwd: &Path, env: &[(String, String)]) -> Result<Duration, &'static str> {
    let began = std::time::Instant::now();
    let (acp, mut rx) = Acp::spawn(cmd, &cwd.to_string_lossy(), env).map_err(|_| "spawn failed")?;
    let answer = tokio::time::timeout(
        Duration::from_mins(3),
        acp.request("initialize", json!({"protocolVersion": 1, "clientCapabilities": {}})),
    )
    .await;
    let elapsed = began.elapsed();
    let result = match answer {
        Ok(Ok(_)) => Ok(elapsed),
        Err(_) => Err("initialize timed out"),
        Ok(Err(error)) => match exit_tail(&error, &mut rx).await {
            Some(tail) => Err(exit_category(&tail)),
            None => Err("initialize failed without exit detail"),
        },
    };
    acp.kill().await;
    result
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
        let Ok(cmd) = command(&agent, |_| {}).await else {
            failures.push(format!("{id} ({kind:?}): install failed"));
            continue;
        };
        let installed_in = began.elapsed();
        let version = agent["version"]
            .as_str()
            .filter(|v| v.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
            .unwrap_or("unknown");
        let installed = cmd.program.contains(&*build_dir(&agent).expect("its folder").to_string_lossy());
        let reused = command(&agent, |_| {}).await.is_ok_and(|again| again == cmd);
        // Each way twice, the second timed: the first run of the old way fills npm's or uv's cache, and the second is a
        // start as a host made it every time.
        let old = old_cmd(&agent).acp();
        let cold_old = initialize(&old, &cwd, &[]).await;
        let cold_new = initialize(&cmd.acp(), &cwd, &[]).await;
        println!("{id} warm-up: runner {cold_old:?}, install {cold_new:?}");
        let (new, old) = (initialize(&cmd.acp(), &cwd, &[]).await, initialize(&old, &cwd, &[]).await);
        println!(
            "{id} {version} ({kind:?}): installed in {:.1} s; initialize from the install {}, through {} {}",
            installed_in.as_secs_f64(),
            new.as_ref().map_or_else(|e| format!("failed: {e}"), |t| format!("{:.2} s", t.as_secs_f64())),
            if kind == Some(Launch::Npx) { "npx" } else { "uvx" },
            old.as_ref().map_or_else(|e| format!("failed: {e}"), |t| format!("{:.2} s", t.as_secs_f64())),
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

#[tokio::test]
async fn registry_exit_diagnostics_never_echo_child_output() {
    let python = if cfg!(windows) { "python" } else { "python3" };
    let cmd = format!(
        r#"{python} -c "import sys; sys.stdin.readline(); sys.exit('PermissionError: [WinError 32] private')" "#
    );
    let error = initialize(&cmd, Path::new(env!("CARGO_MANIFEST_DIR")), &[]).await.unwrap_err();
    assert_eq!(error, "sharing violation");
    let missing = |name| exit_category(&format!("ModuleNotFoundError: No module named '{name}'"));
    assert_eq!(missing("fast_agent.cli"), "missing fast-agent implementation");
    assert_eq!(missing("fast_agent_acp"), "missing ACP entry point");
    assert_eq!(missing("fast_agent_private"), "missing other module");
    assert_eq!(exit_category("private"), "other stderr");
    assert_eq!(exit_category(""), "empty stderr");
}
