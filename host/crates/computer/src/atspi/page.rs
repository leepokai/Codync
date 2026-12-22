//! What a document says of itself on the accessibility bus.

use anyhow::{Result, ensure};
use std::collections::HashMap;

/// The address of the web page a document is, among its `attributes`: `DocURL` from Firefox, `URI` from Chromium and
/// other browsers. `None` for a document that is no web page: an office app's, or a window of Firefox's own, which is
/// one at a `chrome:` address. A page may give itself any role, so its address is what tells; one whose role does say
/// it's a page (`page_role`) but that has no address fails.
pub(super) fn address(attributes: &HashMap<String, String>, page_role: bool) -> Result<Option<&str>> {
    let address = ["DocURL", "URI"].iter().find_map(|name| attributes.get(*name)).map(String::as_str);
    let address = address.filter(|address| !address.is_empty() && !address.starts_with("chrome:"));
    ensure!(address.is_some() || !page_role, "the web page doesn't say its address");
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "https://github.com/login";

    fn said(attributes: &[(&str, &str)], page_role: bool) -> Result<Option<String>> {
        let attributes = attributes.iter().map(|&(name, value)| (name.to_owned(), value.to_owned())).collect();
        Ok(address(&attributes, page_role)?.map(str::to_owned))
    }

    #[test]
    fn a_pages_address_is_read_from_each_browser_whatever_its_role() {
        let firefox = [("DocURL", PAGE), ("DocType", "html"), ("MimeType", "text/html")];
        let chromium = [("DocType", "html"), ("Title", "Sign in"), ("URI", PAGE)];
        for page_role in [true, false] {
            assert_eq!(said(&firefox, page_role).unwrap().as_deref(), Some(PAGE));
            assert_eq!(said(&chromium, page_role).unwrap().as_deref(), Some(PAGE));
        }
    }

    #[test]
    fn a_document_without_a_web_address_is_no_page_unless_its_role_says_so() {
        let firefoxs_own = [("DocURL", "chrome://browser/content/browser.xhtml")];
        let chromiums_own = [("DocType", ""), ("Title", ""), ("URI", "")];
        for attributes in [&firefoxs_own[..], &chromiums_own, &[]] {
            assert_eq!(said(attributes, false).unwrap(), None);
            assert!(said(attributes, true).is_err(), "a page that can't be checked");
        }
    }
}
