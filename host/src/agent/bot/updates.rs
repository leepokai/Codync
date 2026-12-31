//! Agent → client: `session/update`s, permission requests and streamed text mapped onto entries.

use super::after_stop::TOO_LATE;
use super::fast_mode::Listing;
use super::own_tool::Spelling;
use super::tool_entry::{
    HubNames, STEP_TEXT, Titles, activity, mark_bookkeeping, merge_label, merge_subagent, merge_tool_content, output,
};
use super::tool_label::ToolLabel;
use super::turn::tool_open;
use super::{Actor, Adapter, Allowed, NETWORK, Reacted, Seg, SegKind, approval_request, request_summary, script_call};
use crate::agent::elicitation::Declined;
use crate::agent::project_settings;
use crate::analytics::{Citations, CitedVia, Outlived};
use crate::hub::BotStatus;
use crate::remote::push::{self, AlertKind, AlertSource, Words};
use crate::store::{BotConfig, Entry, EntryKind, Lane};
use codync_agent::acp::{ELICITATION, Incoming, Permission, Request};
use codync_agent::events::{CompactionState, Event, ToolCall, Update};
use codync_agent::native::codex::citations;
use codync_agent::pi::ToolsMissing;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// An approval card's data for the agent's `permission`, titled `title`, asked by an agent working in `cwd` and held to
/// `held`: pending, with the agent's own options. [`approval_request::complete`] adds the rest of the request.
pub(super) fn permission_card(permission: &Permission, title: &str, cwd: &str, held: codync_network::Access) -> Value {
    let tool = &permission.tool;
    let mut card = json!({
        "title": title,
        // The call it asks for: once allowed, its tool entry holds what it returned.
        "toolCallId": tool.id,
        "toolKind": tool.kind.as_deref().unwrap_or("other"),
        "command": permission.command,
        "detail": "",
        "diffs": [],
        "cwd": cwd,
        "options": permission.options.iter().map(|o| json!({"optionId": o.id, "name": o.name, "kind": o.kind})).collect::<Vec<_>>(),
        "status": "pending",
        "selected": Value::Null,
    });
    if held.is_ceiling() {
        hold_permission_card(&mut card, held);
    }
    card
}

/// Whether `option` (none: dismissed) allows what approval `card` asks.
pub(crate) fn allows(card: &Entry, option: Option<&str>) -> bool {
    card.data["options"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|o| o["optionId"].as_str() == option && o["kind"].as_str().is_some_and(|kind| kind.starts_with("allow")))
}

impl Actor {
    pub(super) async fn on_incoming(&mut self, inc: Option<Incoming>) {
        if inc.as_ref().is_some_and(|inc| self.begins_untold(inc)) {
            self.begin_untold().await;
        }
        match inc {
            None | Some(Incoming::Closed { .. }) => {
                let tail = match inc {
                    Some(Incoming::Closed { stderr_tail }) => stderr_tail,
                    _ => String::new(),
                };
                self.conn = None;
                self.forget_row();
                // The in-flight prompt request resolves with an error; finish_turn reports it with this output.
                self.exit_tail = Some(tail);
                self.background_lost();
            }
            Some(Incoming::Update(update)) => {
                if self.turn.is_none() || update.session != self.turn_session {
                    self.on_update_at_rest(update).await;
                } else if !self.on_session_wide(&update).await {
                    self.on_update(update.event);
                }
            }
            Some(Incoming::Notification { .. }) => {}
            Some(Incoming::Request(request)) if self.turn.is_some() => match request.permission() {
                Some(permission) => self.on_permission(request, permission).await,
                // A question for the user, never a permission: the approval setting doesn't answer it.
                None if request.method() == ELICITATION => self.on_elicitation(request).await,
                None => self.answer_outside_turn(request).await,
            },
            Some(Incoming::Request(request)) => self.answer_outside_turn(request).await,
        }
        self.hold_own_turn().await;
    }

    /// An update that is no part of a running turn: what is about the agent, and what it did by itself to the context of
    /// the chat's own session (it compacted an idle chat, or counted it again), as no turn's end records that.
    pub(super) async fn on_update_at_rest(&mut self, update: Update) {
        if self.on_session_wide(&update).await {
            return;
        }
        if let Some(sid) = update.session.filter(|sid| self.session_id.as_ref() == Some(sid)) {
            self.on_context(&sid, update.event);
        }
    }

    /// Any session's update, turn or not, about the agent rather than a reply: an option or mode the agent changed
    /// itself, its commands, work it runs in the background, or a hook that failed. Returns whether it was one.
    pub(super) async fn on_session_wide(&mut self, update: &Update) -> bool {
        let sid = update.session.as_deref();
        match (&update.event, sid) {
            (Event::ConfigOptions(options), Some(sid)) => self.note_options(sid, options, Listing::Update),
            (Event::ModeChanged { mode }, Some(sid)) => self.note_current_mode(sid, mode.as_deref()),
            (Event::Commands(commands), _) => self.note_commands(commands),
            (Event::Task(task), sid) => self.on_task(task.clone(), sid).await,
            (Event::HookFailed(failure), _) => project_settings::hook_failed(&self.hub, &self.cfg, failure),
            _ => return false,
        }
        true
    }

    /// A request no turn handles: a permission gets `answer_background`, a question is declined (no card can wait for
    /// it), anything else isn't supported (dropping it says so).
    pub(super) async fn answer_outside_turn(&self, request: Request) {
        if let Some(permission) = request.permission() {
            self.answer_background(request, &permission).await;
        } else if request.method() == ELICITATION {
            self.decline_elicitation(request, Declined::NoTurn).await;
        }
    }

    /// Pi runs without Codync's tools: said in the chat once per reason, not at every start of its process.
    fn tell_tools_missing(&mut self, why: ToolsMissing) {
        if self.tools_missing.replace(why) == Some(why) {
            return;
        }
        crate::analytics::agent_tools_missing(&self.hub, &self.cfg.backend, why);
        let fix = match why {
            ToolsMissing::Off => {
                "Its built-in MCP support is turned off, or another Pi extension replaced it. Turn on mcp under Built-in \
                 in pi config, or remove the extension that adds its own /mcp, then start a new session."
            }
            ToolsMissing::Unsupported => {
                "This version of Pi can't be given MCP servers. Update Pi, then start a new session."
            }
            ToolsMissing::Unconnected => "It couldn't connect to Codync's MCP servers. Start a new session.",
        };
        let text = format!("Pi is running without Codync's tools (memory, routines, files, connectors).\n{fix}");
        self.notice(&text, super::NoticeStyle::Info);
    }

    pub(super) fn on_update(&mut self, event: Event) {
        let message = matches!(event, Event::Text { .. });
        if message {
            self.untold_says_more();
        }
        self.heard = Instant::now();
        // A reply means Codex has saved the prompt. Don't wait for a long-running tool or the end of the turn.
        if matches!(event, Event::Text { .. } | Event::Thought { .. } | Event::ToolStarted(_)) {
            self.file_codex_session();
        }
        let turn = self.turn.unwrap_or(0);
        if let Event::ToolStarted(call) | Event::ToolUpdated(call) = &event {
            self.scripts.hear(call);
            self.hear_of_goal(call);
        }
        // Kilo says nothing more once the user refused a call.
        let failed = matches!(&event, Event::ToolUpdated(call) if call.status.as_deref() == Some("failed"));
        let works = message || matches!(event, Event::Thought { .. } | Event::ToolStarted(_) | Event::ToolUpdated(_));
        // Counts of what it uses, its options and commands may come from an agent that hangs.
        if works || matches!(event, Event::Plan { .. } | Event::Compaction(_) | Event::ModelCall(_)) {
            self.agent_moved();
        }
        match event {
            Event::Text { text, notice } => {
                if let Some(error) =
                    codync_agent::pi::turn_error_text(crate::agent::APP, &self.cfg.backend, notice.as_deref(), &text)
                {
                    self.agent_error = Some(error.to_owned());
                    return;
                }
                if let Some(why) =
                    codync_agent::pi::tools_missing(crate::agent::APP, &self.cfg.backend, notice.as_deref(), &text)
                {
                    self.tell_tools_missing(why);
                    return;
                }
                if let Some(limit) =
                    codync_agent::acp::refusal::antigravity_limit_chunk(&self.cfg.backend, self.adapter_name(), &text)
                {
                    self.flush_pending_limit_notice();
                    self.last_chunk_unrecognized_limit = false;
                    self.pending_limit_notice = Some(limit);
                    return;
                }
                self.flush_pending_limit_notice();
                self.last_chunk_unrecognized_limit = codync_agent::acp::refusal::antigravity_unrecognized_limit_chunk(
                    &self.cfg.backend,
                    self.adapter_name(),
                    &text,
                );
                self.record_text(&text);
            }
            Event::Thought { text } => {
                self.flush_pending_limit_notice();
                self.last_chunk_unrecognized_limit = false;
                if !self.comes_late(Outlived::Words) {
                    self.append(SegKind::Thought, &text);
                    self.set_activity("Thinking…");
                }
            }
            Event::ToolStarted(call) if self.tool_running(&call.id) => self.change_tool(*call),
            Event::ToolStarted(call) => {
                let call = *call;
                self.flush_pending_limit_notice();
                self.last_chunk_unrecognized_limit = false;
                self.agent_spoke();
                self.close_seg();
                let tool_id = call.id;
                let mut data = json!({
                    "toolCallId": tool_id,
                    "title": call.title.as_deref().unwrap_or("Tool"),
                    "toolKind": call.kind.as_deref().unwrap_or("other"),
                    "status": call.status.as_deref().unwrap_or("pending"),
                    "output": "",
                    "diffs": [],
                    "locations": call.locations.unwrap_or_default(),
                });
                merge_tool_content(&mut data, call.content.as_deref(), STEP_TEXT);
                merge_subagent(&mut data, call.parent, call.subagent);
                self.mark_made_by(&mut data, call.made_by);
                self.label_tool(&mut data, call.input.as_ref(), true);
                mark_bookkeeping(&self.cfg, &mut data);
                crate::chat::memory::turns::touched(&self.hub, &self.cfg, &data);
                let working = activity(&data).to_owned();
                if let Some(e) = self.add_said(EntryKind::Tool, turn, data)
                    && self.tools.insert(tool_id, e.id).is_some()
                {
                    let properties = json!({"agent": self.cfg.backend});
                    crate::analytics::capture(
                        &self.hub,
                        crate::analytics::Event::ToolCardRepeated,
                        properties.as_object().cloned().unwrap_or_default(),
                    );
                }
                self.set_activity(&working);
            }
            Event::ToolUpdated(call) => self.change_tool(*call),
            event @ (Event::Compaction(_) | Event::Usage(_) | Event::ModelCall(_)) => {
                if let Some(sid) = self.turn_session.clone() {
                    self.on_context(&sid, event);
                }
            }
            Event::Other(data) if data["sessionUpdate"] == "_claude_checklist_unreadable" => {
                crate::analytics::capture(
                    &self.hub,
                    crate::analytics::Event::ClaudeChecklistUnreadable,
                    serde_json::Map::new(),
                );
            }
            Event::Plan { .. } if self.comes_late(Outlived::Words) => {}
            Event::Plan { entries } => {
                let data = json!({"entries": entries, "author": self.author()});
                match &self.plan_entry {
                    Some(id) => {
                        self.hub.set_entry(id, &data);
                    }
                    None => {
                        if let Some(e) = self.add_said(EntryKind::Plan, turn, data) {
                            self.plan_entry = Some(e.id);
                        }
                    }
                }
            }
            _ => {}
        }
        if works {
            self.untold_went_on(message || failed);
        }
    }

    /// What the agent reports of the context of its session `sid`: that it compacts it, how full it is, or what of it a
    /// model call found in the cache.
    fn on_context(&mut self, sid: &str, event: Event) {
        match event {
            Event::Compaction(compaction) => {
                let at_rest = self.turn_in(sid).is_none();
                let chats = self.session_id.as_deref() == Some(sid);
                if let Some(conn) = self.conn.as_mut() {
                    conn.reports_compaction = true;
                    match compaction.state {
                        CompactionState::Running if at_rest => conn.own_compaction = Some(Instant::now()),
                        // Not a workflow step's, in a session of its own: the chat's may still run then.
                        CompactionState::Done | CompactionState::Failed if chats => conn.own_compaction = None,
                        _ => {}
                    }
                }
                if let Some(asked) = self.asked_in(sid) {
                    asked.told = Some(compaction.state);
                }
                self.note_not_compacted(&compaction);
                // Claude's adapter carries the summary on one of its completed updates.
                if compaction.state == CompactionState::Done {
                    self.compacted(sid, &compaction.id, compaction.summary);
                }
            }
            Event::Usage(usage) => {
                if let Some(info) = &usage.claude_rate_limit {
                    let profile = crate::agent::login_profiles::of_bot(&self.hub.store, &self.cfg.backend, &self.cfg);
                    crate::usage::ingest_claude_rate_limit(&self.hub, profile, info);
                    self.note_account(info);
                }
                if let Some(used) = usage.used {
                    self.track_usage(sid, used, usage.size.unwrap_or(0));
                }
            }
            Event::ModelCall(call) => self.note_call(sid, call),
            _ => {}
        }
    }

    /// Whether the turn has a call `id` on screen that hasn't ended: a `tool_call` of that id is the same call sent
    /// again (`WorkBuddy` sends one as its arguments start to stream and one once they are whole), not another.
    fn tool_running(&self, id: &str) -> bool {
        let entry = self.tools.get(id).and_then(|entry| self.hub.store.entry(entry));
        entry.is_some_and(|e| tool_open(&e.data))
    }

    /// Writes what an update changed about a tool call on the call's entry.
    fn change_tool(&mut self, call: ToolCall) {
        self.flush_pending_limit_notice();
        self.last_chunk_unrecognized_limit = false;
        if let Some(conn) = self.conn.as_mut() {
            conn.sources.extend(call.sources);
        }
        if let Some(subagent) = &call.subagent {
            self.hear_of_subagent(subagent);
        }
        let Some(entry_id) = self.tools.get(&call.id).cloned() else { return };
        let Some(mut e) = self.hub.store.entry(&entry_id) else { return };
        for (value, key) in [(call.title, "title"), (call.kind, "toolKind"), (call.status, "status")] {
            if let Some(v) = value {
                e.data[key] = v.into();
            }
        }
        if let Some(locations) = call.locations {
            e.data["locations"] = locations;
        }
        merge_tool_content(&mut e.data, call.content.as_deref(), STEP_TEXT);
        // Before the step's cut, which keeps the start.
        if let Some(allowed) = self.allowed.get_mut(&call.id)
            && let Some(returned) = call.content.as_deref().map(output).filter(|returned| !returned.is_empty())
        {
            allowed.end = request_summary::end(&returned);
        }
        merge_subagent(&mut e.data, call.parent, call.subagent);
        self.mark_made_by(&mut e.data, call.made_by);
        self.label_tool(&mut e.data, call.input.as_ref(), true);
        mark_bookkeeping(&self.cfg, &mut e.data);
        crate::chat::memory::turns::touched(&self.hub, &self.cfg, &e.data);
        let working = (e.data["status"] == "in_progress").then(|| activity(&e.data).to_owned());
        self.hub.set_entry(&entry_id, &e.data);
        self.note_failed(&call.id, &e.data);
        if let Some(working) = working {
            self.set_activity(&working);
        }
    }

    /// Call `id` ended as its entry's `data` says: one the user allowed that failed says so on its card, which may be in
    /// another chat than the call (a thread's).
    fn note_failed(&mut self, id: &str, data: &Value) {
        if tool_open(data) {
            return;
        }
        let Some(allowed) = self.allowed.remove(id) else { return };
        if data["status"] == "failed"
            && let Some(mut card) = self.hub.store.entry(&allowed.card)
        {
            request_summary::failed(&mut card.data, &allowed.end);
            self.hub.set_entry(&card.id, &card.data);
        }
    }

    pub(super) async fn on_permission(&mut self, request: Request, permission: Permission) {
        // Before anything could allow it: nobody is asked for a turn that was told to end, to go on after it or not.
        if self.comes_late(Outlived::Approval) || self.cancel_deadline.is_some() {
            let _ = request.choose(None).await;
            return;
        }
        // Before the mode or a ceiling: a request sent again after a host restart waits on the card it had.
        let Some(request) = self.bind_kept_permission(request, &permission).await else { return };
        if self.hub.ceilings.approves_agent_requests(&self.cfg)
            && let Some(option) = permission.allow()
        {
            let _ = request.choose(Some(option)).await;
            return;
        }
        let permission = script_call::asked(permission, self.renamed());
        let tool = &permission.tool;
        let title = tool.title.clone().filter(|t| !t.is_empty()).or_else(|| {
            let eid = self.tools.get(&tool.id)?;
            self.hub.store.entry(eid)?.data["title"].as_str().map(str::to_owned)
        });
        let unnamed = title.is_none();
        let title = title.unwrap_or_else(|| ToolLabel::UNNAMED.into());
        let held = self.hub.ceilings.access(&self.cfg.id);
        let mut data = permission_card(&permission, &title, &self.cfg.cwd, held);
        // What a request sent again after a host restart is known by (`kept_cards`).
        data["request"] = request.id().to_string().into();
        // A call already on screen reported its label when it started.
        let report = !self.tools.contains_key(&tool.id);
        self.label_tool(&mut data, tool.input.as_ref(), report);
        let script = permission.script.as_ref();
        let running = script.and_then(|call| call.script.as_ref()).unwrap_or(&tool.id);
        let running = self.tools.get(running).and_then(|id| self.hub.store.entry(id)).map(|e| e.data);
        // A script's own entry holds the changes its earlier calls made, which this request isn't about.
        let mut cut = approval_request::complete(&mut data, tool, running.as_ref().filter(|_| script.is_none()));
        let input = running.as_ref().map(|e| &e["input"]);
        if let Some((told, script_cut)) = script_call::complete(&mut data, &permission, &self.scripts, input) {
            crate::analytics::approval_in_script(&self.hub, &self.cfg.backend, told);
            cut |= script_cut;
        }
        if cut {
            crate::analytics::approval_cut(&self.hub, &self.cfg.backend);
        }
        if unnamed && data["tool"].is_null() {
            data["tool"] = json!(ToolLabel::unnamed());
        }
        request_summary::write(&mut data);
        let shown = data["tool"]["title"].as_str().map_or(title, str::to_owned);
        if let Some(card) = self.show_card(&shown, data) {
            if let Some(why) = permission.unmatched {
                crate::analytics::approval_unmatched(&self.hub, &self.cfg.backend, why);
            }
            // Dropped unanswered, the request tells the agent `cancelled`.
            self.perms.insert(card, request);
        }
    }

    /// A permission request from work the agent goes on with after its turn ended (a background subagent): no turn
    /// shows a card for it, so it is approved where the bot's mode asks nothing (`Ceilings::approves_in_background`),
    /// for one of this bot's own sessions, unless the user stopped its last turn.
    /// Anything else is declined; a plan thread's is always declined.
    pub(super) async fn answer_background(&self, request: Request, permission: &Permission) {
        // A plan thread's work outside a turn is never let through.
        if self.cfg.plan {
            tracing::info!(bot = %self.id(), "plan thread request outside a turn declined");
            let _ = request.choose(None).await;
            return;
        }
        let Some(conn) = &self.conn else { return };
        let own = permission.session.as_deref().is_some_and(|sid| conn.loaded.contains_key(sid));
        let pick = (self.hub.ceilings.approves_in_background(&self.cfg) && own && !self.stop_requested)
            .then(|| permission.allow())
            .flatten();
        tracing::info!(bot = %self.id(), approved = pick.is_some(), title = permission.tool.title.as_deref(), "permission asked outside a turn");
        let _ = request.choose(pick).await;
    }

    /// `Cmd::ShowAction`: Allow or Deny on a card, with what the action will do in its details. Its card's id.
    pub(super) fn show_action(
        &mut self,
        kind: &str,
        title: &str,
        detail: &str,
        action: &str,
    ) -> anyhow::Result<String> {
        // Another computer's request belongs to no turn here: its card waits on its own.
        let loose = crate::actions::is_request(kind);
        anyhow::ensure!(loose || self.turn.is_some(), "no turn is running, so nobody would wait on its approval card");
        anyhow::ensure!(loose || !self.comes_late(Outlived::Tool), TOO_LATE);
        let mut data = approval_card(title, detail);
        if let Some((server, name, icon)) = crate::actions::Kind::parse(kind).map(crate::actions::Kind::tool) {
            // Labeled as the agent's own call is: every app reads the title in its language, with the feature's symbol.
            data["tool"] = json!(ToolLabel {
                server: server.to_owned(),
                name: name.to_owned(),
                title: title.to_owned(),
                icon,
                site: None,
            });
        }
        data["action"] = action.into();
        data["actionKind"] = kind.into();
        if loose {
            return self.show_loose_card(title, data, action);
        }
        let card = self.show_card(title, data).ok_or_else(|| anyhow::anyhow!("couldn't post its approval card"))?;
        // Before the call hears of it: an expiry from then on closes the card too.
        if let Err(e) = crate::actions::link_card(&self.hub, action, &card) {
            self.continue_when_answered();
            return Err(e);
        }
        self.action_cards.insert(card.clone());
        Ok(card)
    }

    /// A card that waits on no turn (another computer's request): it alerts the user, and makes an idle bot
    /// read Needs you until it is answered; a running turn goes on as it was.
    fn show_loose_card(&mut self, title: &str, data: Value, action: &str) -> anyhow::Result<String> {
        let idle = self.turn.is_none();
        let status = self.hub.runtime(&self.cfg.id);
        let card = self.show_card(title, data).ok_or_else(|| anyhow::anyhow!("couldn't post its approval card"))?;
        if !idle {
            self.hub.set_runtime(&self.cfg.id, |r| {
                r.status = status.status;
                r.activity = status.activity;
            });
        }
        crate::actions::link_card(&self.hub, action, &card)?;
        self.loose_cards.insert(card.clone());
        Ok(card)
    }

    /// `Cmd::CardSettled`: an action's card no longer waits.
    pub(super) fn card_settled(&mut self, entry_id: &str) {
        if self.action_cards.remove(entry_id) {
            self.continue_when_answered();
        }
        if self.loose_cards.remove(entry_id)
            && self.turn.is_none()
            && self.loose_cards.is_empty()
            && self.perms.is_empty()
            && self.hub.runtime(&self.cfg.id).status == BotStatus::NeedsYou
        {
            self.hub.set_runtime(&self.cfg.id, |r| {
                r.status = BotStatus::Idle;
                r.activity.clear();
            });
        }
    }

    /// Back to work once no card of this turn waits.
    pub(super) fn continue_when_answered(&self) {
        if self.perms.is_empty()
            && self.asked.is_empty()
            && self.action_cards.is_empty()
            && self.network_cards.is_empty()
            && self.turn.is_some()
        {
            self.hub.set_runtime(&self.cfg.id, |r| {
                r.status = BotStatus::Working;
                r.activity = "Continuing…".into();
            });
        }
    }

    /// An entry the user must see or act on, in the running turn: in its lane, or, from a thread, where the user is,
    /// its bot's chat, named by the task it works on.
    pub(super) fn add_for_user(&self, kind: EntryKind, mut data: Value) -> Option<Entry> {
        if let Some(step) = &self.active_workflow {
            // A card still has to reach the actor which holds its answer.
            data["workflowStepId"] = step.as_str().into();
            match crate::workflows::cards::destination(&self.hub, step, kind) {
                Ok(Some(home)) => {
                    data["workflowActor"] = self.cfg.id.as_str().into();
                    data["author"] = home.as_str().into();
                    return self.hub.add_entry(&Lane::main(&home), kind, self.hub.store.max_turn(&home), &data);
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(error = format!("{error:#}"), "could not find the workflow chat");
                    return None;
                }
            }
            if !self.cfg.in_box() {
                self.sign(kind, &mut data);
                return self.hub.add_entry(
                    &self.lane.for_user(&self.cfg.id),
                    kind,
                    self.hub.store.max_turn(&self.cfg.id),
                    &data,
                );
            }
        }
        let Some(mark) = crate::chat::work::mark(&self.hub.store, &self.cfg) else {
            return self.add(kind, self.turn.unwrap_or(0), data);
        };
        mark.apply(&mut data);
        self.hub.add_entry(&Lane::main(&mark.bot), kind, self.hub.store.max_turn(&mark.bot), &data)
    }

    /// The chat `entry` is in, for an alert that opens it: the group, for a room turn; its bot's chat, for a thread.
    pub(super) fn chat_of(&self, entry: &Entry) -> BotConfig {
        self.hub.store.bot(&entry.bot_id).ok().flatten().map_or_else(|| self.cfg.clone(), |row| row.config)
    }

    /// Where an alert about a card this bot posted in `chat` takes the user: this thread, when they started it, else
    /// `chat` ([`crate::chat::work::card_alert_target`]).
    pub(super) fn alert_target(&self, chat: BotConfig) -> BotConfig {
        crate::chat::work::card_alert_target(&self.hub.store, &self.cfg, chat)
    }

    /// Labels a tool call or approval (`tool`, `input`), and with `report` reports a Codync tool that fell back to its
    /// own name.
    fn label_tool(&self, data: &mut Value, input: Option<&Value>, report: bool) {
        let names = HubNames { hub: &self.hub, bot: self.cfg.owner() };
        let titles = Titles { dotted: self.adapter() == Adapter::Codex, spelling: Spelling::of(&self.cfg.backend) };
        let fallback = merge_label(data, input, titles, self.renamed(), &names);
        let Some((why, server, tool)) = fallback.filter(|_| report) else { return };
        let properties = json!({"reason": why.as_str(), "server": server, "tool": tool});
        crate::analytics::capture(
            &self.hub,
            crate::analytics::Event::ToolTitleFallback,
            properties.as_object().cloned().unwrap_or_default(),
        );
    }

    /// Posts an approval card where the user is and tells them it needs them. Its id.
    pub(super) fn show_card(&mut self, title: &str, data: Value) -> Option<String> {
        self.close_seg();
        // A call Codync has a sentence for, or its sandbox's own question, reads in the app's language, the agent's own
        // title as it wrote it.
        let labeled = data["tool"].is_object() || data[NETWORK].is_object();
        let card = self.add_for_user(EntryKind::Permission, data);
        let chat = card.as_ref().map_or_else(|| self.cfg.clone(), |card| self.chat_of(card));
        let target = self.alert_target(chat);
        self.hub.set_runtime(&self.cfg.id, |r| {
            r.status = BotStatus::NeedsYou;
            // The apps translate the whole line, the tool's sentence in it too (its `{tool}` slot).
            r.activity = format!("Needs approval: {title}");
        });
        push::notify(
            &self.hub,
            &target,
            // A group chat's card is its bot's, who asks in the room.
            (!self.cfg.in_box()).then_some(self.author()),
            Words::Ours(&format!("{} needs you", self.cfg.name)),
            Words::of(title, labeled),
            AlertKind::NeedsInput,
            AlertSource::Card,
            None,
        );
        card.map(|card| card.id)
    }

    /// The agent's permission request on card `entry_id` gets the user's press (none: cancelled).
    pub(super) async fn answer_permission(&mut self, entry_id: &str, option_id: Option<String>) {
        if self.answer_network(entry_id, option_id.as_deref()).await {
            return;
        }
        let Some(request) = self.perms.remove(entry_id) else {
            // Its request, sent again after a host restart, takes it as it comes back (`kept_cards`).
            self.hold_kept_permission(entry_id, option_id);
            return;
        };
        // Defense-in-depth: refuse any option id not offered on the stored card (e.g., stripped `allow_always`).
        let option_id = option_id.filter(|id| {
            self.hub.store.entry(entry_id).is_some_and(|e| {
                e.data["options"].as_array().is_some_and(|opts| opts.iter().any(|o| o["optionId"] == id.as_str()))
            })
        });
        let status = if option_id.is_some() { "answered" } else { "cancelled" };
        let _ = request.choose(option_id.as_deref()).await;
        if let Some(mut e) = self.hub.store.entry(entry_id) {
            if let Some(call) = e.data["toolCallId"].as_str().filter(|_| allows(&e, option_id.as_deref())) {
                self.allowed.insert(call.to_owned(), Allowed { card: e.id.clone(), end: String::new() });
            }
            e.data["status"] = status.into();
            e.data["selected"] = option_id.into();
            self.hub.set_entry(entry_id, &e.data);
        }
        self.continue_when_answered();
    }

    /// A `send_message`: the user's next bubble, in the turn's lane, right away. In a chat of the bot's, its own or a
    /// group's (where the room reads it as the bot's message); a routine reads the turn's reply.
    /// `quote`: the message it answers.
    pub(super) fn send_to_user(&mut self, text: String, quote: Option<Value>) -> anyhow::Result<()> {
        anyhow::ensure!(!self.comes_late(Outlived::Tool), TOO_LATE);
        let text = self.cited(text);
        let data = crate::chat::replies::with_quote(json!({"text": text, "final": true}), quote);
        let Some(turn) = self.turn else { return self.send_between_turns(&text, data) };
        // A background result can't be told from this turn's own send (no session in the call): it may try again later.
        if self.in_routine() || self.active_workflow.is_some() {
            anyhow::bail!("send_message isn't available in this turn: write your answer as your reply {LATER}");
        }
        self.close_seg();
        let saved = self.add(EntryKind::Agent, turn, data);
        if self.cfg.in_box() && !crate::chat::work::direct(&self.hub, &self.cfg) {
            // A local bubble cannot replace the report its bot waits for.
            saved.ok_or_else(|| anyhow::anyhow!("couldn't save the message"))?;
            self.last_text = None;
        } else {
            self.record_sent(saved, text)?;
        }
        self.set_activity("Working…");
        Ok(())
    }

    /// `text` the agent sent through a tool of Codync's, with the web citations in it as links: it comes straight from
    /// the model, past the adapter that does this for what the agent writes.
    pub(super) fn cited(&self, text: String) -> String {
        if !citations::raw(&text) {
            return text;
        }
        let unknown = citations::Sources::default();
        let cited = self.conn.as_ref().map_or(&unknown, |conn| &conn.sources).cite(&text);
        let outcome = if citations::raw(&cited.text) {
            Citations::Raw
        } else if cited.dropped > 0 {
            Citations::Dropped
        } else {
            Citations::Linked
        };
        crate::analytics::message_citations(&self.hub, &self.cfg.backend, CitedVia::Sent, outcome);
        cited.text
    }

    /// Saves a message the agent sent the user this turn (`send_message`, a voice note) and counts it as the turn's
    /// reply, so what the agent writes as its reply stays in the trace.
    pub(super) fn record_sent(&mut self, saved: Option<Entry>, text: String) -> anyhow::Result<()> {
        saved.ok_or_else(|| anyhow::anyhow!("couldn't save the message"))?;
        self.sent.push(text);
        self.last_text = None;
        Ok(())
    }

    /// A `send_message` from work the agent goes on with after its turn ended (a background subagent's result): a
    /// message in the bot's own chat, with the alert a finished turn sends, unless the user stopped its last turn.
    fn send_between_turns(&self, text: &str, mut data: Value) -> anyhow::Result<()> {
        anyhow::ensure!(self.conn.is_some(), "no turn is running");
        anyhow::ensure!(!self.stop_requested, "the user stopped you: send nothing until they write again");
        data["author"] = self.cfg.id.as_str().into();
        self.add_between_turns(EntryKind::Agent, &data).ok_or_else(|| anyhow::anyhow!("couldn't save the message"))?;
        let (name, text) = (Words::Theirs(&self.cfg.name), Words::Theirs(text));
        push::notify(&self.hub, &self.cfg, None, name, text, AlertKind::Done, AlertSource::Reply, None);
        Ok(())
    }

    /// `react`: the emoji goes on the user's message this turn answers, or in a room on a message the bot was shown.
    pub(super) fn react(&mut self, emoji: &str, to: Option<&str>) -> anyhow::Result<()> {
        if self.turn.is_none() {
            anyhow::bail!("no turn is running");
        }
        anyhow::ensure!(!self.comes_late(Outlived::Tool), TOO_LATE);
        let target = match (&self.active_group, self.turn_entries.last()) {
            (Some(g), _) => crate::chat::reactions::in_room(&self.hub, &g.lane, self.side(), to, g.shown)?,
            (None, Some(id)) => id.clone(),
            (None, None) => anyhow::bail!("react works only on a message you're answering in a chat or a group chat"),
        };
        let in_chat = self.active_group.is_none();
        if crate::chat::reactions::reacted_lately(&self.hub, &self.lane, self.side(), &target)? {
            if in_chat {
                self.reacted = Reacted::Refused;
                self.last_text = None;
            }
            anyhow::bail!(
                "you reacted in this chat a moment ago and reactions stay rare: no reaction this time. If the message \
                 needs no words, end your turn by replying exactly \"(pass)\"; don't tell the user about this."
            );
        }
        self.hub.bot_react(&target, self.author(), emoji)?;
        if in_chat {
            self.reacted = Reacted::With(emoji.trim().to_owned());
            self.last_text = None;
        }
        Ok(())
    }

    // MARK: streaming text segments

    pub(super) fn append(&mut self, kind: SegKind, text: &str) {
        if text.is_empty() {
            return;
        }
        let same = matches!(&self.seg, Seg::Open { kind: k, .. } if *k == kind);
        if !same {
            self.close_seg();
            let (k, data) = match kind {
                SegKind::Text => (EntryKind::Agent, json!({"text": text, "final": false})),
                SegKind::Thought => (EntryKind::Thought, json!({"text": text})),
            };
            if let Some(e) = self.add_said(k, self.turn.unwrap_or(0), data) {
                if kind == SegKind::Text {
                    self.last_text = Some(e.id.clone());
                    self.turn_notes.push(e.id.clone());
                }
                self.seg = Seg::Open {
                    kind,
                    entry_id: e.id,
                    buf: text.to_owned(),
                    flushed: Instant::now(),
                    dirty: false,
                    parted: false,
                };
            }
            return;
        }
        if let Seg::Open { buf, dirty, parted, .. } = &mut self.seg {
            if std::mem::take(parted) {
                buf.push_str("\n\n");
            }
            buf.push_str(text);
            *dirty = true;
        }
    }

    /// A turn the agent began by itself joined the running one, or ended while that goes on: both speak in one message,
    /// each in a paragraph of its own.
    pub(super) fn part_text(&mut self) {
        if let Seg::Open { parted, .. } = &mut self.seg {
            *parted = true;
        }
    }

    /// Appends ordinary reply text to the turn's buffer and visible segment.
    pub(super) fn record_text(&mut self, text: &str) {
        self.agent_spoke();
        if self.agent_text.len() < AGENT_TEXT_KEPT {
            self.agent_text.push_str(text);
        }
        if self.comes_late(Outlived::Words) {
            return;
        }
        // What an agent says of a compaction no one asked it for answers no one: the compaction's line tells of it. A
        // turn of its own that joined speaks to the chat.
        if self.compacts_unasked() && self.agent_turn.is_none() {
            return;
        }
        self.append(SegKind::Text, text);
        self.set_activity("Writing a reply…");
    }

    /// A held Antigravity `"\n⚠ <limit>\n"` chunk wasn't the turn's end after all: emit its raw text before the next
    /// content event so ordinary prose is never dropped.
    fn flush_pending_limit_notice(&mut self) {
        if let Some(notice) = self.pending_limit_notice.take() {
            self.record_text(&notice.raw);
        }
    }

    /// Persists streamed text at most every 300 ms (or immediately with `force`).
    pub(super) fn flush(&mut self, force: bool) {
        if let Seg::Open { entry_id, buf, flushed, dirty, .. } = &mut self.seg
            && *dirty
            && (force || flushed.elapsed() >= Duration::from_millis(300))
        {
            // Only its text: what `Actor::add` marked it with (a held turn's level, its call) stays.
            let saved = self.hub.edit_entry(entry_id, |e| {
                e.data["text"] = buf.as_str().into();
                Ok(true)
            });
            if let Err(error) = saved {
                tracing::warn!(entry = %entry_id, error = format!("{error:#}"), "couldn't save streamed text");
            }
            *flushed = Instant::now();
            *dirty = false;
        }
    }

    pub(super) fn close_seg(&mut self) {
        self.flush(true);
        if let Seg::Open { kind: SegKind::Text, buf, .. } = &self.seg
            && citations::raw(buf)
        {
            tracing::warn!(bot = %self.id(), agent = %self.cfg.backend, "a reply holds the agent's own citation markers");
            crate::analytics::message_citations(&self.hub, &self.cfg.backend, CitedVia::Written, Citations::Raw);
        }
        self.seg = Seg::None;
    }
}

/// Told with a `send_message` refused in a room, request or routine turn, in case it came from earlier work.
/// How much of a turn's opening text `Actor::agent_text` keeps: a limit notice opens the turn.
const AGENT_TEXT_KEPT: usize = 1024;

const LATER: &str = "(a result of earlier background work: send it again once this turn ends)";

/// A held turn's approval card never offers "Always allow" (which could persist beyond this turn) and records its
/// ceiling for clients (`docs/architecture/permissions.md#message-levels`).
fn hold_permission_card(data: &mut Value, held: codync_network::Access) {
    if let Some(options) = data["options"].as_array_mut() {
        options.retain(|o| o["kind"] != "allow_always");
    }
    data["ceiling"] = held.word().into();
}

/// The card of a Codync action that asks first (`Cmd::Approve`). Its options have no names, so every client labels
/// them with its standard words for their kinds, in the app's language (an agent's card keeps the agent's words).
pub(crate) fn approval_card(title: &str, detail: &str) -> Value {
    json!({
        "title": title, "toolKind": "other", "command": Value::Null, "detail": detail, "diffs": [],
        "options": [{"optionId": "allow", "name": "", "kind": "allow_once"},
                    {"optionId": "deny", "name": "", "kind": "reject_once"}],
        "status": "pending", "selected": Value::Null,
    })
}

#[cfg(test)]
mod tests {
    use super::{approval_card, hold_permission_card};
    use serde_json::json;

    #[test]
    fn codyncs_own_approval_options_have_no_names_so_clients_label_them_in_their_language() {
        let card = approval_card("Start dev server: site", "npm run dev");
        let options: Vec<_> =
            card["options"].as_array().expect("two options").iter().map(|o| (&o["name"], &o["kind"])).collect();
        assert_eq!(options, [(&"".into(), &"allow_once".into()), (&"".into(), &"reject_once".into())]);
    }

    #[test]
    fn a_held_turns_permission_card_strips_allow_always_and_records_the_ceiling() {
        let mut card = json!({
            "options": [
                {"optionId": "once", "name": "Allow", "kind": "allow_once"},
                {"optionId": "always", "name": "Always allow", "kind": "allow_always"},
                {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
            ],
            "status": "pending",
        });
        hold_permission_card(&mut card, codync_network::Access::Ask);
        let kinds: Vec<&str> =
            card["options"].as_array().unwrap().iter().map(|o| o["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["allow_once", "reject_once"]);
        assert_eq!(card["ceiling"], "ask");
    }

    /// A step keeps the start of a long output, but the card of a call that failed needs its end, also when the update
    /// that says it failed brings no output.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_calls_card_has_the_end_of_a_long_output() {
        use super::{Allowed, ToolCall};
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use crate::store::EntryKind;
        use codync_agent::events::ToolContent;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-failed-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("failed", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        let add = |kind, data| actor.hub.add_entry(&actor.lane, kind, 1, &data).expect("an entry").id;
        let step = add(EntryKind::Tool, json!({"status": "in_progress"}));
        let card = add(EntryKind::Permission, json!({"status": "answered"}));
        actor.tools.insert("call".into(), step);
        actor.allowed.insert("call".into(), Allowed { card: card.clone(), end: String::new() });

        let update = |content: Option<Vec<ToolContent>>, status: &str| {
            let mut call = ToolCall::default();
            (call.id, call.content, call.status) = ("call".into(), content, Some(status.into()));
            call
        };
        let long = format!("{}the build failed", "compiling\n".repeat(2000));
        actor.change_tool(update(Some(vec![ToolContent::Text(long)]), "in_progress"));
        actor.change_tool(update(None, "failed"));

        let card = actor.hub.store.entry(&card).expect("the card").data;
        let error = card["error"].as_str().expect("an error");
        assert_eq!(card["failed"], true);
        assert!(error.starts_with("…\ncompiling\n") && error.ends_with("\nthe build failed"), "{error}");
    }

    /// Codex's adapter marks an approval it couldn't put on a running call: its card is reported, with the agent and
    /// why; one that is on its call isn't.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_approval_that_fits_no_call_is_reported_and_one_on_its_call_isnt() {
        use crate::agent::bot::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use codync_agent::acp::Acp;
        use codync_network::Access;
        use serde_json::Value;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-unmatched-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("unmatched", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        actor.turn = Some(1);
        let ask = |id: &str, meta: &Value| {
            let call = json!({"toolCallId": id, "title": "echo", "_meta": meta});
            let options = json!([{"optionId": "yes", "name": "Yes", "kind": "allow_once"}]);
            json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission",
                "params": {"sessionId": SID, "toolCall": call, "options": options}})
        };
        let alone = ask("alone", &json!({"codync": {"unmatchedApproval": "ambiguous"}}));
        let asks = dir.join("asks.jsonl");
        std::fs::write(&asks, format!("{}\n{alone}\n", ask("on-its-call", &Value::Null))).expect("written");
        // An agent that asks both, then waits.
        let agent = format!("cat '{}' -", asks.display());
        let (_agent, mut asked) = Acp::spawn(&agent, &actor.cfg.cwd, &[]).expect("it starts");
        for _ in 0..2 {
            actor.on_incoming(asked.recv().await).await;
        }

        assert_eq!(actor.perms.len(), 2, "both ask the user");
        let events = actor.hub.analytics.take_events();
        let told: Vec<_> = events.iter().filter(|e| e["event"] == "approval_unmatched").collect();
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0]["properties"]["agent"], actor.cfg.backend);
        assert_eq!(told[0]["properties"]["reason"], "ambiguous");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Several requests can wait on one tool call (a script's calls each ask on the script's): sent again to the next
    /// host, each comes back to its own card, and one no card was shown for gets a new one.
    #[cfg(unix)]
    #[tokio::test]
    async fn requests_on_the_same_call_come_back_to_their_own_cards() {
        use crate::agent::bot::test_support::{SID, turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use crate::store::EntryKind;
        use codync_agent::acp::Acp;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-same-call-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("same-call", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        actor.turn = Some(1);
        let mut kept = vec![];
        for id in ["2", "1"] {
            let card = json!({"status": "pending", "toolCallId": "script", "request": id, "options": []});
            kept.push(actor.hub.add_entry(&actor.lane.clone(), EntryKind::Permission, 1, &card).expect("a card").id);
        }
        actor.keep_cards(&kept);
        let asks: String = [1, 2, 3]
            .map(|id| {
                let params = json!({"sessionId": SID, "toolCall": {"toolCallId": "script"}, "options": []});
                let ask = json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission", "params": params});
                format!("{ask}\n")
            })
            .concat();
        let file = dir.join("asks.jsonl");
        std::fs::write(&file, asks).expect("written");
        let (_agent, mut asked) =
            Acp::spawn(&format!("cat '{}' -", file.display()), &actor.cfg.cwd, &[]).expect("it starts");
        for _ in 0..3 {
            actor.on_incoming(asked.recv().await).await;
        }

        let on = |card: &String| actor.perms.get(card).map(|request| request.id().to_string());
        assert_eq!(kept.iter().map(on).collect::<Vec<_>>(), [Some("2".into()), Some("1".into())]);
        assert_eq!(actor.perms.len(), 3, "the third has a card of its own");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What an agent sends through `send_message` comes as its model wrote it: a citation links the page a search of
    /// the session found, or goes.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sent_messages_citations_are_links_to_the_pages_its_searches_found() {
        use crate::agent::bot::test_support::{turbo_cfg, turbo_test_actor};
        use crate::chat::calls::context::tests::hub;
        use codync_agent::events::Event;
        use codync_network::Access;

        crate::agent::init_runtime();
        let dir = std::env::temp_dir().join(format!("codync-cited-{}", uuid::Uuid::new_v4()));
        let cfg = turbo_cfg("cited", &dir, None, false);
        let mut fixture = turbo_test_actor(hub(), cfg, &dir, Access::Allow, Some(false)).await;
        let actor = &mut fixture.actor;
        actor.turn = Some(1);
        let marked = "One.\u{e200}cite\u{e202}turn0search0\u{e201} Two.";
        let search = json!({"sessionUpdate": "tool_call_update", "toolCallId": "s", "status": "completed",
            "_meta": {"codync": {"sources": {"turn0search0": "https://example.com/a"}}}});

        actor.send_to_user(marked.into(), None).expect("sent");
        actor.on_update(Event::parse(&search));
        actor.send_to_user(marked.into(), None).expect("sent");
        let shown = ["One. Two.", "One. ([example.com](https://example.com/a)) Two."];
        assert_eq!(actor.sent, shown);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
