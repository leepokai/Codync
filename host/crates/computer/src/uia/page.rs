//! Which of the controls around the focused one are web pages, by what each says of itself in UI Automation.

use anyhow::{Result, ensure};

/// The browser engines, by the framework UI Automation names. Other apps call their text areas documents too, whose
/// value is whatever text is in them, never an address.
const WEB_ENGINES: [&str; 2] = ["Chrome", "Gecko"];

/// Where a control is, going up from the focused one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// The focused control itself, whose value is what is typed in it.
    Field,
    /// Between the field and its window.
    Between,
    /// The app's window. Firefox's has the address of the browser's own interface as its value.
    Window,
}

/// The address of the web page a control is, `None` when it is no page. A page may give itself any role, and with it
/// another type than `document`, so any control between the field and its window whose value is an address counts as
/// one. A browser's document without an address fails. `value` is asked only of a control that may be a page.
pub(super) fn address(
    framework: &str,
    document: bool,
    place: Place,
    value: impl FnOnce() -> Result<String>,
) -> Result<Option<String>> {
    if !WEB_ENGINES.contains(&framework) || !(document || place == Place::Between) {
        return Ok(None);
    }
    let value = value()?;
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
    use super::*;

    /// The pages around a field, from the controls going up from it: framework, whether it's a document, value.
    fn pages(controls: &[(&str, bool, &str)]) -> Result<Vec<String>> {
        let mut pages = Vec::new();
        for (i, (framework, document, value)) in controls.iter().enumerate() {
            let place = match i {
                0 => Place::Field,
                i if i + 1 == controls.len() => Place::Window,
                _ => Place::Between,
            };
            pages.extend(address(framework, *document, place, || Ok((*value).to_owned()))?);
        }
        Ok(pages)
    }

    #[test]
    fn firefoxs_pages_are_found_whatever_role_they_have() {
        // As Firefox shows a page in another; with a role of its own the inner one is no document.
        for document in [true, false] {
            let around = [
                ("Gecko", false, "me@example.com"),
                ("Gecko", document, "https://login.example.com/frame.html"),
                ("Gecko", false, ""),
                ("Gecko", true, "https://example.com/"),
                ("Gecko", false, ""),
                ("Gecko", false, "chrome://browser/content/browser.xhtml"),
            ];
            assert_eq!(pages(&around).unwrap(), ["https://login.example.com/frame.html", "https://example.com/"]);
        }
    }

    #[test]
    fn a_browsers_own_field_is_in_no_page() {
        let around = [
            ("Gecko", false, "https://example.com/"),
            ("Gecko", false, ""),
            ("Gecko", false, "chrome://browser/content/browser.xhtml"),
        ];
        assert_eq!(pages(&around).unwrap(), [""; 0]);
    }

    #[test]
    fn any_address_around_the_field_counts() {
        for page in
            ["https://github.com/login", "about:srcdoc", "data:text/html,<input>", "moz-extension://1f2e/a.html"]
        {
            let around = [("Chrome", false, ""), ("Chrome", false, page), ("Win32", false, "")];
            assert_eq!(pages(&around).unwrap(), [page]);
        }
        for value in ["", "me@example.com", "3", ": a", "Pick one: a or b"] {
            let around = [("Chrome", false, ""), ("Chrome", false, value), ("Win32", false, "")];
            assert!(pages(&around).unwrap().is_empty(), "{value:?}");
        }
    }

    #[test]
    fn a_browsers_document_without_an_address_cant_be_checked() {
        assert!(pages(&[("Chrome", false, ""), ("Chrome", true, ""), ("Win32", false, "")]).is_err());
    }

    #[test]
    fn a_text_editors_document_is_no_page() {
        let around = [("Win32", true, "https://github.com/login"), ("Win32", false, "")];
        assert!(pages(&around).unwrap().is_empty(), "its value is its text");
    }
}
