//! What a host starts on its own clock, with nobody asking: a test's host starts none of it unless it is told to.

use common::host::Host;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::time::Duration;

/// The statuses of `routine`'s runs of `bot`'s that an agent took up.
async fn started(host: &Host, bot: &str, routine: &str) -> Vec<Value> {
    let listing = host.call("routines", json!({"botId": bot})).await;
    let runs = listing["runs"].as_array().expect("the runs are a list").iter();
    let statuses = runs.filter(|r| r["routineId"] == routine).map(|r| r["status"].clone());
    statuses.filter(|status| status != "pending" && status != "cancelled").collect()
}

/// How many of `routine`'s runs of `bot`'s succeeded.
async fn succeeded(host: &Host, bot: &str, routine: &str) -> usize {
    started(host, bot, routine).await.iter().filter(|status| *status == "succeeded").count()
}

async fn ran(host: &Host, bot: &str, routine: &str, times: usize) {
    common::eventually(&format!("routine {routine} ran {times} times"), Duration::from_secs(60), async || {
        succeeded(host, bot, routine).await >= times
    })
    .await;
}

/// Saves `routine`, due every second from now on: its id.
async fn save_due_every_second(host: &Host, mut routine: Value) -> String {
    routine["triggers"] = json!([{"type": "interval", "seconds": 1}]);
    host.call("saveRoutine", routine).await["routine"]["id"].as_str().expect("a saved routine's id").to_owned()
}

/// The bot every new host makes, on a scripted agent, and the routine the host gave it, due every second from now on.
async fn lead_with_its_check_in(host: &Host) -> (String, String) {
    let mut found = None;
    common::eventually("the host made its lead bot and its check-in", Duration::from_secs(60), async || {
        let sync = host.snapshot().await;
        let bots = sync["bots"].as_array().expect("the bots are a list");
        let Some(lead) = bots.iter().find(|b| b["lead"] == true).and_then(|b| b["id"].as_str()) else { return false };
        let routine = host.call("routines", json!({"botId": lead})).await["routines"][0].take();
        found = routine["id"].is_string().then(|| (lead.to_owned(), routine));
        found.is_some()
    })
    .await;
    let (lead, routine) = found.expect("waited for above");
    let agent = common::fixture_command("routine_agent.py", "");
    host.call("updateBot", json!({"id": lead, "backend": "custom", "command": agent})).await;
    let check_in = save_due_every_second(host, routine).await;
    (lead, check_in)
}

#[tokio::test]
async fn a_tests_host_runs_the_check_in_only_when_asked_or_told_to_keep_its_clock() {
    if common::python_missing() {
        return;
    }
    let mut host = Host::start().await;
    let (lead, check_in) = lead_with_its_check_in(&host).await;
    // A routine the test made keeps its schedule. It is due as often as the check-in, and since later.
    let own = save_due_every_second(&host, json!({"botId": lead, "name": "Own", "instruction": "Mine"})).await;
    ran(&host, &lead, &own, 2).await;
    assert_eq!(started(&host, &lead, &check_in).await, Vec::<Value>::new(), "nobody asked for a check-in");

    host.call("runRoutine", json!({"botId": lead, "id": check_in})).await;
    ran(&host, &lead, &check_in, 1).await;

    // Started again on the folder of an earlier run: the check-in is already on, and came due while the host was off.
    let before = succeeded(&host, &lead, &own).await;
    host.restart(|_| std::thread::sleep(Duration::from_secs(1))).await;
    ran(&host, &lead, &own, before + 2).await;
    assert_eq!(started(&host, &lead, &check_in).await, ["succeeded"], "only the one someone asked for");

    host.restart_with(&[("CODYNC_BUILT_IN_SCHEDULES", OsStr::new("on"))]).await;
    ran(&host, &lead, &check_in, 2).await;
}
