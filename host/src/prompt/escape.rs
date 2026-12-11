//! Escaping what goes inside a tag. Outside words lose only what could pass for one of Codync's own tags, so pasted
//! HTML, XML and code (`<div>`, `Vec<T>`) reach the agent as they were written.

use super::Tag;
use std::borrow::Cow;

/// `text` with every `<` that opens or closes one of Codync's tags written `&lt;`: outside words can't end the tag
/// they sit in or pass for Codync's own. Matched loosely (any case, `-` for `_`, spaces after `<` or `</`), the way a
/// model would still read it as the tag.
pub fn data(text: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut copied = 0;
    for (at, _) in text.match_indices('<') {
        if names_ours(&text[at + 1..]) {
            out.push_str(&text[copied..at]);
            out.push_str("&lt;");
            copied = at + 1;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

/// An attribute's value, for between double quotes: quotes, `<`, `&` and line breaks as entities.
pub fn attribute(value: &str) -> Cow<'_, str> {
    if !value.contains(['"', '<', '>', '&', '\n', '\r']) {
        return Cow::Borrowed(value);
    }
    let mut out = String::with_capacity(value.len() + 8);
    for c in value.chars() {
        match c {
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

/// Whether `rest`, the text after a `<`, starts with the name of one of Codync's tags (opening or closing).
fn names_ours(rest: &str) -> bool {
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('/').unwrap_or(rest).trim_start().as_bytes();
    Tag::ALL.iter().any(|tag| {
        let name = tag.name().as_bytes();
        rest.len() >= name.len()
            && rest.iter().zip(name).all(|(&got, &want)| same(got, want))
            && !rest.get(name.len()).is_some_and(|&next| next.is_ascii_alphanumeric() || next == b'_' || next == b'-')
    })
}

/// A byte of a tag name as a model would read it: any case, `-` for `_`.
fn same(got: u8, want: u8) -> bool {
    got.eq_ignore_ascii_case(&want) || (got == b'-' && want == b'_')
}
