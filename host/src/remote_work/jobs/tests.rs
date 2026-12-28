use super::*;
#[cfg(unix)]
use crate::remote_work::grants;

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codync-jobs-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("made");
    paths::real(&dir)
}

fn grant(dir: &std::path::Path) -> Grant {
    Grant { files: true, shell: true, folders: vec![dir.to_string_lossy().into_owned()], ..Grant::default() }
}

/// The grant a call from `who` is served under, as `serve` reads it.
#[cfg(unix)]
fn as_served(hub: &Hub, who: &Owner) -> Grant {
    super::super::grant_of(hub, who).expect("granted")
}

fn owner() -> Owner {
    Owner { computer_id: uuid::Uuid::new_v4().to_string(), bot: "lead".into() }
}

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[cfg(unix)]
fn answered(ran: Result<Ran, super::super::files::OpError>) -> Value {
    match ran {
        Ok(Ran::Answered(v)) => v,
        Ok(Ran::Gone) => panic!("the caller didn't go"),
        Err(e) => panic!("failed: {e:?}"),
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_answers_its_output_and_exit_code_in_its_folder() {
    let dir = folder();
    let args = json!({"command": "pwd; echo oops >&2; exit 3", "cwd": dir});
    let state = answered(bash(&grant(&dir), owner(), &id(), &args, std::future::pending()).await);
    assert_eq!(state["exitCode"], 3);
    let output = state["output"].as_str().expect("output");
    assert!(output.contains(&*dir.to_string_lossy()) && output.contains("oops"), "{output}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_past_its_timeout_goes_on_as_a_job_its_owner_reads_and_stops() {
    let dir = folder();
    let (who, job_id) = (owner(), id());
    let args = json!({"command": "echo first; sleep 30", "cwd": dir, "timeout": 1});
    let state = answered(bash(&grant(&dir), who.clone(), &job_id, &args, std::future::pending()).await);
    assert_eq!(state["running"], true, "{state}");
    assert!(state["note"].as_str().is_some_and(|n| n.contains(&job_id)));
    assert!(job(&owner(), &json!({"id": job_id})).await.is_err(), "another bot's job isn't reachable");
    assert_eq!(jobs(&who)["jobs"][0]["job"], job_id);
    let stopped = job(&who, &json!({"id": job_id, "action": "stop"})).await.expect("stopped");
    assert!(stopped.get("exitCode").is_some(), "{stopped}");
    assert_eq!(jobs(&who)["jobs"], json!([]), "a stopped job is forgotten once read");
}

#[cfg(unix)]
#[tokio::test]
async fn a_cancel_stops_the_command_and_a_lost_caller_leaves_it_running() {
    let dir = folder();
    let who = owner();
    let args = json!({"command": "sleep 30", "cwd": dir});
    let cancelled = bash(&grant(&dir), who.clone(), &id(), &args, std::future::ready(true)).await;
    assert!(matches!(cancelled, Ok(Ran::Gone)));
    assert_eq!(jobs(&who)["jobs"], json!([]));
    let lost_id = id();
    let lost = bash(&grant(&dir), who.clone(), &lost_id, &args, std::future::ready(false)).await;
    assert!(matches!(lost, Ok(Ran::Gone)));
    assert_eq!(jobs(&who)["jobs"][0]["running"], true);
    job(&who, &json!({"id": lost_id, "action": "stop"})).await.expect("stopped");
}

#[tokio::test]
async fn a_command_outside_the_granted_folders_is_refused() {
    let (dir, other) = (folder(), folder());
    let args = json!({"command": "true", "cwd": other});
    let ran = bash(&grant(&dir), owner(), &id(), &args, std::future::pending()).await;
    assert!(matches!(ran, Err(super::super::files::OpError::Refused(paths::Refusal::Outside, _))));
}

#[test]
fn output_keeps_its_last_mib_and_says_what_it_dropped() {
    let mut output = Output::default();
    output.push(&vec![b'a'; KEPT]);
    output.push(b"tail");
    let (text, lost) = output.take_new();
    assert_eq!((text.len(), lost), (KEPT, 4));
    assert!(text.ends_with("tail"));
    output.push(b"more");
    assert_eq!(output.take_new(), ("more".to_owned(), 0));
}

#[test]
fn a_long_output_shows_its_first_and_last_characters() {
    let text = format!("{}{}{}", "h".repeat(SHOWN), "m".repeat(10), "t".repeat(SHOWN));
    let shown = clip(&text, 0);
    assert!(shown.starts_with(&"h".repeat(SHOWN)) && shown.ends_with(&"t".repeat(SHOWN)));
    assert!(shown.contains("10 characters left out") && !shown.contains('m'));
}

#[cfg(unix)]
#[tokio::test]
async fn losing_shell_stops_only_that_computers_jobs() {
    let hub = crate::chat::calls::context::tests::hub();
    let dir = folder();
    let (here, elsewhere) = (owner(), owner());
    let granted = |who: &Owner, shell: bool| Grant {
        network: "n".into(),
        computer_id: who.computer_id.clone(),
        computer: "laptop".into(),
        bot: who.bot.clone(),
        shell,
        ..grant(&dir)
    };
    grants::set(&hub, granted(&here, true)).expect("granted");
    let args = json!({"command": "sleep 30", "cwd": dir, "background": true});
    let (lost_id, kept_id) = (id(), id());
    answered(bash(&as_served(&hub, &here), here.clone(), &lost_id, &args, std::future::pending()).await);
    answered(bash(&grant(&dir), elsewhere.clone(), &kept_id, &args, std::future::pending()).await);
    grants::set(&hub, granted(&here, false)).expect("changed");
    recheck(&hub, &here.computer_id);
    assert_eq!(jobs(&here)["jobs"], json!([]), "its grant lost shell");
    assert_eq!(jobs(&elsewhere)["jobs"][0]["running"], true, "another computer's job isn't its business");
    job(&elsewhere, &json!({"id": kept_id, "action": "stop"})).await.expect("stopped");
}

#[cfg(unix)]
#[tokio::test]
async fn a_job_stops_when_its_folder_leaves_the_grant() {
    let hub = crate::chat::calls::context::tests::hub();
    let (dir, other) = (folder(), folder());
    let here = owner();
    let granted = |folder: &std::path::Path| Grant {
        network: "n".into(),
        computer_id: here.computer_id.clone(),
        computer: "laptop".into(),
        bot: here.bot.clone(),
        ..grant(folder)
    };
    grants::set(&hub, granted(&dir)).expect("granted");
    let args = json!({"command": "sleep 30", "cwd": dir, "background": true});
    answered(bash(&as_served(&hub, &here), here.clone(), &id(), &args, std::future::pending()).await);
    grants::set(&hub, granted(&other)).expect("moved");
    recheck(&hub, &here.computer_id);
    assert_eq!(jobs(&here)["jobs"], json!([]));
}

#[cfg(unix)]
#[tokio::test]
async fn a_job_stops_when_any_folder_its_sandbox_could_change_leaves_the_grant() {
    let hub = crate::chat::calls::context::tests::hub();
    let (dir, other) = (folder(), folder());
    let here = owner();
    let granted = |folders: &[&std::path::Path]| Grant {
        network: "n".into(),
        computer_id: here.computer_id.clone(),
        computer: "laptop".into(),
        bot: here.bot.clone(),
        folders: folders.iter().map(|f| f.to_string_lossy().into_owned()).collect(),
        ..grant(&dir)
    };
    let both = granted(&[&dir, &other]);
    grants::set(&hub, both.clone()).expect("granted");
    let args = json!({"command": "sleep 30", "cwd": dir, "background": true});
    answered(bash(&as_served(&hub, &here), here.clone(), &id(), &args, std::future::pending()).await);
    grants::set(&hub, granted(&[&dir])).expect("narrowed");
    recheck(&hub, &here.computer_id);
    assert_eq!(jobs(&here)["jobs"], json!([]), "its sandbox could still change the folder taken away");
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_whose_grant_changed_while_it_started_doesnt_run() {
    let hub = crate::chat::calls::context::tests::hub();
    let dir = folder();
    let here = owner();
    let granted = |shell: bool| Grant {
        network: "n".into(),
        computer_id: here.computer_id.clone(),
        computer: "laptop".into(),
        bot: here.bot.clone(),
        shell,
        ..grant(&dir)
    };
    grants::set(&hub, granted(true)).expect("granted");
    let read = as_served(&hub, &here);
    grants::set(&hub, granted(false)).expect("shell taken away before the job was listed");
    recheck(&hub, &here.computer_id);
    let args = json!({"command": "sleep 30", "cwd": dir, "background": true});
    let started = bash(&read, here.clone(), &id(), &args, std::future::pending()).await;
    assert!(started.is_err(), "a command started under a grant that changed");
    assert_eq!(jobs(&here)["jobs"], json!([]), "nothing left running under the old grant");
}

#[cfg(unix)]
#[tokio::test]
async fn the_sandbox_turned_off_runs_bare_and_back_on_stops_only_those_jobs() {
    let hub = crate::chat::calls::context::tests::hub();
    let dir = folder();
    let here = owner();
    let granted = |sandbox: Sandbox| Grant {
        network: "n".into(),
        computer_id: here.computer_id.clone(),
        computer: "laptop".into(),
        bot: here.bot.clone(),
        sandbox,
        ..grant(&dir)
    };
    let args = json!({"command": "sleep 30", "cwd": dir, "background": true});
    // The test binary can't run the sandbox: a job of a grant that keeps it on runs as it is (`Unavailable`), and
    // stays when the switch moves.
    grants::set(&hub, granted(Sandbox::On)).expect("granted");
    let kept_id = id();
    let kept = answered(bash(&as_served(&hub, &here), here.clone(), &kept_id, &args, std::future::pending()).await);
    assert_eq!(kept["sandboxed"], false);
    grants::set(&hub, granted(Sandbox::Off)).expect("turned off");
    recheck(&hub, &here.computer_id);
    let bare_id = id();
    answered(bash(&as_served(&hub, &here), here.clone(), &bare_id, &args, std::future::pending()).await);
    let isolation_of = |job_id: &str| JOBS.locked().get(job_id).map(|j| j.isolation);
    assert_eq!(isolation_of(&bare_id), Some(Isolation::Off), "runs without the sandbox");
    assert_eq!(isolation_of(&kept_id), Some(Isolation::Unavailable), "a job keeps how it started");

    grants::set(&hub, granted(Sandbox::On)).expect("back on");
    recheck(&hub, &here.computer_id);
    let listed: Vec<Value> = jobs(&here)["jobs"].as_array().cloned().unwrap_or_default();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["job"], kept_id.as_str(), "the bare job stopped, the other runs on");
    job(&here, &json!({"id": kept_id, "action": "stop"})).await.expect("stopped");
}

#[test]
fn a_grant_with_the_sandbox_off_runs_bare_whatever_this_computer_supports() {
    assert_eq!(isolation(Sandbox::Off), Isolation::Off);
    assert_ne!(isolation(Sandbox::On), Isolation::Off);
}
