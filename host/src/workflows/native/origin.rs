//! An observation remembers the branch it started on, but uses today's chat title.
use crate::{
    chat::work,
    store::{BotConfig, Store},
};
use anyhow::Result;
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path, time::Duration};

const BRANCH_TIMEOUT: Duration = Duration::from_secs(2);

/// Only ask git in the actor's own folder or a configured project. A remote
/// path or an unrelated tool call must never select a repository here.
pub(crate) async fn branch(store: &Store, cfg: &BotConfig, entry: Option<&str>) -> Option<String> {
    if work::task_remote(store, cfg).is_some() {
        return None;
    }
    tokio::time::timeout(BRANCH_TIMEOUT, lookup(store, cfg, entry)).await.ok().flatten()
}

async fn lookup(store: &Store, cfg: &BotConfig, entry: Option<&str>) -> Option<String> {
    let call = entry.and_then(|id| store.entry(id)).filter(|e| e.bot_id == cfg.id);
    let dir = call.as_ref().and_then(|e| e.data["input"]["args"]["dir"].as_str());
    let cwd = Path::new(&cfg.cwd);
    if let Some(dir) = dir.filter(|d| !d.is_empty() && !d.contains('…')) {
        let candidate = cwd.join(dir);
        if candidate.components().any(|c| c == std::path::Component::ParentDir) {
            return head(cwd).await.ok().flatten();
        }
        let project = work::worktree_project(store, cfg);
        for root in std::iter::once(&cfg.cwd).chain(cfg.projects.iter()).chain(project.iter()) {
            // Reject unrelated paths before any filesystem access, then check symlinks.
            if !root.is_empty()
                && candidate.starts_with(root)
                && let Ok(real) = tokio::fs::canonicalize(&candidate).await
                && let Ok(root) = tokio::fs::canonicalize(root).await
                && real.starts_with(root)
            {
                if let Ok(branch) = head(&real).await {
                    return branch;
                }
                break;
            }
        }
    }
    head(cwd).await.ok().flatten()
}

// Git succeeds with an empty name on a detached HEAD. Only a failed
// lookup (for example a non-repository) may fall back to the chat.
async fn head(dir: &Path) -> Result<Option<String>> {
    let name = crate::git::run(dir, &["branch", "--show-current"], BRANCH_TIMEOUT).await?;
    Ok((!name.is_empty()).then_some(name))
}

/// Resolve after releasing the observation query's lock. Several runs from
/// one thread need only one lookup. Missing chats have no navigation target.
pub(super) fn attach(store: &Store, runs: &mut [Value]) -> Result<()> {
    let mut chats = HashMap::new();
    for run in runs {
        let Some(id) = run["botId"].as_str() else { continue };
        let chat = match chats.entry(id.to_owned()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let cfg = store.bot(id)?.filter(|b| !b.deleted).map(|b| b.config);
                e.insert(cfg.and_then(|c| source(store, &c)))
            }
        };
        if let Some(chat) = chat {
            run["origin"] = chat.clone();
        }
    }
    Ok(())
}

fn source(store: &Store, cfg: &BotConfig) -> Option<Value> {
    if cfg.is_group_chat() || crate::workflows::worker::private(&cfg.id) {
        return None;
    }
    if cfg.in_box() {
        let (task, title) = work::conversation_task(store, cfg)?;
        return Some(json!({"botId":cfg.owner(),"threadId":cfg.id,"taskId":task,"title":title}));
    }
    Some(json!({"botId":cfg.id,"title":cfg.name}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::calls::context::tests::{bot, hub};
    use crate::store::{EntryKind, Lane};
    use crate::workflows::native;
    use codync_agent::events::{TaskChange, TaskKind};

    #[test]
    fn workflow_context_lists_each_trigger_once_in_priority_order() {
        let hub = hub();
        let id = uuid::Uuid::new_v4().to_string();
        hub.store
            .with_immediate(|tx| {
                tx.execute("INSERT INTO workflows(id,title,created_at,updated_at) VALUES(?1,'Build',1,1)", [&id])?;
                for (i, kind) in (0_i64..).zip(["manual", "webhook", "schedule", "webhook"]) {
                    tx.execute(
                        "INSERT INTO workflow_nodes(workflow_id,node_id,position,kind,x,y,fields_json)
                         VALUES(?1,?2,?3,'trigger',0,0,'{}')",
                        rusqlite::params![id, i.to_string(), i],
                    )?;
                    tx.execute(
                        "INSERT INTO workflow_triggers(workflow_id,node_id,kind,updated_at) VALUES(?1,?2,?3,1)",
                        rusqlite::params![id, i.to_string(), kind],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        let page = hub.workflows.list(&hub).unwrap();
        assert_eq!(page["workflows"][0]["triggerKinds"], json!(["schedule", "webhook", "manual"]));
    }

    #[test]
    fn workflow_context_keeps_the_start_branch_and_reads_the_current_title() {
        let hub = hub();
        let db = &hub.store;
        let owner = bot("b", "Helper", "/workspace");
        db.save_bot(&owner).unwrap();
        let cfg = BotConfig { thread_of: Some(owner.id.clone()), ..bot("thread-1", "Helper", "/workspace") };
        db.save_bot(&cfg).unwrap();
        work::put_working_for_test(db, &owner.id, &cfg.id);
        let start =
            TaskChange::Started { kind: TaskKind::Workflow, name: "Build".into(), description: None, tool_call: None };
        let id = native::save(db, &cfg.id, "job", &start, Some("feat/start")).unwrap().unwrap();
        assert!(native::save(db, &cfg.id, "job", &start, Some("other")).unwrap().is_none());
        let mut page = json!({"workflows":[]});
        native::include(db, &mut page).unwrap();
        let row = &page["workflows"][0];
        assert_eq!(row["origin"], json!({"botId":"b","threadId":"thread-1","taskId":"i1","title":"Work"}));
        assert_eq!(row["branch"], "feat/start");
        let tasks = db.kv_get("work.b").unwrap();
        db.kv_set("work.b", &tasks.replace("Work", "Renamed")).unwrap();
        let detail = native::view(db, &id).unwrap();
        assert_eq!(detail["run"]["origin"]["title"], "Renamed");
        assert_eq!(detail["run"]["branch"], "feat/start");
        assert_eq!(source(db, &owner).unwrap(), json!({"botId":"b","title":"Helper"}));
    }

    #[tokio::test]
    async fn workflow_context_prefers_the_matched_git_folder_and_falls_back_to_the_chat() {
        let hub = hub();
        let db = &hub.store;
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let child = path.join("child");
        std::fs::create_dir_all(&child).unwrap();
        for (dir, name) in [(&path, "base"), (&child, "target")] {
            crate::git::run(dir, &["init", "-b", name], Duration::from_secs(10)).await.unwrap();
        }
        let cfg = bot("b", "Helper", path.to_str().unwrap());
        db.save_bot(&cfg).unwrap();
        let entry = db
            .insert_entry(&Lane::main(&cfg.id), EntryKind::Tool, 1, &json!({"input":{"args":{"dir":child}}}))
            .unwrap();
        assert_eq!(branch(db, &cfg, Some(&entry.id)).await.as_deref(), Some("target"));
        assert_eq!(branch(db, &cfg, None).await.as_deref(), Some("base"));
        let scoped = bot("b", "Helper", child.to_str().unwrap());
        let outside =
            db.insert_entry(&Lane::main(&cfg.id), EntryKind::Tool, 2, &json!({"input":{"args":{"dir":path}}})).unwrap();
        assert_eq!(branch(db, &scoped, Some(&outside.id)).await.as_deref(), Some("target"));
        let other = bot("c", "Other", path.to_str().unwrap());
        assert_eq!(branch(db, &other, Some(&entry.id)).await.as_deref(), Some("base"));
        // A detached checkout is a known repository with no current branch.
        crate::git::run(
            &child,
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit",
                "--allow-empty",
                "-m",
                "initial",
            ],
            Duration::from_secs(10),
        )
        .await
        .unwrap();
        crate::git::run(&child, &["switch", "--detach"], Duration::from_secs(10)).await.unwrap();
        assert_eq!(branch(db, &cfg, Some(&entry.id)).await, None);
        std::fs::remove_dir_all(path).unwrap();
    }
}
