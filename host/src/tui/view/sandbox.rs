//! The bot form's sandbox fields: the lines under what holds the bot, and how a folder shows.

use ratatui::style::Style;

use super::super::app::{App, Bot, SandboxFolder};
use super::super::l10n::tr;
use super::forms::folder_name;
use super::style::theme;

/// Under what holds the bot, while Codync's sandbox does: what it doesn't limit yet, and what this computer can't
/// enforce.
pub(super) fn lines(app: &App, bot: &Bot) -> Vec<(String, Style)> {
    let t = theme();
    if bot.held_by_codync().is_none() {
        return Vec::new();
    }
    let mut lines = vec![(tr("The network isn't limited yet.").into_owned(), t.secondary)];
    if !app.sandbox_gaps.is_empty() {
        let gaps: Vec<_> = app.sandbox_gaps.iter().map(|gap| tr(gap)).collect();
        lines.push((format!("{}: {}", tr("Partly supported"), gaps.join("; ")), t.amber));
    }
    lines
}

/// "app · Project"; the bot's own folder by what it is.
pub(super) fn folder_label(folder: &SandboxFolder) -> String {
    match folder.kind.as_str() {
        "own" => tr("Bot's folder").into_owned(),
        "project" => format!("{} · {}", folder_name(&folder.path), tr("Project")),
        _ => folder_name(&folder.path),
    }
}
