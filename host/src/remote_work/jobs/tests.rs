use super::*;

fn folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codync-jobs-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).expect("made");
    paths::real(&dir)
}

fn grant(dir: &std::path::Path) -> Grant {
    Grant { files: true, shell: true, folders: vec![dir.to_string_lossy().into_owned()], ..Grant::default() }
}

fn owner() -> Owner {
    Owner { computer_id: uuid::Uuid::new_v4().to_string(), bot: "lead".into() }
}

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

async fn answered(ran: Result<Ran, super::super::files::OpError>) -> Value {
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
    let state = answered(bash(&grant(&dir), owner(), &id(), &args, std::future::pending()).await).await;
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
    let state = answered(bash(&grant(&dir), who.clone(), &job_id, &args, std::future::pending()).await).await;
    assert_eq!(state["running"], true);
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
