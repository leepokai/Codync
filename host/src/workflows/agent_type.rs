//! Freeze approved Markdown agent definitions for a run. A fallback must
//! enforce the same tool restrictions or refuse before receiving a prompt.
use super::{executor::Request, worker};
use crate::store::BotConfig;
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::{collections::BTreeMap, io::Read, path::Path};

pub(super) type Types = BTreeMap<String, Profile>;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Profile {
    name: String,
    description: String,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default, deserialize_with = "list", skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<String>>,
    #[serde(default, deserialize_with = "list", skip_serializing_if = "Option::is_none")]
    disallowed_tools: Option<Vec<String>>,
}

fn list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<String>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Tools {
        Names(Vec<String>),
        Line(String),
    }
    Ok(Some(match Tools::deserialize(d)? {
        Tools::Names(names) => names,
        Tools::Line(line) => line.split(',').map(|s| s.trim().to_owned()).collect(),
    }))
}

fn safe(name: &str) -> bool {
    name.len() <= 80
        && name.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(super) fn check(r: &Request) -> Result<()> {
    ensure!(r.agent_type.as_deref().is_none_or(safe), "invalid workflow agent name");
    ensure!(
        r.disallowed_tools.len() <= 64 && r.disallowed_tools.iter().all(|s| safe(s)),
        "use plain workflow tool names"
    );
    Ok(())
}

fn parse(name: &str, text: &str) -> Result<Profile> {
    let text = text.replace("\r\n", "\n");
    let (yaml, prompt) = text
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---\n"))
        .context("expected workflow agent frontmatter")?;
    let mut p: Profile =
        serde_yaml_ng::from_str(yaml).map_err(|_| anyhow::anyhow!("unsupported workflow agent frontmatter"))?;
    ensure!(
        p.prompt.is_empty() && p.name == name && !p.description.trim().is_empty() && !prompt.trim().is_empty(),
        "check workflow agent name, description and prompt"
    );
    for names in [&p.tools, &p.disallowed_tools].into_iter().flatten() {
        ensure!(names.len() <= 64 && names.iter().all(|s| safe(s)), "use plain workflow tool names");
    }
    prompt.clone_into(&mut p.prompt);
    Ok(p)
}

fn load(root: &Path, name: &str) -> std::io::Result<String> {
    const LIMIT: u64 = 16 * 1024;
    let dir = crate::opened::inside(root, Path::new(".claude/agents"), false)?;
    let file =
        crate::opened::plain(&dir, Path::new(&format!("{name}.md")), cap_std::fs::OpenOptions::new().read(true))?;
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(std::io::Error::other("workflow agent file too large"));
    }
    Ok(text)
}

pub(super) fn read(cfg: &BotConfig, file: &str, requests: &[Request]) -> Result<Types> {
    let mut result = Types::new();
    for r in requests {
        check(r)?;
        let Some(name) = &r.agent_type else { continue };
        if result.contains_key(name) {
            continue;
        }
        ensure!(result.len() < 16, "too many workflow agent definitions");
        let root = if Path::new(file).is_absolute() {
            Some(worker::project(cfg, file)?)
        } else {
            crate::agent::workspace::default_project(cfg)
        };
        let local = root.map(|s| load(Path::new(s), name)).transpose();
        let text = match local {
            Ok(Some(text)) => text,
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => load(&dirs::home_dir().context("missing home directory")?, name)?,
        };
        result.insert(name.clone(), parse(name, &text)?);
    }
    Ok(result)
}

pub(super) fn digest(types: &Types) -> Result<String> {
    if types.is_empty() {
        return Ok(String::new());
    }
    Ok(crate::chat::files::digest_hex(&Sha256::digest(serde_json::to_vec(types)?)))
}

pub(super) fn model(types: &Types, mut r: Request) -> Result<Request> {
    if let Some(name) = &r.agent_type
        && r.model.is_none()
        && r.harness.is_none()
    {
        r.model = types.get(name).context("missing workflow agent")?.model.clone().filter(|m| m != "inherit");
    }
    r.check()?;
    Ok(r)
}

pub(super) fn for_step(types: &Types, r: Request) -> Result<Option<Profile>> {
    let mut p = match r.agent_type {
        Some(name) => types.get(&name).context("missing workflow agent")?.clone(),
        None if r.disallowed_tools.is_empty() => return Ok(None),
        None => Profile::default(),
    };
    p.disallowed_tools.get_or_insert_with(Vec::new).extend(r.disallowed_tools);
    Ok(Some(p))
}

impl Profile {
    pub(crate) fn portable(&self) -> Result<&str> {
        ensure!(
            self.tools.is_none() && self.disallowed_tools.as_ref().is_none_or(Vec::is_empty),
            "this agent cannot enforce workflow tool restrictions"
        );
        Ok(&self.prompt)
    }
    pub(crate) fn claude(&self, params: &mut Value) -> Result<()> {
        if self.tools.is_some() {
            // --tools only filters built-ins. Omit injected servers and disable discovery too.
            params["mcpServers"] = json!([]);
        }
        let meta = &mut params["_meta"];
        if !self.name.is_empty() {
            // The native launcher writes append to a file. Never put the Markdown on a batch command line.
            let append = &mut meta["systemPrompt"]["append"];
            let starter = append.as_str().unwrap_or_default();
            *append = json!(format!("{starter}\n\n{}", self.prompt));
        }
        let options = &mut meta["claudeCode"]["options"];
        if !self.name.is_empty() {
            // interface-text-ok: Claude Code reads this agent definition.
            options["extraArgs"]["agents"] = json!({(self.name.clone()):{
                "description": "Workflow agent", "prompt": "Follow the appended workflow instructions."
            }})
            .to_string()
            .into();
            options["extraArgs"]["agent"] = self.name.clone().into();
        }
        if let Some(names) = &self.tools {
            codync_agent::own_servers::claude_options_off(options);
            let old = &options["tools"];
            ensure!(old.is_null() || old.is_array(), "unknown workflow tool policy");
            options["tools"] = json!(
                names
                    .iter()
                    .filter(|s| old.as_array().is_none_or(|a| a.iter().any(|v| v.as_str() == Some(s.as_str()))))
                    .collect::<Vec<_>>()
            );
        }
        if let Some(denied) = &self.disallowed_tools
            && !denied.is_empty()
        {
            let flag = &mut options["extraArgs"]["disallowedTools"];
            ensure!(flag.is_null() || flag.is_string(), "unknown workflow tool policy");
            *flag =
                flag.as_str().into_iter().chain(denied.iter().map(String::as_str)).collect::<Vec<_>>().join(",").into();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: &str = "---\nname: checker\ndescription: Check changes\ntools: Read, Edit\ndisallowedTools: [Bash]\nmodel: sonnet\n---\nVerify the files.";
    #[test]
    fn approved_agent_survives_replay_and_can_only_narrow_tools() {
        let p = parse("checker", SAMPLE).unwrap();
        let types = Types::from([("checker".to_owned(), p)]);
        let frozen: Types = serde_json::from_slice(&serde_json::to_vec(&types).unwrap()).unwrap();
        assert_eq!(digest(&types).unwrap(), digest(&frozen).unwrap());
        let r = Request {
            agent_type: Some("checker".into()),
            disallowed_tools: vec!["WebFetch".into()],
            ..Request::default()
        };
        let chosen = model(&frozen, r).unwrap();
        assert_eq!(chosen.model.as_deref(), Some("sonnet"));
        let profile = for_step(&frozen, chosen).unwrap().unwrap();
        assert!(profile.portable().is_err());
        let mut params = json!({"_meta":{"claudeCode":{"options":{"tools":["Read","Write"],"extraArgs":{"disallowedTools":"Task"}}}}});
        profile.claude(&mut params).unwrap();
        let options = &params["_meta"]["claudeCode"]["options"];
        assert_eq!(options["tools"], json!(["Read"]));
        let args = &options["extraArgs"];
        assert_eq!(args["agent"], "checker");
        assert!(params["_meta"]["systemPrompt"]["append"].as_str().unwrap().contains("Verify the files."));
        assert_eq!(args["disallowedTools"], "Task,Bash,WebFetch");
    }

    #[test]
    fn a_tool_list_excludes_starter_and_user_mcp_servers() {
        let mut params = json!({"mcpServers":[{"name":"browser"}]});
        parse("checker", SAMPLE).unwrap().claude(&mut params).unwrap();
        assert_eq!(params["mcpServers"], json!([]));
        assert_eq!(params["_meta"]["claudeCode"]["options"]["extraArgs"].get("strict-mcp-config"), Some(&Value::Null));
        let mut unrestricted = json!({"mcpServers":[{"name":"browser"}]});
        parse("checker", &SAMPLE.replace("tools: Read, Edit\n", "")).unwrap().claude(&mut unrestricted).unwrap();
        assert_eq!(unrestricted["mcpServers"], json!([{"name":"browser"}]));
    }

    #[test]
    fn long_agent_instructions_use_the_prompt_file_even_on_batch_launchers() {
        let mut params = json!({"_meta":{"systemPrompt":{"append":"Starter rules"}}});
        let text = "Long agent instructions.".repeat(500);
        let profile = parse("checker", &SAMPLE.replace("Verify the files.", &text)).unwrap();
        profile.claude(&mut params).unwrap();
        assert!(params["_meta"]["claudeCode"]["options"]["extraArgs"].to_string().len() < 1024);
        assert_eq!(params["_meta"]["systemPrompt"]["append"], format!("Starter rules\n\n{text}"));
    }

    #[test]
    fn unknown_permissions_and_unsafe_names_are_refused() {
        for extra in ["permissionMode: bypassPermissions", "hooks: {}", "tools: --dangerous", "tools: [Read, '*']"] {
            assert!(parse("checker", &SAMPLE.replace("tools: Read, Edit", extra)).is_err());
        }
        for option in [
            "agentType:'../private'",
            "agentType:'--help'",
            "disallowedTools:['--help']",
            "bashCommandClamp:true",
            "bot:'bot',agentType:'checker'",
        ] {
            let script = format!("export const meta = {{name:'Test'}}\nreturn await agent('Read',{{{option}}})");
            assert!(super::super::script::requests(&script).is_err(), "{option}");
        }
    }
    #[cfg(unix)]
    #[test]
    fn a_symlink_cannot_supply_an_agent_definition() {
        let dir = std::env::temp_dir().join(format!("codync-profile-{}", uuid::Uuid::new_v4()));
        let folder = dir.join(".claude/agents");
        std::fs::create_dir_all(&folder).unwrap();
        let other = dir.join("outside.md");
        std::fs::write(&other, SAMPLE).unwrap();
        std::os::unix::fs::symlink(other, folder.join("checker.md")).unwrap();
        assert!(load(&dir, "checker").is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
