//! Project agent settings: the read-only lines under the bot form's switch, and what the chat's offer says.

use ratatui::style::Style;

use super::super::app::{Answer, App, Bot, Entry, FileStatus, Group, ProjectFile, ProjectSettings};
use super::super::l10n::tr;
use super::style::theme;

/// Whether the switch is on.
pub(super) fn on(s: &ProjectSettings) -> bool {
    s.state == Answer::On
}

/// The most group rows under the switch: the form is 42 rows and scrolls by field, so a project with dozens of
/// groups shows the first and how many more. The files themselves are on their own sheet (Enter).
const GROUP_ROWS: usize = 12;

/// The lines under the switch: what it does, the project, then one line per group (its agent, category and a summary
/// of its statuses; `!` and amber on one with a problem), up to [`GROUP_ROWS`] and "and N more".
pub(super) fn detail_lines(app: &App, s: &ProjectSettings) -> Vec<(String, Style)> {
    let t = theme();
    let name = std::path::Path::new(&s.project)
        .file_name()
        .map_or_else(|| s.project.clone(), |n| n.to_string_lossy().into_owned());
    let mut lines = vec![
        (tr("Use the project's agent settings in the chat").into_owned(), t.text),
        (tr("From {name}").replace("{name}", &name), t.secondary),
    ];
    let groups = s.groups("");
    for group in groups.iter().take(GROUP_ROWS) {
        let (mark, style) = if group.has_problem() { ("!", t.amber) } else { ("▸", t.text) };
        lines.push((format!("{mark} {}  {}", group_title(app, group), group.summary()), style));
    }
    if groups.len() > GROUP_ROWS {
        lines.push((tr("and {count} more").replace("{count}", &(groups.len() - GROUP_ROWS).to_string()), t.dim));
    }
    lines
}

/// "Claude Code · Skills".
pub(super) fn group_title(app: &App, group: &Group<'_>) -> String {
    format!("{} · {}", app.agent_name(group.agent), tr(group.category.label()))
}

/// What a file needs or carries, on the lines under it: the fix for an untrusted project, `.mcp.json`'s error or its
/// servers.
pub(super) fn file_notes(file: &ProjectFile) -> Vec<(String, Style)> {
    let t = theme();
    let mut lines = Vec::new();
    if file.status == FileStatus::Untrusted {
        let fix = tr("Open the project once with Codex and trust it; Codync then trusts the bot's folder too.");
        lines.push((fix.into_owned(), t.dim));
    }
    if let Some(error) = &file.error {
        lines.push((error.clone(), t.red));
    } else if !file.servers.is_empty() {
        let servers: Vec<String> = file
            .servers
            .iter()
            .map(|server| match server.renamed() {
                Some(name) => format!("{} · {}", server.name, tr("runs as {name}").replace("{name}", name)),
                None => server.name.clone(),
            })
            .collect();
        lines.push((servers.join(", "), t.dim));
    }
    lines
}

/// How a file reaches the chat.
pub(super) fn status_label(file: &ProjectFile) -> String {
    match file.status {
        FileStatus::Linked => tr("Linked").into_owned(),
        FileStatus::Layered => match &file.at {
            Some(at) => format!("{} · {at}", tr("Under the bot's own")),
            None => tr("Under the bot's own").into_owned(),
        },
        FileStatus::Kept => tr("Not used: the bot has its own").into_owned(),
        FileStatus::Untrusted => tr("Codex doesn't trust this project yet").into_owned(),
        FileStatus::Failed => tr("Couldn't link it").into_owned(),
        FileStatus::Unknown => String::new(),
    }
}

/// What follows an offer's text in the chat: its keys while it's open, else the answer written into it.
pub(super) fn offer_hint(b: &Bot, e: &Entry) -> Option<String> {
    e.project_offer()?;
    if b.offer_open(e) {
        return Some(format!(" · p {} · n {}", tr("use project settings"), tr("not now")));
    }
    let answer = if e.project_answer()? {
        tr("Using the project's agent settings")
    } else {
        tr("Not using the project's agent settings")
    };
    Some(format!(" · {answer}"))
}

#[cfg(test)]
mod tests {
    use super::super::super::app::{Overlay, test_app};
    use super::*;
    use serde_json::json;

    /// An app with bot `b` on `/code/app`, whose answer is `state`.
    fn app(state: &str) -> App {
        let mut app = test_app();
        app.projects = true;
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "projects": ["/code/app"],
            "projectSettings": {"project": "/code/app", "state": state, "files": [
                {"path": "CLAUDE.md", "agent": "claude", "status": "layered", "at": ".claude/CLAUDE.md"},
                {"path": "AGENTS.md", "agent": "codex", "status": "kept"},
                {"path": ".codex/config.toml", "agent": "codex", "status": "untrusted"},
                {"path": ".mcp.json", "agent": "claude", "status": "linked",
                 "servers": [{"name": "db", "as": "db"}, {"name": "memory", "as": "project-memory"}]},
                {"path": ".cursor/mcp.json", "agent": "cursor", "status": "linked", "error": "bad JSON"}]}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        app
    }

    fn notice(answer: Option<&str>) -> Entry {
        let mut data =
            json!({"text": "Use the project's agent settings?", "style": "info", "projectSettings": "/code/app"});
        if let Some(answer) = answer {
            data["projectSettingsAnswer"] = answer.into();
        }
        Entry::parse(&json!({"id": "n", "botId": "b", "seq": 1, "kind": "notice", "data": data})).expect("an entry").1
    }

    #[test]
    fn the_field_shows_a_line_per_group_with_its_summary_and_marks_problems() {
        let app = app("on");
        let s = app.bots["b"].project_settings.clone().expect("settings");
        let lines = detail_lines(&app, &s);
        let text: Vec<String> = lines.iter().map(|(l, _)| l.clone()).collect();
        let agent = |id: &str| app.agent_name(id);
        // From an older host: no categories, so each agent's files are one "Files" group.
        assert_eq!(
            text,
            [
                "Use the project's agent settings in the chat".to_owned(),
                "From app".to_owned(),
                format!("▸ {} · Files  1 linked · 1 under the bot's own", agent("claude")),
                format!("! {} · Files  1 not used · 1 not trusted", agent("codex")),
                format!("! {} · Files  1 linked", agent("cursor")),
            ]
        );
        let t = theme();
        let styles: Vec<Style> = lines.iter().skip(2).map(|(_, s)| *s).collect();
        assert_eq!(styles, [t.text, t.amber, t.amber], "a group with a problem in amber");
    }

    #[test]
    fn a_file_notes_its_fix_servers_or_error() {
        let app = app("on");
        let s = app.bots["b"].project_settings.clone().expect("settings");
        let notes = |path: &str| -> Vec<String> {
            let file = s.files.iter().find(|f| f.path == path).expect("the file");
            file_notes(file).into_iter().map(|(l, _)| l).collect()
        };
        assert_eq!(
            notes(".codex/config.toml"),
            ["Open the project once with Codex and trust it; Codync then trusts the bot's folder too."]
        );
        assert_eq!(notes(".mcp.json"), ["db, memory · runs as project-memory"]);
        assert_eq!(notes(".cursor/mcp.json"), ["bad JSON"]);
        assert_eq!(notes("AGENTS.md").len(), 0);
        let layered = s.files.iter().find(|f| f.path == "CLAUDE.md").expect("the file");
        assert_eq!(status_label(layered), "Under the bot's own · .claude/CLAUDE.md");
    }

    #[test]
    fn an_offer_shows_its_keys_while_open_and_its_answer_after() {
        let app = app("ask");
        let b = &app.bots["b"];
        assert_eq!(offer_hint(b, &notice(None)).as_deref(), Some(" · p use project settings · n not now"));
        assert_eq!(offer_hint(b, &notice(Some("on"))).as_deref(), Some(" · Using the project's agent settings"));
        assert_eq!(offer_hint(b, &notice(Some("off"))).as_deref(), Some(" · Not using the project's agent settings"));
        let other = Entry::parse(&json!({"id": "x", "botId": "b", "seq": 2, "kind": "notice", "data": {"text": "hi"}}));
        assert!(offer_hint(b, &other.expect("an entry").1).is_none());

        let mut app = app;
        app.entries.entry("b".into()).or_default().insert(1, notice(None));
        let chat = super::super::transcript::build_chat(&app, &app.bots["b"], 120);
        let text = chat.lines.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
        assert!(text.contains("Use the project's agent settings? · p use project settings · n not now"), "{text}");
    }

    #[tokio::test]
    async fn the_form_draws_the_switch_and_its_files_under_projects() {
        let mut app = app("on");
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = super::super::super::app::FIELDS
            .iter()
            .position(|x| *x == super::super::super::app::Field::ProjectSettings)
            .expect("the field");
        app.overlays.push(Overlay::Form(f));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 60)).expect("terminal");
        terminal.draw(|frame| super::super::draw(frame, &mut app)).expect("draw the form");
        let drawn: String = terminal.backend().buffer().content().iter().map(ratatui::buffer::Cell::symbol).collect();
        for shown in [
            "Project agent settings ◉ On   ○ Off",
            "Use the project's agent settings in the chat",
            "From app",
            "Live links: edits in the project",
            "↵ files",
            "Enter lists the files",
        ] {
            assert!(drawn.contains(shown), "{shown}: {drawn}");
        }
    }

    #[tokio::test]
    async fn a_project_with_many_groups_keeps_the_form_in_its_box() {
        let mut app = app("on");
        // Forty skills are one group; fourteen agents' skills are fourteen.
        let files: Vec<serde_json::Value> = (0..40)
            .map(|n| {
                json!({"path": format!(".claude/skills/skill-{n:02}"), "name": format!("skill-{n:02}"),
                       "agent": format!("agent-{:02}", n % 14), "category": "skills", "status": "linked"})
            })
            .collect();
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "projects": ["/code/app"],
            "projectSettings": {"project": "/code/app", "state": "on", "files": files}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        let s = app.bots["b"].project_settings.clone().expect("settings");
        let lines: Vec<String> = detail_lines(&app, &s).into_iter().map(|(l, _)| l).collect();
        assert_eq!(lines.len(), 2 + GROUP_ROWS + 1, "{lines:?}");
        assert_eq!(lines[2], "▸ agent-00 · Skills  3 linked");
        assert_eq!(lines.last().map(String::as_str), Some("and 2 more"));
        app.selected = Some("b".into());
        app.edit_bot();
        let Some(Overlay::Form(mut f)) = app.overlays.pop() else { panic!("the editor opens") };
        f.field = super::super::super::app::FIELDS
            .iter()
            .position(|x| *x == super::super::super::app::Field::ProjectSettings)
            .expect("the field");
        app.overlays.push(Overlay::Form(f));
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 42)).expect("terminal");
        terminal.draw(|frame| super::super::draw(frame, &mut app)).expect("draw the form");
        let buffer = terminal.backend().buffer();
        let rows: Vec<String> = (0..buffer.area.height)
            .map(|y| (0..buffer.area.width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect();
        let drawn = rows.join("\n");
        for shown in [
            "Project agent settings ◉ On   ○ Off",
            "agent-11 · Skills",
            "and 2 more",
            "Live links: edits in the project",
        ] {
            assert!(drawn.contains(shown), "{shown}: {drawn}");
        }
        let help = rows.iter().position(|r| r.contains("Live links")).expect("the help");
        let more = rows.iter().position(|r| r.contains("and 2 more")).expect("the count");
        assert!(more < help, "the groups stay above the help: {drawn}");
    }
}
