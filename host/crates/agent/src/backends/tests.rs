use super::search_path::TestSearchPath;
use super::*;
use std::collections::HashSet;
use std::path::PathBuf;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("codync-bin-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).expect("create the fixture directory");
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Cleanup must not hide the test result when the directory is already gone.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An executable `name` the lookup can find. Windows only tries `.exe`, `.cmd`, and `.bat`.
fn write_cli(dir: &Path, name: &str) {
    let path = dir.join(if cfg!(windows) { format!("{name}.cmd") } else { name.to_owned() });
    std::fs::write(&path, "#!/bin/sh\n").expect("write the fixture CLI");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mark the fixture executable");
    }
}

#[test]
fn an_installed_cli_comes_before_the_registry_build() {
    let dir = TempDir::new();
    for name in ["codebuddy", "mcode", "cursor-agent"] {
        write_cli(&dir.0, name);
    }
    let _path = TestSearchPath::set(dir.0.clone());
    let builds = ["codebuddy-code", "minimax-code", "cursor"].map(|id| json!({"id": id}));
    registry::set_cache(Some(json!({"agents": builds})));
    let found = [("codebuddy", "codebuddy"), ("minimax", "mcode"), ("cursor", "cursor-agent")]
        .map(|(id, bin)| (id, bin, launch_candidates(id)));
    registry::set_cache(None);
    for (id, bin, candidates) in found {
        let candidates = candidates.expect("an installed CLI can start");
        assert!(
            matches!(&candidates[..], [registry::Candidate::Ready(cmd), registry::Candidate::Build(_)] if cmd.program.contains(bin)),
            "{id}: the installed CLI first, the registry build kept for a CLI too old for ACP"
        );
    }
}

#[test]
fn a_harness_the_registry_also_lists_shows_once() {
    let dir = TempDir::new();
    let _path = TestSearchPath::set(dir.0.clone());
    let agents: Vec<_> =
        HARNESSES.iter().map(|h| h.id).chain(["unknown-agent"]).map(|id| json!({"id": id, "name": id})).collect();
    registry::set_cache(Some(json!({"agents": agents})));
    let listed = list();
    registry::set_cache(None);
    let ids: Vec<_> = listed.iter().filter_map(|b| b["id"].as_str()).collect();
    assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len(), "clients key their lists by id: {ids:?}");
    assert!(ids.contains(&"unknown-agent"), "a registry agent we don't know by name is still offered");
}

#[test]
fn every_harness_is_unique() {
    let ids: HashSet<_> = HARNESSES.iter().map(|h| h.id).collect();
    assert_eq!(ids.len(), HARNESSES.len());
    let bins: Vec<_> = HARNESSES.iter().flat_map(|h| h.bins).collect();
    assert_eq!(bins.iter().collect::<HashSet<_>>().len(), bins.len(), "a CLI belongs to one harness");
}

#[test]
fn workbuddy_session_does_not_prove_sign_in() {
    assert!(!session_proves_sign_in("workbuddy"));
    assert!(session_proves_sign_in("codebuddy"));
}

#[test]
fn workbuddy_starts_its_lite_bundle() {
    let workbuddy = harness("workbuddy").unwrap();
    assert_eq!(workbuddy.local, Some("{bin} --serve --acp"));
    assert!(workbuddy.login.is_none());
    let mut env = vec![("CODEBUDDY_FORCE_LITE_WB_BUNDLE".into(), "0".into())];
    apply_process_env("workbuddy", &mut env);
    assert_eq!(env, vec![("CODEBUDDY_FORCE_LITE_WB_BUNDLE".into(), "0".into())]);
    env.clear();
    apply_process_env("workbuddy", &mut env);
    assert_eq!(env, vec![("CODEBUDDY_FORCE_LITE_WB_BUNDLE".into(), "1".into())]);
    apply_process_env("codebuddy", &mut env);
    assert_eq!(env.len(), 1);
}

#[test]
fn workbuddy_cli_is_not_codebuddy_code() {
    let bundled = "/Applications/WorkBuddy.app/Contents/Resources/app.asar.unpacked/cli/bin/codebuddy";
    assert!(!belongs_to_other("workbuddy", bundled));
    assert!(belongs_to_other("codebuddy", bundled), "the app's CLI is WorkBuddy's, not CodeBuddy Code's");
    assert!(belongs_to_other("workbuddy", "/opt/homebrew/bin/codebuddy"));
}

#[test]
fn a_codebuddy_on_path_is_not_workbuddy() {
    let dir = TempDir::new();
    write_cli(&dir.0, "codebuddy");
    let _path = TestSearchPath::set(dir.0.clone());
    let on_path = dir.0.to_string_lossy().into_owned();
    let from_path =
        |c: &registry::Candidate| matches!(c, registry::Candidate::Ready(cmd) if cmd.program.contains(&on_path));
    assert!(launch_candidates("codebuddy").unwrap().iter().any(from_path), "CodeBuddy Code's own CLI");
    assert!(!launch_candidates("workbuddy").is_ok_and(|c| c.iter().any(from_path)), "never WorkBuddy's");
}

#[test]
fn hermes_uses_native_acp() {
    let h = harness("hermes").unwrap();
    assert_eq!((h.local, h.registry, h.login), (Some("{bin} acp"), None, Some("{bin} acp --setup")));
}

#[test]
fn an_outdated_cli_is_told_to_update() {
    let why = exit_reason("dsh", "Error: profile acp does not exist").expect("a reason");
    assert!(why.starts_with("The DeepSeek Harness on this computer is too old to run in Codync. Update it (run `"));
    // Codync's own npm, which works without one on the computer.
    let shell = if cfg!(windows) { " in Command Prompt" } else { "" };
    let suffix = format!(" npm install -g @deepseek-ai/dsh@latest`{shell} on this computer) and try again.");
    assert!(why.ends_with(&suffix), "{why}");
    // Another harness saying the same isn't outdated for it.
    assert_eq!(exit_reason("kiro", "profile acp does not exist").as_deref(), Some("profile acp does not exist"));
    assert_eq!(exit_reason("dsh", "Error: no API key").as_deref(), Some("Error: no API key"));
}

#[test]
fn claude_code_and_codex_start_only_through_codyncs_own_adapter() {
    let dir = TempDir::new();
    for name in ["claude", "codex"] {
        write_cli(&dir.0, name);
    }
    let _path = TestSearchPath::set(dir.0.clone());
    registry::set_cache(Some(json!({"agents": [{"id": "claude-acp"}, {"id": "codex-acp"}]})));
    let found = ["claude", "codex"].map(|id| (id, launch_candidates(id)));
    registry::set_cache(None);
    for (id, candidates) in found {
        let candidates = candidates.expect("an installed CLI can start");
        assert!(
            matches!(&candidates[..], [registry::Candidate::Ready(cmd)]
                if cmd.args.starts_with(&format!("agent-native {id} ")) && cmd.args.contains(id)),
            "{id}: Codync's adapter on the installed CLI, and no registry adapter"
        );
    }
}

/// What each way to start an agent would download first: its registry build that isn't here yet, also behind an
/// installed CLI. Claude Code and Codex without their CLI have no way to start, so nothing promises a download.
#[test]
fn only_a_missing_registry_build_is_not_on_this_computer() {
    let dir = TempDir::new();
    write_cli(&dir.0, "cursor-agent");
    let _path = TestSearchPath::set(dir.0.clone());
    let binary = json!({registry::platform().expect("a platform with builds"): {"archive": "x", "cmd": "./x"}});
    let builds = ["claude-acp", "codex-acp", "cursor", "unknown-agent"]
        .map(|id| json!({"id": id, "version": "not-here", "distribution": {"binary": binary}}));
    registry::set_cache(Some(json!({"agents": builds})));
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let found = ["claude", "codex", "cursor", "unknown-agent"].map(|id| {
        launch_candidates(id).ok().map(|ways| ways.iter().map(|way| runtime.block_on(way.on_computer())).collect())
    });
    registry::set_cache(None);
    assert_eq!(found, [None, None, Some(vec![true, false]), Some(vec![false])]);
}

/// A Python build is on this computer once uv installed it into its build folder (before #762's install, uv's cache
/// couldn't be read, so it never was). A build this computer can't run downloads nothing: its start says what it needs.
#[test]
fn a_uvx_build_is_on_this_computer_once_installed() {
    let dir = TempDir::new();
    write_cli(&dir.0, "uv");
    let _path = TestSearchPath::set(dir.0.clone());
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let id = format!("test-{}", uuid::Uuid::new_v4());
    let here = |distribution: Value| {
        let build = registry::Candidate::Build(json!({"id": id, "version": "1", "distribution": distribution}));
        runtime.block_on(build.on_computer())
    };
    let uvx = json!({"uvx": {"package": "a==1"}});
    let before = here(uvx.clone());
    let folder = crate::setup::get().data_dir.join("agents").join(&id).join("1");
    let bin = folder.join("bin");
    std::fs::create_dir_all(&bin).expect("the build's commands folder");
    std::fs::write(folder.join(".installed"), "a==1").expect("its mark");
    let incomplete = here(uvx.clone());
    std::fs::write(bin.join(format!("a{}", std::env::consts::EXE_SUFFIX)), "").expect("the installed command");
    let installed = here(uvx);
    let _ = std::fs::remove_dir_all(folder.parent().expect("the agent's folder"));
    assert_eq!((before, incomplete, installed), (false, false, true));
    assert!(here(json!({"npx": {"package": "a@1"}})), "no Node.js here");
}

#[test]
fn doubao_uses_its_own_acp_server() {
    let h = harness("doubao").expect("Doubao is in the catalog");
    assert_eq!(
        (h.local, h.registry, h.login, h.bins),
        (Some("{bin} acp serve"), None, Some("{bin} login"), &["doubao"][..])
    );
    assert!(matches!(h.install, Some(Install::Npm("@bytedance/doubao-cli"))));
    assert!(matches!(h.signed_in, Some(SignInCheck::Cli { args: "auth status", .. })));
}

#[test]
fn doubao_is_listed_only_where_the_catalog_offers_it() {
    let listed = list().iter().any(|agent| agent["id"] == "doubao");
    assert_eq!(listed, catalog::offered("doubao"), "the list follows the catalog's platform rule");
    assert!(catalog::offered("claude"), "a harness without a platform rule is offered everywhere");
}

#[test]
fn an_outdated_doubao_is_told_to_update() {
    let why = exit_reason("doubao", "未知命令或选项: acp").expect("a reason");
    assert!(why.starts_with("The Doubao on this computer is too old to run in Codync."));
    assert!(why.contains("@bytedance/doubao-cli@latest"), "{why}");
    assert_eq!(exit_reason("kilo", "未知命令或选项").as_deref(), Some("未知命令或选项"));
}

#[cfg(unix)]
fn write_versioned_cli(dir: &Path, name: &str, version: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"{version}\"; fi\n"))
        .expect("write mock cli");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn antigravity_listing_and_candidates_agree_on_minimum_cli_version() {
    let dir = TempDir::new();
    let agy = write_versioned_cli(&dir.0, "agy", "1.4.9");
    let _path = TestSearchPath::set(dir.0.clone());
    let antigravity_entry = || list().into_iter().find(|item| item["id"] == "antigravity").unwrap();

    // Until the registry's first download ends there is no build for an older agy to run on.
    registry::set_cache(Some(json!({"agents": []})));
    let early_entry = antigravity_entry();
    assert_eq!((&early_entry["installed"], &early_entry["available"]), (&json!(true), &json!(false)));
    assert!(launch_candidates("antigravity").is_err());

    // With it, an older agy still means Antigravity is set up, as before `agy acp`: it runs on the registry build.
    registry::set_cache(Some(json!({"agents": [{"id": "antigravity-acp", "distribution": {"binary": {
        registry::platform().unwrap(): {"archive": "x", "cmd": "./x"}
    }}}]})));
    let old_entry = antigravity_entry();
    assert_eq!(old_entry["installed"], true);
    assert_eq!(old_entry["available"], true);
    assert_eq!(old_entry["path"], agy.to_string_lossy().as_ref());
    assert!(installed("antigravity"));
    assert_eq!(antigravity::cli().err(), Some(antigravity::Fallback::TooOld));
    assert!(
        launch_candidates("antigravity")
            .unwrap_or_default()
            .into_iter()
            .all(|candidate| !matches!(candidate, registry::Candidate::Ready(_))),
        "agy < 1.5.5 must not become a Ready candidate"
    );
    let trail = LaunchTrail::new("antigravity", antigravity::cli().err());
    assert_eq!(
        trail.started(Server::Registry),
        Some(LaunchReport { server: Some(Server::Registry), fallback: Some(antigravity::Fallback::TooOld) })
    );
    assert_eq!(trail.started(Server::Custom), None, "the bot's own command isn't reported");
    assert_eq!(LaunchTrail::new("codex", None).gave_up(), None, "one server, nothing to report");

    let _ = write_versioned_cli(&dir.0, "agy", "1.5.25");
    // An agy with `agy acp` needs no build.
    registry::set_cache(Some(json!({"agents": []})));
    let new_entry = antigravity_entry();
    assert_eq!(new_entry["installed"], true);
    assert_eq!(new_entry["available"], true);
    assert_eq!(new_entry["path"], agy.to_string_lossy().as_ref());
    assert!(installed("antigravity"));
    let candidates = launch_candidates("antigravity").unwrap();
    assert!(matches!(
        &candidates.first(),
        Some(registry::Candidate::Ready(cmd)) if cmd.program == agy.to_string_lossy() && cmd.args.is_empty()
    ));

    registry::set_cache(None);
}

/// #1690: with an OpenCode older than 2 installed, whose place the registry's build takes, the page named the CLI.
#[cfg(unix)]
#[tokio::test]
async fn the_page_of_an_outdated_opencode_names_the_build_that_runs_in_its_place() {
    let dir = TempDir::new();
    let _path = TestSearchPath::set(dir.0.clone());
    let build = json!({"id": "opencode", "version": "2.7.0", "distribution": {"binary": {
        registry::platform().expect("a platform with builds"): {"archive": "x", "cmd": "./opencode"}
    }}});
    let mut shown = Vec::new();
    for (installed, builds) in [("1.19.6", vec![build.clone()]), ("1.19.6", vec![]), ("opencode v2.7.0", vec![build])] {
        write_versioned_cli(&dir.0, "opencode", installed);
        registry::set_cache(Some(json!({"agents": builds})));
        let info = install_info("opencode").await;
        shown.push(json!([info["runs"], info["replacesCli"], info["build"]["version"]]));
    }
    registry::set_cache(None);
    let cli = json!(["cli", false, null]);
    // Without a build to take its place the old one runs, as at a launch.
    assert_eq!(shown, [json!(["build", true, "2.7.0"]), cli.clone(), cli]);
}

/// Pi's CLI has no ACP mode, so its build starts that CLI: the page mustn't say that the build runs in its place.
#[cfg(unix)]
#[tokio::test]
async fn the_page_of_an_agent_whose_build_uses_its_cli_says_that_nothing_replaces_it() {
    let dir = TempDir::new();
    write_versioned_cli(&dir.0, "pi", "0.73.1");
    let _path = TestSearchPath::set(dir.0.clone());
    let build = json!({"id": "pi-acp", "version": "0.0.36", "distribution": {"npx": {"package": "pi-acp"}}});
    registry::set_cache(Some(json!({"agents": [build]})));
    let info = install_info("pi").await;
    registry::set_cache(None);
    let shown = json!([info["cli"]["version"], info["runs"], info["replacesCli"], info["build"]["version"]]);
    assert_eq!(shown, json!(["0.73.1", "build", false, "0.0.36"]));
}

#[test]
fn a_launch_says_when_the_registry_build_took_an_outdated_clis_place() {
    assert_eq!(LaunchTrail::new("opencode", None).started(Server::Cli), None, "its own CLI runs, nothing to report");
    let trail = LaunchTrail::new("opencode", Some(antigravity::Fallback::TooOld));
    let replaced = LaunchReport { server: Some(Server::Registry), fallback: Some(antigravity::Fallback::TooOld) };
    assert_eq!(trail.started(Server::Registry), Some(replaced));
    let kept = LaunchReport { server: Some(Server::Cli), fallback: None };
    assert_eq!(trail.started(Server::Cli), Some(kept), "the build didn't start, so the old one runs");
}

/// #596: an agent whose CLI is installed but whose adapter needs the Node.js this computer lacks is listed as
/// installed, with what it lacks instead of how to install it.
#[cfg(unix)]
#[test]
fn an_installed_agent_without_the_node_its_adapter_needs_says_so() {
    let dir = TempDir::new();
    for cli in ["pi", "codex"] {
        write_versioned_cli(&dir.0, cli, "1.0.0");
    }
    let _path = TestSearchPath::set(dir.0.clone());
    registry::set_cache(Some(json!({"agents": [{"id": "pi-acp", "distribution": {"npx": {"package": "pi-acp"}}}]})));
    let listed = list();
    registry::set_cache(None);
    let entry = |id: &str| listed.iter().find(|a| a["id"] == id).unwrap();
    let pi = entry("pi");
    assert_eq!((&pi["installed"], &pi["available"], &pi["node"]), (&json!(true), &json!(false), &json!("missing")));
    assert!(pi["installHint"].as_str().unwrap().starts_with("Pi is installed, but it needs Node.js"), "{pi}");
    // Codex runs on its own CLI through Codync's adapter, with no Node.js.
    let codex = entry("codex");
    assert_eq!((&codex["installed"], &codex["available"], &codex["node"]), (&json!(true), &json!(true), &json!(null)));
    let goose = entry("goose");
    assert!(goose["installHint"].as_str().unwrap().starts_with("Install"), "one that isn't there: {goose}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_list_asked_for_during_the_first_registry_download_holds_what_it_adds() {
    let dir = TempDir::new();
    write_versioned_cli(&dir.0, "agy", "1.4.9");
    let _path = TestSearchPath::set(dir.0.clone());
    registry::set_cache(Some(json!({"agents": []})));
    registry::set_first_download(true);

    let mut asked = std::pin::pin!(list_async());
    let early = tokio::time::timeout(std::time::Duration::from_millis(200), &mut asked).await;
    assert!(early.is_err(), "the list waits for the download");

    registry::set_cache(Some(json!({"agents": [{"id": "antigravity-acp", "distribution": {"binary": {
        registry::platform().unwrap(): {"archive": "x", "cmd": "./x"}
    }}}]})));
    registry::set_first_download(false);
    let agents = asked.await.unwrap();
    registry::set_cache(None);
    assert_eq!(agents.iter().find(|a| a["id"] == "antigravity").unwrap()["available"], true);
}

#[cfg(unix)]
#[tokio::test]
async fn the_refresh_loop_leaves_reading_the_saved_registry_to_its_task_and_lists_wait_for_it() {
    let _path = TestSearchPath::set(std::env::temp_dir());
    registry::set_cache(Some(json!({"agents": [{"id": "saved"}]})));
    let moment = std::time::Duration::from_millis(50);

    let refresh = registry::refresh_loop(|_| {});
    let early = tokio::time::timeout(moment, registry::first_download()).await;
    // Dropped at the first of the two to end, so the loop's download never gets to replace the registry.
    let waited = tokio::select! {
        waited = tokio::time::timeout(std::time::Duration::from_secs(4), registry::first_download()) => waited,
        () = refresh => unreachable!("the loop never ends"),
    };
    registry::set_first_download(false);
    registry::set_cache(None);
    assert!(early.is_err(), "nothing is read before the loop's task runs");
    assert!(waited.is_ok(), "a saved registry ends the wait without a download");
}

#[cfg(unix)]
#[tokio::test]
async fn antigravity_launch_candidates_plus_command_for_env_has_no_duplicate_acp_args() {
    let dir = TempDir::new();
    let agy = write_versioned_cli(&dir.0, "agy", "1.5.25");
    let candidates = {
        let _path = TestSearchPath::set(dir.0.clone());
        launch_candidates("antigravity").expect("candidates")
    };
    let candidate = candidates.into_iter().next().expect("local agy Ready candidate");
    assert!(matches!(&candidate, registry::Candidate::Ready(_)), "expected Candidate::Ready for installed agy 1.5.25");
    let resolved = candidate.resolve(|_| {}).await.expect("resolve Ready candidate");

    let agy_str = agy.to_string_lossy();
    let without_slot = prepare_launch("antigravity", Server::Cli, resolved.clone(), &[]).await.expect("agy");
    assert_eq!(without_slot.acp(), format!("{agy_str} acp --app-data-dir antigravity-acp"));
    assert_eq!(without_slot.program.matches(" acp").count(), 1);
    assert_eq!(without_slot.program.matches("--app-data-dir antigravity-acp").count(), 1);

    let with_slot = prepare_launch("antigravity", Server::Cli, resolved, &[("GEMINI_HOME".into(), "/tmp/slot".into())])
        .await
        .expect("agy");
    assert_eq!(with_slot.acp(), format!("{agy_str} acp --gemini-dir /tmp/slot --app-data-dir antigravity-acp"));
    assert_eq!(with_slot.program.matches(" acp").count(), 1);
    assert_eq!(with_slot.program.matches("--app-data-dir antigravity-acp").count(), 1);
}

#[tokio::test]
async fn codex_signs_in_with_a_device_code_unless_asked_for_the_browser() {
    let dir = TempDir::new();
    for name in ["claude", "codex"] {
        write_cli(&dir.0, name);
    }
    let _path = TestSearchPath::set(dir.0.clone());
    assert!(login_command("codex").await.expect("a command").ends_with(" login --device-auth"));
    assert!(browser_login_command("codex").await.expect("a command").ends_with(" login"));
    // An agent with one way to sign in keeps it.
    assert_eq!(browser_login_command("claude").await.expect("a command"), login_command("claude").await.expect("one"));
}

/// The registry lists Moonshot's archived Kimi CLI as `kimi` and Kimi Code as `kimi-code`. Kimi runs on Kimi Code's
/// build, is listed once with its description, and an archived `kimi` on the search path counts as no Kimi Code: the
/// install hint and the build take over, and the launch says why.
#[tokio::test]
async fn kimi_runs_kimi_code_never_the_archived_kimi_cli() {
    let dir = TempDir::new();
    let _path = TestSearchPath::set(dir.0.clone());
    let binary = json!({registry::platform().expect("a platform with builds"): {"archive": "x", "cmd": "./kimi"}});
    let agents = [
        json!({"id": "kimi", "name": "Kimi CLI (Legacy)", "description": "Archived", "distribution": {"binary": binary}}),
        json!({"id": "kimi-code", "name": "Kimi Code", "description": "Kimi Code itself",
            "distribution": {"npx": {"package": "@moonshot-ai/kimi-code@2.10.1", "args": ["acp"]}}}),
    ];
    registry::set_cache(Some(json!({"agents": agents})));
    let not_installed = launch_candidates("kimi");
    let listed = list();
    let launcher = dir.0.join(if cfg!(windows) { "kimi.cmd" } else { "kimi" });
    std::fs::write(&launcher, "#!/usr/bin/python3\nfrom kimi_cli.cli import main\nmain()\n").expect("the old launcher");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).expect("mark it executable");
    }
    let archived = (installed("kimi"), launch_candidates_async("kimi").await);
    registry::set_cache(None);

    let build = |ways: &[registry::Candidate]| match ways {
        [registry::Candidate::Build(agent)] => agent["id"].as_str().map(str::to_owned),
        _ => None,
    };
    assert_eq!(build(&not_installed.expect("Kimi can start")).as_deref(), Some("kimi-code"));
    let kimi: Vec<_> = listed.iter().filter(|b| b["name"] == "Kimi Code" || b["id"] == "kimi-code").collect();
    assert_eq!(kimi.len(), 1, "{kimi:?}");
    assert_eq!((kimi[0]["id"].as_str(), kimi[0]["description"].as_str()), (Some("kimi"), Some("Kimi Code itself")));
    let (installed, launch) = archived;
    let launch = launch.expect("Kimi can start");
    assert!(!installed, "the archived Kimi CLI isn't Kimi Code");
    assert_eq!(build(&launch.candidates).as_deref(), Some("kimi-code"));
    assert_eq!(launch.cli_skipped.map(antigravity::Fallback::as_str), Some("archived"));
}
