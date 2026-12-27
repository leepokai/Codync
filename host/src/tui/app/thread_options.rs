//! A thread page's permissions, Fast mode and summarize setting, changed from its keys as the phones change them in
//! its model panel (`setThreadOptions`, `chat::work::thread_options`): `m` its agent's next mode, `v` Fast mode on or
//! off, `c` the next summarize setting, `U` the bot's settings again where it keeps any of its own. With Thread settings
//! off the thread keeps them as its own; on, they are the bot's threads'. The chat never changes.

use serde_json::{Value, json};

use super::runs::{choices, step_compaction};
use super::{After, App, Permissions, WorkTask};
use crate::tui::l10n::tr;

impl App {
    /// The thread's permissions, Fast mode and summarize setting change here: on a host that takes them, for the
    /// user's own thread that says how it is approved (a plan thread's are Read only).
    pub(in crate::tui) fn thread_options_of<'a>(&self, task: &'a WorkTask) -> Option<&'a Permissions> {
        task.permissions.as_ref().filter(|_| self.thread_options && task.talk && !task.is_plan())
    }

    /// `m`: the next mode the thread's agent lists (loaded first when it hasn't come).
    pub(in crate::tui) fn next_thread_mode(&mut self, bot: &str, task: &str, p: &Permissions) {
        let scope_id = self
            .bots
            .get(bot)
            .and_then(|b| b.work.iter().find(|t| t.id == task))
            .and_then(|t| t.thread.as_deref())
            .unwrap_or(bot)
            .to_owned();
        self.want_models(&p.agent, p.login_profile.as_deref());
        self.want_scoped_modes(&scope_id, &p.agent, p.login_profile.as_deref());
        let (choices, selected) =
            self.choices_for(Some(&scope_id), &p.agent, p.login_profile.as_deref(), p.mode.as_deref());
        let next = &choices[super::cycle(selected, 1, choices.len())];
        let Some(mode) = next.mode.clone() else {
            self.flash("Loading…");
            return;
        };
        if p.mode.as_deref() == Some(mode.as_str()) {
            return;
        }
        let label = next.label.clone();
        self.set_thread_options(bot, task, json!({"mode": mode}));
        self.flash(&format!("{}: {label}", tr("Permissions")));
    }

    /// `v`: Fast mode on or off.
    pub(in crate::tui) fn toggle_thread_fast(&mut self, bot: &str, task: &str, p: &Permissions) {
        self.set_thread_options(bot, task, json!({"fastMode": !p.fast}));
        self.flash(&format!("{}: {}", tr("Fast mode"), tr(if p.fast { "Off" } else { "On" })));
    }

    /// `c`: the next summarize setting, the sizes of the bot's window too where the thread runs on its agent.
    pub(in crate::tui) fn next_thread_compaction(&mut self, bot: &str, task: &str, p: &Permissions) {
        let sizes = self.bots.get(bot).filter(|b| b.backend == p.agent).and_then(|b| b.compaction_sizes.as_ref());
        let next = step_compaction(choices(sizes), p.compaction.unwrap_or_default(), 1);
        self.set_thread_options(bot, task, json!({"compaction": next}));
        let label = crate::tui::view::compaction_label(next, None);
        self.flash(&format!("{}: {label}", tr("Summarize")));
    }

    /// `U`: what the thread keeps of its own goes; it runs as the bot's threads do.
    pub(in crate::tui) fn thread_follows_bot(&mut self, bot: &str, task: &str) {
        self.set_thread_options(bot, task, json!({"follow": true}));
        self.flash("Use the bot's settings");
    }

    fn set_thread_options(&self, bot: &str, task: &str, change: Value) {
        let mut body = json!({"botId": bot, "taskId": task});
        if let (Some(body), Value::Object(change)) = (body.as_object_mut(), change) {
            body.extend(change);
        }
        self.call("setThreadOptions", body, After::Nothing);
    }
}

#[cfg(test)]
mod tests {
    use super::super::{App, Msg, Overlay, next_request, recording_host};
    use crate::tui::manage::ThreadSheet;
    use crate::tui::net::Client;
    use crossterm::event::{KeyCode, KeyEvent};
    use serde_json::{Value, json};

    /// Bot `b` with task `t` (`permissions`), its thread page open.
    async fn page(options: bool, permissions: &Value) -> (App, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let (base, requests) = recording_host().await;
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(Client::new(&base, Some("token")), tx, String::new());
        app.thread_options = options;
        let task = json!({"id": "t", "title": "Fix", "status": "working", "thread": "th", "runsOn": "codex", "talk": true,
            "fastMode": false, "compaction": "off", "permissions": permissions});
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B", "backend": "claude",
            "work": [task]}})));
        let codex = json!({"modes": [{"id": "auto", "name": "Auto review"}, {"id": "read-only", "name": "Read-only"}]});
        app.modes.insert(("codex".into(), None), super::super::parse_modes(&codex));
        app.overlays.push(Overlay::Thread(ThreadSheet::new("b".into(), "t".into(), "th".into())));
        (app, requests)
    }

    /// The body of the next `setThreadOptions` call the host heard.
    async fn options_body(requests: &mut tokio::sync::mpsc::UnboundedReceiver<String>) -> String {
        loop {
            let request = next_request(requests).await;
            if request.starts_with("POST /api/setThreadOptions ") {
                return request.rsplit("\r\n").next().unwrap_or_default().to_owned();
            }
        }
    }

    #[tokio::test]
    async fn a_thread_page_changes_its_permissions_fast_mode_and_summarize_then_follows_the_bot() {
        let (mut app, mut requests) = page(true, &json!({"mode": "auto", "own": true})).await;
        for (c, body) in [
            ('m', r#"{"botId":"b","taskId":"t","mode":"read-only"}"#),
            ('v', r#"{"botId":"b","taskId":"t","fastMode":true}"#),
            ('c', r#"{"botId":"b","taskId":"t","compaction":"early"}"#),
            ('U', r#"{"botId":"b","taskId":"t","follow":true}"#),
        ] {
            app.on_key(KeyEvent::from(KeyCode::Char(c)));
            assert_eq!(options_body(&mut requests).await, body, "{c}");
        }
    }

    #[tokio::test]
    async fn only_a_host_with_thread_options_changes_them_and_u_only_where_the_thread_keeps_its_own() {
        let (app, _requests) = page(false, &json!({"mode": "auto"})).await;
        let task = app.bots["b"].work.first().cloned().expect("its task");
        assert!(app.thread_options_of(&task).is_none(), "an older host shows them only");
        let (app, _requests) = page(true, &json!({"mode": "auto"})).await;
        let p = app.thread_options_of(&task).expect("changed here");
        assert!(!p.own, "following the bot's: no U");
    }

    #[tokio::test]
    async fn a_thread_page_requests_and_cycles_bot_scoped_turbo_without_polluting_shared_modes() {
        let (mut app, mut requests) = page(true, &json!({"mode": "auto"})).await;
        let antigravity = json!({"modes": [{"id": "default", "name": "Default"}, {"id": "auto", "name": "Auto"}]});
        app.modes.insert(("antigravity".into(), None), super::super::parse_modes(&antigravity));
        let task = json!({"id": "t2", "title": "Agy", "status": "working", "thread": "th-agy",
            "runsOn": "antigravity", "talk": true, "fastMode": false, "compaction": "off",
            "permissions": {"mode": "auto"}});
        app.on_msg(Msg::Event(json!({"type": "bot", "bot": {"id": "b", "name": "B", "backend": "antigravity",
            "work": [task]}})));
        let sheet_task = app.bots["b"].work[0].clone();
        app.overlays.clear();
        app.open_thread("b", &sheet_task);

        let mut scoped_req = None;
        for _ in 0..4 {
            let req = next_request(&mut requests).await;
            if req.starts_with("POST /api/agentModels") && req.contains(r#""botId":"th-agy""#) {
                scoped_req = Some(req);
                break;
            }
        }
        assert!(scoped_req.is_some(), "open_thread must request botId-scoped agentModels for the thread");

        let scoped = json!({"modes": [{"id": "default", "name": "Default"}, {"id": "auto", "name": "Auto"}, {"id": "bypassPermissions", "name": "Turbo"}]});
        app.on_sheet_reply(
            crate::tui::manage::Reply::ScopedModes(("th-agy".into(), "antigravity".into(), None)),
            Ok(scoped),
        );
        assert!(
            !app.modes[&("antigravity".into(), None)].iter().any(|m| m.id == "bypassPermissions"),
            "shared modes must stay clean"
        );

        app.on_key(KeyEvent::from(KeyCode::Char('m')));
        assert_eq!(options_body(&mut requests).await, r#"{"botId":"b","taskId":"t2","mode":"bypassPermissions"}"#);
    }
}
