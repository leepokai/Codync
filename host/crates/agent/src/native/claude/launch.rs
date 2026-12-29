//! The command line one session's Claude Code starts with, from what an ACP client asks of the session
//! (`session/new`, `session/load`, `session/resume` or `session/fork`): its folder, MCP servers, more folders, and Codync's `_meta`
//! (`systemPrompt.append`, `claudeCode.options.settings` and `extraArgs`; see `acp::claude::session_meta`).

use super::launch_files::FileArg;
use serde_json::{Map, Value, json};

/// Batch launchers parse arguments again and cap the entire command at 8191 characters.
/// Keep the prompt and local validation alone for those launchers.
pub fn add_schema(args: &mut Vec<String>, bin: &std::path::Path, params: &Value) {
    let schema = &params["_meta"]["claudeCode"]["options"]["outputSchema"];
    let batch = bin.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
    if schema.is_object() && !batch {
        args.extend(["--json-schema".to_owned(), schema.to_string()]);
    }
}

/// Whether the session starts new, continues one Claude Code saved, or begins as a copy of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start<'a> {
    New,
    Resume,
    /// A new session holding this one's conversation; that one stays as it is, even in the middle of a turn.
    Fork(&'a str),
}

/// The arguments for `claude` running session `id`: short ones without a line break, which any launcher passes on. Its
/// texts are [`files`].
pub fn args(id: &str, start: Start<'_>, params: &Value, bypass_allowed: bool) -> Vec<String> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--replay-user-messages",
        "--permission-prompt-tool",
        "stdio",
    ]
    .map(str::to_owned)
    .into();
    match start {
        Start::New => args.extend(["--session-id".to_owned(), id.to_owned()]),
        Start::Resume => args.extend(["--resume".to_owned(), id.to_owned()]),
        Start::Fork(source) => {
            args.extend(["--resume", source, "--fork-session", "--session-id", id].map(str::to_owned));
        }
    }
    // Lets a client switch to `bypassPermissions` later; it doesn't start in it. Claude Code refuses it to root outside a sandbox.
    if bypass_allowed {
        args.push("--allow-dangerously-skip-permissions".to_owned());
    }
    let meta = &params["_meta"];
    if meta["systemPrompt"]["excludeDynamicSections"] == true {
        args.push("--exclude-dynamic-system-prompt-sections".to_owned());
    }
    let options = &meta["claudeCode"]["options"];
    if let Some(tools) = options["tools"].as_array() {
        let names: Vec<&str> = tools.iter().filter_map(Value::as_str).collect();
        args.extend(["--tools".to_owned(), names.join(",")]);
    }
    if let Some(sources) = options["settingSources"].as_array() {
        let names: Vec<&str> = sources.iter().filter_map(Value::as_str).collect();
        args.extend(["--setting-sources".to_owned(), names.join(",")]);
    }
    if options["persistSession"] == false {
        args.push("--no-session-persistence".to_owned());
    }
    if let Some(model) = options["model"].as_str() {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    for (flag, value) in options["extraArgs"].as_object().into_iter().flatten() {
        args.push(format!("--{flag}"));
        match value {
            Value::String(v) => args.push(v.clone()),
            Value::Null | Value::Bool(true) => {}
            other => args.push(other.to_string()),
        }
    }
    args
}

/// The texts session `params` starts with, each for a file of its own: they run to any length and lines, and the MCP
/// servers may carry keys.
pub fn files(params: &Value, bypass_allowed: bool) -> Vec<FileArg> {
    let meta = &params["_meta"];
    let options = &meta["claudeCode"]["options"];
    let mut files = Vec::new();
    // A string replaces Claude Code's own prompt (a one-off job's); `append` adds to it (a bot's instructions).
    if let Some(system) = meta["systemPrompt"].as_str() {
        files.push(FileArg { flag: "--system-prompt-file", name: "system-prompt.md", text: system.to_owned() });
    }
    if let Some(append) = meta["systemPrompt"]["append"].as_str().filter(|s| !s.is_empty()) {
        files.push(FileArg { flag: "--append-system-prompt-file", name: "instructions.md", text: append.to_owned() });
    }
    if let Some(settings) = settings(options, &params["additionalDirectories"], bypass_allowed) {
        files.push(FileArg { flag: "--settings", name: "settings.json", text: settings.to_string() });
    }
    if let Some(servers) = mcp_config(&params["mcpServers"]) {
        files.push(FileArg { flag: "--mcp-config", name: "mcp.json", text: servers.to_string() });
    }
    files
}

/// The variables `claudeCode.options.env` adds to Claude Code's environment (a one-off job's: the env of the login's
/// `settings.json`, where a gateway's address and token may be, #772), kept off the command line; string values only.
pub fn env(params: &Value) -> Vec<(String, String)> {
    let env = params["_meta"]["claudeCode"]["options"]["env"].as_object();
    env.into_iter().flatten().filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_owned()))).collect()
}

/// The `--settings` value: Codync's own, plus the session's more `folders`, and `disableBypassPermissionsMode` when
/// Bypass isn't allowed (a `bypassPermissions` default in the user's settings would make Claude Code exit; this starts
/// it in `default`).
///
/// The folders go in `permissions.additionalDirectories`, which gives Claude Code their files alone: it reads and edits
/// them like its own folder's, and takes no skills, commands, agents or settings from them
/// (<https://code.claude.com/docs/en/permissions#additional-directories-grant-file-access-not-configuration>). What a
/// session uses of a folder's agent config is the app's to bring in ([`crate::project_config`]).
fn settings(options: &Value, folders: &Value, bypass_allowed: bool) -> Option<Value> {
    let own = &options["settings"];
    let mut settings = own.as_object().cloned().unwrap_or_default();
    let mut permissions = own["permissions"].as_object().cloned().unwrap_or_default();
    let listed = own["permissions"]["additionalDirectories"].as_array().into_iter().flatten();
    let given = folders.as_array().into_iter().flatten().filter(|folder| folder.is_string());
    let all: Vec<&Value> = listed.chain(given).collect();
    if !all.is_empty() {
        permissions.insert("additionalDirectories".to_owned(), json!(all));
    }
    if !bypass_allowed {
        permissions.insert("disableBypassPermissionsMode".to_owned(), json!("disable"));
    }
    if !permissions.is_empty() {
        settings.insert("permissions".to_owned(), permissions.into());
    }
    (!settings.is_empty()).then_some(Value::Object(settings))
}

/// ACP's `mcpServers` as Claude Code's `--mcp-config` (`{"mcpServers": {name: …}}`); `None` when there are none.
fn mcp_config(servers: &Value) -> Option<Value> {
    let mut out = Map::new();
    for server in servers.as_array().into_iter().flatten() {
        let Some(name) = server["name"].as_str() else { continue };
        let config = match server["type"].as_str() {
            Some(kind @ ("http" | "sse")) => {
                json!({"type": kind, "url": server["url"], "headers": pairs(&server["headers"])})
            }
            _ => json!({"command": server["command"], "args": server["args"], "env": pairs(&server["env"])}),
        };
        out.insert(name.to_owned(), config);
    }
    (!out.is_empty()).then(|| json!({"mcpServers": out}))
}

/// ACP's `[{name, value}]` as an object.
fn pairs(list: &Value) -> Value {
    let pairs = list.as_array().into_iter().flatten();
    Value::Object(pairs.filter_map(|p| Some((p["name"].as_str()?.to_owned(), p["value"].clone()))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text the file of `flag` holds.
    fn text<'a>(files: &'a [FileArg], flag: &str) -> Option<&'a str> {
        files.iter().find(|file| file.flag == flag).map(|file| file.text.as_str())
    }

    #[test]
    fn a_fork_resumes_its_source_under_an_id_of_its_own() {
        let args = args("s2", Start::Fork("s1"), &json!({"cwd": "/w"}), false);
        let flags = ["--resume", "s1", "--fork-session", "--session-id", "s2"];
        assert!(args.windows(flags.len()).any(|w| w == flags));
    }

    #[test]
    fn only_the_requested_session_has_a_schema() {
        let schema = json!({"type":"object","properties":{"ok":{"type":"boolean"}}});
        let params = json!({"_meta":{"claudeCode":{"options":{"outputSchema":schema}}}});
        let mut constrained = args("first", Start::New, &params, false);
        for bin in ["claude.CMD", "claude.bat"] {
            super::add_schema(&mut constrained, bin.as_ref(), &params);
            assert!(!constrained.iter().any(|s| s == "--json-schema"));
        }
        super::add_schema(&mut constrained, "claude.exe".as_ref(), &params);
        let encoded = schema.to_string();
        assert!(constrained.windows(2).any(|pair| pair[0] == "--json-schema" && pair[1] == encoded));
        let mut next = args("next", Start::New, &json!({}), false);
        super::add_schema(&mut next, "claude".as_ref(), &json!({}));
        assert!(!next.iter().any(|s| s == "--json-schema"));
    }

    #[test]
    fn a_session_carries_codyncs_prompt_settings_servers_and_flags() {
        let params = json!({
            "cwd": "/w",
            "mcpServers": [
                {"name": "chat", "command": "/bin/codync", "args": ["mcp"], "env": [{"name": "K", "value": "v"}]},
                {"type": "http", "name": "web", "url": "https://x", "headers": [{"name": "A", "value": "b"}]},
            ],
            "additionalDirectories": ["/more"],
            "_meta": crate::acp::claude::session_meta("Be brief.",
                &json!({"settings": {"permissions": {"allow": ["mcp__chat"]}},
                        "extraArgs": {"thinking-display": "summarized"}})),
        });
        let args = args("s1", Start::New, &params, true);
        let files = files(&params, true);
        let after = |flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].as_str());
        assert_eq!(after("--session-id"), Some("s1"));
        assert_eq!(text(&files, "--append-system-prompt-file"), Some("Be brief."));
        assert!(args.iter().any(|a| a == "--exclude-dynamic-system-prompt-sections"));
        assert_eq!(after("--thinking-display"), Some("summarized"));
        let servers: Value = serde_json::from_str(text(&files, "--mcp-config").expect("servers")).expect("JSON");
        assert_eq!(
            servers["mcpServers"]["chat"],
            json!({"command": "/bin/codync", "args": ["mcp"], "env": {"K": "v"}})
        );
        assert_eq!(servers["mcpServers"]["web"], json!({"type": "http", "url": "https://x", "headers": {"A": "b"}}));
        let settings: Value = serde_json::from_str(text(&files, "--settings").expect("settings")).expect("JSON");
        assert_eq!(settings, json!({"permissions": {"allow": ["mcp__chat"], "additionalDirectories": ["/more"]}}));
        assert_eq!(after("--add-dir"), None, "what the folder keeps for agents is the app's to bring in");
    }

    #[test]
    fn more_folders_go_in_the_permissions_beside_the_apps_own() {
        let folders = json!(["/code/app", "C:\\code"]);
        let given =
            |options: &Value, bypass| settings(options, &folders, bypass).expect("settings")["permissions"].clone();
        assert_eq!(given(&json!({}), true), json!({"additionalDirectories": folders}));
        assert_eq!(
            given(&json!({}), false),
            json!({"additionalDirectories": folders, "disableBypassPermissionsMode": "disable"})
        );
        let own = json!({"settings": {"permissions": {"additionalDirectories": ["/own"]}}});
        assert_eq!(given(&own, true), json!({"additionalDirectories": ["/own", "/code/app", "C:\\code"]}));
    }

    #[test]
    fn a_session_kept_to_the_apps_servers_leaves_out_claude_codes_own() {
        let mut options = json!({"extraArgs": {"thinking-display": "summarized"}});
        crate::own_servers::claude_options_off(&mut options);
        let params = json!({"cwd": "/w", "mcpServers": [{"name": "chat", "command": "/bin/codync"}],
            "_meta": crate::acp::claude::session_meta("", &options)});
        let args = args("s1", Start::New, &params, true);
        assert!(text(&files(&params, true), "--mcp-config").is_some());
        for flag in ["--strict-mcp-config", "--thinking-display"] {
            assert!(args.iter().any(|a| a == flag), "{flag}: {args:?}");
        }
    }

    #[test]
    fn a_resumed_session_names_its_id_and_root_gets_no_bypass() {
        let args = args("s1", Start::Resume, &json!({"cwd": "/w"}), false);
        assert!(args.windows(2).any(|w| w == ["--resume", "s1"]));
        assert!(!args.iter().any(|a| a.contains("skip-permissions")));
        assert_eq!(text(&files(&json!({"cwd": "/w"}), false), "--mcp-config"), None);
    }

    #[test]
    fn without_bypass_the_settings_disable_it_and_keep_codyncs_own() {
        let meta =
            crate::acp::claude::session_meta("", &json!({"settings": {"permissions": {"allow": ["mcp__chat"]}}}));
        let settings =
            |params: &Value, bypass| serde_json::from_str::<Value>(text(&files(params, bypass), "--settings")?).ok();
        let root = settings(&json!({"cwd": "/w", "_meta": meta}), false).expect("settings");
        assert_eq!(root["permissions"], json!({"allow": ["mcp__chat"], "disableBypassPermissionsMode": "disable"}));
        let plain = settings(&json!({"cwd": "/w"}), false).expect("settings");
        assert_eq!(plain["permissions"]["disableBypassPermissionsMode"], "disable");
        let odd = json!({"claudeCode": {"options": {"settings": {"permissions": "x", "autoMemoryEnabled": false}}}});
        let odd = settings(&json!({"cwd": "/w", "_meta": odd}), false).expect("settings");
        assert_eq!(
            odd,
            json!({"permissions": {"disableBypassPermissionsMode": "disable"}, "autoMemoryEnabled": false})
        );
        assert_eq!(settings(&json!({"cwd": "/w"}), true), None);
    }

    #[test]
    fn a_one_off_job_replaces_the_prompt_and_runs_without_tools_or_history() {
        let meta = json!({"systemPrompt": "Summarize.", "claudeCode": {"options":
            {"tools": [], "persistSession": false, "settingSources": [], "model": "haiku"}}});
        let params = json!({"cwd": "/w", "_meta": meta});
        assert_eq!(text(&files(&params, true), "--system-prompt-file"), Some("Summarize."));
        let args = args("s1", Start::New, &params, true);
        let after = |flag: &str| args.iter().position(|a| a == flag).map(|i| args[i + 1].as_str());
        assert_eq!(
            (after("--tools"), after("--setting-sources"), after("--model")),
            (Some(""), Some(""), Some("haiku"))
        );
        assert!(args.iter().any(|a| a == "--no-session-persistence"));
    }

    #[test]
    fn a_jobs_env_goes_to_the_environment_not_the_command_line() {
        let meta = json!({"claudeCode": {"options": {"env": {"ANTHROPIC_BASE_URL": "http://gw", "N": 1}}}});
        let params = json!({"cwd": "/w", "_meta": meta});
        assert_eq!(env(&params), [("ANTHROPIC_BASE_URL".to_owned(), "http://gw".to_owned())]);
        assert!(!args("s1", Start::New, &params, false).iter().any(|a| a.contains("http://gw")));
        assert_eq!(env(&json!({"cwd": "/w"})), []);
    }
}
