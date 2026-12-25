//! A terminal can choose a file or URL and color mode without pretending to render a bitmap.
use super::{Fields, Input, Submit};
use crate::tui::app::Editor;
use crate::tui::l10n::tr;

pub fn icon_fields(target: String) -> Fields {
    Fields {
        title: "Custom icon".into(),
        note: format!(
            "{} {}",
            tr("PNG, JPEG, WebP up to 5 MiB; SVG up to 256 KiB."),
            tr(
                "The apps show the image; terminals keep the dotted character. Leave it empty to change only the colors."
            )
        ),
        choices: vec!["Original".into(), "Tint icon".into(), "Use default".into()],
        choice: 0,
        inputs: vec![Input {
            name: "source".into(),
            label: "Image URL".into(),
            secret: false,
            required: false,
            multiline: false,
            placeholder: "File path or https://…".into(),
            ed: Editor::default(),
        }],
        cursor: 0,
        error: None,
        saving: false,
        submit: Submit::Icon(target),
    }
}
