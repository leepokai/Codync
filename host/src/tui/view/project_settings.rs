//! Project agent settings: the read-only lines under the bot form's switch, and what the chat's offer says.

use ratatui::style::Style;

use super::super::app::{Answer, App, Bot, Entry, FileStatus, ProjectFile, ProjectSettings};
use super::super::l10n::tr;
use super::style::theme;

/// Whether the switch is on.
pub(super) fn on(s: &ProjectSettings) -> bool {
    s.state == Answer::On
}

/// The most rows the files take under the switch: the form is 42 rows and scrolls by field, so a project with
/// dozens of skills shows the first and how many more.
const FILE_ROWS: usize = 12;

/// The lines under the switch: what it does, the project, then each file with its agent and status, and what it needs
/// or carries, up to [`FILE_ROWS`] and "and N more".
pub(super) fn detail_lines(app: &App, s: &ProjectSettings) -> Vec<(String, Style)> {
    let t = theme();
    let name = std::path::Path::new(&s.project)
        .file_name()
        .map_or_else(|| s.project.clone(), |n| n.to_string_lossy().into_owned());
    let mut lines = vec![
        (tr("Use the project's agent settings in the chat").into_owned(), t.text),
        (tr("From {name}").replace("{name}", &name), t.secondary),
    ];
    let mut rows = 0;
    for (shown, file) in s.files.iter().enumerate() {
        let file_lines = file_lines(app, file);
        let more = s.files.len() - shown;
        // The last row says how many are left, unless this is the last file and fits.
        let room = if more == 1 { FILE_ROWS } else { FILE_ROWS - 1 };
        if rows + file_lines.len() > room {
            lines.push((tr("and {count} more").replace("{count}", &more.to_string()), t.dim));
            break;
        }
        rows += file_lines.len();
        lines.extend(file_lines);
    }
    lines
}

/// One file's lines: its status, then what it needs or carries.
fn file_lines(app: &App, file: &ProjectFile) -> Vec<(String, Style)> {
    let t = theme();
    let agent = app.agent_name(&file.agent);
    let style = if matches!(file.status, FileStatus::Untrusted | FileStatus::Failed) { t.amber } else { t.text };
    let mut lines = vec![(format!("{}  {agent}  {}", file.path, status_label(file)), style)];
    if file.status == FileStatus::Untrusted {
        let fix = tr("Open the project once with Codex and trust it; Codync then trusts the bot's folder too.");
        lines.push((format!("  {fix}"), t.dim));
    }
    if let Some(error) = &file.error {
        lines.push((format!("  {error}"), t.red));
    } else if !file.servers.is_empty() {
        let servers: Vec<String> = file
            .servers
            .iter()
            .map(|server| match server.renamed() {
                Some(name) => format!("{} · {}", server.name, tr("runs as {name}").replace("{name}", name)),
                None => server.name.clone(),
            })
            .collect();
        lines.push((format!("  {}", servers.join(", ")), t.dim));
    }
    lines
}

/// How a file reaches the chat.
fn status_label(file: &ProjectFile) -> String {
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
    fn the_files_say_how_each_reaches_the_chat() {
        let app = app("on");
        let s = app.bots["b"].project_settings.clone().expect("settings");
        let lines: Vec<String> = detail_lines(&app, &s).into_iter().map(|(l, _)| l).collect();
        let agent = |id: &str| app.agent_name(id);
        assert_eq!(
            lines,
            [
                "Use the project's agent settings in the chat".to_owned(),
                "From app".to_owned(),
                format!("CLAUDE.md  {}  Under the bot's own · .claude/CLAUDE.md", agent("claude")),
                format!("AGENTS.md  {}  Not used: the bot has its own", agent("codex")),
                format!(".codex/config.toml  {}  Codex doesn't trust this project yet", agent("codex")),
                "  Open the project once with Codex and trust it; Codync then trusts the bot's folder too.".to_owned(),
                format!(".mcp.json  {}  Linked", agent("claude")),
                "  db, memory · runs as project-memory".to_owned(),
                format!(".cursor/mcp.json  {}  Linked", agent("cursor")),
                "  bad JSON".to_owned(),
            ]
        );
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
        ] {
            assert!(drawn.contains(shown), "{shown}: {drawn}");
        }
    }

    #[tokio::test]
    async fn a_project_with_many_skills_keeps_the_form_in_its_box() {
        let mut app = app("on");
        let skills: Vec<serde_json::Value> = (0..40)
            .map(|n| json!({"path": format!(".claude/skills/skill-{n:02}"), "agent": "claude", "status": "linked"}))
            .collect();
        let bot = json!({"id": "b", "name": "B", "backend": "claude", "projects": ["/code/app"],
            "projectSettings": {"project": "/code/app", "state": "on", "files": skills}});
        app.bots.insert("b".into(), Bot::parse(&bot).expect("a bot"));
        let s = app.bots["b"].project_settings.clone().expect("settings");
        let lines: Vec<String> = detail_lines(&app, &s).into_iter().map(|(l, _)| l).collect();
        assert_eq!(lines.len(), 2 + FILE_ROWS, "{lines:?}");
        assert_eq!(lines.last().map(String::as_str), Some("and 29 more"));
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
        for shown in
            ["Project agent settings ◉ On   ○ Off", "skill-00", "and 29 more", "Live links: edits in the project"]
        {
            assert!(drawn.contains(shown), "{shown}: {drawn}");
        }
        let help = rows.iter().position(|r| r.contains("Live links")).expect("the help");
        let more = rows.iter().position(|r| r.contains("and 29 more")).expect("the count");
        assert!(more < help, "the files stay above the help: {drawn}");
    }
}
