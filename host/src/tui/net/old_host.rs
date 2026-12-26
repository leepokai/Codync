// Hosts before 2.51.0: goes when MIN_HOST reaches 2.51.0 (`capsule`, `came_home` and `reports`, for hosts before
// 2.66.0, when it reaches that).
//
//! The terminal client also talks to a host that isn't its own build (`--url` through an SSH tunnel, a service
//! still running the binary from before an update). Such a host calls a task an `item` and a thread a `task`.
//! This is the one place that knows: the rest of the client speaks the names of 2.51.0.

use serde_json::{Map, Value, json};

/// The first host that speaks tasks and threads.
const RENAMED_IN: &str = "2.51.0";

fn rename(map: &mut Map<String, Value>, old: &str, new: &str) {
    if let Some(value) = map.remove(old) {
        map.insert(new.to_owned(), value);
    }
}

/// `new`'s value also under `old`: each host reads the name it knows and ignores the other.
fn also(map: &mut Map<String, Value>, new: &str, old: &str) {
    if let Some(value) = map.get(new).cloned() {
        map.insert(old.to_owned(), value);
    }
}

/// The calls that name a task by `taskId` (`itemId` before).
const TASK_CALLS: [&str; 8] =
    ["send", "steer", "unqueue", "workFirst", "workCutIn", "dropWork", "stopWork", "retryWork"];

/// A call as either host takes it. What names a task or a bot's thread settings carries both names whatever
/// `version` says, so a version that is missing or left from the last connection never sends a thread's message
/// to the chat. Only `threadEntries` goes by `version` (unknown counts as this client's own): a wrong guess there
/// is a read that fails.
pub fn outgoing(version: &str, method: &'static str, mut body: Value) -> (&'static str, Value) {
    let Some(args) = body.as_object_mut() else { return (method, body) };
    if method == "threadEntries" {
        if crate::compat::at_least(version, RENAMED_IN) {
            return (method, body);
        }
        rename(args, "threadId", "taskId");
        return ("taskEntries", body);
    }
    if TASK_CALLS.contains(&method) {
        also(args, "taskId", "itemId");
    } else if method == "updateBot" || method == "createBot" {
        also(args, "maxThreads", "maxAgents");
        also(args, "threadWorktrees", "taskWorktrees");
    }
    (method, body)
}

/// An event or an answer as this client reads it, whichever host sent it. By shape, not by version: the first
/// events can arrive before `hello` says which host this is, and a host from 2.51.0 sends none of the old shapes.
pub fn incoming(v: &mut Value) {
    let Some(top) = v.as_object_mut() else { return };
    if top.get("type").and_then(Value::as_str) == Some("taskEntry") {
        top.insert("type".into(), "threadEntry".into());
        rename(top, "task", "thread");
    } else if top.get("task").is_some_and(Value::is_object) && top.get("entries").is_some_and(Value::is_array) {
        // `taskEntries`' answer.
        rename(top, "task", "thread");
    }
    for (one, many, read) in [("bot", "bots", bot as fn(&mut Value)), ("entry", "entries", entry)] {
        top.get_mut(one).into_iter().for_each(read);
        top.get_mut(many).and_then(Value::as_array_mut).into_iter().flatten().for_each(read);
    }
}

fn bot(v: &mut Value) {
    let Some(bot) = v.as_object_mut() else { return };
    rename(bot, "maxAgents", "maxThreads");
    rename(bot, "taskWorktrees", "threadWorktrees");
    let work = bot.get_mut("work").and_then(Value::as_array_mut).into_iter().flatten();
    for task in work.filter_map(Value::as_object_mut) {
        rename(task, "task", "thread");
    }
}

/// An entry a thread put in its bot's chat: `data.task {id, title}` was the thread, `data.item` the task.
fn entry(v: &mut Value) {
    let told = v["kind"] == "user" && v["data"]["from"] == "host";
    let answers = v["data"]["conversationAnchor"].as_str().is_some_and(|at| !at.starts_with("exchange:"));
    if let Some(link) = v.pointer_mut("/data/conversation").and_then(Value::as_object_mut) {
        capsule(link, told, answers);
    }
    if let Some(data) = v.get_mut("data").and_then(Value::as_object_mut) {
        came_home(data);
        reports(data);
    }
    if let Some(Value::Object(data)) = v.get_mut("data")
        && data.get("task").is_some_and(Value::is_object)
    {
        rename(data, "task", "thread");
        let task = data.remove("item").unwrap_or(Value::Null);
        data.insert("task".into(), task);
    }
}

/// Before 2.66.0 a capsule said how its message stood as `status`, and that it was work as its `lead`. `told`: it is on
/// what a thread was told: an answer (`answers`: it is at the message it answers), or its bot's words, which nobody answers.
fn capsule(link: &mut Map<String, Value>, told: bool, answers: bool) {
    if link.contains_key("state") || !link.contains_key("status") {
        return;
    }
    if told {
        link.insert("brought".into(), true.into());
        if !answers {
            return;
        }
    }
    let work = link.get("lead").is_some_and(|lead| lead == "handedOut");
    let state = match link.get("status").and_then(Value::as_str) {
        Some("queued" | "sent") => "waiting",
        Some("completed") if work => "done",
        Some("completed") => "answered",
        Some("failed") => "failed",
        Some("cancelled") => "stopped",
        _ => return,
    };
    link.insert("state".into(), state.into());
    if work {
        link.insert("work".into(), true.into());
    }
}

/// Before 2.66.0 a conclusion had whom it was `from` in the chat or thread it came home to, where it is a capsule now: whose
/// it is, held to what, and its words where no page has them.
fn came_home(data: &mut Map<String, Value>) {
    if !data.get("conclusion").is_some_and(|said| said["from"].is_string()) {
        return;
    }
    let Some(said) = data.remove("conclusion") else { return };
    let page = said["conversation"].as_str().filter(|page| !page.is_empty());
    let state = if said["failed"] == true { "failed" } else { "answered" };
    let link = json!({"id": page, "name": said["from"], "topic": said["topic"], "level": said["level"], "state": state,
        "brought": true, "words": said["text"]});
    data.insert("conversation".into(), link);
}

/// Before 2.66.0 what an exchange came to was on the message it ended with (`reports`), not an entry of its own. One that
/// was never handed on (`history`) goes to nobody, and words the message says itself aren't said again.
fn reports(data: &mut Map<String, Value>) {
    let text = data.get("text").and_then(Value::as_str).unwrap_or_default().trim().to_owned();
    let Some(reports) = data.get_mut("reports").and_then(Value::as_array_mut) else { return };
    reports.retain(|said| said["text"].as_str().is_some_and(|words| words.trim() != text));
    for said in reports.iter_mut().filter(|said| said["delivery"] == "history").filter_map(Value::as_object_mut) {
        said.remove("to");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_names_a_task_and_a_bots_threads_for_either_host() {
        // Whatever the version, the last connection's included: both names go.
        for version in ["2.50.0", "2.51.0", "2.52.1-dev", ""] {
            for method in TASK_CALLS {
                assert_eq!(
                    outgoing(version, method, json!({"botId": "b", "taskId": "i1"})),
                    (method, json!({"botId": "b", "taskId": "i1", "itemId": "i1"})),
                    "{version}"
                );
            }
            for method in ["updateBot", "createBot"] {
                assert_eq!(
                    outgoing(version, method, json!({"id": "b", "maxThreads": 2, "threadWorktrees": false})),
                    (
                        method,
                        json!({"id": "b", "maxThreads": 2, "threadWorktrees": false,
                            "maxAgents": 2, "taskWorktrees": false})
                    ),
                    "{version}"
                );
            }
            // A message to the chat names no task and gains nothing.
            let chat = json!({"botId": "b", "text": "hi"});
            assert_eq!(outgoing(version, "send", chat.clone()), ("send", chat));
        }
        assert_eq!(
            outgoing("2.50.0", "threadEntries", json!({"botId": "b", "threadId": "task-1"})),
            ("taskEntries", json!({"botId": "b", "taskId": "task-1"}))
        );
        // A host from 2.51.0, or one that hasn't said its version yet, reads a thread as written.
        for version in ["2.51.0", "2.52.1-dev", ""] {
            let body = json!({"botId": "b", "threadId": "thread-1"});
            assert_eq!(outgoing(version, "threadEntries", body.clone()), ("threadEntries", body), "{version}");
        }
    }

    #[test]
    fn a_talk_that_waits_on_a_host_before_2_66_reads_as_waiting() {
        let read = |link: Value| {
            let mut v = json!({"type": "entry", "entry": {"kind": "notice", "data": {"conversation": link}}});
            incoming(&mut v);
            v["entry"]["data"]["conversation"].take()
        };
        for (status, state) in [
            ("queued", "waiting"),
            ("sent", "waiting"),
            ("completed", "answered"),
            ("failed", "failed"),
            ("cancelled", "stopped"),
        ] {
            assert_eq!(read(json!({"id": "c", "name": "Owen", "status": status}))["state"], state);
        }
        let work = read(json!({"id": "c", "name": "Ship", "status": "completed", "lead": "handedOut"}));
        assert_eq!((&work["state"], &work["work"]), (&json!("done"), &json!(true)));
        let now = json!({"id": "c", "name": "Owen", "state": "waiting"});
        assert_eq!(read(now.clone()), now, "one of today stays as it is");
    }

    #[test]
    fn what_a_host_before_2_66_told_a_thread_or_brought_home_is_no_talk_that_is_over() {
        let read = |kind: &str, data: Value| {
            let mut v = json!({"type": "threadEntry", "entry": {"kind": kind, "data": data}});
            incoming(&mut v);
            v["entry"]["data"].take()
        };
        let told = |status: &str, at: Option<&str>| {
            let link = json!({"id": "c", "name": "Ada", "status": status, "incoming": true});
            read("user", json!({"from": "host", "conversation": link, "conversationAnchor": at}))["conversation"].take()
        };
        // They come with no anchor too.
        for at in [None, Some("exchange:c:followup:1")] {
            let words = told("completed", at);
            assert_eq!((&words["brought"], &words["state"]), (&json!(true), &Value::Null), "nobody answers it");
        }
        for (status, state) in [("completed", "answered"), ("failed", "failed"), ("cancelled", "stopped")] {
            let answer = told(status, Some("m1"));
            assert_eq!((&answer["brought"], &answer["state"]), (&json!(true), &json!(state)), "it says how it ended");
        }

        let said = json!({"conversation": "c", "from": "Owen", "to": "Ada", "topic": "Backups", "text": "Keep four weeks.",
            "level": "ask", "failed": false});
        let link = json!({"id": "c", "name": "Owen", "topic": "Backups", "level": "ask", "state": "answered",
            "brought": true, "words": "Keep four weeks."});
        for kind in ["notice", "user"] {
            let home = read(kind, json!({"text": "Settled", "from": "host", "conclusion": said}));
            assert_eq!((&home["conversation"], &home["conclusion"]), (&link, &Value::Null), "{kind}");
        }
        let alone = read(
            "notice",
            json!({"conclusion": {"conversation": "", "from": "Backups", "text": "It stopped.", "failed": true}}),
        );
        assert_eq!((&alone["conversation"]["id"], &alone["conversation"]["state"]), (&Value::Null, &json!("failed")));
        let now = json!({"conclusion": {"home": "a", "to": "Ada", "text": "Fine.", "level": "allow"}});
        assert_eq!(read("notice", now.clone()), now, "the card of a page of today");
    }

    #[test]
    fn what_a_host_before_the_rename_sends_reads_as_the_new_names() {
        let read = |mut v: Value| {
            incoming(&mut v);
            v
        };
        let old_bot = json!({"id": "b", "maxAgents": 2, "taskWorktrees": true,
            "work": [{"id": "i1", "status": "working", "task": "task-1"}, {"id": "i2", "status": "waiting", "task": null}]});
        let bot = json!({"id": "b", "maxThreads": 2, "threadWorktrees": true,
            "work": [{"id": "i1", "status": "working", "thread": "task-1"}, {"id": "i2", "status": "waiting", "thread": null}]});
        assert_eq!(read(json!({"type": "bot", "bot": old_bot.clone()})), json!({"type": "bot", "bot": bot.clone()}));
        assert_eq!(
            read(json!({"type": "snapshot", "bots": [old_bot]})),
            json!({"type": "snapshot", "bots": [bot.clone()]})
        );

        let old_card = json!({"id": "e", "kind": "permission", "data": {"status": "pending",
            "task": {"id": "task-1", "title": "Fix login"}, "item": "i1"}});
        let card = json!({"id": "e", "kind": "permission", "data": {"status": "pending",
            "thread": {"id": "task-1", "title": "Fix login"}, "task": "i1"}});
        assert_eq!(
            read(json!({"type": "entry", "entry": old_card.clone()})),
            json!({"type": "entry", "entry": card.clone()})
        );
        assert_eq!(read(json!({"entries": [old_card]})), json!({"entries": [card.clone()]}), "a page of history");

        let said = json!({"id": "m", "kind": "agent", "data": {"text": "hi"}});
        assert_eq!(
            read(json!({"type": "taskEntry", "rev": 7, "task": "task-1", "entry": said.clone()})),
            json!({"type": "threadEntry", "rev": 7, "thread": "task-1", "entry": said.clone()})
        );
        assert_eq!(
            read(json!({"task": {"id": "task-1", "title": "Fix login"}, "entries": [said.clone()]})),
            json!({"thread": {"id": "task-1", "title": "Fix login"}, "entries": [said]}),
            "taskEntries' answer"
        );

        // What the host only passes through stays as it is, at any depth.
        let tool = json!({"type": "entry", "entry": {"id": "t", "kind": "tool",
            "data": {"detail": {"kind": "x", "maxAgents": 1, "data": {"task": {"id": "1"}}}}}});
        assert_eq!(read(tool.clone()), tool);

        // What a host from 2.51.0 sends stays as it is.
        for new in [json!({"type": "bot", "bot": bot}), json!({"type": "entry", "entry": card})] {
            assert_eq!(read(new.clone()), new);
        }
    }
}
