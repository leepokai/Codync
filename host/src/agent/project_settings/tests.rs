use super::*;
use crate::remote::identity::Identity;
use crate::store::Store;
use std::path::PathBuf;

struct World {
    hub: std::sync::Arc<Hub>,
    dir: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn world() -> World {
    let dir = std::env::temp_dir().join(format!("codync-project-settings-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("project/.claude/skills/review")).unwrap();
    std::fs::write(dir.join("project/CLAUDE.md"), "project").unwrap();
    std::fs::write(dir.join("project/.claude/skills/review/SKILL.md"), "skill").unwrap();
    std::fs::create_dir_all(dir.join("plain")).unwrap();
    let store = Store::open(&dir.join("t.db")).unwrap();
    let hub = Hub::new(store, "test".into(), Identity::load_or_create(&dir).unwrap(), "token".into(), 0);
    World { hub, dir }
}

fn bot(w: &World, id: &str, project: Option<&str>) -> BotConfig {
    let own = w.dir.join(id);
    std::fs::create_dir_all(&own).unwrap();
    let projects: Vec<String> = project.map(|p| w.dir.join(p).to_string_lossy().into_owned()).into_iter().collect();
    let cfg: BotConfig = serde_json::from_value(json!({
        "id": id, "name": id, "backend": "claude", "cwd": own, "projects": projects,
    }))
    .unwrap();
    w.hub.store.save_bot(&cfg).unwrap();
    cfg
}

fn saved(w: &World, id: &str) -> BotConfig {
    w.hub.store.bot(id).unwrap().unwrap().config
}

fn notices(w: &World, id: &str) -> Vec<Value> {
    w.hub.store.history(id, i64::MAX, 100).unwrap().into_iter().filter(|e| e.kind == "notice").map(|e| e.data).collect()
}

#[test]
fn an_answer_counts_for_its_project_only() {
    let w = world();
    let mut cfg = bot(&w, "t0-a", Some("project"));
    assert_eq!(state(&cfg).map(|(_, s)| s), Some(State::Ask));
    let project = cfg.projects[0].clone();
    cfg.project_settings = Some(ProjectChoice { project: project.clone(), on: true });
    assert_eq!(linked(&cfg), Some(project.as_str()));
    cfg.projects = vec![w.dir.join("plain").to_string_lossy().into_owned()];
    assert_eq!(state(&cfg).map(|(_, s)| s), Some(State::Ask), "a new default project is asked about again");
    assert_eq!(state(&bot(&w, "t0-b", None)), None);
}

#[test]
fn existing_bots_with_project_config_turn_on_once_and_say_so() {
    let w = world();
    bot(&w, "t1-with", Some("project"));
    bot(&w, "t1-without", Some("plain"));
    bot(&w, "t1-none", None);
    migrate(&w.hub);
    assert_eq!(linked(&saved(&w, "t1-with")), Some(saved(&w, "t1-with").projects[0].as_str()));
    assert_eq!(std::fs::read_to_string(w.dir.join("t1-with/CLAUDE.md")).unwrap(), "project", "linked");
    assert!(w.dir.join("t1-with/.claude/skills/review/SKILL.md").exists());
    assert_eq!(notices(&w, "t1-with").len(), 1);
    assert!(notices(&w, "t1-with")[0]["text"].as_str().unwrap().contains("CLAUDE.md, .claude/skills/review"));
    assert_eq!(state(&saved(&w, "t1-without")).map(|(_, s)| s), Some(State::Ask), "nothing to use");
    assert_eq!(notices(&w, "t1-without"), [] as [Value; 0]);
    // Once: the user's later no stays.
    set(&w.hub, "t1-with", false, Via::Settings).unwrap();
    migrate(&w.hub);
    assert_eq!(linked(&saved(&w, "t1-with")), None);
    assert!(std::fs::symlink_metadata(w.dir.join("t1-with/CLAUDE.md")).is_err(), "the link went");
    assert!(w.dir.join("project/CLAUDE.md").exists(), "the project's file stays");
}

#[test]
fn a_new_project_with_config_is_offered_and_the_answer_closes_the_offer() {
    let w = world();
    let before = bot(&w, "t2-a", None);
    let after = bot(&w, "t2-a", Some("project"));
    offer(&w.hub, Some(&before), &after);
    let offered = notices(&w, "t2-a");
    assert_eq!(offered.len(), 1);
    assert_eq!(offered[0]["projectSettings"], after.projects[0].as_str());
    // The same project saved again isn't offered twice.
    offer(&w.hub, Some(&after), &after);
    assert_eq!(notices(&w, "t2-a").len(), 1);
    let answered = set(&w.hub, "t2-a", true, Via::Offer).unwrap();
    assert_eq!(answered["projectSettings"]["state"], "on");
    assert_eq!(
        answered["projectSettings"]["files"][0],
        json!({"path": "CLAUDE.md", "name": "CLAUDE.md", "agent": "claude", "category": "instructions", "status": "linked"})
    );
    let skill = answered["projectSettings"]["files"].as_array().unwrap().iter().find(|f| f["category"] == "skills");
    assert_eq!(skill.map(|f| (&f["path"], &f["name"])), Some((&json!(".claude/skills/review"), &json!("review"))));
    assert_eq!(notices(&w, "t2-a")[0]["projectSettingsAnswer"], "on");
    // A project without agent config isn't offered.
    let plain = bot(&w, "t2-b", Some("plain"));
    offer(&w.hub, None, &plain);
    assert_eq!(notices(&w, "t2-b"), [] as [Value; 0]);
}

#[test]
fn the_bots_own_claude_md_comes_first_and_the_projects_loads_under_it() {
    let w = world();
    bot(&w, "t3-a", Some("project"));
    std::fs::write(w.dir.join("t3-a/CLAUDE.md"), "mine").unwrap();
    let bot = set(&w.hub, "t3-a", true, Via::Settings).unwrap();
    assert_eq!(
        bot["projectSettings"]["files"][0],
        json!({"path": "CLAUDE.md", "name": "CLAUDE.md", "agent": "claude", "category": "instructions",
            "status": "layered", "at": ".claude/CLAUDE.md"})
    );
    assert_eq!(std::fs::read_to_string(w.dir.join("t3-a/CLAUDE.md")).unwrap(), "mine");
    assert_eq!(std::fs::read_to_string(w.dir.join("t3-a/.claude/CLAUDE.md")).unwrap(), "project");
}

#[test]
fn a_failing_project_server_is_told_in_the_chat_once_a_while() {
    let w = world();
    bot(&w, "t4-a", Some("project"));
    assert!(mcp_failed(&w.hub, "t4-a", "db", run::Stage::Start, "x").is_err(), "not for a bot that doesn't use them");
    set(&w.hub, "t4-a", true, Via::Settings).unwrap();
    mcp_failed(&w.hub, "t4-a", "db", run::Stage::Start, "couldn't start node: not found").unwrap();
    mcp_failed(&w.hub, "t4-a", "db", run::Stage::Start, "couldn't start node: not found").unwrap();
    let failed: Vec<Value> = notices(&w, "t4-a").into_iter().filter(|n| n["style"] == "error").collect();
    assert_eq!(failed.len(), 1);
    assert!(failed[0]["text"].as_str().unwrap().contains("MCP server db"));
}

#[test]
fn turned_off_in_settings_the_links_go_and_the_answer_stays_for_that_project() {
    let w = world();
    bot(&w, "t5-a", Some("project"));
    set(&w.hub, "t5-a", true, Via::Settings).unwrap();
    assert!(w.dir.join("t5-a/CLAUDE.md").exists());
    let off = set(&w.hub, "t5-a", false, Via::Settings).unwrap();
    assert_eq!(off["projectSettings"]["state"], "off");
    assert_eq!(linked(&saved(&w, "t5-a")), None);
    assert!(std::fs::symlink_metadata(w.dir.join("t5-a/CLAUDE.md")).is_err(), "the link went");
    assert!(std::fs::symlink_metadata(w.dir.join("t5-a/.claude/skills/review")).is_err());
    assert_eq!(std::fs::read_to_string(w.dir.join("project/CLAUDE.md")).unwrap(), "project", "the project's stays");
}

#[test]
fn a_projects_deepseek_harness_skills_are_linked_one_by_one() {
    let w = world();
    let skill = w.dir.join("project/.dsh/skills/triage");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), "skill").unwrap();
    bot(&w, "t5-dsh", Some("project"));
    set(&w.hub, "t5-dsh", true, Via::Settings).unwrap();
    let cfg = saved(&w, "t5-dsh");
    let linked = Path::new(&cfg.cwd).join(".dsh/skills/triage");
    assert!(linked.join("SKILL.md").is_file(), "dsh reads it from the folder it starts in");
    let files = wire(&w.hub.store, &cfg)["files"].clone();
    let shown = files.as_array().unwrap().iter().find(|f| f["agent"] == "dsh").expect("shown under its agent");
    assert_eq!(
        *shown,
        json!({"path": ".dsh/skills/triage", "name": "triage", "agent": "dsh", "category": "skills", "status": "linked"})
    );
}

#[test]
fn only_a_claude_code_chat_gets_the_projects_mcp_servers() {
    let w = world();
    std::fs::write(w.dir.join("project/.mcp.json"), r#"{"mcpServers": {"db": {"command": "node"}}}"#).unwrap();
    let mut cfg = bot(&w, "t6-a", Some("project"));
    let exe = Path::new("/bin/codync-host");
    assert_eq!(session_servers(&w.hub.store, &cfg, &[], exe, 1), [] as [Value; 0], "not while it isn't on");
    set(&w.hub, "t6-a", true, Via::Settings).unwrap();
    cfg = saved(&w, "t6-a");
    let codync = [json!({"name": "db"})];
    let servers = session_servers(&w.hub.store, &cfg, &codync, exe, 1);
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0]["name"], "project-db", "named past the session's own");
    let files = wire(&w.hub.store, &cfg)["files"].clone();
    assert!(files.as_array().unwrap().iter().any(|f| f["path"] == ".mcp.json"));
    assert!(instructions(&cfg).unwrap().contains(".mcp.json"));
    cfg.backend = "codex".into();
    assert_eq!(session_servers(&w.hub.store, &cfg, &codync, exe, 1), [] as [Value; 0]);
    let files = wire(&w.hub.store, &cfg)["files"].clone();
    assert!(!files.as_array().unwrap().iter().any(|f| f["path"] == ".mcp.json"), "{files}");
    assert!(!instructions(&cfg).unwrap().contains(".mcp.json"));
}

#[cfg(unix)]
#[test]
fn a_link_that_couldnt_be_made_shows_as_failed() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = world();
    bot(&w, "t7-a", Some("project"));
    let claude = w.dir.join("t7-a/.claude");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o555)).unwrap();
    let on = set(&w.hub, "t7-a", true, Via::Settings).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let status = |path: &str| {
        on["projectSettings"]["files"].as_array().unwrap().iter().find(|f| f["path"] == path).unwrap()["status"].clone()
    };
    assert_eq!(status("CLAUDE.md"), "linked");
    assert_eq!(status(".claude/skills/review"), "failed");
}

#[cfg(unix)]
#[test]
fn a_link_that_keeps_failing_is_counted_once_a_host_run() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = world();
    bot(&w, "t7-b", Some("project"));
    let claude = w.dir.join("t7-b/.claude");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o555)).unwrap();
    set(&w.hub, "t7-b", true, Via::Settings).unwrap();
    // Every agent start syncs again, and the link fails again.
    sync(&w.hub, &saved(&w, "t7-b"));
    sync(&w.hub, &saved(&w, "t7-b"));
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let failed: Vec<Value> =
        w.hub.analytics.take_events().into_iter().filter(|e| e["event"] == "project_settings_link_failed").collect();
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0]["properties"]["reason"], "permission");
}

#[test]
fn a_deleted_bots_links_and_record_go() {
    let w = world();
    let cfg = bot(&w, "t8-a", Some("project"));
    set(&w.hub, "t8-a", true, Via::Settings).unwrap();
    assert!(links::load("t8-a").has("CLAUDE.md"));
    forget(&w.hub, &cfg)();
    assert!(std::fs::symlink_metadata(w.dir.join("t8-a/CLAUDE.md")).is_err());
    assert_eq!(links::load("t8-a"), Record::default());
    assert!(w.dir.join("project/CLAUDE.md").exists());
}

#[test]
fn trust_codync_gave_goes_when_the_linked_project_isnt_trusted() {
    let w = world();
    let home = w.dir.join("codex-home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(w.dir.join("project/.codex")).unwrap();
    std::fs::write(w.dir.join("project/.codex/config.toml"), "model = \"o3\"").unwrap();
    std::fs::create_dir_all(w.dir.join("other/.codex")).unwrap();
    std::fs::write(w.dir.join("other/.codex/config.toml"), "model = \"o3\"").unwrap();
    *w.hub.store.secret_key.locked() = Some(zeroize::Zeroizing::new(vec![7; 32]));
    let saved_home = json!({"CODEX_HOME": home}).to_string();
    crate::market::vault::write(&w.hub.store, "agent-env:codex", &saved_home).unwrap();
    let config = home.join("config.toml");
    let entry = |folder: &str| {
        format!("[projects.'{}']\ntrust_level = \"trusted\"\n", trust::real(&w.dir.join(folder)).display())
    };
    std::fs::write(&config, entry("project")).unwrap();
    let mut cfg = bot(&w, "t9-a", Some("project"));
    cfg.backend = "codex".into();
    w.hub.store.save_bot(&cfg).unwrap();
    let on = set(&w.hub, "t9-a", true, Via::Settings).unwrap();
    let own = w.dir.join("t9-a");
    assert!(trust::trusted(&trust::load(&config), &own), "trusted as its project is");
    let codex = |bot: &Value| {
        bot["projectSettings"]["files"].as_array().unwrap().iter().find(|f| f["path"] == ".codex/config.toml").unwrap()
            ["status"]
            .clone()
    };
    assert_eq!(codex(&on), "linked");
    // Another default project, one Codex doesn't trust: Codync's trust goes before it's linked.
    cfg = saved(&w, "t9-a");
    cfg.projects.insert(0, w.dir.join("other").to_string_lossy().into_owned());
    w.hub.store.save_bot(&cfg).unwrap();
    let other = set(&w.hub, "t9-a", true, Via::Settings).unwrap();
    assert!(!trust::trusted(&trust::load(&config), &own), "never kept for a project that isn't trusted");
    assert_eq!(codex(&other), "untrusted");
    assert_eq!(links::load("t9-a").codex_trust, [] as [PathBuf; 0]);
}

#[test]
fn a_snapshot_reads_the_cache_and_a_stale_one_refreshes_off_the_lock() {
    let w = world();
    let cfg = bot(&w, "t10-a", Some("project"));
    let mut events = w.hub.events.subscribe();
    assert_eq!(snapshot(&w.hub, &cfg), Value::Null, "never built: null for now");
    let sent = loop {
        let event = events.blocking_recv().unwrap();
        if event["type"] == "bot" && event["bot"]["id"] == "t10-a" {
            break event;
        }
    };
    assert_eq!(sent["bot"]["projectSettings"]["state"], "ask", "the refresh sent the bot again");
    // Built and kept: a file added later shows once something refreshes it.
    std::fs::write(w.dir.join("project/AGENTS.md"), "agents").unwrap();
    assert_eq!(snapshot(&w.hub, &cfg)["files"].as_array().unwrap().len(), 2);
    let on = set(&w.hub, "t10-a", true, Via::Settings).unwrap();
    assert_eq!(on["projectSettings"]["files"].as_array().unwrap().len(), 3, "set refreshes it before it emits");
}

#[cfg(unix)]
#[test]
fn switching_to_a_login_profile_sharing_the_default_codex_config_keeps_trust() {
    let w = world();
    let cfg = bot(&w, "t11-a", Some("project"));
    let project = w.dir.join("project");
    let own = w.dir.join("t11-a");
    let default_home = w.dir.join("default-codex");
    let profile_home = w.dir.join("profile-codex");
    std::fs::create_dir_all(&default_home).unwrap();
    std::fs::create_dir_all(&profile_home).unwrap();
    let default_cfg = default_home.join("config.toml");
    let profile_cfg = profile_home.join("config.toml");
    let entry = format!("[projects.'{}']\ntrust_level = \"trusted\"\n", trust::real(&project).display());
    std::fs::write(&default_cfg, entry).unwrap();
    std::os::unix::fs::symlink(&default_cfg, &profile_cfg).unwrap();

    let mut record = Record::default();
    sync_trust(&cfg, std::slice::from_ref(&default_cfg), Some(&project), &mut record);
    assert!(trust::trusted(&trust::load(&default_cfg), &own));
    assert_eq!(record.codex_trust, [trust::real(&default_cfg)]);

    // Switching to a login profile whose config.toml links to the default keeps the trust and its ownership.
    sync_trust(&cfg, std::slice::from_ref(&profile_cfg), Some(&project), &mut record);
    assert!(trust::trusted(&trust::load(&default_cfg), &own), "trust stays after login switch");
    assert_eq!(record.codex_trust, [trust::real(&default_cfg)], "ownership carries forward");

    // Turning it off still removes the entry Codync added.
    sync_trust(&cfg, std::slice::from_ref(&profile_cfg), None, &mut record);
    assert!(!trust::trusted(&trust::load(&default_cfg), &own));
    assert_eq!(record.codex_trust, [] as [PathBuf; 0]);
}

#[test]
fn a_stale_sync_uses_the_saved_answer_and_skips_a_deleted_bot() {
    let w = world();
    bot(&w, "t12-a", Some("project"));
    set(&w.hub, "t12-a", true, Via::Settings).unwrap();
    let stale_on = saved(&w, "t12-a");
    set(&w.hub, "t12-a", false, Via::Settings).unwrap();
    // A session starting with an older BotConfig must not re-link after the user turned it off.
    sync(&w.hub, &stale_on);
    assert!(std::fs::symlink_metadata(w.dir.join("t12-a/CLAUDE.md")).is_err());

    // After the bot is deleted, a stale sync never recreates its links or record.
    set(&w.hub, "t12-a", true, Via::Settings).unwrap();
    let live = saved(&w, "t12-a");
    let cleanup = forget(&w.hub, &live);
    w.hub.store.delete_bot("t12-a").unwrap();
    cleanup();
    sync(&w.hub, &live);
    assert!(std::fs::symlink_metadata(w.dir.join("t12-a/CLAUDE.md")).is_err());
    assert_eq!(links::load("t12-a"), Record::default());
}

#[tokio::test]
async fn overlapping_set_calls_keep_folder_and_reconfigure_in_step_with_saved_answer() {
    let w = world();
    bot(&w, "t13-a", Some("project"));
    let mut rx = w.hub.attach_bot_for_test("t13-a");
    std::thread::scope(|scope| {
        for n in 0..20 {
            let hub = w.hub.clone();
            scope.spawn(move || set(&hub, "t13-a", n % 2 == 0, Via::Settings).unwrap());
        }
    });
    let live = saved(&w, "t13-a");
    let on = linked(&live).is_some();
    assert_eq!(w.dir.join("t13-a/CLAUDE.md").exists(), on, "folder matches saved answer");
    assert_eq!(snapshot(&w.hub, &live)["state"], if on { "on" } else { "off" }, "cache matches saved answer");
    let mut last = None;
    while let Ok(cmd) = rx.try_recv() {
        if let Cmd::Reconfigure(cfg) = cmd {
            last = Some(linked(&cfg).is_some());
        }
    }
    assert_eq!(last, Some(on), "last Reconfigure matches saved answer");
}

/// Runs the commands of the `PreToolUse` hooks in `own`'s Claude Code settings as Claude Code does for a session that
/// started there (`sh -c` in that folder, which is also `CLAUDE_PROJECT_DIR`; an `args` hook without a shell), and
/// returns what each printed.
#[cfg(unix)]
fn run_hooks(own: &Path) -> Vec<String> {
    let settings: Value = serde_json::from_slice(&std::fs::read(own.join(".claude/settings.json")).unwrap()).unwrap();
    let hooks = settings["hooks"]["PreToolUse"][0]["hooks"].as_array().unwrap();
    let own = dunce::canonicalize(own).unwrap();
    hooks
        .iter()
        .map(|hook| {
            let command = hook["command"].as_str().unwrap();
            let mut run = if let Some(args) = hook["args"].as_array() {
                let filled = |text: &str| text.replace("${CLAUDE_PROJECT_DIR}", &own.to_string_lossy());
                let mut run = std::process::Command::new(filled(command));
                run.args(args.iter().map(|arg| filled(arg.as_str().unwrap())));
                run
            } else {
                let mut run = std::process::Command::new("sh");
                run.args(["-c", command]);
                run
            };
            let out = run.current_dir(&own).env("CLAUDE_PROJECT_DIR", &own).output().unwrap();
            assert!(out.status.success(), "{command}: {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
        })
        .collect()
}

/// A project whose hooks run its own script (`tools/guard.sh`, which prints the folder it runs in and the one it is
/// told is the project), named every way a hook can name it.
#[cfg(unix)]
fn with_hooks(w: &World) {
    let project = w.dir.join("project");
    std::fs::create_dir_all(project.join("tools")).unwrap();
    std::fs::write(project.join("tools/guard.sh"), "echo \"$(pwd -P) $CLAUDE_PROJECT_DIR\"\n").unwrap();
    let hook = |command: &str| json!({"type": "command", "command": command, "timeout": 5});
    let settings = json!({
        "permissions": {"allow": ["Bash(ls:*)"]},
        "hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [
            hook("sh \"$CLAUDE_PROJECT_DIR/tools/guard.sh\""),
            hook("sh ./tools/guard.sh"),
            {"type": "command", "command": "sh", "args": ["${CLAUDE_PROJECT_DIR}/tools/guard.sh"]},
        ]}]},
    });
    std::fs::write(project.join(".claude/settings.json"), settings.to_string()).unwrap();
}

#[cfg(unix)]
#[test]
fn a_projects_hooks_run_in_the_project_from_the_bots_folder() {
    let w = world();
    with_hooks(&w);
    bot(&w, "t14-a", Some("project"));
    let on = set(&w.hub, "t14-a", true, Via::Settings).unwrap();
    let project = saved(&w, "t14-a").projects[0].clone();
    let ran = format!("{} {project}", dunce::canonicalize(&project).unwrap().display());
    assert_eq!(run_hooks(&w.dir.join("t14-a")), [ran.as_str(); 3]);
    let files = on["projectSettings"]["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f["path"] == ".claude/settings.json" && f["status"] == "linked"), "{files:?}");
}

#[cfg(unix)]
#[test]
fn a_hooked_settings_file_follows_the_project_and_goes_with_its_hooks() {
    use std::os::unix::fs::PermissionsExt as _;
    let w = world();
    with_hooks(&w);
    let cfg = bot(&w, "t15-a", Some("project"));
    let (at, source) = (w.dir.join("t15-a/.claude/settings.json"), w.dir.join("project/.claude/settings.json"));
    let read = || serde_json::from_slice::<Value>(&std::fs::read(&at).unwrap()).unwrap();
    let write = |settings: &Value| std::fs::write(&source, settings.to_string()).unwrap();
    // Linked before Codync ran hooks in the project: the link gives way to the file.
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&source, &at).unwrap();
    let link = json!({"links": [{"path": ".claude/settings.json", "target": source}]});
    links::save("t15-a", &serde_json::from_value(link).unwrap()).unwrap();
    set(&w.hub, "t15-a", true, Via::Settings).unwrap();
    assert!(std::fs::symlink_metadata(&at).unwrap().is_file(), "a file of its own");
    assert_eq!(std::fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o600);
    let before = std::fs::read_to_string(&source).unwrap();
    // The project's edit is there at the next start.
    let mut settings: Value = serde_json::from_str(&before).unwrap();
    settings["permissions"]["allow"] = json!(["Bash(pwd)"]);
    write(&settings);
    sync(&w.hub, &cfg);
    assert_eq!(read()["permissions"]["allow"], json!(["Bash(pwd)"]));
    // Without hooks it is a link again, and with them a file again.
    write(&json!({"permissions": {}}));
    sync(&w.hub, &cfg);
    assert_eq!(std::fs::read_link(&at).unwrap(), source);
    std::fs::write(&source, &before).unwrap();
    sync(&w.hub, &cfg);
    assert_eq!(run_hooks(&w.dir.join("t15-a")).len(), 3);
    // Off: gone, and the project's file was never written.
    set(&w.hub, "t15-a", false, Via::Settings).unwrap();
    assert!(std::fs::symlink_metadata(&at).is_err());
    assert_eq!(std::fs::read_to_string(&source).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn an_edited_settings_file_stays_the_users_but_its_hooks_are_codyncs_to_update_and_take_out() {
    let w = world();
    with_hooks(&w);
    let cfg = bot(&w, "t16-a", Some("project"));
    let own = w.dir.join("t16-a");
    let (at, source) = (own.join(".claude/settings.json"), w.dir.join("project/.claude/settings.json"));
    let read = || serde_json::from_slice::<Value>(&std::fs::read(&at).unwrap()).unwrap();
    set(&w.hub, "t16-a", true, Via::Settings).unwrap();
    // Always allow, as Claude Code saves it: the rule stays through later starts.
    let mut edited = read();
    edited["permissions"]["allow"] = json!(["Bash(ls:*)", "Bash(make)"]);
    std::fs::write(&at, edited.to_string()).unwrap();
    sync(&w.hub, &cfg);
    assert_eq!(read(), edited);
    // The project changes its hooks: they follow, the rule stays.
    let mut project: Value = serde_json::from_slice(&std::fs::read(&source).unwrap()).unwrap();
    project["hooks"]["PreToolUse"][0]["hooks"].as_array_mut().unwrap().truncate(1);
    std::fs::write(&source, project.to_string()).unwrap();
    sync(&w.hub, &cfg);
    assert_eq!(run_hooks(&own).len(), 1);
    assert_eq!(read()["permissions"], edited["permissions"]);
    // Off: the project's hooks no longer run, and the file is the user's.
    set(&w.hub, "t16-a", false, Via::Settings).unwrap();
    assert_eq!(read(), json!({"permissions": edited["permissions"]}));
    // Hooks the user wrote there themselves are never touched.
    let theirs = json!({"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "say done"}]}]}});
    std::fs::write(&at, theirs.to_string()).unwrap();
    let on = set(&w.hub, "t16-a", true, Via::Settings).unwrap();
    assert_eq!(read(), theirs);
    let files = on["projectSettings"]["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f["path"] == ".claude/settings.json" && f["status"] == "kept"), "{files:?}");
}

#[cfg(unix)]
#[test]
fn an_edited_settings_file_gets_the_projects_hooks_whatever_they_become() {
    let w = world();
    with_hooks(&w);
    let cfg = bot(&w, "t18-a", Some("project"));
    let own = w.dir.join("t18-a");
    let (at, source) = (own.join(".claude/settings.json"), w.dir.join("project/.claude/settings.json"));
    let read = || serde_json::from_slice::<Value>(&std::fs::read(&at).unwrap()).unwrap();
    let project_becomes = |settings: &str| {
        std::fs::write(&source, settings).unwrap();
        sync(&w.hub, &cfg);
    };
    let hooked = std::fs::read_to_string(&source).unwrap();
    set(&w.hub, "t18-a", true, Via::Settings).unwrap();
    let mut edited = read();
    edited["permissions"]["allow"] = json!(["Bash(make)"]);
    std::fs::write(&at, edited.to_string()).unwrap();
    // Saved half-edited: its hooks stay on until the file can be read again.
    project_becomes("{\"hooks\": {");
    assert_eq!(read(), edited);
    project_becomes(&hooked);
    assert_eq!(run_hooks(&own).len(), 3);
    // Only hooks that run no command: they stay on as they are.
    let prompt = json!({"PreToolUse": [{"hooks": [{"type": "prompt", "prompt": "safe?"}]}]});
    project_becomes(&json!({"hooks": prompt}).to_string());
    assert_eq!(read(), json!({"permissions": edited["permissions"], "hooks": prompt}));
    project_becomes(&hooked);
    assert_eq!(run_hooks(&own).len(), 3);
    // None at all (another branch checked out), then back.
    project_becomes("{}");
    assert_eq!(read(), json!({"permissions": edited["permissions"]}));
    project_becomes(&hooked);
    assert_eq!(read(), edited);
    // The whole file gone (a branch without it), then back.
    std::fs::remove_file(&source).unwrap();
    for _ in 0..2 {
        sync(&w.hub, &cfg);
        assert_eq!(read(), json!({"permissions": edited["permissions"]}));
    }
    project_becomes(&hooked);
    assert_eq!(read(), edited);
    // Off: only what was edited in the bot's folder is left.
    set(&w.hub, "t18-a", false, Via::Settings).unwrap();
    assert_eq!(read(), json!({"permissions": edited["permissions"]}));
}

#[test]
fn a_failed_hook_is_counted_by_whether_it_looked_in_the_bots_folder() {
    let w = world();
    bot(&w, "t17-a", Some("project"));
    set(&w.hub, "t17-a", true, Via::Settings).unwrap();
    let own = PathBuf::from(&saved(&w, "t17-a").cwd);
    let failed = |error: &str, exit: i64| {
        let update = json!({"sessionUpdate": "hook_failed", "event": "PreToolUse", "exitCode": exit, "error": error});
        let codync_agent::events::Event::HookFailed(failure) = codync_agent::events::Event::parse(&update) else {
            panic!("a failed hook")
        };
        notice::HookReason::of(&failure, &own)
    };
    let missing = format!("Error: Cannot find module '{}'", own.join("tools/guard.mjs").display());
    assert_eq!(failed(&missing, 1), notice::HookReason::BotFolder);
    assert_eq!(failed("sh: guard: command not found", 127), notice::HookReason::NotFound);
    assert_eq!(failed("no", 1), notice::HookReason::Other);
    assert!(w.hub.project_settings.first_hook_failure("t17-a", "PreToolUse", notice::HookReason::Other));
    assert!(!w.hub.project_settings.first_hook_failure("t17-a", "PreToolUse", notice::HookReason::Other), "once a run");
}

fn pi_bot(w: &World, id: &str) -> BotConfig {
    let mut cfg = bot(w, id, Some("plain"));
    cfg.backend = "pi".into();
    w.hub.store.save_bot(&cfg).unwrap();
    let home = w.dir.join("pi-home");
    std::fs::create_dir_all(&home).unwrap();
    *w.hub.store.secret_key.locked() = Some(zeroize::Zeroizing::new(vec![7; 32]));
    crate::market::vault::write(&w.hub.store, "agent-env:pi", &json!({"PI_CODING_AGENT_DIR": home}).to_string())
        .unwrap();
    cfg
}

#[tokio::test]
async fn pi_project_servers_need_both_consent_and_saved_trust_and_never_reach_a_task() {
    let w = world();
    let cfg = pi_bot(&w, "pi-servers");
    let dir = trust::real(&w.dir.join("plain"));
    std::fs::create_dir_all(dir.join(".pi")).unwrap();
    let config = json!({"mcpServers": {
        "chat": {"command": "node", "args":["./tool.js"], "env":{"KEY":"private-value"}},
        "sub": {"command":"./db", "cwd":"tools", "exposure":"deferred"},
        "docs": {"url":"https://example.invalid/mcp", "headers":{"Authorization":"private-value"}},
        "disabled": {"command":"off", "enabled":false}
    }});
    std::fs::write(dir.join(".pi/mcp.json"), config.to_string()).unwrap();
    migrate(&w.hub);
    assert_eq!(state(&saved(&w, &cfg.id)).unwrap().1, State::Ask);
    assert_eq!(notices(&w, "pi-servers").len(), 1);
    assert!(pi_launch(&w.hub, &cfg).await.unwrap().is_none());
    let wire = set(&w.hub, &cfg.id, true, Via::Offer).unwrap();
    assert_eq!(wire["projectSettings"]["files"][0]["status"], "failed");
    assert!(!Path::new(&cfg.cwd).join(".pi/mcp.json").exists());
    let mut cfg = saved(&w, &cfg.id);
    let blocked = pi_launch(&w.hub, &cfg).await.unwrap().unwrap();
    assert!(!blocked.payload.contains("private-value"));
    let trust_file = w.dir.join("pi-home/trust.json");
    std::fs::write(&trust_file, json!({dir.parent().unwrap().to_string_lossy():true}).to_string()).unwrap();
    let ready = pi_launch(&w.hub, &cfg).await.unwrap().unwrap();
    assert_ne!(blocked.stamp, ready.stamp);
    let payload: Value = serde_json::from_str(&ready.payload).unwrap();
    let servers = &payload["servers"];
    assert_eq!(servers["project-chat"]["cwd"], json!(dir));
    assert_eq!(servers["project-chat"]["env"]["KEY"], "private-value");
    assert_eq!(servers["sub"]["cwd"], json!(dir.join("tools")));
    assert_eq!(servers["sub"]["exposure"], "deferred");
    assert_eq!(servers["docs"], config["mcpServers"]["docs"]);
    assert_eq!(servers.as_object().unwrap().len(), 3);
    let snapshot = super::wire(&w.hub.store, &cfg);
    assert!(!snapshot.to_string().contains("private-value"));
    assert_eq!(snapshot["files"][0]["servers"].as_array().unwrap().len(), 3);
    assert_eq!(session_servers(&w.hub.store, &cfg, &[], Path::new("host"), 1), [] as [Value; 0]);
    cfg.thread_of = Some("owner".into());
    assert!(pi_launch(&w.hub, &cfg).await.unwrap().is_none());
    cfg.thread_of = None;
    std::fs::write(
        &trust_file,
        json!({dir.parent().unwrap().to_string_lossy():true,dir.to_string_lossy():false}).to_string(),
    )
    .unwrap();
    assert_eq!(pi_launch(&w.hub, &cfg).await.unwrap().unwrap().stamp, blocked.stamp);
    cfg.projects.insert(0, w.dir.join("project").to_string_lossy().into_owned());
    assert!(pi_launch(&w.hub, &cfg).await.unwrap().is_none());
    set(&w.hub, &cfg.id, false, Via::Settings).unwrap();
    assert!(pi_launch(&w.hub, &saved(&w, &cfg.id)).await.unwrap().is_none());
}

#[tokio::test]
async fn pi_reads_context_by_name_and_trusted_resources_at_source_without_loading_extensions() {
    let w = world();
    let cfg = pi_bot(&w, "pi-skills");
    let dir = trust::real(&w.dir.join("plain"));
    for file in [
        "AGENTS.md",
        "AGENTS.override.md",
        ".pi/settings.json",
        ".pi/extensions/hook.js",
        ".pi/skills/demo/SKILL.md",
        ".agents/skills/shared/SKILL.md",
        ".pi/prompts/review.md",
        ".pi/prompts/ignore.txt",
    ] {
        let file = dir.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "from project").unwrap();
    }
    let own = Path::new(&cfg.cwd);
    std::fs::create_dir_all(own.join(".pi/skills/demo")).unwrap();
    std::fs::write(w.dir.join("pi-home/trust.json"), json!({dir.to_string_lossy():true}).to_string()).unwrap();
    let answer = set(&w.hub, &cfg.id, true, Via::Settings).unwrap();
    let files = answer["projectSettings"]["files"].to_string();
    assert!(!files.contains("extensions") && !files.contains("settings.json"));
    assert_eq!(std::fs::read_to_string(own.join("AGENTS.override.md")).unwrap(), "from project");
    assert!(!own.join(".pi/settings.json").exists());
    assert!(!own.join(".agents/skills/shared").exists());
    let launch = pi_launch(&w.hub, &saved(&w, &cfg.id)).await.unwrap().unwrap();
    let data: Value = serde_json::from_str(&launch.payload).unwrap();
    assert_eq!(data["skillPaths"], json!([dir.join(".agents/skills/shared")]));
    assert_eq!(data["promptPaths"], json!([dir.join(".pi/prompts/review.md")]));
    set(&w.hub, &cfg.id, false, Via::Settings).unwrap();
    assert!(!own.join("AGENTS.override.md").exists());
    assert!(own.join(".pi/skills/demo").is_dir());
    std::fs::write(own.join("CLAUDE.md"), "from bot").unwrap();
    set(&w.hub, &cfg.id, true, Via::Settings).unwrap();
    assert!(!own.join("AGENTS.override.md").exists());
    assert!(!own.join("AGENTS.md").exists());
    assert_eq!(std::fs::read_to_string(own.join("CLAUDE.md")).unwrap(), "from bot");
}

#[tokio::test]
async fn pi_reports_bad_config_and_keeps_the_bots_servers_private() {
    let w = world();
    let cfg = pi_bot(&w, "pi-bad");
    let dir = trust::real(&w.dir.join("plain"));
    std::fs::create_dir_all(dir.join(".pi")).unwrap();
    let config = dir.join(".pi/mcp.json");
    std::fs::write(&config, "{").unwrap();
    let trust_file = w.dir.join("pi-home/trust.json");
    std::fs::write(&trust_file, json!({dir.to_string_lossy():true}).to_string()).unwrap();
    let wire = set(&w.hub, &cfg.id, true, Via::Settings).unwrap();
    assert!(wire["projectSettings"]["files"][0]["error"].is_string());
    let cfg = saved(&w, &cfg.id);
    let native = json!({"mcpServers":{"my-db":{"enabled":false, "command":"mine"}}});
    std::fs::write(w.dir.join("pi-home/mcp.json"), native.to_string()).unwrap();
    let entries = json!({"mcpServers":{
        "my_db":{"command":"new"}, "auth":{"url":"https://example.invalid", "auth":{"provider":"private"}},
        "override":{"exposure":"direct"}
    }});
    std::fs::write(&config, entries.to_string()).unwrap();
    let launch = pi_launch(&w.hub, &cfg).await.unwrap().unwrap();
    let data: Value = serde_json::from_str(&launch.payload).unwrap();
    assert_eq!(data["servers"].as_object().unwrap().len(), 1);
    assert_eq!(data["servers"]["project-my_db"]["command"], "new");
    assert!(!launch.payload.contains("private"));
    std::fs::write(&trust_file, "malformed").unwrap();
    assert!(!pi_launch(&w.hub, &cfg).await.unwrap().unwrap().payload.contains("project-my_db"));
}

#[cfg(unix)]
#[tokio::test]
async fn pi_does_not_register_or_remove_a_project_file_the_bot_already_uses() {
    let w = world();
    let cfg = pi_bot(&w, "pi-native");
    let dir = trust::real(&w.dir.join("plain"));
    std::fs::create_dir_all(dir.join(".pi")).unwrap();
    let file = dir.join(".pi/mcp.json");
    std::fs::write(&file, json!({"mcpServers":{"native":{"command":"server"}}}).to_string()).unwrap();
    let own = Path::new(&cfg.cwd).join(".pi");
    std::fs::create_dir_all(&own).unwrap();
    let link = own.join("mcp.json");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    std::fs::write(w.dir.join("pi-home/trust.json"), json!({dir.to_string_lossy():true}).to_string()).unwrap();
    set(&w.hub, &cfg.id, true, Via::Settings).unwrap();
    let launch = pi_launch(&w.hub, &saved(&w, &cfg.id)).await.unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&launch.payload).unwrap()["servers"], json!({}));
    set(&w.hub, &cfg.id, false, Via::Settings).unwrap();
    assert_eq!(std::fs::read_link(link).unwrap(), file);
}
