//! Claude's checklist tools return a snapshot or one confirmed change. Match results to
//! calls by id, since the same result shapes can come from unrelated tools.
use super::{Event, HashMap, Value, text};
use serde_json::json;

#[derive(Debug, Default)]
pub(super) struct Checklist {
    calls: HashMap<String, Call>,
    tasks: Vec<Item>,
    incomplete: bool,
}

#[derive(Debug)]
enum Call {
    List,
    Get,
    Create,
    Update { id: String, subject: Option<String>, status: Option<String> },
}

#[derive(Debug)]
struct Item {
    id: String,
    subject: String,
    status: String,
}

fn state(value: &str) -> Option<String> {
    matches!(value, "pending" | "in_progress" | "completed").then(|| value.to_owned())
}

impl Item {
    fn read(row: &Value, new: bool) -> Option<Self> {
        Some(Self {
            id: text(&row["id"])?,
            subject: text(&row["subject"])?,
            status: if new { "pending".into() } else { state(row["status"].as_str()?)? },
        })
    }
}

impl Checklist {
    pub(super) fn start(&mut self, key: &str, name: &str, input: &Value) {
        let call = match name {
            "TaskList" => Call::List,
            "TaskGet" => Call::Get,
            "TaskCreate" => Call::Create,
            "TaskUpdate" => {
                let Some(id) = text(&input["taskId"]) else { return };
                Call::Update { id, subject: text(&input["subject"]), status: text(&input["status"]) }
            }
            _ => return,
        };
        self.calls.insert(key.to_owned(), call);
    }

    pub(super) fn end_turn(&mut self) {
        self.calls.clear();
    }

    pub(super) fn finish(&mut self, key: &str, failed: bool, line: &Value) -> Option<Event> {
        let call = self.calls.remove(key)?;
        if failed {
            return None;
        }
        let result = line.get("tool_use_result").unwrap_or(&line["toolUseResult"]);
        if result["success"] == false || matches!(call, Call::Get) && result["task"].is_null() {
            return None;
        }
        if self.apply(call, result).is_none() {
            return Some(Event::Other(json!({"sessionUpdate":"_claude_checklist_unreadable"})));
        }
        if self.incomplete {
            return None;
        }
        let entries: Vec<_> = self
            .tasks
            .iter()
            .map(|item| json!({"content":item.subject,"status":item.status,"priority":"medium"}))
            .collect();
        Some(Event::Plan { entries: Value::Array(entries) })
    }

    fn apply(&mut self, call: Call, result: &Value) -> Option<()> {
        match call {
            Call::List => {
                self.tasks =
                    result["tasks"].as_array()?.iter().map(|row| Item::read(row, false)).collect::<Option<_>>()?;
                self.incomplete = false;
            }
            Call::Get | Call::Create => {
                let item = Item::read(&result["task"], matches!(call, Call::Create))?;
                if let Some(old) = self.tasks.iter_mut().find(|old| old.id == item.id) {
                    *old = item;
                } else {
                    self.tasks.push(item);
                }
            }
            Call::Update { id, subject, status } => {
                if result["success"] != true || result["taskId"] != id {
                    return None;
                }
                let Some(index) = self.tasks.iter().position(|item| item.id == id) else {
                    // Another agent may have created this task. Wait for the next full snapshot.
                    self.incomplete = true;
                    return Some(());
                };
                if status.as_deref() == Some("deleted") {
                    self.tasks.remove(index);
                    return Some(());
                }
                let item = &mut self.tasks[index];
                if let Some(status) = status {
                    item.status = state(&status)?;
                }
                if let Some(subject) = subject {
                    item.subject = subject;
                }
            }
        }
        Some(())
    }
}
