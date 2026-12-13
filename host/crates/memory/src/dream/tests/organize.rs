//! Keeping `MEMORY.md` in order: lines under their topics, repeats merged, whenever a run happens.

use super::*;

fn filing(line: &str, topic: &str) -> Filing {
    Filing { line: line.into(), topic: topic.into() }
}

fn merge(lines: &[&str], text: &str) -> Merge {
    Merge { lines: lines.iter().map(|l| (*l).to_owned()).collect(), shared: false, text: text.into() }
}

fn topical(text: &str, topic: &str, quote: &str) -> Add {
    Add { topic: topic.into(), ..add(text, quote, "m1") }
}

/// Audits and applies `plan` to bot `a`'s memory.
fn run(conn: &Connection, messages: &[Message], plan: Plan) -> (Edits, Vec<String>) {
    let snapshot = snapshot(conn, "a", false, "2026-10-17").unwrap();
    let (kept, mut rejected) = audit(&snapshot, messages, plan);
    let (edits, dropped) = edits(conn, &snapshot, &kept, messages).unwrap();
    rejected.extend(dropped);
    (edits, rejected)
}

#[test]
fn a_new_line_goes_under_its_topic_and_across_topics_under_general() {
    let conn = db();
    seed(&conn, Author::Bot, "## codync\n- Opens a PR\n\n## 通用\n- Keeps it minimal\n");
    let messages = [user("u1", "ship it with pnpm, answer briefly, and Kyoto is in May")];
    let quote = "ship it with pnpm";
    let plan = Plan {
        add: vec![
            topical("Uses pnpm", "Codync", quote),
            topical("Answers briefly", "", quote),
            topical("Kyoto in May", "trip-kyoto", quote),
        ],
        ..Plan::default()
    };
    let (edits, rejected) = run(&conn, &messages, plan);
    assert!(rejected.is_empty(), "{rejected:?}");
    assert_eq!(
        main_after(&edits),
        "## codync\n- Opens a PR\n- Uses pnpm\n\n## 通用\n- Keeps it minimal\n- Answers briefly\n\n## trip-kyoto\n- Kyoto in May\n"
    );
}

#[test]
fn the_general_heading_follows_the_language_of_the_memory() {
    for (line, heading) in [("Answers briefly", "General"), ("回答要簡短", "通用"), ("返事は短くする", "全般")]
    {
        let conn = db();
        let messages = [user("u1", "please keep every answer short")];
        let plan = Plan { add: vec![topical(line, "Not A Slug", "keep every answer short")], ..Plan::default() };
        let (edits, _) = run(&conn, &messages, plan);
        assert_eq!(main_after(&edits), format!("## {heading}\n- {line}\n"));
    }
}

#[test]
fn the_shared_memory_gets_no_headings() {
    let conn = db();
    let snapshot = snapshot(&conn, "a", true, "2026-10-17").unwrap();
    let messages = [user("u1", "I live in Taipei these days")];
    let plan = Plan {
        add: vec![Add { shared: true, ..topical("Lives in Taipei", "home", "I live in Taipei") }],
        ..Plan::default()
    };
    let (kept, _) = audit(&snapshot, &messages, plan);
    let (edits, _) = edits(&conn, &snapshot, &kept, &messages).unwrap();
    assert_eq!(main_after(&edits), "- Lives in Taipei\n");
}

#[test]
fn loose_lines_are_filed_once_without_new_words() {
    let conn = db();
    seed(&conn, Author::User, "- Opens a PR\n- Likes tea\n");
    let plan = || Plan {
        file: vec![filing("Opens a PR", "codync"), filing("Likes tea", ""), filing("Never said", "x")],
        ..Plan::default()
    };
    let snapshot = snapshot(&conn, "a", false, "2026-10-17").unwrap();
    let material = prompt(&snapshot, &[]).1;
    assert!(material.contains("under no heading:\n- Opens a PR\n- Likes tea"), "{material}");
    let (edits, rejected) = run(&conn, &[], plan());
    assert!(rejected.is_empty(), "{rejected:?}");
    let filed = "## codync\n- Opens a PR\n\n## General\n- Likes tea\n";
    assert_eq!(main_after(&edits), filed, "the user's lines too, as they were");
    assert!(edits.added.is_empty() && edits.removed.is_empty(), "nothing is new or forgotten");
    assert_eq!(edits.filed.iter().map(|f| f.topic.as_str()).collect::<Vec<_>>(), ["codync", "General"]);

    // The user takes a line back out of its heading: it stays where they put it.
    for line in &edits.filed {
        mark_filed(&conn, Some("a"), filed, &line.text).unwrap();
    }
    seed(&conn, Author::App, "- Opens a PR\n- Likes tea\n");
    assert!(run(&conn, &[], plan()).0.files.is_empty(), "filed once");
}

#[test]
fn filing_keeps_a_line_as_written_and_leaves_frontmatter_alone() {
    let conn = db();
    seed(&conn, Author::User, "---\ndescription: mine\n---\n1. Ships on Fridays\n* Likes tea\n");
    let lines = ["---", "description: mine", "1. Ships on Fridays", "Likes tea"];
    let plan = Plan { file: lines.iter().map(|l| filing(l, "")).collect(), ..Plan::default() };
    let snapshot = snapshot(&conn, "a", false, "2026-10-17").unwrap();
    let material = prompt(&snapshot, &[]).1;
    assert!(material.contains("under no heading:\n- 1. Ships on Fridays\n- Likes tea"), "{material}");
    let (edits, _) = run(&conn, &[], plan);
    let filed = "---\ndescription: mine\n---\n\n## General\n1. Ships on Fridays\n* Likes tea\n";
    assert_eq!(main_after(&edits), filed, "its own list marker stays, and the frontmatter isn't a line to file");
}

#[test]
fn a_line_already_under_a_heading_stays() {
    let conn = db();
    seed(&conn, Author::Bot, "## codync\n- Opens a PR\n");
    let plan = Plan { file: vec![filing("Opens a PR", "other")], ..Plan::default() };
    assert!(run(&conn, &[], plan).0.files.is_empty(), "nothing to file");
}

#[test]
fn repeats_merge_into_one_line_but_never_the_users() {
    let filler = lines((0..6).map(|i| format!("Filler {i}")));
    let conn = db();
    seed(&conn, Author::Bot, &format!("## codync\n- Opens a PR into dev\n- PRs go into dev\n{filler}"));
    let plan = || Plan {
        merge: vec![merge(&["Opens a PR into dev", "PRs go into dev"], "Opens PRs into dev")],
        ..Plan::default()
    };
    let (edits, rejected) = run(&conn, &[], plan());
    assert!(rejected.is_empty(), "{rejected:?}");
    assert!(main_after(&edits).starts_with("## codync\n- Opens PRs into dev\n- Filler 0\n"), "{edits:?}");
    assert_eq!(edits.removed.len(), 2);
    assert_eq!(edits.added[0].text, "Opens PRs into dev");

    // What the user had forgotten doesn't come back as a merge.
    store::bury(&conn, Some("a"), ["Opens PRs into dev"], []).unwrap();
    assert!(run(&conn, &[], plan()).0.files.is_empty(), "the forgotten line stays out");

    for author in [Author::User, Author::App] {
        let conn = db();
        seed(&conn, author, &format!("- Opens a PR into dev\n- PRs go into dev\n{filler}"));
        let (edits, rejected) = run(&conn, &[], plan());
        assert!(edits.files.is_empty() && rejected[0].contains("the user wrote"), "{rejected:?}");
    }
}

#[test]
fn a_merge_never_writes_a_line_memory_already_has() {
    let filler = lines((0..6).map(|i| format!("Filler {i}")));
    let conn = db();
    let bots = format!("- Installs with pnpm\n- pnpm for deps\n{filler}");
    seed(&conn, Author::Bot, &bots);
    seed(&conn, Author::User, &format!("{bots}- Uses pnpm for installs\n"));
    let twice = merge(&["Installs with pnpm", "pnpm for deps"], "uses pnpm for installs.");
    let (edits, rejected) = run(&conn, &[], Plan { merge: vec![twice], ..Plan::default() });
    assert!(edits.files.is_empty() && rejected[0].contains("already has"), "{edits:?} {rejected:?}");

    // Taking one of its own lines' words is fine: the other goes.
    let overtaken = merge(&["Installs with pnpm", "pnpm for deps"], "Installs with pnpm");
    let (edits, rejected) = run(&conn, &[], Plan { merge: vec![overtaken], ..Plan::default() });
    assert!(rejected.is_empty(), "{rejected:?}");
    assert!(main_after(&edits).starts_with("- Installs with pnpm\n- Filler 0\n"), "{edits:?}");
}

#[test]
fn a_line_a_run_left_under_no_heading_is_still_filed_later() {
    let filler = lines((0..6).map(|i| format!("Filler {i}")));
    let conn = db();
    seed(&conn, Author::Bot, &format!("- Opens a PR into dev\n- PRs go into dev\n{filler}"));
    let merged = merge(&["Opens a PR into dev", "PRs go into dev"], "Opens PRs into dev");
    let (edits, _) = run(&conn, &[], Plan { merge: vec![merged], ..Plan::default() });
    let after = main_after(&edits);
    assert!(after.starts_with("- Opens PRs into dev\n"), "{after}");
    // As the host records a run's new lines.
    mark_filed(&conn, Some("a"), after, &edits.added[0].text).unwrap();
    seed(&conn, Author::Dream, after);
    let plan = Plan { file: vec![filing("Opens PRs into dev", "codync")], ..Plan::default() };
    let (edits, _) = run(&conn, &[], plan);
    assert!(main_after(&edits).ends_with("## codync\n- Opens PRs into dev\n"), "{edits:?}");
}

#[test]
fn a_merge_keeps_pointers_and_one_line_only_gains_one() {
    let conn = db();
    let filler = lines((0..10).map(|i| format!("Filler {i}")));
    seed(&conn, Author::Bot, &format!("- Ships by PR → codync/decisions.md\n- Tests on a Mac\n- Uses pnpm\n{filler}"));
    write(&conn, Some("a"), Author::Bot, "codync/testing.md", "---\ndescription: Testing\n---\n- x\n");
    write(&conn, Some("a"), Author::Bot, "codync/decisions.md", "---\ndescription: Decisions\n---\n- y\n");
    let rejected_for = |m: Merge| run(&conn, &[], Plan { merge: vec![m], ..Plan::default() }).1.join(" ");
    let lost = merge(&["Ships by PR → codync/decisions.md", "Tests on a Mac"], "Ships by PR, tests on a Mac");
    assert!(rejected_for(lost).contains("pointer"));
    let reworded = merge(&["Tests on a Mac"], "Tests on Linux → codync/testing.md");
    assert!(rejected_for(reworded).contains("only gains a pointer"));
    let nowhere = merge(&["Tests on a Mac"], "Tests on a Mac → codync/gone.md");
    assert!(rejected_for(nowhere).contains("only gains a pointer"));
    let invented = merge(&["Tests on a Mac", "Uses pnpm"], "Tests on a Mac with pnpm → codync/gone.md");
    assert!(rejected_for(invented).contains("no such note"));
    let linked = merge(&["Tests on a Mac"], "Tests on a Mac → codync/testing.md");
    let (edits, rejected) = run(&conn, &[], Plan { merge: vec![linked], ..Plan::default() });
    assert!(rejected.is_empty(), "{rejected:?}");
    assert!(main_after(&edits).contains("- Tests on a Mac → codync/testing.md\n"));
}

#[test]
fn detail_moves_out_before_memory_is_full_and_its_pointer_sits_under_the_topic() {
    let conn = db();
    seed(
        &conn,
        Author::Bot,
        "## codync\n- The CI label job is flaky since the rename\n- Opens a PR\n\n## 通用\n- 保持簡單\n",
    );
    let plan = Plan {
        move_out: vec![MoveOut {
            line: "The CI label job is flaky since the rename".into(),
            shared: false,
            file: "codync/ci.md".into(),
            description: "CI".into(),
            summary: "CI pitfalls".into(),
        }],
        ..Plan::default()
    };
    let (edits, rejected) = run(&conn, &[], plan);
    assert!(rejected.is_empty(), "{rejected:?}");
    assert_eq!(main_after(&edits), "## codync\n- Opens a PR\n- CI pitfalls → codync/ci.md\n\n## 通用\n- 保持簡單\n");
}

#[test]
fn reads_the_new_fields() {
    let plan = parse(
        r#"{"add": [{"text": "a", "topic": "codync"}], "file": [{"line": "b", "topic": ""}], "merge": [{"lines": ["c", "d"], "text": "e"}]}"#,
    )
    .unwrap();
    assert_eq!((plan.add[0].topic.as_str(), plan.file.len(), plan.merge[0].lines.len()), ("codync", 1, 2));
}

#[test]
fn lines_under_a_title_are_still_filed() {
    let conn = db();
    seed(&conn, Author::Bot, "# Memory\n- Opens a PR\n\n## codync\n- Uses pnpm\n");
    let plan = Plan { file: vec![filing("Opens a PR", "codync")], ..Plan::default() };
    let (edits, rejected) = run(&conn, &[], plan);
    assert!(rejected.is_empty(), "{rejected:?}");
    assert_eq!(main_after(&edits), "# Memory\n\n## codync\n- Uses pnpm\n- Opens a PR\n");
}

#[test]
fn each_merge_counts_as_a_change_and_two_never_write_one_line() {
    let filler = lines((0..40).map(|i| format!("Filler {i}")));
    let pairs = (0..12).map(|i| [format!("Repeat {i} a"), format!("Repeat {i} b")]);
    let conn = db();
    seed(&conn, Author::Bot, &format!("{}{filler}", lines(pairs.clone().flatten())));
    let merges = pairs.map(|[a, b]| merge(&[&a, &b], &format!("Repeat {a}"))).collect();
    let (kept, rejected) =
        audit(&snapshot(&conn, "a", false, "2026-10-17").unwrap(), &[], Plan { merge: merges, ..Plan::default() });
    assert_eq!(kept.merge.len(), MAX_CHANGES);
    assert!(rejected.iter().all(|r| r.contains("as many changes")), "{rejected:?}");

    let same = [merge(&["Repeat 0 a", "Repeat 0 b"], "Repeats"), merge(&["Repeat 1 a", "Repeat 1 b"], "Repeats")];
    let (edits, rejected) = run(&conn, &[], Plan { merge: same.into(), ..Plan::default() });
    assert_eq!(main_after(&edits).matches("- Repeats\n").count(), 1, "{edits:?}");
    assert!(rejected[0].contains("couldn't be made"), "{rejected:?}");
}
