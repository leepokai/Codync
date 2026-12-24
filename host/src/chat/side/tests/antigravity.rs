//! Antigravity's side questions, on a stand-in for its CLI that says how it ran ([`AGENT`]): with Turbo's launch flag or
//! not, in which mode, and what its request to run a command was answered. The unit tests' host never runs the sandbox,
//! so they start where `/side` has picked one ([`ask`]).

use super::*;
use crate::chat::oneshot;
use codync_agent::backends::TestSearchPath;
use codync_agent::modes::BYPASS;
use codync_agent::turbo::SKIP_PERMISSIONS;
use codync_network::Access;

/// Stands in for Antigravity's `agy acp`. Its session lists Antigravity's modes and opens in `default`; it wants to run
/// one command, and asks first unless it was launched with Turbo's flag. Its answer says how it ran: `turbo` (whether it
/// got the flag), `mode` and `switches` (the mode the host put it in, and how often it did), `asked` (`never`, or what
/// its request was answered). `HOLD` in the question: first it leaves `working` in its folder, says nothing until
/// `release` is there, 10 seconds at most, and leaves `went-on`. Run with `limited`, it is out of usage.
const AGENT: &str = r#"
import json, pathlib, sys, time
turbo = "--dangerously-skip-permissions" in sys.argv
mode, switches = "default", 0
def send(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)
def ask():
    options = [{"optionId": "allow", "name": "Allow", "kind": "allow_once"},
               {"optionId": "always", "name": "Always allow", "kind": "allow_always"}]
    tool = {"toolCallId": "run", "title": "Run a command", "kind": "execute"}
    send({"id": "permission", "method": "session/request_permission",
          "params": {"sessionId": "side", "toolCall": tool, "options": options}})
    for line in sys.stdin:
        answer = json.loads(line)
        if answer.get("id") == "permission":
            return answer.get("result", {}).get("outcome", {}).get("optionId", "cancelled")
for line in sys.stdin:
    message = json.loads(line)
    method, rid, params = message.get("method"), message.get("id"), message.get("params", {})
    if rid is None:
        continue
    result = {}
    if method == "initialize":
        result = {"protocolVersion": 1, "agentInfo": {"name": "Antigravity ACP Server", "version": "1.5.25"},
                  "agentCapabilities": {"loadSession": True, "sessionCapabilities": {"resume": {}, "list": {}}}}
    elif method == "session/new":
        modes = [{"id": id, "name": id.title()} for id in ("default", "auto", "plan")]
        result = {"sessionId": "side", "modes": {"currentModeId": mode, "availableModes": modes}}
    elif method == "session/set_mode":
        mode, switches = params["modeId"], switches + 1
    elif method == "session/prompt" and "limited" in sys.argv:
        limit = {"code": -32603, "message": "You've hit your limit", "data": {"errorKind": "rate_limit"}}
        send({"id": rid, "error": limit})
        continue
    elif method == "session/prompt":
        if "HOLD" in params["prompt"][0]["text"]:
            pathlib.Path("working").touch()
            until = time.time() + 10
            while time.time() < until and not pathlib.Path("release").exists():
                time.sleep(0.01)
            pathlib.Path("went-on").touch()
        text = f"turbo: {turbo} mode: {mode} switches: {switches} asked: {'never' if turbo else ask()}"
        send({"method": "session/update", "params": {"sessionId": "side", "update": {
            "sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})
        result = {"stopReason": "end_turn"}
    send({"id": rid, "result": result})
"#;

/// An Antigravity bot on a host of its own, where the stand-in is the official CLI.
struct Agy {
    hub: Arc<Hub>,
    cfg: BotConfig,
    dir: PathBuf,
    _path: TestSearchPath,
}

impl Drop for Agy {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

impl Agy {
    /// In `mode`, on the official CLI; or with `own`, on a command of the user's own that runs the stand-in with those
    /// arguments.
    fn new(mode: Option<&str>, own: Option<&str>) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        crate::agent::init_runtime();
        let dir = temp();
        std::fs::create_dir_all(dir.join("a")).unwrap();
        let (agent, agy) = (dir.join("agent.py"), dir.join("agy"));
        std::fs::write(&agent, AGENT).unwrap();
        let run = codync_agent::shell::python(&agent);
        let cli = format!("#!/bin/sh\nif [ \"$1\" = --version ]; then echo 1.5.25; exit; fi\nexec {run} \"$@\"\n");
        std::fs::write(&agy, cli).unwrap();
        std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = TestSearchPath::set(dir.clone());
        let cfg: BotConfig = serde_json::from_value(json!({
            "id": "a", "name": "Tester", "backend": "antigravity", "cwd": dir.join("a"), "mode": mode,
            "command": own.map(|args| format!("{run} {args}")), "notify": false,
        }))
        .unwrap();
        // Never started: a started host sends its analytics on, and `launches` reads them.
        let hub = crate::chat::calls::context::tests::hub();
        hub.store.save_bot(&cfg).unwrap();
        Self { hub, cfg, dir, _path: path }
    }

    /// The kinds of option each approval card it showed offers.
    fn cards(&self) -> Vec<Vec<String>> {
        let kinds = |card: Entry| {
            card.data["options"].as_array().unwrap().iter().map(|o| o["kind"].as_str().unwrap().into()).collect()
        };
        self.permissions().map(kinds).collect()
    }

    /// Its approval cards.
    fn permissions(&self) -> impl Iterator<Item = Entry> {
        self.hub.store.history("a", i64::MAX, 100).unwrap().into_iter().filter(|e| e.kind == "permission")
    }

    /// What side question `question` is answered, with every card it shows allowed.
    async fn ask(&self, question: &str) -> Result<String> {
        let allowing = async {
            loop {
                for card in self.permissions().filter(|card| card.data["status"] == "pending") {
                    press(&self.hub, &card, Some("allow")).await.unwrap();
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let jobs = Jobs::side(&self.cfg, &Gateways::default());
        tokio::select! {
            answer = ask(&self.hub, &jobs, |_| Ok(Profile::Off), question, None) => answer.map(|answer| answer.text),
            () = allowing => unreachable!("it goes on until the question ends"),
        }
    }

    /// What a side question is answered when `change` happens while its agent works on it, silent.
    async fn ask_while(&self, change: impl FnOnce()) -> Result<String> {
        let working = async {
            while !self.dir.join("a/working").exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            change();
        };
        let working = tokio::time::timeout(Duration::from_mins(1), working);
        let (answer, changed) = tokio::join!(self.ask("HOLD what's done?"), working);
        changed.expect("the question's agent got to work");
        answer
    }

    /// Its `turbo_launch` events as `work outcome reason`, read once.
    fn launches(&self) -> Vec<String> {
        let said =
            |e: &Value| ["work", "outcome", "reason"].map(|k| e["properties"][k].as_str().unwrap_or("-")).join(" ");
        let events = self.hub.analytics.take_events();
        events.iter().filter(|e| e["event"] == "turbo_launch").map(said).collect()
    }
}

/// The bug: every tool call of a side question asked, on a bot whose chat asks nothing.
#[tokio::test]
async fn a_side_question_of_a_bot_in_turbo_runs_in_turbo_and_asks_nothing() {
    let agy = Agy::new(Some(BYPASS), None);
    let answer = agy.ask("what's done?").await.unwrap();
    assert_eq!(answer, "turbo: True mode: default switches: 0 asked: never");
    assert!(agy.cards().is_empty(), "no approval card: {:?}", agy.cards());
    assert_eq!(agy.launches(), ["side started -"]);
}

#[tokio::test]
async fn a_side_question_of_a_bot_in_another_mode_still_asks_as_that_mode_does() {
    for (mode, expected) in [
        (None, "turbo: False mode: default switches: 0 asked: allow"),
        (Some("auto"), "turbo: False mode: auto switches: 1 asked: allow"),
        (Some("plan"), "turbo: False mode: plan switches: 1 asked: allow"),
    ] {
        let agy = Agy::new(mode, None);
        assert_eq!(agy.ask("what's done?").await.unwrap(), expected, "{mode:?}");
        assert_eq!(agy.cards(), [["allow_once", "allow_always"]], "{mode:?}: the user answers what it asks");
        assert!(agy.launches().is_empty(), "{mode:?} isn't Turbo");
    }
}

/// Without the official CLI nothing carries Turbo's flag, so a side question works in the mode that stands in for it in
/// the bot's chat. A flag in the user's own command is theirs, not Codync's Turbo.
#[tokio::test]
async fn a_side_question_without_the_official_cli_works_in_turbos_stand_in() {
    for (args, expected) in [
        ("", "turbo: False mode: auto switches: 1 asked: allow"),
        (SKIP_PERMISSIONS, "turbo: True mode: auto switches: 1 asked: never"),
    ] {
        let agy = Agy::new(Some(BYPASS), Some(args));
        assert_eq!(agy.ask("what's done?").await.unwrap(), expected, "{args:?}");
        assert_eq!(agy.launches(), ["side refused cli_unavailable"], "{args:?}");
    }
}

/// While a ceiling holds the bot's chat it holds its side questions the same: no flag, a mode no freer than it (never
/// Turbo's stand-in, which is for a missing CLI), and cards that never offer Always allow.
#[tokio::test]
async fn a_ceiling_on_the_chat_holds_a_side_question_to_its_mode() {
    for (mode, access, expected) in [
        (BYPASS, Access::Ask, "turbo: False mode: default switches: 0 asked: allow"),
        (BYPASS, Access::Auto, "turbo: False mode: default switches: 0 asked: allow"),
        ("auto", Access::Ask, "turbo: False mode: default switches: 0 asked: allow"),
        ("auto", Access::Auto, "turbo: False mode: auto switches: 1 asked: allow"),
    ] {
        let agy = Agy::new(Some(mode), None);
        agy.hub.ceilings.set("a", access);
        assert_eq!(agy.ask("what's done?").await.unwrap(), expected, "{mode} under {access:?}");
        assert_eq!(agy.cards(), [["allow_once"]], "{mode} under {access:?}");
        assert!(agy.launches().is_empty(), "no CLI was missing: {mode} under {access:?}");
    }
}

/// Neither the flag nor what a freer mode already does can be taken back, so the question stops, and at once: its agent
/// may be busy with one step for minutes.
#[tokio::test]
async fn a_stricter_ceiling_that_comes_while_a_side_question_runs_stops_it() {
    for (mode, launches) in [(BYPASS, &["side started -", "side refused ceiling_boundary"][..]), ("auto", &[])] {
        let agy = Agy::new(Some(mode), None);
        let answer = agy.ask_while(|| agy.hub.ceilings.set("a", Access::Ask)).await;
        let error = format!("{:#}", answer.expect_err(mode));
        assert!(error.contains("came under a stricter permission level"), "{mode}: {error}");
        assert!(!agy.dir.join("a/went-on").exists(), "{mode}: before its agent did anything more");
        assert_eq!(agy.launches(), launches, "{mode}");
    }
}

/// One that is lifted, or that holds another bot, stops nothing: the question goes on as it started.
#[tokio::test]
async fn a_ceiling_no_stricter_than_at_its_start_lets_a_side_question_go_on() {
    let agy = Agy::new(Some("auto"), None);
    agy.hub.ceilings.set("a", Access::Ask);
    let answer = agy.ask_while(|| {
        agy.hub.ceilings.set("another", Access::Ask);
        agy.hub.ceilings.set("a", Access::Allow);
        std::fs::write(agy.dir.join("a/release"), "").unwrap();
    });
    assert_eq!(answer.await.unwrap(), "turbo: False mode: default switches: 0 asked: allow");
}

/// Out of usage, the question goes on no freer than its chat is held: past an agent with no mode careful enough, which
/// is given nothing, to one that asks, though the bot's mode is Turbo and the agent has the flag for it.
#[tokio::test]
async fn a_side_question_that_moves_on_stays_under_the_chats_ceiling() {
    let mut agy = Agy::new(Some(BYPASS), Some("limited"));
    let modeless = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/relay_agent.py");
    let modeless = crate::store::Fallback {
        backend: "fixture".into(),
        command: Some(format!("{} modeless", codync_agent::shell::python(&modeless))),
        ..Default::default()
    };
    let official = crate::store::Fallback { backend: "antigravity".into(), ..Default::default() };
    agy.cfg.fallbacks = vec![modeless, official];
    agy.hub.ceilings.set("a", Access::Ask);
    let answer = agy.ask("what's done?").await.unwrap();
    assert_eq!(answer, "turbo: False mode: default switches: 0 asked: allow");
    let asked = std::fs::read_to_string(agy.dir.join("a/modeless.jsonl")).unwrap();
    assert!(asked.contains("session/new") && !asked.contains("session/prompt"), "{asked}");
}

/// Codync's own background jobs run on the same agent and refuse all it asks: Turbo would let it act unasked.
#[tokio::test]
async fn a_background_job_of_a_bot_in_turbo_never_runs_in_turbo() {
    let agy = Agy::new(Some(BYPASS), None);
    let jobs = Jobs::naming(&agy.cfg, &Gateways::default());
    let answer = oneshot::one_shot(&agy.hub, &jobs, "Name this chat.", "hello").await.unwrap();
    assert_eq!(answer.text, "turbo: False mode: default switches: 0 asked: cancelled");
    assert!(agy.cards().is_empty() && agy.launches().is_empty());
}
