//! How the terminal shows a bot's fallback chain (`agent::fallback`): the agent it's on, and each step's state.

use std::borrow::Cow;

use super::super::app::{App, Bot, WorkTask};
use super::time::now_ms;
use super::usage::when_future;
use crate::agent::fallback::Reason;
use crate::store::Fallback;
use crate::tui::l10n::{fill, tr};

/// A step's agent, login and model: "Claude Code (Work) · default".
pub(in crate::tui) fn step_label(app: &App, f: &Fallback) -> String {
    let agent = app.agent_name(&f.backend);
    let agent = f
        .login_profile
        .as_deref()
        .map_or(agent.clone(), |id| format!("{agent} ({})", app.login_profile_name(&f.backend, id)));
    format!("{agent} · {}", f.model.as_deref().unwrap_or("default"))
}

/// Fallback `i` of `bot`'s chain: "1 Codex · gpt-5.5 (in use)", "2 Claude Code (Work) · default (Usage resets 15:00)".
/// `chat`: of the chat's own chain, whose step the bot is on (Advisor mode's threads each run their own).
pub(in crate::tui) fn step_item(app: &App, bot: Option<&Bot>, i: usize, f: &Fallback, chat: bool) -> String {
    let login_profile = f.login_profile.as_deref();
    let item = format!("{} {}", i + 1, step_label(app, f));
    if chat
        && bot.is_some_and(|b| {
            b.agent_step.as_deref() == Some(f.backend.as_str()) && b.step_login_profile.as_deref() == login_profile
        })
    {
        format!("{item} (in use)")
    } else if let Some(note) = bot.and_then(|b| rest_note(b, &f.backend, login_profile)) {
        format!("{item} ({note})")
    } else {
        item
    }
}

/// A resting login's state, in the interface language: "Usage resets 15:00" or "Resting until 15:00".
pub(in crate::tui) fn rest_note(bot: &Bot, agent: &str, login_profile: Option<&str>) -> Option<String> {
    let rest = bot.rests(agent, login_profile, now_ms())?;
    Some(fill(&tr(rest_phrase(rest.reason)), &[("time", &when_future(rest.until))]))
}

/// A resting login's phrase before it's translated.
pub(in crate::tui) fn rest_phrase(reason: Reason) -> &'static str {
    if reason == Reason::UsageLimit { "Usage resets {time}" } else { "Resting until {time}" }
}

/// The Settings page's line while the bot runs on a fallback, in the interface language: "Using Codex until Claude
/// Code resets at 15:00" on a usage limit, "Using Codex while Claude Code is signed out" on another rest. A login on a
/// login profile goes by it too ("Claude Code (Work)"), and so does the computer's own when both are the same agent.
/// The phrase is translated before the names go in, so a login profile named "Work while traveling" stays whole.
pub(in crate::tui) fn using_line(app: &App, bot: &Bot) -> Option<String> {
    let step = bot.agent_step.as_deref()?;
    let same = step == bot.backend;
    let own = login_name(app, &bot.backend, bot.login_profile.as_deref(), same);
    let using = login_name(app, step, bot.step_login_profile.as_deref(), same);
    let rest = bot.rests(&bot.backend, bot.login_profile.as_deref(), now_ms());
    let time = rest.map(|r| when_future(r.until)).unwrap_or_default();
    Some(fill(&tr(&using_phrase(rest.map(|r| r.reason))), &[("to", &using), ("own", &own), ("time", &time)]))
}

/// A login on a fallback's title: its agent, by its login profile when it runs on one, and by the default one when
/// the other login of the title is the same agent ("Claude Code (Work)", "Claude Code (Default login profile)").
fn login_name(app: &App, agent: &str, login_profile: Option<&str>, same: bool) -> String {
    let on = login_profile
        .map(|id| app.login_profile_name(agent, id))
        .or_else(|| same.then(|| app.default_login_profile_name(agent)));
    on.map_or_else(|| app.agent_name(agent), |on| format!("{} ({on})", app.agent_name(agent)))
}

/// A chat or a thread on a fallback: the login it runs `on`, the `head` it fell back from, how long that rests and why
/// (`None`: it doesn't, or the host didn't say), and whether the head is back (`back`).
pub(in crate::tui) struct OnStep<'a> {
    pub on: (&'a str, Option<&'a str>),
    pub head: (&'a str, Option<&'a str>),
    pub rest: Option<(i64, Reason)>,
    pub back: bool,
}

/// The chat's or a thread's title while it runs on a fallback, in the interface language, worded like the other apps'
/// message box: "↪ Using Codex: Claude Code reached its usage limit, resets 15:00", "↪ Using Codex while Claude Code is
/// signed out", "↪ Codex" (no rest known); once the head rests no more, "Claude Code has recovered; your next message
/// goes back to it".
pub(in crate::tui) fn step_title(app: &App, step: &OnStep<'_>) -> String {
    let same = step.on.0 == step.head.0;
    let own = login_name(app, step.head.0, step.head.1, same);
    if step.back {
        return fill(&tr("{own} has recovered; your next message goes back to it"), &[("own", &own)]);
    }
    let to = login_name(app, step.on.0, step.on.1, same);
    let note = match step.rest {
        Some((until, Reason::UsageLimit)) => fill(
            &tr("Using {to}: {own} reached its usage limit, resets {time}"),
            &[("to", &to), ("own", &own), ("time", &when_future(until))],
        ),
        Some((_, reason)) => fill(&tr(&using_phrase(Some(reason))), &[("to", &to), ("own", &own)]),
        None => to,
    };
    format!("↪ {note}")
}

/// Bot `bot`'s chat title while it runs on a fallback ([`step_title`]); none on its own agent.
pub(in crate::tui) fn chat_step_title(app: &App, bot: &Bot) -> Option<String> {
    let step = bot.agent_step.as_deref()?;
    let rest = bot.rests(&bot.backend, bot.login_profile.as_deref(), now_ms()).map(|r| (r.until, r.reason));
    let on = OnStep {
        on: (step, bot.step_login_profile.as_deref()),
        head: (&bot.backend, bot.login_profile.as_deref()),
        rest,
        back: bot.head_back,
    };
    Some(step_title(app, &on))
}

/// A thread's page title while its thread runs on a fallback ([`step_title`]); none on its own.
pub(in crate::tui) fn thread_step_title(app: &App, task: &WorkTask) -> Option<String> {
    let f = task.fallback.as_ref()?;
    let on = OnStep {
        on: (&f.agent, f.login_profile.as_deref()),
        head: (&f.head_agent, f.head_login_profile.as_deref()),
        rest: f.head_rest.filter(|(until, _)| *until > now_ms()),
        back: f.head_back,
    };
    Some(step_title(app, &on))
}

/// The Settings page line's phrase before it's translated, for why the bot's own login rests (none: it can't answer);
/// only a usage limit gives a reset time.
pub(in crate::tui) fn using_phrase(rest: Option<Reason>) -> Cow<'static, str> {
    match rest {
        Some(Reason::UsageLimit) => Cow::Borrowed("Using {to} until {own} resets at {time}"),
        rest => Cow::Owned(format!("Using {{to}} while {{own}} {}", rest.map_or("can't answer", Reason::phrase))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::test_app;
    use serde_json::json;

    #[tokio::test]
    async fn the_line_tells_two_logins_of_one_agent_apart() {
        let mut app = test_app();
        app.backends = vec![
            json!({"id": "claude", "name": "Claude Code", "loginProfiles": [{"id": "a1", "name": "Work"}]}),
            json!({"id": "codex", "name": "Codex"}),
        ];
        let line = |step| {
            let bot = json!({"id": "b", "name": "B", "backend": "claude", "agentStep": step});
            using_line(&app, &Bot::parse(&bot).expect("a bot"))
        };
        assert_eq!(
            line(json!({"agent": "claude", "loginProfile": "a1"})).as_deref(),
            Some("Using Claude Code (Work) while Claude Code (Default login profile) can't answer")
        );
        assert_eq!(line(json!({"agent": "codex"})).as_deref(), Some("Using Codex while Claude Code can't answer"));
    }

    #[tokio::test]
    async fn the_chat_and_a_thread_title_say_what_they_run_on_and_when_the_head_is_back() {
        let mut app = test_app();
        app.backends = vec![json!({"id": "claude", "name": "Claude Code"}), json!({"id": "codex", "name": "Codex"})];
        let soon = now_ms() + 3_600_000;
        let chat = |step: serde_json::Value, resting: serde_json::Value| {
            let bot = json!({"id": "b", "name": "B", "backend": "claude", "agentStep": step, "resting": resting});
            chat_step_title(&app, &Bot::parse(&bot).expect("a bot"))
        };
        let limit = json!([{"agent": "claude", "until": soon, "reason": "usageLimit"}]);
        let title = chat(json!({"agent": "codex"}), limit).expect("on a fallback");
        assert_eq!(title, format!("↪ Using Codex: Claude Code reached its usage limit, resets {}", when_future(soon)));
        let signed_out = json!([{"agent": "claude", "until": soon, "reason": "signedOut"}]);
        assert_eq!(
            chat(json!({"agent": "codex"}), signed_out).as_deref(),
            Some("↪ Using Codex while Claude Code is signed out")
        );
        let model_only = json!([{"agent": "claude", "until": soon, "reason": "usageLimit", "model": "fable"}]);
        assert_eq!(
            chat(json!({"agent": "codex"}), model_only).as_deref(),
            Some("↪ Codex"),
            "one model's rest isn't the login's"
        );
        assert_eq!(
            chat(json!({"agent": "codex", "headBack": true}), json!([])).as_deref(),
            Some("Claude Code has recovered; your next message goes back to it")
        );
        let bot = Bot::parse(&json!({"id": "b", "name": "B", "backend": "claude"})).expect("a bot");
        assert!(chat_step_title(&app, &bot).is_none(), "on its own agent");

        let task = |fallback: serde_json::Value| {
            WorkTask::parse(&json!({"id": "t", "status": "working", "fallback": fallback})).expect("a task")
        };
        let on = task(json!({"step": 1, "agent": "codex", "head": {"agent": "claude"},
            "headRest": {"until": soon, "reason": "usageLimit"}, "headBack": false}));
        assert_eq!(
            thread_step_title(&app, &on),
            Some(format!("↪ Using Codex: Claude Code reached its usage limit, resets {}", when_future(soon)))
        );
        let back = task(json!({"step": 1, "agent": "codex", "head": {"agent": "claude"}, "headBack": true}));
        assert_eq!(
            thread_step_title(&app, &back).as_deref(),
            Some("Claude Code has recovered; your next message goes back to it")
        );
        assert!(thread_step_title(&app, &task(serde_json::Value::Null)).is_none());
    }

    #[tokio::test]
    async fn only_a_usage_limit_gives_the_line_a_reset_time() {
        let mut app = test_app();
        app.backends = vec![json!({"id": "claude", "name": "Claude Code"}), json!({"id": "codex", "name": "Codex"})];
        let line = |reason: &str| {
            let rest = json!({"agent": "claude", "until": now_ms() + 3_600_000, "reason": reason});
            let bot = json!({"id": "b", "name": "B", "backend": "claude", "agentStep": {"agent": "codex"}, "resting": [rest]});
            using_line(&app, &Bot::parse(&bot).expect("a bot")).expect("on a fallback")
        };
        assert!(line("usageLimit").starts_with("Using Codex until Claude Code resets at "));
        for reason in ["signedOut", "rateLimited", "outOfCredits", "overloaded", "notStarting"] {
            assert!(!line(reason).contains("resets"), "{reason}");
        }
        assert_eq!(line("signedOut"), "Using Codex while Claude Code is signed out");
    }
}
