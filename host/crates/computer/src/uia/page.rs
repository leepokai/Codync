//! Which of the controls around the focused one are web pages, by what each says of itself in UI Automation.

use anyhow::{Result, ensure};

/// The browser engines, by the framework UI Automation names. Other apps call their text areas documents too, whose
/// value is whatever text is in them, never an address.
const WEB_ENGINES: [&str; 2] = ["Chrome", "Gecko"];

/// What a control is, by the type UI Automation gives it and where it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Document,
    /// Text is typed in it, so its value is that text.
    Field,
    /// The app's window. Firefox's has the address of the browser's own interface as its value.
    Window,
    Other,
}

/// The address of the web page a control is, `None` when it is no page. A page may give itself another role, and with
/// it another type than `document`, but never a field's, so any other control whose value is an address counts as one,
/// the focused one too. A browser's document without an address fails. `value` is asked only of a control that may be a
/// page.
pub(super) fn address(framework: &str, kind: Kind, value: impl FnOnce() -> Result<String>) -> Result<Option<String>> {
    if !WEB_ENGINES.contains(&framework) || matches!(kind, Kind::Field | Kind::Window) {
        return Ok(None);
    }
    let value = value()?;
    let document = kind == Kind::Document;
    ensure!(!document || !value.is_empty(), "the page doesn't say its address");
    Ok((document || has_scheme(&value)).then_some(value))
}

/// Whether `value` begins as an address does (`https:`, `about:`, `data:`).
fn has_scheme(value: &str) -> bool {
    value.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    })
}

#[cfg(test)]
mod tests {
    use super::Kind::{Document, Field, Other, Window};
    use super::*;

    /// Firefox's window, the last control going up from a field in it.
    const FIREFOX: (&str, Kind, &str) = ("Gecko", Window, "chrome://browser/content/browser.xhtml");

    /// The pages around the focused control, from it and those going up from it: framework, kind, value.
    fn pages(controls: &[(&str, Kind, &str)]) -> Result<Vec<String>> {
        let mut pages = Vec::new();
        for (framework, kind, value) in controls {
            pages.extend(address(framework, *kind, || Ok((*value).to_owned()))?);
        }
        Ok(pages)
    }

    #[test]
    fn firefoxs_pages_are_found_whatever_role_they_have() {
        // As Firefox shows a page in another; with a role of its own the inner one is no document.
        for kind in [Document, Other] {
            let around = [
                ("Gecko", Field, "me@example.com"),
                ("Gecko", kind, "https://login.example.com/frame.html"),
                ("Gecko", Other, ""),
                ("Gecko", Document, "https://example.com/"),
                ("Gecko", Other, ""),
                FIREFOX,
            ];
            let both = ["https://login.example.com/frame.html", "https://example.com/"];
            assert_eq!(pages(&around).unwrap(), both);
            assert_eq!(pages(&around[1..]).unwrap(), both, "a page that has the focus itself counts too");
        }
    }

    #[test]
    fn what_is_typed_in_a_field_is_no_page() {
        for typed in ["https://example.com/", "at: 10:30"] {
            assert_eq!(pages(&[("Gecko", Field, typed), ("Gecko", Other, ""), FIREFOX]).unwrap(), [""; 0]);
            // A combo box around its text field has the same text.
            let page = "https://github.com/login";
            let around = [("Chrome", Field, typed), ("Chrome", Field, typed), ("Chrome", Document, page)];
            assert_eq!(pages(&around).unwrap(), [page]);
        }
    }

    #[test]
    fn any_address_around_the_field_counts() {
        for page in
            ["https://github.com/login", "about:srcdoc", "data:text/html,<input>", "moz-extension://1f2e/a.html"]
        {
            assert_eq!(pages(&[("Chrome", Field, ""), ("Chrome", Other, page)]).unwrap(), [page]);
        }
        for value in ["", "me@example.com", "3", ": a", "Pick one: a or b"] {
            assert!(pages(&[("Chrome", Field, ""), ("Chrome", Other, value)]).unwrap().is_empty(), "{value:?}");
        }
    }

    #[test]
    fn a_browsers_document_without_an_address_cant_be_checked() {
        assert!(pages(&[("Chrome", Field, ""), ("Chrome", Document, "")]).is_err());
    }

    #[test]
    fn a_text_editors_document_is_no_page() {
        let around = [("Win32", Document, "https://github.com/login"), ("Win32", Window, "")];
        assert!(pages(&around).unwrap().is_empty(), "its value is its text");
    }
}
