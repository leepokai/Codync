//! A plan thread's plan, over its thread sheet: one version as Markdown, which version of how many and when it was
//! saved, and the keys that step through the versions.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::super::app::App;
use super::super::l10n::{fill, keys, tr};
use super::super::manage::{PlanFetched, PlanRead, PlanSheet};
use super::super::md::{self, truncate};
use super::buffer::{centered, frame_box, hline, put_keys, put_line, u};
use super::style::theme;
use super::time::when;

/// Which version shows of how many, and when it was saved: "v2 of 3 · saved 14:02".
fn version_line(read: &PlanRead) -> String {
    let of = fill(
        &tr("v{version} of {count}"),
        &[("version", &read.version.to_string()), ("count", &read.versions.len().max(1).to_string())],
    );
    let saved = when(read.saved_at);
    if saved.is_empty() { of } else { format!("{of} · {}", fill(&tr("saved {time}"), &[("time", &saved)])) }
}

/// The sheet's keys: the arrows only where there is a version that way.
fn plan_keys(read: Option<&PlanRead>) -> String {
    let at = read.and_then(|r| r.versions.iter().position(|v| v.version == r.version));
    let older = read.zip(at).is_some_and(|(r, at)| at + 1 < r.versions.len());
    let newer = at.is_some_and(|at| at > 0);
    let keys = [older.then_some("← older"), newer.then_some("→ newer"), Some("r refresh · ↑↓ scroll · esc back")];
    keys.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

pub(super) fn plan(buf: &mut Buffer, area: Rect, app: &App, p: &PlanSheet) {
    let t = theme();
    let r = centered(area, 96, area.height.saturating_sub(4));
    let thread = app.task_of(&p.bot, &p.task).map_or_else(String::new, |task| task.title.clone());
    let title = if thread.is_empty() {
        tr("Plan").into_owned()
    } else {
        format!("{} · {}", tr("Plan"), truncate(&thread, 60))
    };
    let inner = frame_box(buf, r, t.text, t.panel, Some((&title, t.text)));
    if inner.height < 6 {
        return;
    }
    let read = match &p.fetched {
        PlanFetched::Loaded(read) => Some(read),
        _ => None,
    };
    hline(buf, inner.x, inner.bottom() - 2, inner.width, t.dim.patch(t.panel));
    put_keys(buf, inner.x + 1, inner.bottom() - 1, inner.width - 1, &plan_keys(read), t.dim.patch(t.panel));

    let body = Rect::new(inner.x, inner.y, inner.width, inner.height - 2);
    let width = usize::from(body.width);
    let lines: Vec<Line<'static>> = match &p.fetched {
        PlanFetched::Loading => vec![Line::from(Span::styled(format!(" {}", tr("Loading…")), t.dim))],
        PlanFetched::NoPlan => vec![Line::from(Span::styled(format!(" {}", tr("No plan saved yet")), t.dim))],
        PlanFetched::Failed(e) => {
            vec![Line::from(Span::styled(format!(" {} · {}", tr(e), keys("r try again")), t.red))]
        }
        PlanFetched::Loaded(read) => {
            let mut lines =
                vec![Line::from(Span::styled(format!(" {}", version_line(read)), t.secondary)), Line::default()];
            lines.extend(md::render(&read.text, width, 1));
            lines
        }
    };
    let h = usize::from(body.height);
    let max = lines.len().saturating_sub(h);
    p.max_scroll.set(max);
    p.page.set(h);
    for (i, l) in lines.iter().skip(p.scroll.min(max)).take(h).enumerate() {
        put_line(buf, body.x, body.y + u(i), body.width, l);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::PlanDoc;

    fn read(version: i64, of: &[i64]) -> PlanRead {
        let versions = of.iter().map(|&v| PlanDoc { version: v, title: String::new(), saved_at: 0 }).collect();
        PlanRead { version, title: "Login".into(), text: String::new(), saved_at: 0, versions }
    }

    #[test]
    fn the_keys_offer_only_the_versions_there_are() {
        assert_eq!(plan_keys(Some(&read(3, &[3, 2, 1]))), "← older · r refresh · ↑↓ scroll · esc back");
        assert_eq!(plan_keys(Some(&read(2, &[3, 2, 1]))), "← older · → newer · r refresh · ↑↓ scroll · esc back");
        assert_eq!(plan_keys(Some(&read(1, &[3, 2, 1]))), "→ newer · r refresh · ↑↓ scroll · esc back");
        assert_eq!(plan_keys(None), "r refresh · ↑↓ scroll · esc back", "loading: no versions yet");
        assert_eq!(version_line(&read(2, &[3, 2, 1])), "v2 of 3");
    }
}
