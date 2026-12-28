//! Failed routine runs, through a real host and a fixture agent: one that failed before changing
//! anything is tried again on its own; one that acted waits for the user's retry, with its event.

use common::host::Host;
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A webhook routine of a new fixture bot (started with `args`) doing `instruction` within `timeout` seconds: the
/// bot and the routine.
async fn routine(host: &Host, name: &str, args: &str, instruction: &str, timeout: u64) -> (String, String) {
    let bot = host.fixture_bot(name, "routine_agent.py", args).await;
    let body = json!({"botId": bot, "name": name, "instruction": instruction, "triggers": [{"type": "webhook"}],
        "timeoutSeconds": timeout});
    let id = host.call("saveRoutine", body).await["routine"]["id"].as_str().expect("id is a string").to_owned();
    (bot, id)
}

async fn deliver(host: &Host, bot: &str, routine: &str, text: &str) {
    let hook = host.call("routineWebhook", json!({"botId": bot, "id": routine})).await;
    let response = reqwest::Client::new()
        .post(hook["localUrl"].as_str().expect("localUrl is a string"))
        .bearer_auth(hook["key"].as_str().expect("key is a string"))
        .json(&json!({"text": text}))
        .send()
        .await
        .expect("the request reaches the server");
    assert!(response.status().is_success());
}

/// Waits for a run of `routine` in `status`.
async fn run(host: &Host, bot: &str, routine: &str, status: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let listing = host.call("routines", json!({"botId": bot})).await;
        let runs = listing["runs"].as_array().expect("runs is a list");
        if let Some(run) = runs.iter().find(|r| r["routineId"] == routine && r["status"] == status) {
            return run.clone();
        }
        assert!(Instant::now() < deadline, "no {status} run: {listing}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The data of the notice that reports run `id`'s outcome.
async fn outcome(host: &Host, bot: &str, id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let history = host.call("history", json!({"botId": bot})).await;
        let notice = format!("routine-result-{id}");
        if let Some(e) =
            history["entries"].as_array().expect("entries is a list").iter().find(|e| e["id"] == notice.as_str())
        {
            return e["data"].clone();
        }
        assert!(Instant::now() < deadline, "no outcome notice for {id}: {history}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn now_ms() -> i64 {
    i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).expect("the clock is past 1970").as_millis())
        .expect("milliseconds since 1970 fit in an i64")
}

#[tokio::test]
async fn a_run_that_failed_before_acting_is_tried_again_on_its_own() {
    let host = Host::start().await;
    let (bot, id) = routine(&host, "quiet", "", "FAIL_ONCE[quiet]", 30).await;
    let started = now_ms();
    deliver(&host, &bot, &id, "payload").await;
    let failed = run(&host, &bot, &id, "failed").await;
    let waiting = run(&host, &bot, &id, "pending").await;
    assert_eq!(waiting["attempt"], 1);
    assert!(waiting["notBefore"].as_i64().unwrap() >= started + 60_000, "{waiting}");
    assert_eq!(waiting["event"]["text"], "payload", "the retry gets the same delivery");
    let notice = outcome(&host, &bot, failed["id"].as_str().unwrap()).await;
    assert!(notice["text"].as_str().unwrap().ends_with("Trying again in 1 minute."), "{notice}");
    assert_eq!((&notice["style"], &notice["retry"]), (&json!("info"), &json!(false)));
    // Running the routine now doesn't add a run: the waiting retry goes now.
    let now = host.call("runRoutine", json!({"botId": bot, "id": id})).await;
    assert_eq!(now["run"]["id"], waiting["id"]);
    assert_eq!(run(&host, &bot, &id, "succeeded").await["id"], waiting["id"]);
}

#[tokio::test]
async fn a_run_that_acted_waits_for_the_user_to_retry_it() {
    let host = Host::start().await;
    let (bot, id) = routine(&host, "acted", "", "ACT_FIRST FAIL_ONCE[acted]", 30).await;
    deliver(&host, &bot, &id, "payload").await;
    let failed = run(&host, &bot, &id, "failed").await;
    let failed_id = failed["id"].as_str().unwrap();
    assert!(failed["retryable"] == true && failed["retryAt"].is_null(), "{failed}");
    let notice = outcome(&host, &bot, failed_id).await;
    assert_eq!((&notice["style"], &notice["retry"]), (&json!("error"), &json!(true)));
    let listing = host.call("routines", json!({"botId": bot})).await;
    assert!(!listing["runs"].as_array().unwrap().iter().any(|r| r["status"] == "pending"), "no automatic retry");

    let retried = host.call("retryRoutineRun", json!({"botId": bot, "runId": failed_id})).await;
    assert_eq!(retried["run"]["event"]["text"], "payload", "the retry gets the same delivery");
    assert_eq!(run(&host, &bot, &id, "succeeded").await["id"], retried["run"]["id"]);
    assert_eq!(outcome(&host, &bot, failed_id).await["retry"], false, "the notice no longer offers a retry");
    let again = host.refused("retryRoutineRun", json!({"botId": bot, "runId": failed_id})).await;
    assert!(again.contains("can't be retried"), "{again}");
}

#[tokio::test]
async fn a_run_that_hit_its_time_limit_waits_for_the_user() {
    let host = Host::start().await;
    let (bot, id) = routine(&host, "hung", "", "BLOCK[forever] IGNORE_CANCEL", 2).await;
    deliver(&host, &bot, &id, "payload").await;
    let failed = run(&host, &bot, &id, "failed").await;
    assert!(failed["detail"].as_str().unwrap().contains("time limit"), "{failed}");
    assert!(failed["retryable"] == true && failed["retryAt"].is_null(), "it could hold the bot that long again");
    let listing = host.call("routines", json!({"botId": bot})).await;
    assert!(!listing["runs"].as_array().unwrap().iter().any(|r| r["status"] == "pending"), "no automatic retry");
}

#[tokio::test]
async fn a_run_whose_agent_did_not_start_within_its_time_limit_waits_for_the_user() {
    let host = Host::start().await;
    let (bot, id) = routine(&host, "stuck", "--hang-new", "never starts", 1).await;
    deliver(&host, &bot, &id, "payload").await;
    let failed = run(&host, &bot, &id, "failed").await;
    assert!(failed["detail"].as_str().unwrap().contains("time limit"), "{failed}");
    assert!(failed["retryable"] == true && failed["retryAt"].is_null(), "it could hold the bot that long again");
    let listing = host.call("routines", json!({"botId": bot})).await;
    assert!(!listing["runs"].as_array().unwrap().iter().any(|r| r["status"] == "pending"), "no automatic retry");
}

/// How many events of `kind` `routine_agent.py` logged.
fn agent_events(host: &Host, bot: &str, kind: &str) -> usize {
    host.log(bot, "events.jsonl").iter().filter(|e| e["event"] == kind).count()
}

/// Gives the routine of the `failed` run a time limit of `seconds` and tries that run again: the new run, once it ended.
async fn retry_within(host: &Host, bot: &str, failed: &Value, seconds: u64) -> Value {
    let listing = host.call("routines", json!({"botId": bot})).await;
    let routines = listing["routines"].as_array().expect("routines is a list");
    let mut body = routines.iter().find(|r| r["id"] == failed["routineId"]).expect("the routine is listed").clone();
    body["timeoutSeconds"] = seconds.into();
    host.call("saveRoutine", body).await;
    let retried = host.call("retryRoutineRun", json!({"botId": bot, "runId": failed["id"]})).await;
    let mut ended = None;
    common::eventually("the run ends", Duration::from_mins(2), async || {
        let listing = host.call("routines", json!({"botId": bot})).await;
        let runs = listing["runs"].as_array().expect("runs is a list");
        ended = runs.iter().find(|r| r["id"] == retried["run"]["id"] && !r["finishedAt"].is_null()).cloned();
        ended.is_some()
    })
    .await;
    ended.expect("eventually returned only once it ended")
}

/// A time limit that cuts `session/new` short must not leave the agent to open that session (tools and all) under
/// an id the host never learns: an agent that can resume stops, and the next run starts it again.
#[tokio::test]
async fn a_session_cut_short_by_the_time_limit_is_not_left_open() {
    let host = Host::start().await;
    let mut limit = 2;
    let (bot, id) = routine(&host, "slow", "--slow-new", "slow start", limit).await;
    deliver(&host, &bot, &id, "payload").await;
    let mut failed = run(&host, &bot, &id, "failed").await;
    // The limit counts the agent's start too, which takes longer than 2 s on a busy computer: a run cut off before it
    // asked for its session is tried again with twice the time.
    while agent_events(&host, &bot, "opening") == 0 {
        limit *= 2;
        assert!(limit <= 32, "the agent never got to open a session: {failed}");
        failed = retry_within(&host, &bot, &failed, limit).await;
    }
    assert!(failed["detail"].as_str().unwrap().contains("time limit"), "{failed}");
    // An agent still there would open it now, long before the next one has started and answered.
    std::fs::write(host.workspace(&bot).join("open-session"), "").expect("let the session open");
    let retried = retry_within(&host, &bot, &failed, 60).await;
    assert_eq!(retried["status"], "succeeded", "{retried}");
    assert_eq!(agent_events(&host, &bot, "late"), 0, "the agent opened a session the host never learned of");
}

/// The routine `id` as the listing shows it.
async fn listed(host: &Host, bot: &str, id: &str) -> Value {
    let listing = host.call("routines", json!({"botId": bot})).await;
    listing["routines"].as_array().expect("routines is a list").iter().find(|r| r["id"] == id).cloned().expect("listed")
}

/// A run whose agent needs a sign-in can't do better a minute later: it isn't tried again, its routine waits for the
/// agent and says so once, and a turn of that agent that goes through (the user signed in) lets it run again.
#[tokio::test]
async fn a_run_whose_agent_needs_a_sign_in_waits_for_it_instead_of_retrying() {
    let host = Host::start().await;
    // Run as Codex, an agent Codync signs in to.
    let command = common::fixture_command("routine_agent.py", "");
    let bot = json!({"name": "signed-out", "backend": "codex", "command": command, "connectors": [], "notify": false});
    let bot = host.call("createBot", bot).await["bot"]["id"].as_str().expect("an id").to_owned();
    let body = json!({"botId": bot, "name": "signed-out", "instruction": "SIGNED_OUT", "triggers": [{"type": "webhook"}],
        "timeoutSeconds": 30});
    let id = host.call("saveRoutine", body).await["routine"]["id"].as_str().expect("an id").to_owned();
    deliver(&host, &bot, &id, "payload").await;
    let failed = run(&host, &bot, &id, "failed").await;
    assert!(failed["retryAt"].is_null(), "not tried again on its own: {failed}");
    let listing = host.call("routines", json!({"botId": bot})).await;
    assert!(!listing["runs"].as_array().unwrap().iter().any(|r| r["status"] == "pending"), "no automatic retry");
    let routine = listed(&host, &bot, &id).await;
    assert_eq!(
        (&routine["needsSetup"]["agent"], &routine["needsSetup"]["setup"]),
        (&json!("codex"), &json!("sign_in"))
    );
    assert!(routine["nextRunAt"].is_null(), "{routine}");
    let notice = outcome(&host, &bot, failed["id"].as_str().unwrap()).await;
    assert!(notice["text"].as_str().unwrap().starts_with("Routine paused: Codex needs you to sign in"), "{notice}");
    assert_eq!(notice["style"], "error");

    // Another delivery while it waits still runs its own event, and fails the same way without telling again.
    deliver(&host, &bot, &id, "second").await;
    common::eventually("the second run ends", Duration::from_secs(30), async || {
        let listing = host.call("routines", json!({"botId": bot})).await;
        listing["runs"].as_array().unwrap().iter().filter(|r| r["status"] == "failed").count() == 2
    })
    .await;
    let history = host.call("history", json!({"botId": bot})).await;
    let entries = history["entries"].as_array().expect("entries is a list");
    let told = |e: &&Value| e["data"]["text"].as_str().is_some_and(|t| t.starts_with("Routine paused"));
    assert_eq!(entries.iter().filter(told).count(), 1, "told once: {history}");
    let cards = entries.iter().filter(|e| e["data"]["connectionRequest"]["kind"] == "agent").count();
    assert_eq!(cards, 1, "one sign-in card: {history}");
    // The retry moved to the newest delivery, on a quiet notice of its own.
    let listing = host.call("routines", json!({"botId": bot})).await;
    let second = listing["runs"].as_array().unwrap().iter().find(|r| r["id"] != failed["id"]).expect("the second run");
    let quiet = outcome(&host, &bot, second["id"].as_str().unwrap()).await;
    assert_eq!((&quiet["style"], &quiet["retry"]), (&json!("info"), &json!(true)), "{quiet}");
    assert_eq!(outcome(&host, &bot, failed["id"].as_str().unwrap()).await["retry"], false);

    // Signed in: the bot's next turn goes through, and the routine runs again.
    std::fs::write(host.workspace(&bot).join("signed-in"), "").expect("sign the agent in");
    host.reply(&bot, "hello").await;
    common::eventually("the routine stops waiting", Duration::from_secs(10), async || {
        listed(&host, &bot, &id).await["needsSetup"].is_null()
    })
    .await;
}
