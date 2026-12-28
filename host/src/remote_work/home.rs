//! The home side of the `remote` tools (`remoteCall`): a bot's tool call made on the computer it names, its answer
//! written for the model with the computer in front of every place (`vps:/srv/app`), so the two sides never blur
//! ([keeping them apart](../../../docs/features/remote-computers.md#what-the-agent-is-told)).

use super::computers::{self, Reach};
use super::{copy, paths, tools};
use crate::hub::Hub;
use crate::network::calls::{self, Ask, Op};
use base64::Engine;
use codync_network::CallError;
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::time::Duration;

/// The most a remote read or other answer brings back.
const ANSWER_MAX: usize = 16 * 1024 * 1024;
/// How long a call other than a command may take.
const CALL_FOR: Duration = Duration::from_mins(2);
/// How much longer than a command's own timeout its call waits.
const BASH_MARGIN: Duration = Duration::from_mins(1);

/// How long the host waits on `remoteCall` for tool `name` (`mcp::send` adds its own margin).
pub fn timeout(name: &str, args: &Value) -> Duration {
    match name {
        tools::BASH => Duration::from_secs(args["timeout"].as_u64().unwrap_or(120).min(600)) + BASH_MARGIN,
        tools::COPY => copy::TIMEOUT,
        // It may wait its turn for the screen there.
        tools::SCREEN => crate::screen::WAIT + CALL_FOR,
        _ => CALL_FOR,
    }
}

/// A mix-up of the two sides the host can see (`remote_path_mixed`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mixed {
    NoComputer,
    UnknownComputer,
    PrefixInPath,
}

impl Mixed {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoComputer => "no_computer",
            Self::UnknownComputer => "unknown_computer",
            Self::PrefixInPath => "prefix_in_path",
        }
    }
}

fn text(text: impl Into<String>) -> Value {
    json!({"content": [{"type": "text", "text": text.into()}]})
}

fn error(text: impl Into<String>) -> Value {
    json!({"content": [{"type": "text", "text": text.into()}], "isError": true})
}

/// `remoteCall {botId, name, arguments, callId, session?}`: one `remote` tool call of `bot`'s, as its MCP result.
pub async fn tool_call(hub: &Hub, bot: &str, name: &str, args: &Value, session: &str, id: &str) -> Value {
    let read_only = hub.store.bot(bot).ok().flatten().is_some_and(|row| row.config.plan);
    // A plan thread may look at another computer's screen, never act on it (that computer refuses what would change).
    if read_only && !tools::READS.contains(&name) && name != tools::SCREEN {
        return error(format!("{name} changes another computer; a plan thread only reads there"));
    }
    let owner = computers::owner(hub, bot);
    match name {
        tools::COMPUTERS => computers_now(hub, &owner).await,
        tools::COPY => copy::run(hub, bot, &owner, session, args).await,
        tools::SCREEN_TOOLS | tools::SCREEN => {
            let mut args = args.clone();
            if read_only {
                args["looksOnly"] = true.into();
            }
            // That computer's screen is held per chat here, so two threads wait for each other there too.
            args["chat"] = bot.into();
            if name == tools::SCREEN {
                // A release its last turn's end sent goes first, so it never gives back the hold this call takes.
                super::screen::released(bot).await;
                // Before the call: one that fails there may still have taken the screen, which this turn's end gives back.
                if let Some(computer) = args["computer"].as_str().map(str::trim).filter(|c| !c.is_empty()) {
                    super::screen::used(bot, computer);
                }
            }
            on_computer(hub, &owner, session, id, name, &args).await
        }
        _ => on_computer(hub, &owner, session, id, name, args).await,
    }
}

/// `remote_computers`: every computer this bot may use, asked now.
async fn computers_now(hub: &Hub, owner: &str) -> Value {
    let rows = computers::refresh(hub, owner).await;
    let here = hub.network.my_name().unwrap_or_default();
    let listed: Vec<Value> = rows.iter().map(computers::Row::told).collect();
    text(json!({"thisComputer": here, "computers": listed}).to_string())
}

/// The op a tool runs on the computer it names, with the arguments that computer takes.
fn op_of(name: &str, args: &Value) -> Option<(Op, Value)> {
    let mut args = args.clone();
    if let Some(map) = args.as_object_mut() {
        map.remove("computer");
    }
    let op = match name {
        tools::READ => Op::Read,
        tools::WRITE => Op::Write,
        tools::EDIT => Op::Edit,
        tools::GLOB => Op::Glob,
        tools::GREP => Op::Grep,
        tools::BASH => Op::Bash,
        tools::JOB => Op::Job,
        tools::SCREEN_TOOLS => Op::ScreenTools,
        tools::SCREEN => Op::Screen,
        _ => return None,
    };
    Some((op, args))
}

/// The computer `args` names for this bot, or what the agent reads when it names none or one it doesn't have.
pub fn computer_of(hub: &Hub, owner: &str, args: &Value) -> Result<computers::Row, Value> {
    let Some(computer) = args["computer"].as_str().map(str::trim).filter(|c| !c.is_empty()) else {
        crate::analytics::remote_path_mixed(hub, Mixed::NoComputer);
        let names = computers::names(&computers::cached(hub, owner));
        return Err(error(format!(
            "name the computer in `computer` (one of: {names}); your own tools work on this computer"
        )));
    };
    computers::named(hub, owner, computer).map_err(|why| {
        crate::analytics::remote_path_mixed(hub, Mixed::UnknownComputer);
        error(why)
    })
}

async fn on_computer(hub: &Hub, owner: &str, session: &str, id: &str, name: &str, args: &Value) -> Value {
    let row = match computer_of(hub, owner, args) {
        Ok(row) => row,
        Err(answer) => return answer,
    };
    for key in ["path", "cwd"] {
        if let Some(given) = args[key].as_str()
            && let Err(why) = paths::plain(given)
        {
            crate::analytics::remote_path_mixed(hub, Mixed::PrefixInPath);
            return error(format!("{why:#}"));
        }
    }
    if row.reach == Reach::TooOld {
        return error(format!("Codync on {} is too old for remote work: update it there", row.computer));
    }
    let Some((op, call_args)) = op_of(name, args) else {
        return error(format!("no remote tool {name}"));
    };
    let caller = computers::caller(hub, owner, session);
    let ask =
        Ask { id: Some(id.to_owned()), max: ANSWER_MAX, limit: timeout(name, args), ..Ask::new(caller, op, call_args) };
    let answer = calls::ask(hub, &row.computer, ask).await;
    match answer {
        Ok((result, data)) => shown(&row.computer, op, args, &result, &data),
        Err(e) => {
            // What it allows may have changed (or it went away): asked again for the next turn's note.
            let heard = match &e {
                CallError::Refused(_) | CallError::Failed(_) => None,
                other => Some(Err(other.clone())),
            };
            if let Some(heard) = heard {
                computers::heard_from(hub, owner, &row.computer_id, heard);
            } else if e.to_string().contains("hasn't given") {
                let caller = computers::caller(hub, owner, "");
                let asked = calls::ask(hub, &row.computer, Ask::new(caller, Op::Grants, json!({}))).await;
                computers::heard_from(hub, owner, &row.computer_id, asked.map(|(v, _)| v));
            }
            error(failed(&row.computer, op, id, args, &e))
        }
    }
}

/// What the agent reads when a call failed.
fn failed(computer: &str, op: Op, id: &str, args: &Value, e: &CallError) -> String {
    match (op, e) {
        (Op::Bash, CallError::Lost(_)) => {
            format!("lost {computer} while the command ran; it may still be running there as job {id} (remote_job)")
        }
        (_, CallError::Lost(_)) => format!("lost {computer} while it answered: try again"),
        _ => {
            let at = args["path"].as_str().or(args["cwd"].as_str()).map(|p| format!(" ({computer}:{p})"));
            format!("{e}{}", at.unwrap_or_default())
        }
    }
}

/// A computer's answer, as the model reads it.
fn shown(computer: &str, op: Op, args: &Value, result: &Value, data: &[u8]) -> Value {
    let at = |p: &str| format!("{computer}:{p}");
    let path = args["path"].as_str().unwrap_or_default();
    match op {
        Op::Read => match result["kind"].as_str() {
            Some("image") if !data.is_empty() => json!({"content": [
                {"type": "text", "text": at(path)},
                {"type": "image", "data": base64::engine::general_purpose::STANDARD.encode(data),
                    "mimeType": result["mime"]},
            ]}),
            Some("text") => {
                let mut out = format!("{}\n{}", at(path), result["lines"].as_str().unwrap_or_default());
                if result["more"] == true {
                    let next = result["from"].as_u64().unwrap_or(1) + result["shown"].as_u64().unwrap_or(0);
                    let _ = write!(out, "[more lines follow: read on with offset {next}]");
                }
                text(out)
            }
            Some("folder") => text(format!("{} is a folder:\n{}", at(path), result["entries"])),
            _ => text(format!("{}: {result}", at(path))),
        },
        Op::Bash | Op::Job => {
            let cwd = result["cwd"].as_str().or(args["cwd"].as_str()).unwrap_or_default();
            let command = args["command"].as_str().map_or_else(|| format!("job {}", args["id"]), str::to_owned);
            let mut out = format!("{} $ {command}\n{}", at(cwd), result["output"].as_str().unwrap_or_default());
            if let Some(code) = result.get("exitCode") {
                let _ = write!(out, "\n[exit code {code}]");
            } else if let Some(note) = result["note"].as_str() {
                let _ = write!(out, "\n[{note}]");
            } else if result["running"] == true {
                let _ = write!(out, "\n[running as job {}]", result["job"]);
            }
            if result["sandboxed"] == false {
                let _ = write!(out, "\n[{computer} runs commands without a sandbox]");
            }
            text(out)
        }
        Op::ScreenTools => text(format!("{computer}'s screen tools, for remote_screen: {}", result["tools"])),
        Op::Screen => {
            let mut result = result.clone();
            super::screen::put_images(&mut result, data);
            let said = format!("on {computer}'s screen: {}", args["tool"].as_str().unwrap_or_default());
            if let Some(content) = result["content"].as_array_mut() {
                content.insert(0, json!({"type": "text", "text": said}));
            }
            result
        }
        Op::Glob => {
            let found: Vec<String> =
                result["paths"].as_array().into_iter().flatten().filter_map(Value::as_str).map(at).collect();
            let more = if result["more"] == true { "\n[more matched]" } else { "" };
            text(format!("{}{more}", if found.is_empty() { "no files matched".to_owned() } else { found.join("\n") }))
        }
        Op::Grep => {
            let found = result["found"].as_str().unwrap_or_default();
            let lines: Vec<String> = found.lines().map(at).collect();
            let more = if result["more"] == true { "\n[more matched]" } else { "" };
            text(format!("{}{more}", if lines.is_empty() { "no matches".to_owned() } else { lines.join("\n") }))
        }
        _ => text(format!("{}: {result}", at(path))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_answer_names_its_computer() {
        let read = shown(
            "vps",
            Op::Read,
            &json!({"path": "/srv/a"}),
            &json!({"kind": "text", "lines": "     1\tx\n",
            "from": 1, "shown": 1, "more": true}),
            &[],
        );
        let text = read["content"][0]["text"].as_str().expect("text");
        assert!(text.starts_with("vps:/srv/a\n") && text.contains("offset 2"), "{text}");
        let bash = shown(
            "vps",
            Op::Bash,
            &json!({"command": "ls", "cwd": "/srv"}),
            &json!({"output": "a\n", "exitCode": 0, "cwd": "/srv", "sandboxed": true}),
            &[],
        );
        assert_eq!(bash["content"][0]["text"], "vps:/srv $ ls\na\n\n[exit code 0]");
        let grep = shown("vps", Op::Grep, &json!({}), &json!({"found": "/srv/a:1:x\n"}), &[]);
        assert_eq!(grep["content"][0]["text"], "vps:/srv/a:1:x");
    }

    #[test]
    fn an_image_comes_back_as_image_content() {
        let shown =
            shown("vps", Op::Read, &json!({"path": "/a.png"}), &json!({"kind": "image", "mime": "image/png"}), b"png");
        assert_eq!(shown["content"][1]["type"], "image");
        assert_eq!(shown["content"][1]["mimeType"], "image/png");
    }

    #[test]
    fn a_tool_runs_its_own_op_without_the_computer_argument() {
        let (op, args) = op_of(tools::READ, &json!({"computer": "vps", "path": "/a"})).expect("an op");
        assert_eq!((op, args), (Op::Read, json!({"path": "/a"})));
        assert!(op_of(tools::COMPUTERS, &json!({})).is_none());
    }
}
