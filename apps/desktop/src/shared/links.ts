/** Whether a link opens anywhere (web or mail): a path or other address on the computer stays plain text (#779). URL schemes ignore case. */
export const isWebLink = (url: string) => /^(https?|mailto):/i.test(url)

/**
 * What a bare `http(s)` URL in a reply looks like: the scan ends at whitespace, `<`, a backtick or a quote.
 * Only a glued ASCII letter or digit keeps it plain (`xhttps://…` is a word, not a URL); glued CJK or
 * punctuation links, as Android's autolink library treats them — CJK prose doesn't space before a URL.
 */
export const bareLinkPattern = /(?<![A-Za-z0-9])https?:\/\/[^\s<>"`]+/iu

/** Whether a scanned bare URL has a host worth opening: a letter, digit or `[` (IPv6) right after `//`. */
export const isBareWebUrl = (url: string) => /^https?:\/\/[\p{L}\p{N}\[]/iu.test(url)

/** The punctuation prose never intends as part of a URL, however legal inside one (the GFM autolink rule). */
const trailingPunctuation = new Set([...'?!.,:;*_~\''])

/**
 * How much of a greedily scanned bare URL is the URL itself: trailing punctuation and closing
 * brackets the URL doesn't open stay outside (`https://en.wikipedia.org/wiki/A_(b)` keeps its
 * balanced final `)`, `https://x.com).` keeps neither). Mirrored in iOS `MarkdownBareLinks` and
 * the terminal's `bare_url_len`.
 */
export function bareUrlLength(scanned: string): number {
  const counts = countBrackets(scanned)
  const count = (char: string) => counts.get(char) ?? 0
  let end = scanned.length
  for (;;) {
    const before = end
    while (end > 0 && trailingPunctuation.has(scanned[end - 1])) end--
    while (end > 0 && scanned[end - 1] === '>') end--
    for (const [open, close] of ['()', '[]', '{}']) {
      while (end > 0 && scanned[end - 1] === close && count(close) > count(open)) {
        counts.set(close, count(close) - 1)
        end--
      }
    }
    if (end === before) return end
  }
}

function countBrackets(text: string): Map<string, number> {
  const counts = new Map<string, number>()
  for (const char of text) {
    if ('()[]{}'.includes(char)) counts.set(char, (counts.get(char) ?? 0) + 1)
  }
  return counts
}
