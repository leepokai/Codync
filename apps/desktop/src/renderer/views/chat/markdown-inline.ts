import { firstBareLink } from './bare-links.ts'

/** A piece of a Markdown line: plain text, a code span, or a styled run of pieces (`Markdown.tsx` draws them). */
export type Inline =
  | string
  | { kind: 'code'; text: string }
  | { kind: 'strong' | 'em' | 'strike'; children: Inline[] }
  | { kind: 'link'; url: string; children: Inline[]; bare?: true }

/** Private-use characters around a code span's index while the emphasis around it is read: no Markdown marker, and not
 * a word character. */
const CODE_OPEN = ''
const CODE_CLOSE = ''
const CODE_SLOT = new RegExp(`${CODE_OPEN}(\\d+)${CODE_CLOSE}`)
const CODE_MARK = new RegExp(`[${CODE_OPEN}${CODE_CLOSE}]`)

/** Inline Markdown: `code`, **bold**, *italic*, ~~strike~~, [links](url), bare web addresses. Code spans come first (nothing inside them is
 * styled), each held as one placeholder while the emphasis around it is read, so `**`.env` keys**` is bold with its
 * code inside: read apart, the two `**` never pair up and show as they are. */
export function parseInline(text: string): Inline[] {
  const codes: string[] = []
  const held = text.replace(/`([^`\n]+)`/g, (_, code: string) => `${CODE_OPEN}${codes.push(code) - 1}${CODE_CLOSE}`)
  return emphasis(held, codes)
}

/** Whether a `**` shows as it is right beside a code span (`markdown_marker_shown`): what bold opening or closing on a
 * code span left before 2.58.3 (`**`.env` keys**`). */
export function boldMarkerBesideCode(pieces: Inline[]): boolean {
  return pieces.some((p, i) => {
    if (typeof p === 'string') return false
    if (p.kind !== 'code') return boldMarkerBesideCode(p.children)
    const before = pieces[i - 1]
    const after = pieces[i + 1]
    return (typeof before === 'string' && before.endsWith('**')) || (typeof after === 'string' && after.startsWith('**'))
  })
}

/** Plain text with its code spans put back. */
function withCode(text: string, codes: string[]): Inline[] {
  return text
    .split(CODE_SLOT)
    .map((part, i): Inline => (i % 2 ? { kind: 'code', text: codes[Number(part)] ?? '' } : part))
    .filter((part) => part !== '')
}

/** Links (a code span in the address leaves the link text), **bold** / __bold__, ~~strike~~, *italic* (no space just
 * inside its stars, so `*.js and *.ts` stay as they are), _italic_ between words, and a bare web address (`bare-links.ts`)
 * that starts before any of them, so a `_` or `*` inside it stays the address's. `inLink`: a link's label, where a bare
 * address is the label's text and gets no link of its own. */
const pattern = /\[([^\]]+)\]\(([^)\s\uE000\uE001]+)\)|\*\*([^*]+)\*\*|__([^_]+)__|~~([^~]+)~~|\*(?!\s)([^*\n]+)(?<!\s)\*|(?<![\w])_([^_\n]+)_(?![\w])/
function emphasis(text: string, codes: string[], inLink = false): Inline[] {
  const out: Inline[] = []
  let rest = text
  // The next bare address, found once and kept while it is still ahead (`ahead` counts what `rest` has dropped).
  let next = inLink ? null : firstBareLink(text, CODE_MARK)
  let ahead = 0
  while (rest) {
    const m = pattern.exec(rest)
    if (next && next.index < ahead) {
      const found = firstBareLink(rest, CODE_MARK)
      next = found && { ...found, index: found.index + ahead, end: found.end + ahead }
    }
    const bare = next && { ...next, index: next.index - ahead, end: next.end - ahead }
    if (bare && (!m || bare.index < m.index)) {
      if (bare.index > 0) out.push(...withCode(rest.slice(0, bare.index), codes))
      out.push({ kind: 'link', url: bare.url, children: [bare.text], bare: true })
      rest = rest.slice(bare.end)
      ahead += bare.end
      continue
    }
    if (!m) {
      out.push(...withCode(rest, codes))
      break
    }
    if (m.index > 0) out.push(...withCode(rest.slice(0, m.index), codes))
    if (m[1] !== undefined) out.push({ kind: 'link', url: m[2]!, children: emphasis(m[1], codes, true) })
    else if (m[3] !== undefined || m[4] !== undefined) out.push({ kind: 'strong', children: emphasis(m[3] ?? m[4]!, codes, inLink) })
    else if (m[5] !== undefined) out.push({ kind: 'strike', children: emphasis(m[5], codes, inLink) })
    else out.push({ kind: 'em', children: emphasis(m[6] ?? m[7]!, codes, inLink) })
    rest = rest.slice(m.index + m[0].length)
    ahead += m.index + m[0].length
  }
  return out
}
