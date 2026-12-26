//! Claude's own `_meta`: what a session passes to Claude Code through Codync's adapter ([`crate::native`]), and the
//! extension that reports the work Claude runs in the background.

use serde_json::{Map, Value, json};

/// The `_meta` of a new or loaded session: `append` added to Claude Code's own system prompt, with the per-session
/// parts of that prompt (working directory, git status) moved to the first message so every session shares one
/// cached system prompt, and `options` for the SDK's query (`settings`, `extraArgs`).
pub fn session_meta(append: &str, options: &Value) -> Value {
    json!({"systemPrompt": {"append": append, "excludeDynamicSections": true}, "claudeCode": {"options": options}})
}

/// The `_meta` of a throwaway job's session (dreaming, naming): `system` as its whole system prompt, no tools, no
/// saved session and none of the user's settings but `env` (a login's `settings.json` env, which the adapter merges
/// over its own environment: a gateway's address and token may be there), on `model` (`None`: Claude Code's default
/// or the one picked after `session/new`). It drops what other sessions send it: a `-p` session takes them in too.
pub fn job_meta(system: &str, env: Map<String, Value>, model: Option<String>) -> Value {
    let mut options = json!({"tools": [], "persistSession": false, "settingSources": [],
        "settings": {"crossSessionInbound": "refuse"}});
    if let Some(model) = model {
        options["model"] = json!(model);
    }
    if !env.is_empty() {
        options["env"] = Value::Object(env);
    }
    json!({"systemPrompt": system, "claudeCode": {"options": options}})
}

/// The `_meta` of a side question's session: [`job_meta`] with Claude Code's own tools (the session's permission mode
/// says which ask), its own sandbox off, since the app's OS sandbox holds the whole process
/// ([`crate::footprint::claude_sandbox_off`]), and its messaging with other sessions closed ([`refuse_peer_sessions`]).
pub fn side_meta(system: &str, env: Map<String, Value>, model: Option<String>) -> Value {
    let mut meta = job_meta(system, env, model);
    let options = &mut meta["claudeCode"]["options"];
    if let Some(options) = options.as_object_mut() {
        options.remove("tools");
    }
    let mut settings = json!({});
    crate::footprint::claude_sandbox_off(&mut settings);
    refuse_peer_sessions(&mut settings);
    options["settings"] = settings;
    meta
}

/// Closes Claude Code's own messaging between separate sessions of one computer, in a session's `settings`: this one
/// drops what other sessions send it and can't list them. `SendMessage` stays, since denying it also stops messaging
/// the session's own subagents: it can still write to a session whose name it already knows (one the user named with
/// `/rename` or `--name`), which drops it too when that session refuses.
/// <https://code.claude.com/docs/en/cross-session-messaging#turn-off-cross-session-messaging>
pub fn refuse_peer_sessions(settings: &mut Value) {
    settings["crossSessionInbound"] = "refuse".into();
    let deny = &mut settings["permissions"]["deny"];
    if !deny.is_array() {
        *deny = json!([]);
    }
    if let Some(deny) = deny.as_array_mut() {
        deny.push("ListAgents".into());
    }
}

/// Claude Code ignores an `autoCompactWindow` under this many tokens.
const MIN_COMPACT_WINDOW: u64 = 100_000;

/// Claude Code compacts this far under its `autoCompactWindow`, keeping the room for its reply (by its code; 200k
/// compacted at 169k, 300k at 269k in #1626).
const COMPACT_ROOM: u64 = 33_000;

/// How far under a size of `tokens` Claude Code compacts; none for one [`set_compact_window`] doesn't give it.
pub fn compact_room(tokens: u64) -> Option<u64> {
    (tokens >= MIN_COMPACT_WINDOW).then_some(COMPACT_ROOM)
}

/// Whether a turn's `error` is Claude Code giving up because its context filled up again right after each compaction.
pub fn compaction_thrashed(error: &str) -> bool {
    error.contains("Autocompact is thrashing")
}

/// Has Claude Code compact on its own once the context reaches about `tokens`, in a session's `settings`. A top-level
/// value there replaces the user's own (`modelSettings` too: a settings source that sets it drops the per-model ones
/// of the sources before it); one larger than the model's window is held to it. Under Claude Code's minimum it is
/// left out, and Claude Code keeps the user's.
pub fn set_compact_window(settings: &mut Value, tokens: u64) {
    if compact_room(tokens).is_some() {
        settings["autoCompactWindow"] = tokens.into();
    }
}

/// The size Claude Code compacts `model` at on its own, by the user's `settings` (a login's `settings.json`): the
/// model's `modelSettings.<model>.autoCompactWindow`, which replaces the top-level `autoCompactWindow` in its file, else that one. None
/// for `"auto"` (the window tuned for the model), unset, or under Claude Code's minimum. `model` is a model list's
/// entry, `names` its name then its description ("Opus 5.5", or for `default` the model it stands for): Claude Code
/// keys `modelSettings` by the canonical id, `claude-opus-5-5`.
// ponytail: the login's settings.json only; a project's or managed settings that set it too aren't read.
pub fn own_compact_window(settings: &Value, names: &[&str]) -> Option<u64> {
    let models = settings["modelSettings"].as_object();
    let own = names.iter().find_map(|n| models?.get(&canonical_id(n))?.get("autoCompactWindow"));
    own.unwrap_or(&settings["autoCompactWindow"]).as_u64().filter(|n| *n >= MIN_COMPACT_WINDOW)
}

/// "Opus 5.5" → `claude-opus-5-5`; an id stays as it is.
fn canonical_id(name: &str) -> String {
    if name.starts_with("claude-") {
        return name.to_owned();
    }
    let words: Vec<String> = name.split_whitespace().map(|w| w.to_lowercase().replace('.', "-")).collect();
    format!("claude-{}", words.join("-"))
}

/// What `initialize`'s `clientCapabilities._meta` adds to hear about the work Claude runs apart from its turn: a
/// command, workflow or subagent it started in the background, a monitor, a turn it began by itself
/// ([`Event::Task`](crate::events::Event::Task)). The adapter gives its `asyncTasks` extension only to a client in
/// its AIR form, which also leaves out of later messages what an earlier one said about a tool call; the reader puts
/// that back, so every event reads as for any other client.
pub fn background_tasks_meta() -> Value {
    json!({"jetbrains": {"air": {"version": 1, "capabilities": ["asyncTasks"]}}})
}

/// What `initialize`'s `clientCapabilities._meta` adds to hear of the same work with each turn Claude begins by itself
/// ([`TaskKind::Turn`](crate::events::TaskKind::Turn)) apart from the prompt's: a prompt ends with its own turn, and
/// what a subagent left running says is none (Codync's own adapter).
pub fn own_turns_meta() -> Value {
    json!({"codync": {"ownTurns": true}})
}

/// Whether an `initialize` answer says the agent reports its background work, or a client's `clientCapabilities` ask
/// it to ([`background_tasks_meta`], the same in both).
pub(crate) fn reports_tasks(says: &Value) -> bool {
    says["_meta"]["jetbrains"]["air"]["capabilities"].as_array().is_some_and(|c| c.iter().any(|c| c == "asyncTasks"))
}

/// Whether a client's `clientCapabilities` ask for [`own_turns_meta`].
pub(crate) fn asks_own_turns(capabilities: &Value) -> bool {
    capabilities["_meta"]["codync"]["ownTurns"] == true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_side_session_keeps_claudes_tools_with_its_own_sandbox_off_and_nothing_kept() {
        let meta = side_meta("Answer.", Map::new(), Some("haiku".into()));
        let options = &meta["claudeCode"]["options"];
        assert!(options.get("tools").is_none(), "its own tools: {options}");
        assert_eq!(
            options["settings"],
            json!({"sandbox": {"enabled": false}, "crossSessionInbound": "refuse", "permissions": {"deny": ["ListAgents"]}})
        );
        assert_eq!((options["persistSession"].clone(), options["model"].clone()), (json!(false), json!("haiku")));
        assert_eq!(options["settingSources"], json!([]));
        let job = &job_meta("Answer.", Map::new(), None)["claudeCode"]["options"];
        assert_eq!(job["tools"], json!([]), "jobs have none");
        assert_eq!(job["settings"], json!({"crossSessionInbound": "refuse"}), "nor take in other sessions' messages");
    }

    #[test]
    fn instructions_and_options_go_where_the_adapter_reads_them() {
        let meta = session_meta("Be brief.", &json!({"settings": {}}));
        assert_eq!(meta["systemPrompt"], json!({"append": "Be brief.", "excludeDynamicSections": true}));
        assert_eq!(meta["claudeCode"]["options"], json!({"settings": {}}));
    }

    #[test]
    fn a_thread_drops_what_other_sessions_send_and_cannot_list_them_but_keeps_what_was_denied() {
        let mut settings = json!({"permissions": {"deny": ["Edit"]}});
        refuse_peer_sessions(&mut settings);
        assert_eq!(settings["crossSessionInbound"], "refuse");
        assert_eq!(settings["permissions"]["deny"], json!(["Edit", "ListAgents"]));
        let mut bare = json!({});
        refuse_peer_sessions(&mut bare);
        assert_eq!(bare["permissions"]["deny"], json!(["ListAgents"]));
    }

    #[test]
    fn a_job_gets_no_tools_user_settings_or_saved_session_but_the_env_it_is_given() {
        let env = json!({"ANTHROPIC_BASE_URL": "http://gw"});
        let meta = job_meta("sys", env.as_object().cloned().expect("an object"), Some("gw-model".into()));
        assert_eq!(meta["systemPrompt"], "sys");
        assert_eq!(
            meta["claudeCode"]["options"],
            json!({"tools": [], "persistSession": false, "settingSources": [], "model": "gw-model", "env": env,
                "settings": {"crossSessionInbound": "refuse"}})
        );
        let plain = job_meta("sys", Map::new(), None);
        assert_eq!(
            plain["claudeCode"]["options"],
            json!({"tools": [], "persistSession": false, "settingSources": [], "settings": {"crossSessionInbound": "refuse"}})
        );
    }

    #[test]
    fn a_compact_window_under_claude_codes_minimum_is_left_out() {
        let mut settings = json!({});
        set_compact_window(&mut settings, 90_000);
        assert!(settings.get("autoCompactWindow").is_none());
        set_compact_window(&mut settings, 300_000);
        assert_eq!(settings["autoCompactWindow"], 300_000);
    }

    #[test]
    fn claude_codes_own_size_is_the_models_entry_else_the_top_level_one() {
        let settings = json!({"autoCompactWindow": 200_000, "modelSettings": {
            "claude-opus-5-5": {"autoCompactWindow": 400_000},
            "claude-fable-5-2": {"autoCompactWindow": "auto"},
            "claude-haiku-5-5": {"effortLevel": "low"},
        }});
        let own = |names: &[&str]| own_compact_window(&settings, names);
        assert_eq!(own(&["Opus 5.5"]), Some(400_000));
        assert_eq!(own(&["Default (recommended)", "Opus 5.5"]), Some(400_000), "default: the model it stands for");
        assert_eq!(own(&["Fable 5.2"]), None, "auto replaces the top-level size");
        assert_eq!(own(&["Haiku 5.5"]), Some(200_000), "an entry without a size keeps the top-level one");
        assert_eq!(own(&["Sonnet 5.5"]), Some(200_000));
        assert_eq!(own(&["claude-opus-5-5"]), Some(400_000), "a model picked by its id");
        assert_eq!(own_compact_window(&json!({"autoCompactWindow": 50_000}), &["Opus 5.5"]), None);
    }
}
