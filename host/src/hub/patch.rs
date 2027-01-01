//! An edit to a bot's settings: the fields a client sends, laid over what is saved.

use crate::store::BotConfig;
use anyhow::{Result, bail};
use serde_json::Value;

/// `stored` with `patch` laid over it: a field the patch leaves out keeps its saved value, a `null`
/// clears it. The id, creation, lead, project settings and sandbox fields never change here.
pub(crate) fn patched(stored: &BotConfig, patch: &Value) -> Result<BotConfig> {
    let mut merged = serde_json::to_value(stored)?;
    for (k, v) in patch.as_object().into_iter().flatten() {
        if k == "limits"
            && let Some(sent) = v.as_object()
        {
            // The limits an app sends join the saved ones: one it leaves out keeps what the user set.
            for (limit, value) in sent {
                merged[k][limit] = value.clone();
            }
        } else if agents_own(patch, k) {
            // A switch the bot doesn't show (`null`) or the user's agent config sets keeps the bot's own.
        } else if !matches!(
            k.as_str(),
            "id" | "createdAt" | "createdBy" | "lead" | "projectSettings" | "sandbox" | "ownedBy"
        ) {
            merged[k] = v.clone();
        }
    }
    let mut cfg: BotConfig = serde_json::from_value(merged)?;
    // A list that names each step's agent alone (a bot's own tools) sends no login profile, which isn't the user
    // clearing it: the step keeps its saved one (the apps send `loginProfile`, `null` for none).
    if let Some(sent) = patch.get("fallbacks").and_then(Value::as_array) {
        let agents: Vec<&str> = sent.iter().map(|step| step["backend"].as_str().unwrap_or_default()).collect();
        let saved = crate::agent::fallback::saved_steps(&stored.fallbacks, &agents);
        for ((step, sent), saved) in cfg.fallbacks.iter_mut().zip(sent).zip(saved) {
            if sent.get("loginProfile").is_none() {
                step.login_profile = saved.and_then(|f| f.login_profile.clone());
            }
        }
    }
    if cfg.name.trim().is_empty() {
        cfg.name.clone_from(&stored.name);
    }
    // A name the user picked ends automatic naming; the namer passes `autoName` itself.
    if cfg.name != stored.name && patch.get("autoName").is_none() {
        cfg.auto_name = false;
    }
    // Options belong to one model; an app that doesn't know them can't clear them itself.
    if (cfg.model != stored.model || cfg.backend != stored.backend) && patch.get("modelOptions").is_none() {
        cfg.model_options.clear();
    }
    // An older app sends the bool it knows: on keeps Always, off is Off.
    if patch.get("worktreeMode").is_none()
        && let Some(on) = patch.get("threadWorktrees").and_then(Value::as_bool)
    {
        cfg.worktree_mode = stored.worktree_mode.with_switch(on);
    }
    if cfg.kind != stored.kind {
        bail!("a bot can't become a group, or a group a bot");
    }
    Ok(cfg)
}

/// Whether field `k` of `patch` is a switch the bot's wire shows only as a view: `null` where the bot has none to
/// show, or the user's own agent config's value (its `…From` is `agent`), which a client sending the bot back as it
/// got it mustn't write into the bot's switch. *Compact while idle*'s time and size are its `null`s where the switch
/// isn't shown; with it, or alone, `null` is the user's choice of the recommended one.
fn agents_own(patch: &Value, k: &str) -> bool {
    let from = match k {
        "idleCompaction" => "idleCompactionFrom",
        "cacheWarming" => "cacheWarmingFrom",
        "idleCompactionAfter" | "idleCompactionSize" => {
            return patch.get("idleCompaction").is_some_and(Value::is_null);
        }
        _ => return false,
    };
    patch[k].is_null() || patch[from] == "agent"
}

#[cfg(test)]
mod tests {
    use super::patched;
    use crate::store::BotConfig;
    use serde_json::json;

    #[test]
    fn a_patch_keeps_the_saved_section_unless_it_names_one() {
        let stored: BotConfig = serde_json::from_value(
            json!({"id": "a", "name": "a", "backend": "claude", "cwd": "/nowhere", "section": "Play"}),
        )
        .expect("a bot config");
        let section = |patch| patched(&stored, &patch).expect("a valid patch").section;
        assert_eq!(section(json!({"id": "a", "name": "b"})).as_deref(), Some("Play"), "left out: kept");
        assert_eq!(section(json!({"id": "a", "section": null})), None, "null: out of its section");
        assert_eq!(section(json!({"id": "a", "section": "Work"})).as_deref(), Some("Work"));
    }

    #[test]
    fn dreamings_settings_stay_when_the_bot_changes_agent() {
        let stored: BotConfig = serde_json::from_value(json!({"id": "a", "name": "a", "backend": "claude",
            "dreamAgent": {"backend": "codex", "loginProfile": null, "model": "gpt-6-luna"},
            "dreamModelRule": "perAgent", "dreamModels": {"claude": "sonnet", "codex": "gpt-6-luna"}}))
        .expect("a bot config");
        let moved = patched(&stored, &json!({"backend": "gemini", "loginProfile": "work"})).expect("a valid patch");
        assert_eq!(moved.dream_agent, stored.dream_agent);
        assert_eq!(moved.dream_model_rule, crate::store::DreamModelRule::PerAgent);
        assert_eq!(moved.dream_models, stored.dream_models);
        let follows = patched(&stored, &json!({"dreamAgent": null})).expect("a valid patch");
        assert!(follows.dream_agent.is_none(), "null: the bot's own agent again");
        let one = patched(&stored, &json!({"dreamModels": {"codex": "gpt-6-sol"}})).expect("a valid patch");
        assert_eq!(one.dream_models.len(), 1, "the map sent is the whole map");
        let default: BotConfig = serde_json::from_value(
            json!({"id": "a", "name": "a", "backend": "claude", "dreamModelRule": null, "dreamModel": "sonnet"}),
        )
        .expect("a bot with an unknown key and a null rule");
        assert_eq!(default.dream_model_rule, crate::store::DreamModelRule::Cheapest);
        assert!(default.dream_agent.is_none() && default.dream_models.is_empty());
    }

    #[test]
    fn a_bot_sent_back_as_it_came_keeps_its_idle_and_warming_switches() {
        let stored: BotConfig = serde_json::from_value(json!({"id": "a", "name": "a", "backend": "claude",
            "idleCompaction": false, "cacheWarming": true}))
        .expect("a bot config");
        let switches = |patch| {
            let cfg = patched(&stored, &patch).expect("a valid patch");
            (cfg.idle_compaction, cfg.cache_warming)
        };
        assert_eq!(switches(json!({"idleCompaction": null, "cacheWarming": null})), (false, true), "none shown");
        let agents = json!({"idleCompaction": true, "idleCompactionFrom": "agent", "cacheWarming": false,
            "cacheWarmingFrom": "agent"});
        assert_eq!(switches(agents), (false, true), "the agent config's, not the bot's");
        let set = json!({"idleCompaction": true, "idleCompactionFrom": null, "cacheWarming": false});
        assert_eq!(switches(set), (true, false));
    }

    #[test]
    fn a_time_and_size_of_the_users_own_go_only_when_they_ask_for_the_recommended_ones() {
        let stored: BotConfig = serde_json::from_value(json!({"id": "a", "name": "a", "backend": "claude",
            "idleCompactionAfter": 120, "idleCompactionSize": 150_000}))
        .expect("a bot config");
        let own = |patch| {
            let cfg = patched(&stored, &patch).expect("a valid patch");
            (cfg.idle_compaction_after, cfg.idle_compaction_size)
        };
        let kept = (Some(120), Some(150_000));
        assert_eq!(own(json!({"name": "b"})), kept, "left out, as an app from before them does");
        let hidden = json!({"idleCompaction": null, "idleCompactionAfter": null, "idleCompactionSize": null});
        assert_eq!(own(hidden), kept, "sent back as it came from a bot that shows none");
        assert_eq!(own(json!({"idleCompactionAfter": null})), (None, Some(150_000)), "the recommended time");
        let both = json!({"idleCompaction": true, "idleCompactionAfter": null, "idleCompactionSize": null});
        assert_eq!(own(both), (None, None));
        assert_eq!(own(json!({"idleCompactionAfter": 30, "idleCompactionSize": 60_000})), (Some(30), Some(60_000)));
    }

    #[test]
    fn a_patch_keeps_the_saved_limits_it_leaves_out() {
        let stored: BotConfig = serde_json::from_value(json!({"id": "a", "name": "a", "backend": "claude",
            "limits": {"waitingRequests": {"on": true, "at": 32}}}))
        .expect("a bot config");
        let cfg =
            patched(&stored, &json!({"limits": {"waitingTasks": {"on": true, "at": 20}}})).expect("a valid patch");
        let limits = serde_json::to_value(&cfg.limits).expect("limits serialize");
        assert_eq!(limits["waitingRequests"], json!({"on": true, "at": 32}), "left out: kept");
        assert_eq!(limits["waitingTasks"], json!({"on": true, "at": 20}));
    }

    #[test]
    fn a_patch_never_changes_the_project_settings_answer() {
        let stored: BotConfig = serde_json::from_value(json!({"id": "a", "name": "a", "backend": "claude",
            "projects": ["/code/app"], "projectSettings": {"project": "/code/app", "on": true}}))
        .expect("a bot config");
        let answer = |patch| patched(&stored, &patch).expect("a valid patch").project_settings;
        let kept = stored.project_settings.clone();
        assert_eq!(
            answer(json!({"projectSettings": {"project": "/code/app", "on": false}})),
            kept,
            "an older app's echo"
        );
        assert_eq!(answer(json!({"projectSettings": null})), kept);
        assert_eq!(
            answer(json!({"projectSettings": {"project": "/code/app", "state": "on", "files": []}})),
            kept,
            "the wire shape"
        );
    }

    #[test]
    fn a_fallback_sent_without_a_login_profile_keeps_its_saved_one() {
        let stored: BotConfig =
            serde_json::from_value(json!({"id": "a", "name": "a", "backend": "codex", "fallbacks": [
                {"backend": "claude", "loginProfile": "a1"}, {"backend": "claude", "loginProfile": "a2"},
            ]}))
            .expect("a bot config");
        let profiles = |fallbacks| -> Vec<Option<String>> {
            let cfg = patched(&stored, &json!({"name": "b", "fallbacks": fallbacks})).expect("a valid patch");
            cfg.fallbacks.into_iter().map(|f| f.login_profile).collect()
        };
        let older = json!([{"backend": "claude"}, {"backend": "gemini"}, {"backend": "claude", "model": "opus"}]);
        assert_eq!(profiles(older), [Some("a1".into()), None, Some("a2".into())], "a list of agents alone");
        let cleared = json!([{"backend": "claude", "loginProfile": null}, {"backend": "claude", "loginProfile": "a1"}]);
        assert_eq!(profiles(cleared), [None, Some("a1".into())], "a step that names its login profile, or none");
    }

    #[test]
    fn an_older_apps_thread_worktrees_switch_never_drops_always() {
        use crate::store::WorktreeMode::{Always, Off, SideBySide};
        let stored = |mode: &str| -> BotConfig {
            serde_json::from_value(json!({"id": "a", "name": "a", "backend": "claude", "worktreeMode": mode}))
                .expect("a bot config")
        };
        let mode = |from: &str, patch| patched(&stored(from), &patch).expect("a valid patch").worktree_mode;
        assert_eq!(mode("always", json!({"name": "b", "threadWorktrees": true})), Always, "saving another field");
        assert_eq!(mode("off", json!({"threadWorktrees": true})), SideBySide);
        assert_eq!(mode("always", json!({"threadWorktrees": false})), Off);
        assert_eq!(mode("off", json!({"threadWorktrees": true, "worktreeMode": "always"})), Always, "the new key wins");
        assert_eq!(mode("always", json!({"name": "b"})), Always);
    }

    #[test]
    fn a_new_model_keeps_only_the_options_sent_with_it() {
        let stored: BotConfig = serde_json::from_value(
            json!({"id": "a", "name": "a", "backend": "claude", "model": "opus", "modelOptions": {"effort": "low"}}),
        )
        .expect("a bot config");
        let effort = |patch| patched(&stored, &patch).expect("a valid patch").model_options.get("effort").cloned();
        assert_eq!(effort(json!({"model": "sonnet"})), None, "left out: the new model's defaults");
        let sent = json!({"model": "sonnet", "modelOptions": {"effort": "medium"}});
        assert_eq!(effort(sent).as_deref(), Some("medium"));
        assert_eq!(effort(json!({"name": "b"})).as_deref(), Some("low"), "same model: kept");
    }

    #[test]
    fn another_agent_keeps_the_picked_mode_unless_the_patch_picks_one() {
        let stored: BotConfig = serde_json::from_value(
            json!({"id": "a", "name": "a", "backend": "claude", "cwd": "/nowhere", "mode": "plan"}),
        )
        .expect("a bot config");
        let mode = |patch| patched(&stored, &patch).expect("a valid patch").mode;
        assert_eq!(mode(json!({"backend": "codex"})).as_deref(), Some("plan"), "Codex runs it as its stand-in");
        assert_eq!(mode(json!({"backend": "codex", "mode": "read-only"})).as_deref(), Some("read-only"));
        assert_eq!(mode(json!({"name": "b"})).as_deref(), Some("plan"));
    }
}
