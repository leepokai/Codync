//! The new bot dialog: the bot's face in its color, a name, then color and shape.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use super::super::app::{COLORS, NewBot, NewBotField, SHAPES};
use super::super::l10n::tr;
use super::super::md::width as w;
use super::avatar::{Mood, braille, large};
use super::buffer::put_line;
use super::buffer::{centered, frame_box, put, rput, u};
use super::overlay::input_line;
use super::style::{bot_color, theme};

pub(super) fn new_bot_view(buf: &mut Buffer, area: Rect, n: &NewBot) {
    let t = theme();
    // The apps' 9 × 9 face where the terminal has the rows for it, else the roster's two-line one.
    let tall = area.height >= 22;
    let r = centered(area, 56, if tall { 20 } else { 18 });
    let inner = frame_box(buf, r, t.text, t.panel, Some((tr("New bot").as_ref(), t.text)));
    let mid = |width: usize| inner.x + inner.width.saturating_sub(u(width)) / 2;
    let (shape, color) = (SHAPES[n.shape], COLORS[n.color]);
    let (face, top) = if tall {
        (large(shape, color, Mood::Idle), inner.y + 1)
    } else {
        (braille(shape, color, Mood::Idle, 0.0, 2), inner.y + 3)
    };
    for (y, row) in (top..).zip(face) {
        put_line(buf, mid(row.width()), y, inner.width, &row.patch_style(t.panel));
    }
    let below = if tall { 2 } else { 0 };
    // Left empty, the host names the bot after its first conversations.
    let placeholder = "Name your bot";
    let shown = if n.name.text.is_empty() { placeholder } else { n.name.text.as_str() };
    let name_w = u(w(shown) + 1).min(inner.width);
    let y = inner.y + 9 + below;
    let field = Rect::new(mid(usize::from(name_w)), y, name_w, 1);
    input_line(buf, field, y, &n.name, placeholder, n.field == NewBotField::Name, false);
    // ‹ › mark the row the arrows change.
    let label = |f: NewBotField| if n.field == f { t.bold } else { t.secondary }.patch(t.panel);
    let on_color = n.field == NewBotField::Color;
    // The label column holds "Color" in any language, and at least "Shape ".
    let color = tr("Color");
    let label_w = u((w(&color) + 1).max(6));
    // Label, "‹ ", the swatches (2 cells and a gap each), then "›".
    let x0 = mid(usize::from(label_w) + 2 + COLORS.len() * 3 + 1);
    let y = inner.y + 11 + below;
    put(buf, x0, y, label_w, &color, label(NewBotField::Color));
    let mut x = x0 + label_w;
    x = put(buf, x, y, 2, if on_color { "‹ " } else { "  " }, label(NewBotField::Color));
    for (ci, c) in COLORS.iter().enumerate() {
        let s = if t.color { Style::default().bg(bot_color(c)) } else { t.text };
        let mark = if ci == n.color { "◆ " } else { "  " };
        x = put(buf, x, y, 2, mark, s.fg(t.on_color)) + 1;
    }
    put(buf, x, y, 1, if on_color { "›" } else { " " }, label(NewBotField::Color));
    let shape = SHAPES[n.shape];
    let shape = if n.field == NewBotField::Shape { format!("‹ {shape} ›") } else { format!("  {shape}") };
    put(buf, x0, y + 1, label_w, "Shape", label(NewBotField::Shape));
    let x = x0 + label_w;
    put(buf, x, y + 1, u(w(&shape)), &shape, label(NewBotField::Shape));
    let by = inner.bottom() - 1;
    if let Some(e) = &n.error {
        put(buf, inner.x, by - 1, inner.width, e, t.red.patch(t.panel));
    }
    let create = if n.saving.is_some() { " … Saving " } else { " ↵ Create " };
    let x = put(buf, inner.x, by, 14, create, t.btn_primary) + 1;
    put(buf, x, by, 12, " esc Cancel ", t.text.patch(t.btn).add_modifier(Modifier::BOLD));
    let hint = if n.field == NewBotField::Name { "tab color and shape" } else { "←→ change · tab next" };
    rput(buf, inner.right(), by, hint, t.dim.patch(t.panel));
}

#[cfg(test)]
mod tests {
    use super::super::super::app::Editor;
    use super::super::super::l10n::set_language;
    use super::*;

    /// The color row's cells in a 60-column terminal `height` rows tall, the new bot dialog on its color field.
    fn color_row_in(language: &str, height: u16) -> Vec<String> {
        let area = Rect::new(0, 0, 60, height);
        let mut buf = Buffer::empty(area);
        let n = NewBot {
            name: Editor::default(),
            color: 0,
            shape: 0,
            field: NewBotField::Color,
            error: None,
            saving: None,
        };
        let previous = set_language(language);
        new_bot_view(&mut buf, area, &n);
        set_language(previous);
        // Tall enough for the 9 × 9 face the rows sit two lower.
        let y = if height >= 22 { centered(area, 56, 20).y + 14 } else { centered(area, 56, 18).y + 12 };
        (area.left()..area.right()).map(|x| buf[(x, y)].symbol().to_owned()).collect()
    }

    fn color_row(language: &str) -> Vec<String> {
        color_row_in(language, 22)
    }

    #[test]
    fn a_short_terminal_keeps_every_row_with_the_two_line_face() {
        let row = color_row_in("en", 20);
        assert_eq!(row.iter().position(|cell| cell == "‹"), Some(15));
    }

    fn arrow_x(language: &str) -> Option<usize> {
        color_row(language).iter().position(|cell| cell == "‹")
    }

    #[test]
    fn the_color_row_keeps_its_column_in_every_language() {
        assert_eq!(arrow_x("en"), Some(15));
        for language in ["es", "de", "ja", "zh-Hant"] {
            assert_eq!(arrow_x(language), Some(15), "{language}");
        }
    }

    #[test]
    fn a_long_translation_widens_the_label_column() {
        assert!(color_row("fr").concat().contains("Couleur ‹"));
    }
}
