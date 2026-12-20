//! The web citations Codex's models write into their text: U+E200 `cite`, then each source's id after U+E202
//! (`turn0search1`), then U+E201. Those ids mean something only inside the session (its searches' results name each
//! one's page), so nothing a person reads may hold them: a known id becomes a link to its page, an unknown one goes.
//! An address is never guessed from an id.

use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use url::Url;

/// What opens a citation.
const OPEN: &str = "\u{e200}cite\u{e202}";
const CLOSE: char = '\u{e201}';
const NEXT: char = '\u{e202}';
/// The longest a citation gets (a few ids of some 25 characters each): text that runs on past it isn't one.
const LONGEST: usize = 1024;

/// The pages a session's searches found, by the id a citation names them with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources(BTreeMap<String, String>);

impl Sources {
    /// The sources of a `webSearch` item's `results` (only Codex's own search names them; the model provider's
    /// doesn't).
    pub(super) fn of_item(item: &Value) -> Self {
        let results = item["results"].as_array().into_iter().flatten();
        Self(results.filter_map(|r| Some((r["ref_id"].as_str()?.to_owned(), r["url"].as_str()?.to_owned()))).collect())
    }

    /// As [`Sources::to_value`] wrote them.
    pub(crate) fn parse(sources: &Value) -> Self {
        let sources = sources.as_object().into_iter().flatten();
        Self(sources.filter_map(|(id, url)| Some((id.clone(), url.as_str()?.to_owned()))).collect())
    }

    pub(crate) fn to_value(&self) -> Value {
        self.0.iter().map(|(id, url)| (id.clone(), Value::from(url.as_str()))).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds `found`'s.
    pub fn extend(&mut self, found: Self) {
        self.0.extend(found.0);
    }

    /// `text` as a person reads it: each citation a link to its known pages in brackets, or gone when none is known.
    pub fn cite(&self, text: &str) -> Cited {
        let mut cited = Cited { text: String::with_capacity(text.len()), linked: 0, dropped: 0 };
        let mut rest = text;
        while let Some((before, ids, after)) = next(rest) {
            let links = self.links(ids);
            *(if links.is_empty() { &mut cited.dropped } else { &mut cited.linked }) += 1;
            cited.text.push_str(before);
            cited.text.push_str(&links);
            rest = after;
        }
        cited.text.push_str(rest);
        cited
    }

    /// The known pages among `ids` as ` ([example.com](https://example.com/a), …)`, each once.
    fn links(&self, ids: &str) -> String {
        let mut pages: Vec<Url> = Vec::new();
        for id in ids.split(NEXT) {
            let page = self.0.get(id).and_then(|url| Url::parse(url).ok());
            if let Some(page) = page.filter(|p| matches!(p.scheme(), "http" | "https") && !pages.contains(p)) {
                pages.push(page);
            }
        }
        let mut links = String::new();
        for page in &pages {
            let host = page.host_str().unwrap_or_default();
            let name = host.strip_prefix("www.").unwrap_or(host);
            // A bracket in the address would end the Markdown link.
            let address = page.as_str().replace('(', "%28").replace(')', "%29");
            let before = if links.is_empty() { " (" } else { ", " };
            let _ = write!(links, "{before}[{name}]({address})");
        }
        if !links.is_empty() {
            links.push(')');
        }
        links
    }
}

/// A text with its citations taken out of Codex's own form ([`Sources::cite`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cited {
    pub text: String,
    /// The citations that became links, and those whose pages aren't known.
    pub linked: usize,
    pub dropped: usize,
}

/// Whether `text` holds a citation as Codex wrote it.
pub fn raw(text: &str) -> bool {
    text.contains(OPEN)
}

/// The first citation of `text`: what comes before it, its ids, and the rest.
fn next(text: &str) -> Option<(&str, &str, &str)> {
    let mut from = 0;
    while let Some(at) = text[from..].find(OPEN).map(|at| from + at) {
        let ids = at + OPEN.len();
        if let Some(end) = text[ids..].find(CLOSE).filter(|end| *end <= LONGEST) {
            return Some((&text[..at], &text[ids..ids + end], &text[ids + end + CLOSE.len_utf8()..]));
        }
        from = ids;
    }
    None
}

/// Where a citation `text` ends in the middle of begins, if it does.
fn unfinished(text: &str) -> Option<usize> {
    let at = text.rfind('\u{e200}')?;
    let tail = &text[at..];
    let begun = OPEN.starts_with(tail) || (tail.starts_with(OPEN) && !tail.contains(CLOSE));
    (begun && tail.len() <= LONGEST).then_some(at)
}

/// Text that arrives in pieces, held back where a citation has begun until the rest of it is there.
#[derive(Debug, Default)]
pub(super) struct Streamed(String);

impl Streamed {
    /// What is ready to show once `delta` came.
    pub(super) fn push(&mut self, delta: &str, sources: &Sources) -> Option<String> {
        self.0.push_str(delta);
        let held = unfinished(&self.0).map(|at| self.0.split_off(at)).unwrap_or_default();
        let ready = std::mem::replace(&mut self.0, held);
        Some(sources.cite(&ready).text).filter(|t| !t.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sources() -> Sources {
        Sources::of_item(&json!({"type": "webSearch", "results": [
            {"type": "text_result", "ref_id": "turn0search0", "url": "https://www.example.com/a_(b)"},
            {"type": "text_result", "ref_id": "turn0search1", "url": "https://docs.rs/url"},
            {"type": "text_result", "ref_id": "turn0search2", "url": "https://docs.rs/url"},
            {"type": "text_result", "ref_id": "turn0view0", "url": "javascript:alert(1)"},
            {"type": "other"},
        ]}))
    }

    fn marker(ids: &[&str]) -> String {
        let ids: String = ids.iter().map(|id| format!("\u{e202}{id}")).collect();
        format!("\u{e200}cite{ids}\u{e201}")
    }

    #[test]
    fn a_citation_links_its_known_pages_and_leaves_without_one() {
        let cite = |ids: &[&str]| sources().cite(&format!("One.{} Two.", marker(ids))).text;
        assert_eq!(
            cite(&["turn0search0", "turn9view9", "turn0search1", "turn0search2"]),
            "One. ([example.com](https://www.example.com/a_%28b%29), [docs.rs](https://docs.rs/url)) Two."
        );
        assert_eq!(cite(&["turn968886319view0"]), "One. Two.");
        assert_eq!(cite(&["turn0view0"]), "One. Two.", "only a web page is linked");
        let both = sources().cite(&(marker(&["turn0search0"]) + &marker(&["turn9view9"])));
        assert_eq!((both.linked, both.dropped), (1, 1));
    }

    #[test]
    fn other_text_stays_as_it_is() {
        let plain = "[a](https://a.example) cite turn0search0 \u{e200}visualize\u{e202}x\u{e201}";
        assert_eq!(sources().cite(plain).text, plain);
        assert!(!raw(plain));
        assert!(raw(&marker(&["turn0search0"])));
        let long = format!("{OPEN}{}{CLOSE}", "x".repeat(LONGEST + 1));
        assert_eq!(sources().cite(&long).text, long);
    }

    #[test]
    fn a_citation_cut_across_pieces_is_shown_once_it_is_whole() {
        let text = format!("事實。{} Two.", marker(&["turn0search1"]));
        let mut streamed = Streamed::default();
        let shown: Vec<String> = text.chars().filter_map(|c| streamed.push(&c.to_string(), &sources())).collect();
        assert!(!shown.iter().any(|s| s.contains('\u{e200}') || s.contains("cite")), "{shown:?}");
        assert_eq!(shown.concat(), "事實。 ([docs.rs](https://docs.rs/url)) Two.");

        // Something else that opens the same way isn't held for long.
        let mut streamed = Streamed::default();
        assert_eq!(streamed.push("a\u{e200}", &sources()).as_deref(), Some("a"));
        assert_eq!(streamed.push("visualize", &sources()).as_deref(), Some("\u{e200}visualize"));
    }

    #[test]
    fn sources_come_back_as_they_were_written() {
        assert_eq!(Sources::parse(&sources().to_value()), sources());
        assert!(Sources::parse(&Value::Null).is_empty());
    }
}
