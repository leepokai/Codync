//! What an ACP client sends, in Codex's terms: a prompt's content blocks as `UserInput`, its MCP servers as the
//! `mcp_servers` entries of Codex's config, and Codex's `skills/list` as ACP `available_commands_update`.

use serde_json::{Map, Value, json};
use std::collections::HashSet;

/// Codex's built-in `/compact` command, always announced first.
const COMPACT_NAME: &str = "compact";
const COMPACT_DESCRIPTION: &str = "Summarize the conversation so far to free up context";

/// One enabled skill Codex reported from `skills/list`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: Option<String>,
}

/// Enabled, typable skills from Codex's `skills/list` answer, in the order Codex reports them (higher-precedence
/// scopes first). Duplicate names and `compact` are skipped so Codex's own `/compact` keeps its name and the first
/// enabled skill wins.
pub fn skills_from_list(listed: &Value) -> Vec<Skill> {
    let mut seen = HashSet::new();
    seen.insert(COMPACT_NAME.to_owned());
    listed["data"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| entry["skills"].as_array().into_iter().flatten())
        .filter(|skill| skill["enabled"].as_bool() != Some(false))
        .filter_map(|skill| {
            let name = skill["name"].as_str()?.trim().trim_start_matches('/');
            if name.is_empty() || name.contains(char::is_whitespace) || !seen.insert(name.to_owned()) {
                return None;
            }
            let description = skill_description(skill);
            let path = skill["path"].as_str().map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned);
            Some(Skill { name: name.to_owned(), description, path })
        })
        .collect()
}

fn skill_description(skill: &Value) -> String {
    fn pick(v: &Value) -> Option<&str> {
        v.as_str().map(str::trim).filter(|s| !s.is_empty())
    }
    pick(&skill["interface"]["shortDescription"])
        .or_else(|| pick(&skill["shortDescription"]))
        .or_else(|| pick(&skill["description"]))
        .unwrap_or_default()
        .to_owned()
}

/// ACP `available_commands_update` listing `/compact` followed by Codex's enabled `skills`.
pub fn available_commands(skills: &[Skill]) -> Value {
    let mut listed = Vec::with_capacity(skills.len() + 1);
    listed.push(json!({"name": COMPACT_NAME, "description": COMPACT_DESCRIPTION}));
    for skill in skills {
        listed.push(json!({"name": skill.name, "description": skill.description}));
    }
    json!({"sessionUpdate": "available_commands_update", "availableCommands": listed})
}

/// ACP content blocks as Codex's `UserInput` items.
#[cfg(test)]
pub fn user_input(prompt: &Value) -> Value {
    turn_input(prompt, &[])
}

/// ACP content blocks as Codex's `UserInput` items, adding Codex's `skill` item when the prompt opens with
/// `/<name>` matching one of Codex's enabled `skills`.
pub fn turn_input(prompt: &Value, skills: &[Skill]) -> Value {
    let mut items: Vec<Value> = prompt.as_array().into_iter().flatten().filter_map(item).collect();
    if let Some(skill) = leading_skill(prompt, skills)
        && let Some(path) = &skill.path
    {
        items.push(json!({"type": "skill", "name": skill.name, "path": path}));
    }
    Value::Array(items)
}

fn leading_skill<'a>(prompt: &Value, skills: &'a [Skill]) -> Option<&'a Skill> {
    let first = prompt.as_array()?.first()?;
    if first["type"] != "text" {
        return None;
    }
    let name = slash_name(first["text"].as_str()?)?;
    skills.iter().find(|s| s.name == name)
}

fn slash_name(text: &str) -> Option<&str> {
    let body = text.trim_start().strip_prefix('/')?;
    let name = body.split_once(char::is_whitespace).map_or(body, |(name, _)| name);
    (!name.is_empty()).then_some(name)
}

fn item(b: &Value) -> Option<Value> {
    let text = |text: String| json!({"type": "text", "text": text, "text_elements": []});
    match b["type"].as_str()? {
        "text" => Some(text(b["text"].as_str()?.to_owned())),
        "image" => {
            let (mime, data) = (b["mimeType"].as_str()?, b["data"].as_str()?);
            Some(json!({"type": "image", "url": format!("data:{mime};base64,{data}")}))
        }
        "resource" => {
            let resource = &b["resource"];
            let uri = resource["uri"].as_str().unwrap_or_default();
            Some(text(format!("<context ref=\"{uri}\">\n{}\n</context>", resource["text"].as_str()?)))
        }
        "resource_link" => {
            let uri = b["uri"].as_str()?;
            Some(text(format!("[@{}]({uri})", b["name"].as_str().unwrap_or(uri))))
        }
        _ => None,
    }
}

/// Whether the prompt is Codex's `/compact`, which compacts the thread instead of running a turn.
pub fn is_compact(prompt: &Value) -> bool {
    let blocks = prompt.as_array().map_or(&[][..], Vec::as_slice);
    matches!(blocks, [only] if only["type"] == "text" && only["text"].as_str().is_some_and(|t| t.trim() == "/compact"))
}

/// ACP's `mcpServers` as Codex's config entries, by name.
pub fn mcp_servers(servers: &Value) -> Vec<(String, Value)> {
    servers
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|server| {
            let name = server["name"].as_str()?.to_owned();
            let config = match server["type"].as_str() {
                Some("http" | "sse") => json!({"url": server["url"], "http_headers": pairs(&server["headers"])}),
                _ => json!({"command": server["command"], "args": server["args"], "env": pairs(&server["env"])}),
            };
            Some((name, config))
        })
        .collect()
}

/// ACP's `[{name, value}]` as an object.
fn pairs(list: &Value) -> Value {
    let pairs = list.as_array().into_iter().flatten();
    let map: Map<String, Value> =
        pairs.filter_map(|p| Some((p["name"].as_str()?.to_owned(), p["value"].clone()))).collect();
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_become_codex_input_and_only_a_bare_compact_compacts() {
        let prompt =
            json!([{"type": "text", "text": "hi"}, {"type": "image", "mimeType": "image/png", "data": "AA=="}]);
        let input = user_input(&prompt);
        assert_eq!(input[0], json!({"type": "text", "text": "hi", "text_elements": []}));
        assert_eq!(input[1]["url"], "data:image/png;base64,AA==");
        assert!(is_compact(&json!([{"type": "text", "text": "/compact"}])));
        assert!(!is_compact(&json!([{"type": "text", "text": "/compact now"}])));
    }

    #[test]
    fn servers_keep_their_env_and_headers_as_objects() {
        let servers = mcp_servers(&json!([{"name": "web", "type": "http", "url": "https://x",
            "headers": [{"name": "A", "value": "b"}]}]));
        assert_eq!(servers[0], ("web".to_owned(), json!({"url": "https://x", "http_headers": {"A": "b"}})));
    }

    #[test]
    fn skills_from_list_keeps_enabled_typable_skills_and_never_shadows_compact() {
        let listed = json!({"data": [{"cwd": "/w", "errors": [], "skills": [
            {"name": "review-diff", "description": "Long repo desc", "interface": {"shortDescription": "Review diff"},
             "path": "/w/.agents/skills/review-diff/SKILL.md", "scope": "repo", "enabled": true},
            {"name": "review-diff", "description": "Lower-scope duplicate",
             "path": "/home/.codex/skills/review-diff/SKILL.md", "scope": "user", "enabled": true},
            {"name": "off-skill", "description": "Disabled", "path": "/w/.agents/skills/off-skill/SKILL.md",
             "scope": "repo", "enabled": false},
            {"name": "tools:lint", "description": "Full lint desc", "shortDescription": "Lint files",
             "path": "/home/.codex/plugins/cache/m/tools/1.0.0/skills/lint/SKILL.md", "scope": "user", "enabled": true},
            {"name": "/notes", "description": "  Take notes  ", "path": "/home/.codex/skills/notes/SKILL.md",
             "scope": "user", "enabled": true},
            {"name": "compact", "description": "Must not shadow compact", "path": "/w/.agents/skills/compact/SKILL.md",
             "scope": "repo", "enabled": true},
            {"name": "two words", "description": "Not typable", "path": "/w/.agents/skills/bad/SKILL.md",
             "scope": "repo", "enabled": true},
        ]}]});
        let skills = skills_from_list(&listed);
        assert_eq!(
            skills,
            [
                Skill {
                    name: "review-diff".into(),
                    description: "Review diff".into(),
                    path: Some("/w/.agents/skills/review-diff/SKILL.md".into()),
                },
                Skill {
                    name: "tools:lint".into(),
                    description: "Lint files".into(),
                    path: Some("/home/.codex/plugins/cache/m/tools/1.0.0/skills/lint/SKILL.md".into()),
                },
                Skill {
                    name: "notes".into(),
                    description: "Take notes".into(),
                    path: Some("/home/.codex/skills/notes/SKILL.md".into()),
                },
            ]
        );
        let update = available_commands(&skills);
        assert_eq!(
            update,
            json!({"sessionUpdate": "available_commands_update", "availableCommands": [
                {"name": "compact", "description": COMPACT_DESCRIPTION},
                {"name": "review-diff", "description": "Review diff"},
                {"name": "tools:lint", "description": "Lint files"},
                {"name": "notes", "description": "Take notes"},
            ]})
        );
    }

    #[test]
    fn turn_input_attaches_skill_only_for_a_leading_known_skill_command() {
        let skills = [
            Skill {
                name: "review-diff".into(),
                description: "Review diff".into(),
                path: Some("/w/.agents/skills/review-diff/SKILL.md".into()),
            },
            Skill {
                name: "tools:lint".into(),
                description: "Lint".into(),
                path: Some("/home/.codex/plugins/cache/m/tools/1.0.0/skills/lint/SKILL.md".into()),
            },
        ];

        // Leading skill with arguments and an attached image.
        let with_args = json!([
            {"type": "text", "text": "/review-diff check src"},
            {"type": "image", "mimeType": "image/png", "data": "AA=="},
        ]);
        let input = turn_input(&with_args, &skills);
        assert_eq!(input.as_array().unwrap().len(), 3);
        assert_eq!(
            input[2],
            json!({"type": "skill", "name": "review-diff", "path": "/w/.agents/skills/review-diff/SKILL.md"})
        );

        // Bare plugin skill and newline-delimited skill.
        for text in ["/tools:lint", "/tools:lint\ncheck src"] {
            let input = turn_input(&json!([{"type": "text", "text": text}]), &skills);
            assert_eq!(
                input[1],
                json!({"type": "skill", "name": "tools:lint", "path": "/home/.codex/plugins/cache/m/tools/1.0.0/skills/lint/SKILL.md"}),
                "{text}"
            );
        }

        // Mid-text, unknown command, /compact, and path-like words never attach a skill item.
        for text in ["please use /review-diff", "/unknown arg", "/compact keep notes", "/review-diff/extra"] {
            let input = turn_input(&json!([{"type": "text", "text": text}]), &skills);
            assert_eq!(input.as_array().unwrap().len(), 1, "{text}");
        }
    }
}
