//! What a web page says of itself on the accessibility bus.

use std::collections::HashMap;

/// The address among a page's document attributes: `DocURL` from Firefox, `URI` from Chromium and other browsers.
pub(super) fn address(attributes: &HashMap<String, String>) -> Option<&str> {
    ["DocURL", "URI"].iter().find_map(|name| attributes.get(*name)).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pages_address_is_read_from_each_browser() {
        let page = "https://github.com/login";
        for (browser, attributes, expected) in [
            ("Firefox", vec![("DocURL", page), ("DocType", "html"), ("MimeType", "text/html")], Some(page)),
            ("Chromium", vec![("DocType", "html"), ("Title", "Sign in"), ("URI", page)], Some(page)),
            ("a document without one", vec![("DocType", "html"), ("Title", page)], None),
        ] {
            let said = attributes.into_iter().map(|(name, value)| (name.to_owned(), value.to_owned())).collect();
            assert_eq!(address(&said), expected, "{browser}");
        }
    }
}
