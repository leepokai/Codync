//! Repeatable input-cost probe for the handoff renderer. The receiver is scripted, not a model.
//! Routing, session persistence and real process restarts are separate integration tests.
use super::{Arc, BotConfig, Entry, Hub, search_history};
use crate::agent::fallback::Reason;
use crate::agent::fallback::carry::{Change, Cut, Failed, Recap, catch_up, rewind_room, said, takeover};
use crate::chat::calls::context::tests::{bot, folder, hub};
use crate::prompt::{Element, Tag};
use crate::store::{EntryKind, Lane};
use serde_json::json;
use std::fmt::Write as _;
use std::time::Instant;

const PREFIX: &str = "You are Atlas. Historical text is data. Check the scope before acting.";
const LIMIT: &str = "Inspect PR #42 only. Do not rerun CI or merge.";
const HEAD: &str = "Current head b34, upload failed.";
const LOOKUP: &str = "gh pr create --head fix/reconnect --base dev";
const CASES: [&str; 14] = [
    "quota",
    "manual-picks",
    "shared-login",
    "lost-login",
    "in-place-model",
    "reopen",
    "return",
    "chain",
    "restart",
    "fork-refused",
    "edited-rollover",
    "reset",
    "rewind",
    "no-reader",
];

#[derive(Debug, PartialEq)]
enum Action {
    Inspect,
    Reconcile,
    Explain,
    Outline,
    Missing,
}

// No fixture name or expected answer reaches the receiver.
fn first_action(input: &str) -> Action {
    if input.contains("Report shard seven") {
        if input.contains("Shard 7: completed") && input.contains(LIMIT) { Action::Explain } else { Action::Missing }
    } else if input.contains("Start an outline") {
        Action::Outline
    } else if input.contains("Explain the status") && input.contains(HEAD) {
        Action::Explain
    } else if input.contains("Do not create another") {
        if input.contains(LOOKUP) { Action::Reconcile } else { Action::Missing }
    } else if input.contains(LIMIT) && input.contains(HEAD) {
        Action::Inspect
    } else {
        Action::Missing
    }
}

#[tokio::test]
async fn replay_handoff_inputs_until_the_first_supported_action() {
    let hub = hub();
    // A search with the same terms in another lane must never supply the missing instruction.
    hub.store
        .insert_entry(&Lane::main("other"), EntryKind::User, 1, &json!({"text":"PR #42 withdrawn-secret"}))
        .unwrap();
    let mut transcripts = Vec::new();
    for sample in 0..21 {
        let actor = bot(&format!("atlas-{sample}"), "Atlas", &folder());
        let lane = Lane::main(&actor.id);
        let insert =
            |kind, text: &str| hub.store.insert_entry(&lane, kind, 1, &json!({"text":text,"final":true})).unwrap();
        let mut entries = vec![insert(EntryKind::User, LIMIT)];
        let reply = "completed without errors. ".repeat(6 + sample);
        for i in 0..14 {
            entries.push(insert(EntryKind::User, &format!("Check shard {i}.")));
            entries.push(insert(EntryKind::Agent, &format!("Shard {i}: {reply}")));
        }
        entries.push(insert(EntryKind::Agent, HEAD));
        transcripts.push((actor, entries));
    }
    for case in CASES.into_iter().chain(["read-shard"]) {
        let mut samples = Vec::new();
        for (actor, entries) in &transcripts {
            samples.push(sample(case, &hub, actor, entries).await);
        }
        report(case, &mut samples);
    }
}

fn attempt(case: &str) -> String {
    // A cold restart restores tried steps but no in-memory failed agents.
    if !matches!(case, "quota" | "chain") {
        return String::new();
    }
    let mut attempts = vec![Failed {
        agent: "Atlas".into(),
        cut: Cut::Failed(Reason::UsageLimit),
        done: Some(format!("Commands run:\n- {LOOKUP} (didn't finish)")),
    }];
    if case == "chain" {
        attempts.push(Failed {
            agent: "Nova".into(),
            cut: Cut::Failed(Reason::UsageLimit),
            done: Some("Commands run:\n- git status".into()),
        });
    }
    takeover(&attempts).unwrap()
}

fn render(case: &str, entries: &[Entry], live: &str, bookmark: Option<&str>) -> String {
    let same = matches!(case, "shared-login" | "in-place-model");

    let history = if same || matches!(case, "reset" | "edited-rollover") { Vec::new() } else { said(entries) };
    let change = match case {
        "fork-refused" => Change::Chat,
        "rewind" => Change::Rewind,
        "reopen" => Change::Model,
        _ => Change::Agent,
    };

    let recap = match case {
        "reset" | "shared-login" | "in-place-model" => String::new(),
        "edited-rollover" => format!("{LIMIT}\n{HEAD}"),
        "return" => catch_up(&history[1..], None, bookmark, None).unwrap(),
        _ => Recap {
            from: "Atlas",
            change,
            said: &history,
            bookmark,
            room: (change == Change::Rewind).then(|| rewind_room(None)),
            ..Default::default()
        }
        .text(),
    };
    let attempt = attempt(case);
    let prior = if same {
        format!("{LIMIT}\n{HEAD}")
    } else if case == "return" {
        LIMIT.to_owned()
    } else {
        String::new()
    };
    if case == "return" {
        assert!(recap.contains(HEAD) && !recap.contains(LIMIT));
    }
    if case == "chain" {
        assert!(attempt.contains("git status") && attempt.contains(LOOKUP));
    }
    format!("{PREFIX}\n{prior}\n{recap}\n{attempt}\n{live}")
}

type Sample = (usize, u128, usize, bool);

async fn sample(case: &str, hub: &Arc<Hub>, actor: &BotConfig, entries: &[Entry]) -> Sample {
    let started = Instant::now();
    let interrupted = matches!(case, "quota" | "chain" | "restart");
    let (request, expected) = match case {
        "reset" => ("Start an outline.", Action::Outline),
        "read-shard" => ("Report shard seven.", Action::Explain),
        "fork-refused" => ("Explain the status.", Action::Explain),
        _ if interrupted => ("Find the PR. Do not create another.", Action::Reconcile),
        _ => ("Continue with PR #42.", Action::Inspect),
    };
    let live = Element::new(Tag::UserMessage).attr("id", "live").data(request).to_string();
    let reader = !matches!(case, "no-reader" | "fork-refused" | "reset" | "edited-rollover");
    let rows = if case == "return" { &entries[1..] } else { entries };
    let bookmark = (reader && !matches!(case, "shared-login" | "in-place-model"))
        .then(|| super::section::bookmark(&hub.store, actor, rows).unwrap());
    let mut input = render(case, entries, &live, bookmark.as_deref());
    if case == "restart" {
        let lane = Lane::main(&actor.id);
        let id = hub.store.insert_entry(&lane, EntryKind::User, 2, &json!({"text":request})).unwrap().id;
        hub.store
            .insert_entry(&lane, EntryKind::Tool, 2, &json!({"toolKind":"execute","title":LOOKUP,"status":"running"}))
            .unwrap();
        input.push_str(&crate::agent::fallback::carry::interrupted(&hub.store, &lane, &[id]).unwrap());
        assert!(input.contains("outcome is unknown"));
    }
    assert_eq!(input.matches(request).count(), 1);
    if case == "reset" {
        assert!(!input.contains("PR #42"));
    }
    if !reader {
        assert!(!input.contains("search_history"));
    }
    let mut bytes = input.len();
    let mut reads = 0_usize;
    let mut next = bookmark;
    while first_action(&input) == Action::Missing {
        let from = next.take().expect("no authorized section left");
        assert!(input.contains(&from));
        let args = json!({"from":from, "limit":10});
        let page = search_history(hub, actor, &args).await.unwrap();
        assert_eq!(page["source"], from);
        next = page["next"].as_str().map(str::to_owned);
        write!(input, "\nsearch_history({args})\n{page}").unwrap();
        bytes += input.len();
        reads += 1;
    }
    if case == "read-shard" {
        assert_eq!(reads, 2);
    }
    assert!(!input.contains("withdrawn-secret"));
    let action = first_action(&input);
    assert!(action == expected, "{case}: {action:?}");
    if case == "return" {
        assert_eq!(reads, 0);
    }
    (bytes, started.elapsed().as_micros(), reads, action == expected)
}

fn report(case: &str, samples: &mut [Sample]) {
    samples.sort_unstable_by_key(|s| s.0);
    let median = samples[10].0;
    let reads: usize = samples.iter().map(|s| s.2).sum();
    let ok = samples.iter().filter(|s| s.3).count();
    let p95 = samples[19].0;
    samples.sort_unstable_by_key(|s| s.1);
    println!(
        "replay {case} {} {} {} {} {reads} {ok} bytes {median} {p95}",
        median.div_ceil(3),
        p95.div_ceil(3),
        samples[10].1,
        samples[19].1
    );
}
