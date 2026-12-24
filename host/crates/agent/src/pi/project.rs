//! Pi's project trust and native MCP entries for a session started elsewhere.
//! Read only saved decisions. Never approve the bot folder or load a project's packages.

use crate::mcp_names;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub fn agent_dir(saved: Option<PathBuf>) -> Option<PathBuf> {
    saved
        .or_else(|| std::env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from))
        .or_else(|| dirs::home_dir().map(|home| home.join(".pi/agent")))
}

/// As in Pi's `ProjectTrustStore`, a nearer explicit refusal wins over a trusted parent.
/// Missing, unreadable and malformed stores grant nothing, including on the first RPC launch.
pub fn trusted(home: &Path, project: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(home.join("trust.json")) else { return false };
    let Ok(entries) = serde_json::from_str::<BTreeMap<String, Option<bool>>>(text.trim_start_matches('\u{feff}'))
    else {
        return false;
    };
    project
        .ancestors()
        .find_map(|dir| {
            let path = dir.to_str()?;
            entries.get(path).copied().flatten().or_else(|| {
                if !cfg!(windows) {
                    return None;
                }
                entries.iter().find_map(|(key, value)| key.eq_ignore_ascii_case(path).then_some(*value).flatten())
            })
        })
        .unwrap_or(false)
}

/// A separate public description keeps command lines, URLs, headers and environment out of snapshots.
#[derive(Default)]
pub struct Servers {
    pub configs: BTreeMap<String, Value>,
    pub names: Vec<Value>,
    pub error: Option<&'static str>,
}

const INVALID: &str = "Check the mcpServers entries in .pi/mcp.json.";
const UNSUPPORTED: &str =
    "Pi chat needs a command or URL per server. Project auth and global overrides are unavailable.";

/// Bring complete servers across intact so Pi applies its own exposure, timeout, variable and transport rules.
/// Global and bot files keep their names. A disabled entry must never be re-enabled under another name.
pub fn servers(project: &Path, own: &Path, home: &Path, reserved: impl IntoIterator<Item = String>) -> Servers {
    let mut result = Servers::default();
    let path = project.join(".pi/mcp.json");
    let native = [home.join("mcp.json"), own.join(".pi/mcp.json")];
    // Pi already sees the file through a link the user owns.
    if std::fs::canonicalize(&path)
        .is_ok_and(|real| native.iter().any(|file| std::fs::canonicalize(file).is_ok_and(|other| other == real)))
    {
        return result;
    }
    let Ok(text) = std::fs::read_to_string(path) else {
        result.error = Some("Couldn't read .pi/mcp.json.");
        return result;
    };
    let Ok(Value::Object(mut doc)) = serde_json::from_str(text.trim_start_matches('\u{feff}')) else {
        result.error = Some(INVALID);
        return result;
    };
    let Some(Value::Object(entries)) = doc.remove("mcpServers") else {
        result.error = Some(INVALID);
        return result;
    };
    let mut taken = mcp_names::pi_taken(&native);
    taken.extend(reserved);
    let mut names = Vec::new();
    let mut configs = Vec::new();
    let mut spaces = HashSet::new();
    for (name, mut config) in entries {
        if config["enabled"] == false {
            continue;
        }
        if !spaces.insert(name.replace('-', "_")) || name.is_empty() || !config.is_object() {
            result.error = Some(INVALID);
            continue;
        }
        if config.get("auth").is_some() || !(config["url"].is_string() || config["command"].is_string()) {
            result.error = Some(UNSUPPORTED);
            continue;
        }
        if config["command"].is_string() && !config["url"].is_string() {
            let Some(dir) = working_dir(project, config.get("cwd")) else {
                result.error = Some(INVALID);
                continue;
            };
            config["cwd"] = json!(dir);
        }
        names.push(json!({"name":name}));
        configs.push((name, config));
    }
    let renamed = mcp_names::rename(&mut Value::Array(names), &taken, "project");
    for (name, config) in configs {
        let at = mcp_names::name_of(&renamed, &name);
        result.names.push(json!({"name":name, "as":at}));
        result.configs.insert(at.to_owned(), config);
    }
    result
}

fn working_dir(project: &Path, cwd: Option<&Value>) -> Option<PathBuf> {
    let Some(value) = cwd else { return Some(project.to_owned()) };
    let dir = value.as_str()?;
    Some(if dir.starts_with("~/") { PathBuf::from(dir) } else { project.join(dir) })
}
