import { LinkifyIt } from 'linkify-it'

/** A bare web address found in a reply's plain text: where it starts and ends, and the address itself. */
export type BareLink = { index: number; end: number; url: string; text: string }

/**
 * linkify-it for bare `http(s)` addresses only: no `www.` guesses, mail, IPs, `ftp:` or `//`. It leaves out the
 * trailing punctuation and unbalanced closing brackets that end a sentence (`see https://x.dev.` keeps its dot as
 * text), the GFM rule Android's commonmark autolink, Foundation's autolinks on iOS and the terminal's `linkify` follow too.
 */
const finder = new LinkifyIt({ fuzzyLink: false, fuzzyEmail: false, fuzzyIP: false }).add('ftp:', null).add('mailto:', null).add('//', null)

/**
 * The first bare address in `text` worth a link of its own, or null. `held` marks the characters that stand for
 * something else (`markdown-inline.ts`' code span placeholders): an address touching one, or sitting in an unparsed
 * `[..](..)`'s address, stays text, since it is only part of what the agent wrote there.
 */
export function firstBareLink(text: string, held: RegExp): BareLink | null {
  if (!/https?:\/\//i.test(text)) return null
  for (const m of finder.match(text) ?? []) {
    if (held.test(m.raw) || held.test(text[m.lastIndex] ?? '') || held.test(text[m.index - 1] ?? '')) continue
    if (text.startsWith('](', m.index - 2)) continue
    // GFM also leaves out a trailing `:`, `*`, `_` or `~` (`see https://x.dev: it…`), which linkify-it keeps.
    const raw = m.raw.replace(/[:*_~]+$/, '')
    return { index: m.index, end: m.index + raw.length, url: m.url.slice(0, m.url.length - (m.raw.length - raw.length)), text: raw }
  }
  return null
}
