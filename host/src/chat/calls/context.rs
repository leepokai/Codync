//! What the voice of a call hears before it speaks: its rules, then the background as named sections, each capped,
//! empty ones left out, each saying where it came from. It goes to the voice provider, on the user's own key.

mod role;
use role::rules;

use super::speech::{call_so_far, spoken};
use super::tools::{runtime, waiting};
use crate::hub::{BotStatus, Hub};
use crate::prompt::{Element, Tag};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use crate::voice::Provider;
use codync_mem::files::{self as mf, MAIN};
use std::path::Path;
use std::sync::Arc;

/// Each section's cap (characters) and the whole background's: about 16k on Gemini, and up to 3k more of the call so
/// far for a session that replaces another. `OpenAI` Realtime keeps a smaller context, so it gets [`OPENAI_TENTHS`]
/// tenths of each.
const CAPS: Caps = Caps {
    now: 300,
    user: 3_000,
    bot: 2_000,
    remembers: 3_000,
    project: 1_000,
    work: 1_500,
    conversation: 3_500,
    others: 1_000,
    shared: 700,
    so_far: 3_000,
};
/// Of each cap, in tenths.
const OPENAI_TENTHS: usize = 6;
/// The chat messages the voice reads, and how much of each.
const MESSAGES: i64 = 20;
const MESSAGE_CHARS: usize = 600;
/// Entries looked through for the bot's current work, past calls and shared files.
pub(super) const RECENT: i64 = 300;

struct Caps {
    now: usize,
    user: usize,
    bot: usize,
    remembers: usize,
    project: usize,
    work: usize,
    conversation: usize,
    others: usize,
    shared: usize,
    so_far: usize,
}

/// The voice's instructions for a call with `cfg`'s bot; `so_far`: what was said on the call before this provider
/// session (one that replaces a dropped session picks up from it).
pub async fn instructions(
    hub: &Arc<Hub>,
    cfg: &BotConfig,
    provider: Option<Provider>,
    language: Option<&str>,
    so_far: &[super::CallLine],
    google_search: bool,
) -> String {
    let tenths = if provider == Some(Provider::OpenAi) { OPENAI_TENTHS } else { 10 };
    let cap = |n: usize| n * tenths / 10;
    let project = super::project::now(crate::agent::workspace::work_folder(cfg)).await;
    let (h, c, l) = (hub.clone(), cfg.clone(), language.map(str::to_owned));
    let sections = tokio::task::spawn_blocking(move || background(&h, &c, l.as_deref())).await.unwrap_or_default();
    let mut out = Vec::new();
    let caps = &CAPS;
    let named = [
        ("Now", "this computer's clock and the user's phone", sections.now, caps.now),
        ("About the user", "the memory the user's bots share", sections.user, caps.user),
        ("This bot", "its settings in Codync", sections.bot, caps.bot),
        ("What the bot remembers", "its own memory", sections.remembers, caps.remembers),
        ("The project now", "git, in the bot's folder", project, caps.project),
        ("Current work", "the bot's status and its chat", sections.work, caps.work),
        ("The conversation", "the bot's chat and earlier calls", sections.conversation, caps.conversation),
        ("Other bots on this computer", "Codync", sections.others, caps.others),
        ("Shared in this chat", "files and artifacts in the bot's chat", sections.shared, caps.shared),
        ("This call so far", "this call's transcript, newest last", call_so_far(so_far, cap(caps.so_far)), caps.so_far),
    ];
    for (title, from, body, n) in named {
        let body = body.trim();
        if !body.is_empty() {
            out.push(format!("## {title} (from {from})\n{}", codync_agent::acp::truncate(body, cap(n))));
        }
    }
    let background = Element::new(Tag::CallBackground).data(&out.join("\n\n"));
    format!("{}\n\n{background}", rules(hub, cfg, google_search))
}

#[derive(Default)]
struct Sections {
    now: String,
    user: String,
    bot: String,
    remembers: String,
    work: String,
    conversation: String,
    others: String,
    shared: String,
}

fn background(hub: &Hub, cfg: &BotConfig, language: Option<&str>) -> Sections {
    let recent = hub.store.history(&cfg.id, i64::MAX, RECENT).unwrap_or_default();
    Sections {
        now: now(language),
        user: user(hub, cfg),
        bot: bot(hub, cfg),
        remembers: remembers(hub, cfg),
        work: work(hub, cfg, &recent),
        conversation: conversation(hub, cfg, &recent),
        others: others(hub, cfg),
        shared: shared(&recent),
    }
}

fn now(language: Option<&str>) -> String {
    let now = chrono::Local::now();
    let mut lines = vec![format!("{} (UTC{})", now.format("%A %Y-%m-%d %H:%M"), now.format("%:z"))];
    if let Some(language) = language.filter(|l| !l.trim().is_empty()) {
        lines.push(format!(
            "The phone's language setting: {} (only for speaking before the user has; then follow the language they speak)",
            codync_agent::acp::truncate(language.trim(), 40)
        ));
    }
    lines.join("\n")
}

/// A layer's `MEMORY.md` and its notes' names and descriptions (a description the checks refuse stays out).
fn layer(hub: &Hub, bot: Option<&str>, owner: &str, shared: bool) -> String {
    let main = hub.store.memory_read(|c| mf::current(c, bot, MAIN)).ok().flatten().unwrap_or_default();
    let index = hub.store.memory_read(|c| mf::index(c, owner, shared)).ok();
    let notes = index.map(|i| if bot.is_some() { i.bot } else { i.yours.unwrap_or_default() }).unwrap_or_default();
    let mut out = main.trim().to_owned();
    let listed: Vec<String> = notes
        .iter()
        .map(|f| {
            let about = f.description.as_deref().filter(|d| codync_mem::check::content(d).is_ok()).unwrap_or("");
            if about.is_empty() { format!("- {}", f.name) } else { format!("- {}: {about}", f.name) }
        })
        .collect();
    if !listed.is_empty() {
        out = format!("{out}\nNotes (ask the bot to read one):\n{}", listed.join("\n"));
    }
    out
}

fn user(hub: &Hub, cfg: &BotConfig) -> String {
    if cfg.is_group() || !crate::chat::memory::on(cfg) || !crate::chat::memory::shared(cfg) {
        return String::new();
    }
    layer(hub, None, &cfg.id, true)
}

fn remembers(hub: &Hub, cfg: &BotConfig) -> String {
    if cfg.is_group() || !crate::chat::memory::on(cfg) {
        return String::new();
    }
    layer(hub, Some(&cfg.id), &cfg.id, false)
}

fn bot(hub: &Hub, cfg: &BotConfig) -> String {
    let mut lines = vec![format!("Name: {}", cfg.name)];
    if !cfg.description.trim().is_empty() {
        lines.push(format!("Description: {}", cfg.description.trim()));
    }
    if cfg.is_group() {
        lines.push("A group chat; its members answer in turn:".into());
        for id in &cfg.members {
            if let Ok(Some(m)) = hub.store.bot(id) {
                lines.push(format!("- {}: {}", m.config.name, m.config.description.trim()));
            }
        }
        return lines.join("\n");
    }
    let model = cfg.model.as_deref().map(|m| format!(", model {m}")).unwrap_or_default();
    lines.push(format!("Runs on: {}{model}", crate::agent::fallback::name(&cfg.backend)));
    let folder = crate::agent::workspace::work_folder(cfg);
    let project = Path::new(folder).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    lines.push(format!("Folder: {folder} (project {project})"));
    // What the bot does before it acts: the agent's mode, then what comes of what still asks.
    let mode = match cfg.mode.as_deref() {
        None | Some(codync_agent::modes::ASK) => "the agent's default mode".to_owned(),
        Some(codync_agent::modes::AUTO) => "the agent's Auto mode (it decides what's safe)".to_owned(),
        Some(codync_agent::modes::APPROVE) => {
            "the agent's default mode, every request approved automatically".to_owned()
        }
        Some(mode) => format!("the agent's {mode} mode"),
    };
    let rest = if codync_agent::modes::asks_nothing(cfg.mode.as_deref()) {
        "Codync's own actions (dev servers, team changes) run without asking"
    } else {
        "what it still asks about, and Codync's own actions (dev servers, team changes), come to the user as approval cards"
    };
    lines.push(format!("Permissions: {mode}; {rest}"));
    if !cfg.connectors.is_empty() {
        lines.push(format!("Connectors: {}", cfg.connectors.join(", ")));
    }
    if !cfg.skills.is_empty() {
        lines.push(format!("Skills: {}", cfg.skills.join(", ")));
    }
    lines.push(format!("Computer use: {}", if cfg.computer { "on" } else { "off" }));
    let routines = hub.routines.list(&cfg.id);
    for r in routines["routines"].as_array().into_iter().flatten() {
        let when: Vec<&str> =
            r["triggerDescriptions"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).collect();
        let off = if r["enabled"] == true { "" } else { " (off)" };
        lines.push(format!("Routine: {} — {}{off}", r["name"].as_str().unwrap_or_default(), when.join("; ")));
    }
    lines.join("\n")
}

fn work(hub: &Hub, cfg: &BotConfig, recent: &[Entry]) -> String {
    let rt = runtime(hub, cfg);
    let status = match rt.status {
        BotStatus::Idle => "idle",
        BotStatus::Working => "working",
        BotStatus::NeedsYou => "waiting for the user",
        BotStatus::Failed => "stopped on an error",
    };
    let mut lines = vec![format!("Status: {status}")];
    if !rt.activity.trim().is_empty() {
        lines.push(format!("Doing: {}", rt.activity.trim()));
    }
    if let Some(w) = waiting(recent) {
        let work = w.work.map(|title| format!(" for its work in the background \"{title}\"")).unwrap_or_default();
        lines.push(format!("Waiting for approval{work}: {} (options: {})", w.request, w.options.join(", ")));
    }
    let queued = recent.iter().filter(|e| e.kind == EntryKind::User.as_str() && e.data["status"] == "queued").count();
    if queued > 0 {
        lines.push(format!("Messages waiting for it: {queued}"));
    }
    if let Some(failure) =
        recent.iter().rev().find(|e| e.kind == EntryKind::Notice.as_str() && e.data["style"] == "error")
    {
        lines.push(format!("Last failure: {}", spoken(failure.data["text"].as_str().unwrap_or_default(), 300)));
    }
    lines.extend(crate::chat::work::lines(hub, cfg, "Its").filter(|_| !cfg.is_group()));
    lines.join("\n")
}

/// The chat's last `count` messages as the voice reads them: who wrote each, and its text shortened for speech.
pub(super) fn said(hub: &Hub, cfg: &BotConfig, count: i64, chars: usize) -> Vec<(String, String)> {
    let messages = hub.store.messages_after(&Lane::main(&cfg.id), 0, count).unwrap_or_default();
    messages
        .iter()
        .map(|e| {
            let who = super::writer(e)
                .map_or_else(|| hub.bot_name(e.data["author"].as_str().unwrap_or(&cfg.id)), str::to_owned);
            (who, spoken(e.data["text"].as_str().unwrap_or_default(), chars))
        })
        .collect()
}

fn conversation(hub: &Hub, cfg: &BotConfig, recent: &[Entry]) -> String {
    let mut lines: Vec<String> =
        said(hub, cfg, MESSAGES, MESSAGE_CHARS).into_iter().map(|(who, text)| format!("{who}: {text}")).collect();
    let calls: Vec<String> = recent
        .iter()
        .rev()
        .filter(|e| e.kind == EntryKind::Notice.as_str() && e.data["callSeconds"].is_number())
        .take(3)
        .map(|e| {
            let gist = e.data["transcript"].as_array().into_iter().flatten().find(|l| l["from"] == "user");
            let gist =
                gist.and_then(|l| l["text"].as_str()).map(|t| format!(": \"{}\"", spoken(t, 120))).unwrap_or_default();
            format!("- {} ({}){gist}", e.data["text"].as_str().unwrap_or(super::UNTITLED), local_time(e.created_at))
        })
        .collect();
    if !calls.is_empty() {
        lines.push(format!("Earlier calls with this bot:\n{}", calls.join("\n")));
    }
    lines.join("\n")
}

/// When something happened, on this computer's clock (as "Now" reads).
pub(crate) fn local_time(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map_or_else(|| "unknown date".into(), |t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
}

fn others(hub: &Hub, cfg: &BotConfig) -> String {
    let rows = hub.store.bots().unwrap_or_default();
    rows.iter()
        .filter(|r| !r.deleted && r.config.id != cfg.id && r.config.conversation.is_none())
        .map(|r| {
            let about = r.config.description.trim();
            if about.is_empty() { format!("- {}", r.config.name) } else { format!("- {}: {about}", r.config.name) }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn shared(recent: &[Entry]) -> String {
    let mut titles: Vec<String> = Vec::new();
    for e in recent.iter().rev() {
        if let Some(title) = e.data["artifact"]["title"].as_str() {
            titles.push(format!("- {title} (artifact)"));
        }
        for f in e.data["files"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(e.data["attachments"].as_array().into_iter().flatten())
        {
            if let Some(name) = f["name"].as_str() {
                titles.push(format!("- {name}"));
            }
        }
        if titles.len() >= 10 {
            break;
        }
    }
    titles.join("\n")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::{BotKind, Store};
    use codync_mem::files::{Author, Cause, Change};
    use serde_json::json;

    pub(crate) fn hub() -> Arc<Hub> {
        let dir = std::env::temp_dir().join(format!("codync-call-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::open(Path::new(":memory:")).unwrap();
        let identity = crate::remote::identity::Identity::load_or_create(&dir).unwrap();
        Hub::new(store, "h".into(), identity, "t".into(), 0)
    }

    pub(crate) fn bot(id: &str, name: &str, cwd: &str) -> BotConfig {
        BotConfig {
            id: id.into(),
            kind: BotKind::Agent,
            members: vec![],
            conversation: None,
            name: name.into(),
            description: "Keeps the shop's site running".into(),
            avatar_color: "blue".into(),
            avatar_shape: "blob".into(),
            backend: "claude".into(),
            command: None,
            login_profile: None,
            cwd: cwd.into(),
            mode: None,
            model: Some("opus".into()),
            model_options: std::collections::BTreeMap::new(),
            fast_mode: false,
            fallbacks: vec![],
            thread_agent: None,
            thread_fallbacks: Vec::new(),
            thread_mode: None,
            thread_fast_mode: None,
            thread_compaction: None,
            self_fallbacks: true,
            pinned: false,
            position: 0,
            hidden: false,
            plain: false,
            plan: false,
            workflow: None,
            section: None,
            notify: None,
            notification_level: None,
            projects: vec![],
            project_settings: None,
            shared_folders: std::collections::BTreeMap::new(),
            connectors: vec!["github".into()],
            skills: vec![],
            computer: false,
            manage_team: false,
            offered_to_network: true,
            reachable_by_assistants: true,
            created_by: None,
            shared_memory: Some(true),
            harness_memory: false,
            codync_memory: true,
            remember_person: true,
            dream_agent: None,
            dream_model_rule: crate::store::DreamModelRule::Cheapest,
            dream_models: std::collections::BTreeMap::new(),
            dream_idle_minutes: None,
            dream_batch: None,
            compaction: codync_mem::compaction::Threshold::Early,
            auto_name: false,
            thread_of: None,
            max_threads: Some(3),
            worktree_mode: crate::store::WorktreeMode::SideBySide,
            slow_near_limit: false,
            slow_near_limit_percent: 75,
            pause_near_limit: false,
            pause_near_limit_percent: 90,
            limits: crate::store::Limits::default(),
            lead: false,
            created_at: 0,
        }
    }

    /// `MEMORY.md` straight into the store, as a scan would record it.
    fn remember(hub: &Hub, layer: Option<&str>, content: &str) {
        let change = Change {
            bot: layer,
            name: MAIN,
            content: Some(content),
            author: Author::User,
            author_bot: None,
            cause: Cause::Edit,
            message: None,
            mtime: 0,
            size: content.len() as u64,
        };
        hub.store.memory_write(|c, now, rev| mf::record(c, &change, now, rev)).unwrap();
    }

    /// git in `dir` alone, as the host runs it: a pre-commit hook running these tests sets `GIT_DIR` and
    /// `GIT_INDEX_FILE` for the commit.
    async fn git(dir: &Path, args: &[&str]) -> bool {
        crate::git::run(dir, args, std::time::Duration::from_secs(10)).await.is_ok()
    }

    #[tokio::test]
    async fn the_voice_hears_its_role_then_the_background_within_caps() {
        let hub = hub();
        let repo = std::env::temp_dir().join(format!("codync-call-repo-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::write(repo.join("cart.ts"), "x").unwrap();
        let repo_ok = git(&repo, &["init", "-q", "-b", "main"]).await
            && git(&repo, &["add", "cart.ts"]).await
            && git(&repo, &["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "-m", "Add the cart"]).await;
        // Unstaged, so its porcelain line starts with a space.
        std::fs::write(repo.join("cart.ts"), "y").unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let cfg = BotConfig { mode: Some("auto".into()), ..bot(&id, "Mika", &repo.to_string_lossy()) };
        hub.store.save_bot(&cfg).unwrap();
        hub.store.save_bot(&bot(&uuid::Uuid::new_v4().to_string(), "Owen", "/tmp")).unwrap();
        remember(&hub, Some(&id), "- The shop deploys from main\n");
        remember(&hub, None, "- Lives in Taipei\n");
        let chat = Lane::main(&id);
        for turn in 0..30 {
            let long = format!("message {turn} {}", "x".repeat(2_000));
            hub.store.insert_entry(&chat, EntryKind::User, turn, &json!({"text": long})).unwrap();
            hub.store
                .insert_entry(&chat, EntryKind::Agent, turn, &json!({"text": "Done.", "final": true, "author": id}))
                .unwrap();
        }

        let gemini = instructions(&hub, &cfg, Some(Provider::Gemini), Some("zh-TW"), &[], false).await;
        assert!(gemini.starts_with("You are the voice relay for Mika"), "the role comes first: {}", &gemini[..80]);
        assert!(gemini.contains("You are not Mika") && gemini.contains("send_to_bot"));
        assert!(
            gemini.contains("the language the user is speaking right now")
                && gemini.contains("follow the language they speak"),
            "the voice answers in the language spoken, the phone's setting is only a fallback"
        );
        for heading in [
            "## Now",
            "## About the user",
            "## This bot",
            "## What the bot remembers",
            "## The conversation",
            "## Other bots",
        ] {
            assert!(gemini.contains(heading), "{heading} is there");
        }
        let approvals = "Permissions: the agent's Auto mode (it decides what's safe); what it still asks about, and \
                         Codync's own actions (dev servers, team changes), come to the user as approval cards";
        for fact in ["Lives in Taipei", "The shop deploys from main", "zh-TW", "github", "Owen", approvals] {
            assert!(gemini.contains(fact), "{fact} reaches the voice");
        }
        if repo_ok {
            assert!(
                gemini.contains("## The project now")
                    && gemini.contains("Branch: main")
                    && gemini.contains("Changed files (1): cart.ts")
            );
            assert!(gemini.contains("Add the cart"));
        }
        assert!(!gemini.contains("## Shared in this chat"), "empty sections stay out");
        let conversation = gemini.split("## The conversation").nth(1).unwrap().split("\n## ").next().unwrap();
        assert!(conversation.chars().count() <= CAPS.conversation + 80, "the conversation keeps to its cap");
        let background = gemini.chars().count() - rules(&hub, &cfg, false).chars().count();
        assert!(background <= 16_000 + 1_000, "the background keeps to about 16k: {background}");
        let openai = instructions(&hub, &cfg, Some(Provider::OpenAi), None, &[], false).await;
        assert!(openai.chars().count() < gemini.chars().count(), "OpenAI's smaller context gets less");
    }

    #[tokio::test]
    async fn the_voice_does_not_hear_a_message_held_for_later() {
        let hub = hub();
        let cfg = bot("b-held-call", "Mika", "/tmp");
        hub.store.save_bot(&cfg).unwrap();
        let lane = Lane::main(&cfg.id);
        hub.store.insert_entry(&lane, EntryKind::User, 1, &json!({"text": "what we said today"})).unwrap();
        hub.store
            .insert_entry(
                &lane,
                EntryKind::User,
                2,
                &json!({"text": "the secret scheduled words", "status": "scheduled", "notBefore": 9_999_999_999_i64}),
            )
            .unwrap();
        let prompt = instructions(&hub, &cfg, Some(Provider::Gemini), None, &[], false).await;
        assert!(prompt.contains("what we said today"), "the conversation reaches the voice");
        assert!(!prompt.contains("the secret scheduled words"), "a future message does not");
    }

    #[test]
    fn earlier_calls_are_dated_on_this_computers_clock() {
        let hub = hub();
        let cfg = bot("b-clock", "Mika", "/tmp");
        hub.store.save_bot(&cfg).unwrap();
        let data =
            json!({"text": "Release plan", "callSeconds": 30, "transcript": [{"from": "user", "text": "ship it"}]});
        let call = hub.store.insert_entry(&Lane::main(&cfg.id), EntryKind::Notice, 1, &data).unwrap();
        let recent = hub.store.history(&cfg.id, i64::MAX, RECENT).unwrap();
        let local = chrono::DateTime::from_timestamp_millis(call.created_at).unwrap().with_timezone(&chrono::Local);
        let section = conversation(&hub, &cfg, &recent);
        assert!(
            section.contains(&format!("- Release plan ({}): \"ship it\"", local.format("%Y-%m-%d %H:%M"))),
            "{section}"
        );
    }
}
