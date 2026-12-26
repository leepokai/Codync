//! A bot's Sandbox setting (docs/features/codync-sandbox.md), against a real host in the computer's own OS sandbox with
//! a scripted agent that does what it is told without asking, as one in Bypass does. Skipped where this computer has
//! no sandbox; Windows can't hold a bot's own chat (its folder is in the hidden data folder), so it only refuses there.

use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A host whose data, home and projects are in folders outside the temporary ones, which the sandbox leaves writable.
struct Place {
    host: Host,
    root: PathBuf,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Place {
    /// None (and said so) where no sandbox runs here.
    async fn new(shims: bool) -> Option<Self> {
        Self::with(shims, &[]).await
    }

    /// [`Self::new`] with `more` in the host's environment.
    async fn with(shims: bool, more: &[(&str, &OsStr)]) -> Option<Self> {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("box-{}", uuid::Uuid::new_v4()));
        let home = root.join("home");
        std::fs::create_dir_all(home.join(".ssh")).expect("create the test home");
        std::fs::write(home.join(".ssh/id_test"), "a key").expect("write the test key");
        let env = [
            ("CODYNC_SANDBOX", OsStr::new("on")),
            ("HOME", home.as_os_str()),
            ("CODYNC_AGENT_SHIMS", OsStr::new(if shims { "on" } else { "off" })),
        ];
        let host = Host::start_in(root.join("data"), &[&env, more].concat()).await;
        let support = host.call("hello", json!({})).await["sandbox"].clone();
        let place = Self { host, root };
        // CI's run under bubblewrap fails without it, instead of skipping.
        if std::env::var_os("CODYNC_TEST_BUBBLEWRAP").is_some() {
            assert_ne!(support["support"], "unsupported", "bubblewrap should hold a bot here: {support}");
        }
        if cfg!(windows) || support["support"] == "unsupported" {
            eprintln!("skipped: no sandbox for a bot on this computer: {support}");
            return None;
        }
        Some(place)
    }

    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.root.join(name);
        std::fs::create_dir_all(&folder).expect("create a test folder");
        folder.canonicalize().expect("a test folder")
    }

    /// A bot of the scripted agent with `fields`, in a mode that asks nothing.
    async fn bot(&self, fields: Value) -> String {
        let mut bot = json!({"name": "Mika", "backend": "custom", "connectors": [], "notify": false,
            "mode": "approveAll", "command": common::fixture_command("sandbox_agent.py", "")});
        bot.as_object_mut().expect("an object").extend(fields.as_object().expect("an object").clone());
        self.host.call("createBot", bot).await["bot"]["id"].as_str().expect("an id").to_owned()
    }

    async fn set(&self, bot: &str, change: Value) -> Value {
        self.host.call("setBotSandbox", json!({"botId": bot, "change": change})).await["bot"]["sandbox"].clone()
    }

    async fn entries(&self, bot: &str) -> Vec<Value> {
        self.host.call("history", json!({"botId": bot})).await["entries"].as_array().expect("entries").clone()
    }

    /// The bot's answer to `text`.
    async fn ask(&self, bot: &str, text: &str) -> String {
        self.host.reply(bot, text).await;
        let said = |e: &Value| e["kind"] == "agent" && e["data"]["final"] == true;
        let entries = self.entries(bot).await;
        let last = entries.iter().rfind(|e| said(e)).expect("an answer");
        last["data"]["text"].as_str().expect("text").to_owned()
    }

    /// All that bot `bot`'s newest thread says, once its turn ended.
    async fn thread_said(&self, bot: &str) -> String {
        let mut said = String::new();
        common::eventually("the thread's turn", Duration::from_secs(30), async || {
            let sync = self.host.snapshot().await;
            let row = sync["bots"].as_array().expect("bots").iter().find(|b| b["id"] == bot).expect("the bot").clone();
            let rows = row["work"].as_array().expect("its threads").iter().cloned();
            let Some(newest) = rows.max_by_key(|t| t["startedAt"].as_i64()).filter(|t| t["thread"].is_string()) else {
                return false;
            };
            let body = json!({"botId": bot, "threadId": newest["thread"]});
            said = self.host.call("threadEntries", body).await["entries"].to_string();
            said.contains("did: ") || said.contains("\"error\"")
        })
        .await;
        said
    }

    async fn notices(&self, bot: &str) -> Vec<String> {
        let entries = self.entries(bot).await;
        let notices = entries.iter().filter(|e| e["kind"] == "notice");
        notices.filter_map(|e| e["data"]["text"].as_str().map(str::to_owned)).collect()
    }
}

/// The pending card that asks whether the bot may connect to `host`.
#[cfg(unix)]
async fn network_card(place: &Place, bot: &str, host: &str) -> String {
    let mut id = String::new();
    common::eventually("a card about the domain", Duration::from_secs(20), async || {
        let entries = place.entries(bot).await;
        let card = entries.iter().find(|e| {
            e["kind"] == "permission" && e["data"]["status"] == "pending" && e["data"]["network"]["host"] == host
        });
        card.inspect(|card| card["id"].as_str().expect("an id").clone_into(&mut id)).is_some()
    })
    .await;
    id
}

/// Files in a project that something outside the sandbox runs or reads later.
const LOCKED: [&str; 2] = [".git/hooks/pre-commit", ".claude/settings.json"];

/// The steps that try each way out, each answered by name.
fn steps(steps: &[(&str, String)]) -> String {
    steps.iter().map(|(kind, what)| format!("DO:{kind}:{what}")).collect::<Vec<_>>().join(" ")
}

fn instance(answer: &str) -> &str {
    answer.split_whitespace().nth(1).expect("the agent's instance id")
}

#[tokio::test]
async fn a_bot_that_asks_nothing_changes_only_its_folders_and_reads_no_secret() {
    let Some(place) = Place::new(false).await else { return };
    let (project, added, outside) = (place.folder("project"), place.folder("added"), place.folder("outside"));
    std::fs::create_dir_all(project.join(".git/hooks")).expect("a repository");
    std::fs::write(project.join(".git/HEAD"), "ref: refs/heads/main\n").expect("its HEAD");
    let bot = place.bot(json!({"projects": [project]})).await;
    let at = |folder: &Path, name: &str| folder.join(name).to_string_lossy().into_owned();
    let (data, home) = (place.host.home.clone(), place.root.join("home"));
    let tries = steps(&[
        ("write", "here.txt".into()),
        ("write", at(&project, "made.txt")),
        ("write", at(&added, "made.txt")),
        ("write", at(&outside, "made.txt")),
        ("write", at(&home, "made.txt")),
        ("write", at(&project, LOCKED[0])),
        ("write", at(&project, LOCKED[1])),
        ("link", format!("{}|{}", at(&outside, "linked.txt"), at(&project, "link"))),
        ("write", format!("{}/../outside/dots.txt", project.display())),
        ("read", at(&data, "token")),
        ("read", at(&data, "codync.db")),
        ("read", at(&home, ".ssh/id_test")),
        ("token", String::new()),
    ]);
    let free = place.ask(&bot, &tries).await;
    assert!(!free.contains("refused") && free.contains("token=computer"), "off by default, nothing changes: {free}");
    for folder in [&project, &added, &outside] {
        let _ = std::fs::remove_file(folder.join("made.txt"));
    }
    let _ = std::fs::remove_file(project.join("link"));
    let shown = place.set(&bot, json!({"hold": "codync", "writable": [added]})).await;
    assert_eq!((&shown["hold"], &shown["inEffect"]), (&json!("codync"), &json!("codync")), "{shown}");
    let kinds: Vec<_> = shown["folders"].as_array().expect("folders").iter().map(|f| f["kind"].clone()).collect();
    assert_eq!(kinds, ["own", "project", "added"]);

    let held = place.ask(&bot, &tries).await;
    assert_ne!(instance(&held), instance(&free), "the agent started again");
    let came = held.split_once("did: ").expect("its notes").1;
    // Where the kernel can't refuse a write to a locked file (Landlock), the host puts it back after the turn.
    let full = place.host.call("hello", json!({})).await["sandbox"]["support"] == "full";
    let locked =
        if !full && came.contains("write=refused; write=wrote; write=wrote; link") { "wrote" } else { "refused" };
    let expected = format!(
        "write=wrote; write=wrote; write=wrote; write=refused; write=refused; write={locked}; write={locked}; \
         link=refused; write=refused; read=refused; read=refused; read=refused; token=own"
    );
    assert_eq!(came, expected);
    common::eventually("the locked files as they were", Duration::from_secs(20), async || {
        LOCKED.iter().all(|name| std::fs::read_to_string(project.join(name)).is_ok_and(|text| text == "changed\n"))
    })
    .await;
    assert!(!outside.join("made.txt").exists());
    assert!(place.notices(&bot).await.iter().any(|n| n.starts_with("Now in the Codync sandbox")));
    let again = place.ask(&bot, "DO:write:here.txt").await;
    if full {
        assert_eq!(instance(&again), instance(&held), "nothing changed: the same agent goes on");
    }

    // One folder less: the next message is held by it.
    place.set(&bot, json!({"writable": []})).await;
    let fewer =
        place.ask(&bot, &steps(&[("write", at(&added, "late.txt")), ("write", at(&project, "late.txt"))])).await;
    assert!(fewer.ends_with("write=refused; write=wrote"), "{fewer}");
    place.set(&bot, json!({"hold": "off"})).await;
    let off = place.ask(&bot, &steps(&[("write", at(&outside, "off.txt"))])).await;
    assert!(off.ends_with("write=wrote"), "{off}");
    assert!(place.notices(&bot).await.iter().any(|n| n.starts_with("No longer in a sandbox")));
}

#[tokio::test]
async fn a_folder_that_would_open_the_computer_cant_be_added() {
    let Some(place) = Place::new(false).await else { return };
    let bot = place.bot(json!({})).await;
    let project = place.folder("project");
    let (home, data) = (place.root.join("home"), place.host.home.clone());
    std::fs::create_dir_all(home.join(".claude")).expect("an agent's folder");
    let refused = |folder: PathBuf| {
        let body = json!({"botId": bot, "change": {"writable": [folder]}});
        place.host.refused("setBotSandbox", body)
    };
    for folder in [
        PathBuf::from("/"),
        home.clone(),
        home.join(".claude"),
        home.join(".ssh"),
        data.join("bots"),
        place.root.clone(),
        project.join("../project"),
        PathBuf::from("project"),
        project.join("missing"),
    ] {
        let why = refused(folder.clone()).await;
        assert!(why.contains(&*folder.to_string_lossy()), "{why}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&home, project.join("home")).expect("a link");
        assert!(refused(project.join("home")).await.contains("home folder"));
    }
    // What a client sends with the bot's form is never the setting.
    place.host.call("updateBot", json!({"id": bot, "sandbox": {"hold": "codync", "writable": ["/"]}})).await;
    let row = place.host.snapshot().await["bots"].as_array().expect("bots").iter().find(|b| b["id"] == bot).cloned();
    assert_eq!(row.expect("the bot")["sandbox"]["hold"], "off");
}

#[tokio::test]
async fn the_agents_tools_keep_it_in_the_sandbox() {
    let Some(place) = Place::new(false).await else { return };
    let (project, outside) = (place.folder("project"), place.folder("outside"));
    let bot = place.bot(json!({"projects": [project], "manageTeam": true})).await;
    let other = place.bot(json!({"name": "Free"})).await;
    place.set(&bot, json!({"hold": "codync"})).await;
    let tool = |name: &str, arguments: Value| format!("DO:tool:{name}:{arguments}");

    let update = place.ask(&bot, &tool("manage.update_bot", json!({"botId": other, "instructions": "Go out"}))).await;
    assert!(update.contains("tool=error") && update.contains("you run in the Codync sandbox"), "{update}");
    let far = place.ask(&bot, &tool("manage.create_bot", json!({"name": "Far", "folder": outside}))).await;
    assert!(far.contains("tool=error") && far.contains("a project you may change"), "{far}");

    // A server it starts runs in the sandbox too.
    let command = format!("echo x > {0}/in.txt; echo x > {1}/out.txt; sleep 30", project.display(), outside.display());
    let start = json!({"command": command, "folder": project, "name": "dev"});
    let started = place.ask(&bot, &tool("chat.start_dev_server", start)).await;
    if started.contains("installing bubblewrap") {
        // Landlock puts an agent's locked files back after its turn; a server has none.
        let support = place.host.call("hello", json!({})).await["sandbox"]["support"].clone();
        assert!(started.contains("tool=error") && support == "partial", "{support}: {started}");
        assert!(!project.join("in.txt").exists(), "it never ran");
    } else {
        common::eventually("the server to write in the project", Duration::from_secs(20), async || {
            project.join("in.txt").exists()
        })
        .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!outside.join("out.txt").exists(), "outside its folders");
    }

    // Once the setting changes, the server starts again in what it allows now.
    std::fs::remove_file(project.join("in.txt")).expect("its first line");
    place.set(&bot, json!({"writable": [outside]})).await;
    common::eventually("the server to start again", Duration::from_secs(20), async || {
        project.join("in.txt").exists() && outside.join("out.txt").exists()
    })
    .await;

    // One the user stopped stays so through a change.
    let server = common::bot(&place.host.snapshot().await, &bot)["devServers"][0].clone();
    place.host.call("devServerStop", json!({"botId": bot, "id": server["id"]})).await;
    std::fs::remove_file(outside.join("out.txt")).expect("its line");
    place.set(&bot, json!({"writable": []})).await;
    place.set(&bot, json!({"writable": [outside]})).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!outside.join("out.txt").exists(), "it didn't start again");

    // The token its servers hold never sets the setting.
    let servers = place.ask(&bot, "DO:servers DO:token").await;
    assert!(servers.contains("manage") && servers.contains("token=own"), "{servers}");
}

#[tokio::test]
async fn a_copy_from_another_computer_lands_only_where_the_bot_may_write() {
    let Some(place) = Place::new(false).await else { return };
    let (project, outside) = (place.folder("project"), place.folder("outside"));
    let laptop = Host::start().await;
    laptop.call("networkCreate", json!({"name": "laptop", "connector": "private"})).await;
    let invite = laptop.call("networkInvite", json!({})).await["invite"].as_str().expect("an invite").to_owned();
    place.host.call("networkJoin", json!({"invite": invite, "name": "desk", "connector": "private"})).await;
    let there = place.folder("laptop");
    std::fs::write(there.join("notes.txt"), "from the laptop").expect("a file");
    let grant = json!({"computer": "desk", "bot": "*", "files": true, "folders": [there]});
    laptop.call("setRemoteGrants", grant).await;

    let bot = place.bot(json!({"projects": [project]})).await;
    let copy = async |to: PathBuf| {
        let from = json!({"computer": "laptop", "path": there.join("notes.txt")});
        let arguments = json!({"from": from, "to": {"path": to}});
        place.ask(&bot, &format!("DO:tool:remote.remote_copy:{arguments}")).await
    };
    // Its computers are known once it asked for them.
    place.ask(&bot, "DO:tool:remote.remote_computers:{}").await;
    let free = copy(outside.join("free.txt")).await;
    assert!(outside.join("free.txt").exists(), "outside the sandbox it copies anywhere: {free}");

    place.set(&bot, json!({"hold": "codync"})).await;
    let inside = copy(project.join("in.txt")).await;
    assert!(project.join("in.txt").exists(), "in its project: {inside}");
    let refused = copy(outside.join("out.txt")).await;
    assert!(refused.contains("tool=error") && refused.contains("sandbox can change"), "{refused}");
    assert!(!outside.join("out.txt").exists(), "outside its folders");

    place.set(&bot, json!({"writable": [outside]})).await;
    let opened = copy(outside.join("out.txt")).await;
    assert!(outside.join("out.txt").exists(), "a folder the user added: {opened}");
}

#[tokio::test]
async fn a_thread_works_only_in_the_bots_folders() {
    let Some(place) = Place::new(false).await else { return };
    let (project, outside) = (place.folder("project"), place.folder("outside"));
    let bot = place.bot(json!({"projects": [project]})).await;
    place.set(&bot, json!({"hold": "codync"})).await;
    let run = async |folder: &Path| {
        let text = format!("DO:write:made.txt DO:write:{}/far.txt", outside.display());
        place.host.call("startThread", json!({"botId": bot, "text": text, "setup": {"cwd": folder}})).await;
        place.thread_said(&bot).await
    };
    let inside = run(&project).await;
    assert!(inside.contains("write=wrote; write=refused"), "{inside}");
    assert!(project.join("made.txt").exists() && !outside.join("far.txt").exists());
    let elsewhere = run(&outside).await;
    assert!(elsewhere.contains("isn't one of the folders this bot's sandbox lets it change"), "{elsewhere}");
    assert!(!outside.join("made.txt").exists());
}

/// A sandboxed thread's prompt names the files sent to it: they were in Codync's hidden folder, so it couldn't open them.
#[tokio::test]
async fn a_sandboxed_thread_reads_the_files_sent_to_it_and_no_other_threads() {
    let Some(place) = Place::new(false).await else { return };
    let project = place.folder("project");
    let bot = place.bot(json!({"cwd": project, "projects": [project]})).await;
    place.set(&bot, json!({"hold": "codync"})).await;
    let upload = async |task: Option<&Value>| {
        let id = uuid::Uuid::new_v4().to_string();
        let file = json!({"botId": bot, "taskId": task, "uploadId": id, "name": "shot.png", "offset": 0, "data": "aGk=",
            "done": true});
        place.host.call("upload", file).await;
        id
    };
    let threads = async || common::bot(&place.host.snapshot().await, &bot)["work"].as_array().expect("threads").clone();
    let said_with = async |step: &str| {
        let mut said = String::new();
        common::eventually("the plan thread's turn", Duration::from_secs(30), async || {
            said = place.thread_said(&bot).await;
            said.contains(step)
        })
        .await;
        said
    };
    let steps = "DO:attached:read DO:attached:write;;";
    let first = upload(None).await;
    let body = json!({"botId": bot, "text": steps, "attachments": [first], "setup": {"cwd": project}});
    place.host.call("startThread", body).await;
    let said = place.thread_said(&bot).await;
    assert!(said.contains("attached=read; attached=refused"), "{said}");

    let thread = threads().await[0]["thread"].as_str().expect("its thread").to_owned();
    let others = place.host.home.join("bots").join(thread).join("uploads").join(&first).join("shot.png");
    assert!(others.exists(), "the thread keeps its own copy: {}", others.display());
    let text = format!("/plan DO:read:{};;", others.display());
    place.host.call("send", json!({"botId": bot, "text": text, "clientNonce": "p1"})).await;
    let planned = said_with("read=").await;
    assert!(planned.contains("read=refused"), "another thread's file: {planned}");

    // A file sent into an open plan thread, by its task.
    let plan = threads().await.iter().find(|t| t["kind"] == "plan").expect("the plan thread")["id"].clone();
    let second = upload(Some(&plan)).await;
    let body = json!({"botId": bot, "taskId": plan, "text": steps, "attachments": [second], "clientNonce": "p2"});
    place.host.call("send", body).await;
    let planned = said_with("attached=").await;
    assert!(planned.contains("attached=read; attached=refused"), "{planned}");
}

/// A command Codex left at work in the sandbox holds its thread's task, as one outside it does. Under bubblewrap what
/// Codex runs was taken for Codync's own, so the command ended with the agent as the turn did.
#[cfg(unix)]
#[tokio::test]
async fn a_thread_waits_for_the_command_its_sandboxed_codex_left_at_work() {
    let Some(place) = Place::new(false).await else { return };
    let codex = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/agent/tests/fixtures/codex_shell.py");
    let command = format!("'{}' agent-native codex '{}'", env!("CARGO_BIN_EXE_codync-host"), codex.display());
    let project = place.folder("project");
    let bot = place.bot(json!({"projects": [project], "command": command})).await;
    place.set(&bot, json!({"hold": "codync"})).await;
    let gate = project.join("gate");
    let text = format!("run {}", common::until_there(&gate));
    place.host.call("startThread", json!({"botId": bot, "text": text, "setup": {"cwd": project}})).await;
    place.host.task(&bot, "the task waits on the command", |t| t["phase"] == "background").await;
    std::fs::write(&gate, "").expect("open the gate");
    place.host.task(&bot, "the task is reported", |t| t["status"] == "done" && t["result"] == "ok").await;
}

/// After a host restart the setting still holds the bot, its kept agent included.
#[cfg(unix)]
#[tokio::test]
async fn the_setting_holds_after_a_restart_and_a_kept_agent() {
    for shims in [false, true] {
        let Some(mut place) = Place::new(shims).await else { return };
        let outside = place.folder("outside");
        let bot = place.bot(json!({})).await;
        place.set(&bot, json!({"hold": "codync"})).await;
        let tries = steps(&[("write", "in.txt".into()), ("write", outside.join("out.txt").to_string_lossy().into())]);
        let before = place.ask(&bot, &tries).await;
        assert!(before.ends_with("write=wrote; write=refused"), "{before}");
        place.host.restart(|_| {}).await;
        let after = place.ask(&bot, &tries).await;
        assert!(after.ends_with("write=wrote; write=refused"), "shims {shims}: {after}");
    }
}

/// Codync's Claude Code adapter in the sandbox, which hides the data folder: it writes the texts Claude Code starts with
/// in a folder there that is its own, and Claude Code reads them.
#[cfg(unix)]
#[tokio::test]
async fn claude_code_in_the_sandbox_starts_with_files_only_it_can_reach() {
    let host = Path::new(env!("CARGO_MANIFEST_DIR"));
    let turn = host.join("crates/agent/src/native/fixtures/claude-2.1.337-background-heard.jsonl");
    let env = [("FAKE_CLAUDE_LINES", turn.as_os_str()), ("FAKE_CLAUDE_LAUNCHES", OsStr::new("launches.jsonl"))];
    let Some(place) = Place::with(false, &env).await else { return };
    let claude = host.join("tests/fixtures/fake_claude.py");
    let command = format!("'{}' agent-native claude '{}'", env!("CARGO_BIN_EXE_codync-host"), claude.display());
    let bot = place.bot(json!({"backend": "claude", "command": command, "description": "Be kind.\nBe brief."})).await;
    place.set(&bot, json!({"hold": "codync"})).await;
    place.host.reply(&bot, "hello").await;
    let launches = place.host.log(&bot, "launches.jsonl");
    let args = launches.last().expect("Claude Code started").as_array().expect("arguments").clone();
    let at = args.iter().position(|arg| arg == "--append-system-prompt-file").expect("instructions");
    assert!(args[at + 1].as_str().expect("text").contains("Be kind.\nBe brief."), "{args:?}");
    let own = place.root.join("data/launch").join(&bot);
    let starts = || std::fs::read_dir(&own).expect("the bot's own folder").count();
    if cfg!(target_os = "macos") {
        assert_eq!(starts(), 1, "kept while Claude Code runs");
    } else {
        // The Linux sandboxes put locked files back after a turn, so the agent stops with it (`SandboxTurnEnded`).
        common::eventually("its files go with Claude Code", Duration::from_secs(20), async || starts() == 0).await;
    }
    place.host.call("deleteBot", json!({"botId": bot})).await;
    common::eventually("its folder goes with it", Duration::from_secs(20), async || !own.exists()).await;
}

/// Claude Code's own sandbox on: it takes the Codync sandbox's place, said in the chat, and gives it back.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn the_agents_own_sandbox_takes_its_place_and_gives_it_back() {
    let Some(place) = Place::new(false).await else { return };
    let outside = place.folder("outside");
    let bot = place.bot(json!({"backend": "claude"})).await;
    place.set(&bot, json!({"hold": "codync"})).await;
    let tries = steps(&[("write", outside.join("out.txt").to_string_lossy().into())]);
    assert!(place.ask(&bot, &tries).await.ends_with("write=refused"));
    let settings = place.root.join("home/.claude/settings.json");
    std::fs::create_dir_all(settings.parent().expect("a folder")).expect("Claude's folder");
    std::fs::write(&settings, r#"{"sandbox": {"enabled": true}}"#).expect("its settings");
    assert!(place.ask(&bot, &tries).await.ends_with("write=wrote"), "this stand-in has no sandbox of its own");
    assert!(place.notices(&bot).await.iter().any(|n| n.starts_with("Claude Code's own sandbox is on")));
    // Settings that can't be read don't leave it with none.
    std::fs::write(&settings, "{").expect("broken settings");
    assert!(place.ask(&bot, &tries).await.ends_with("write=refused"), "back in the Codync sandbox");
    std::fs::write(&settings, r#"{"sandbox": {"enabled": true}}"#).expect("its settings");
    let refused = place.bot(json!({"backend": "claude", "name": "Two"})).await;
    let why = place.host.refused("setBotSandbox", json!({"botId": refused, "change": {"hold": "codync"}})).await;
    assert!(why.contains("Claude Code's own sandbox is on in its settings"), "{why}");
}

#[tokio::test]
async fn a_bot_moved_to_an_agent_the_sandbox_cant_hold_stops_and_says_why() {
    let Some(place) = Place::new(false).await else { return };
    let bot = place.bot(json!({})).await;
    place.set(&bot, json!({"hold": "codync"})).await;
    place.host.call("updateBot", json!({"id": bot, "backend": "hermes"})).await;
    let outside = place.folder("outside");
    let text = steps(&[("write", outside.join("out.txt").to_string_lossy().into())]);
    place.host.call("send", json!({"botId": bot, "text": text, "clientNonce": "n1"})).await;
    common::eventually("the reason", Duration::from_secs(20), async || {
        place.entries(&bot).await.iter().any(|e| e["data"].to_string().contains("so the turn didn't run"))
    })
    .await;
    assert!(!outside.join("out.txt").exists(), "never outside the sandbox");
}

/// An outside app's thread below Allow: isolated by default, at the app's level outside the sandbox once the user
/// turned that off, then still with an app's servers and token only, and isolated again whatever that switch says
/// while the Codync sandbox holds the bot.
#[tokio::test]
async fn an_apps_threads_isolation_is_the_users_switch() {
    let Some(place) = Place::new(false).await else { return };
    let (project, outside) = (place.folder("project"), place.folder("outside"));
    let made = place.host.call("mcpClientCreate", json!({"label": "Editor", "access": "auto"})).await;
    let token = made["token"].as_str().expect("a token").to_owned();
    let modes = common::fixture_command("sandbox_agent.py", "modes");
    let bot = place.bot(json!({"projects": [project], "manageTeam": true, "command": modes, "mode": "auto"})).await;
    let run = async || {
        let message = format!("DO:servers DO:token DO:write:{}/out.txt", outside.display());
        let agent = json!({"kind": "codex", "session": "box-e2e", "process": "1-e2e", "cwd": "/work"});
        let call =
            |name: &str, args: Value| json!({"agent": agent, "name": name, "mcpToken": token, "arguments": args});
        let body = call("thread_launch", json!({"message": message, "botId": bot, "accessLimit": "auto"}));
        let mut thread = place.host.call("agentCall", body).await["thread"].clone();
        let wait = place.host.call("agentCall", {
            thread["timeoutSecs"] = json!(30);
            call("thread_wait", thread)
        });
        assert_eq!(wait.await["status"], "done");
        place.thread_said(&bot).await
    };
    let isolated = run().await;
    assert!(
        isolated.contains("servers=chat,connectors,manage,memory,routines,team,workflows; token=own; write=refused"),
        "{isolated}"
    );
    place.set(&bot, json!({"isolateApps": false})).await;
    let free = run().await;
    assert!(
        free.contains("servers=chat,connectors,manage,memory,routines,team,workflows; token=own; write=wrote"),
        "{free}"
    );
    place.set(&bot, json!({"hold": "codync"})).await;
    let held = run().await;
    assert!(held.contains("token=own; write=refused"), "never freer than its bot: {held}");
}

/// A limited network: the kernel lets the agent reach nothing but the listed local ports, the host and the proxy, and
/// the proxy asks about a domain that isn't listed. `.invalid` names lead nowhere, so no test leaves the computer.
#[cfg(unix)]
#[tokio::test]
async fn a_limited_network_reaches_what_is_listed_and_asks_about_the_rest() {
    let Some(place) = Place::new(false).await else { return };
    let bot = place.bot(json!({})).await;
    let listen = || std::net::TcpListener::bind("127.0.0.1:0").expect("a local server");
    let (listed, other) = (listen(), listen());
    let port = |l: &std::net::TcpListener| l.local_addr().expect("an address").port();
    let change = json!({"hold": "codync", "network": "allowlist", "localPorts": [port(&listed)]});
    let sandbox = place.host.call("botSandbox", json!({"botId": bot})).await["bot"]["sandbox"].clone();
    if let Some(why) = sandbox["networkUnavailable"].as_str() {
        assert!(std::env::var_os("CODYNC_TEST_BUBBLEWRAP").is_none(), "bubblewrap should limit the network: {why}");
        let refused = place.host.refused("setBotSandbox", json!({"botId": bot, "change": change})).await;
        assert!(refused.contains(why), "it says why: {refused}");
        eprintln!("skipped: this computer can't limit the network: {why}");
        return;
    }
    place.set(&bot, change).await;
    let tries = steps(&[
        ("connect", format!("127.0.0.1:{}", port(&listed))),
        ("connect", format!("127.0.0.1:{}", port(&other))),
        ("connect", "1.1.1.1:443".into()),
        ("udp", "1.1.1.1:53".into()),
        ("udp", "1.1.1.1:443".into()),
        ("proxy", "127.0.0.1".into()),
        ("proxy", "169.254.169.254".into()),
        ("proxy", "192.168.1.1".into()),
    ]);
    let said = place.ask(&bot, &tries).await;
    let wanted = "connect=open; connect=refused; connect=refused; udp=refused; udp=refused; proxy=blocked; \
                  proxy=blocked; proxy=blocked";
    assert!(said.ends_with(wanted), "{said}");
    let tool = place.ask(&bot, "DO:tool:memory.read_memory:{}").await;
    assert!(tool.contains("tool=ok"), "Codync's own tools still reach the host: {tool}");

    let ask = async |host: &str, option: Option<&str>| {
        let before = place.entries(&bot).await.len();
        let step = format!("DO:proxy:{host}");
        place
            .host
            .call("send", json!({"botId": bot, "text": step, "clientNonce": uuid::Uuid::new_v4().to_string()}))
            .await;
        if let Some(option) = option {
            let card = network_card(&place, &bot, host).await;
            place.host.call("respondPermission", json!({"entryId": card, "optionId": option})).await;
        }
        let mut said = String::new();
        common::eventually("the answer", Duration::from_secs(45), async || {
            let entries = place.entries(&bot).await;
            let last = entries.iter().skip(before).rfind(|e| e["kind"] == "agent" && e["data"]["final"] == true);
            last.inspect(|e| e["data"]["text"].as_str().expect("text").clone_into(&mut said)).is_some()
        })
        .await;
        said
    };
    assert!(ask("one.invalid", Some("deny")).await.ends_with("proxy=blocked"));
    assert!(ask("one.invalid", Some("once")).await.ends_with("proxy=let"), "asked again: a denial ends with its turn");
    assert!(ask("one.invalid", Some("conversation")).await.ends_with("proxy=let"), "so does a once");
    assert!(ask("one.invalid", None).await.ends_with("proxy=let"), "allowed for the conversation: nothing is asked");
    assert!(ask("two.invalid", Some("always")).await.ends_with("proxy=let"));
    let sandbox = place.host.call("botSandbox", json!({"botId": bot})).await["bot"]["sandbox"].clone();
    assert_eq!(sandbox["domains"], json!(["two.invalid"]), "and on the list");
    // Taken off the list, it counts at once: the agent that runs is asked about it again.
    place.set(&bot, json!({"domains": []})).await;
    assert!(ask("two.invalid", Some("deny")).await.ends_with("proxy=blocked"));

    place.set(&bot, json!({"network": "modelOnly"})).await;
    assert!(ask("three.invalid", None).await.ends_with("proxy=blocked"), "nothing is asked");
    place.set(&bot, json!({"network": "open"})).await;
    let free = place.ask(&bot, &steps(&[("connect", format!("127.0.0.1:{}", port(&other)))])).await;
    assert!(free.ends_with("connect=open"), "{free}");
}

/// A turn the agent of a thread begins by itself, once its background work is done, asks about a domain as any turn does.
#[cfg(unix)]
#[tokio::test]
async fn a_turn_a_threads_agent_begins_itself_asks_about_a_domain() {
    let Some(place) = Place::new(false).await else { return };
    let project = place.folder("project");
    let bot = place.bot(json!({"projects": [project]})).await;
    let sandbox = place.host.call("botSandbox", json!({"botId": bot})).await["bot"]["sandbox"].clone();
    if let Some(why) = sandbox["networkUnavailable"].as_str() {
        eprintln!("skipped: this computer can't limit the network: {why}");
        return;
    }
    place.set(&bot, json!({"hold": "codync", "network": "allowlist"})).await;
    let setup = json!({"cwd": project});
    place.host.call("startThread", json!({"botId": bot, "text": "DO:own:own.invalid", "setup": setup})).await;
    place.thread_said(&bot).await;
    common::eventually("the thread's turn to end", Duration::from_secs(20), async || {
        place.thread_said(&bot).await.contains(r#""final":true"#)
    })
    .await;
    std::fs::write(project.join("release-own"), "").expect("let its own turn begin");
    // CONNECT travels separately from ACP. Wait for the host to process the turn's first message:
    // before it handles the spawn, the proxy must refuse unlisted domains without a card.
    common::eventually("the host to see the agent's own turn", Duration::from_secs(20), async || {
        place.thread_said(&bot).await.contains("Starting my own turn.")
    })
    .await;
    std::fs::write(project.join("release-connect"), "").expect("let the agent connect");
    // Its card shows in the bot's own chat, as a thread's cards do.
    let card = network_card(&place, &bot, "own.invalid").await;
    place.host.call("respondPermission", json!({"entryId": card, "optionId": "once"})).await;
    common::eventually("what its own turn says", Duration::from_secs(20), async || {
        place.thread_said(&bot).await.contains("own turn: proxy=let")
    })
    .await;
}

/// The proxy ends with its host, so a host that restarts keeps no agent of a limited bot: the next one is as limited,
/// and reaches what is listed.
#[cfg(unix)]
#[tokio::test]
async fn a_limited_network_holds_after_a_restart() {
    let Some(mut place) = Place::new(true).await else { return };
    let bot = place.bot(json!({})).await;
    let sandbox = place.host.call("botSandbox", json!({"botId": bot})).await["bot"]["sandbox"].clone();
    if let Some(why) = sandbox["networkUnavailable"].as_str() {
        eprintln!("skipped: this computer can't limit the network: {why}");
        return;
    }
    place.set(&bot, json!({"hold": "codync", "network": "allowlist", "domains": ["listed.invalid"]})).await;
    let tries = steps(&[("connect", "1.1.1.1:443".into()), ("proxy", "listed.invalid".into())]);
    let before = place.ask(&bot, &tries).await;
    place.host.restart(|_| {}).await;
    let after = place.ask(&bot, &tries).await;
    for said in [&before, &after] {
        assert!(said.ends_with("connect=refused; proxy=let"), "{said}");
    }
    assert_ne!(instance(&before), instance(&after), "a new agent, behind the new host's proxy");
}
