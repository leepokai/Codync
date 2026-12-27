import Foundation

/// Bare web addresses in a reply: Foundation's Markdown parser already links them (its GFM autolinks:
/// trailing punctuation and unbalanced closing brackets left out, nothing in code or a link's label,
/// and the whole address even with `_` or `*` in it), as the desktop's linkify-it, Android's commonmark
/// autolink and the terminal's `linkify` find them. `MarkdownText.inline` keeps only the web ones.
enum MarkdownBareLinks {
    /// Whether `url` is an address `source` writes out bare rather than as a Markdown link (`[label](url)`,
    /// `<url>` or a reference definition), so a tap counts as `bare_url` rather than `markdown`.
    static func isBare(_ url: URL, in source: String) -> Bool {
        let address = url.absoluteString
        return !["](\(address)", "](<\(address)", "<\(address)>", "]: \(address)"].contains(where: source.contains)
    }
}
