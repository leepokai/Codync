import { bareLinkPattern, bareUrlLength, isBareWebUrl } from '../../../shared/links.ts'

/** A piece of a Markdown line: plain text, a code span, or a styled run of pieces (`Markdown.tsx` draws them). */
export type Inline =
  | string
  | { kind: 'code'; text: string }
  | { kind: 'strong' | 'em' | 'strike'; children: Inline[] }
  | { kind: 'link'; url: string; children: Inline[] }

/** Private-use characters around a code span's index while the emphasis around it is read: no Markdown marker, and not
 * a word character. */
const CODE_OPEN = ''
const CODE_CLOSE = ''
const CODE_SLOT = new RegExp(`${CODE_OPEN}(\\d+)${CODE_CLOSE}`)

/** Inline Markdown: `code`, **bold**, *italic*, ~~strike~~, [links](url). Code spans come first (nothing inside them is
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

function mergePlain(pieces: Inline[]): Inline[] {
  const out: Inline[] = []
  for (const piece of pieces) {
    const last = out[out.length - 1]
    if (typeof piece === 'string' && typeof last === 'string') out[out.length - 1] = last + piece
    else out.push(piece)
  }
  return out
}

/** A bare URL scan, shortened at a held code span because its backtick ends the scan in the source. */
function bareMatch(text: string): { index: number; scanned: string } | null {
  const bare = bareLinkPattern.exec(text)
  if (!bare) return null
  const scanned = bare[0]
  const code = scanned.indexOf(CODE_OPEN)
  return { index: bare.index, scanned: code >= 0 ? scanned.slice(0, code) : scanned }
}

/** Whether a bare candidate stands inside a Markdown link destination, which never linkifies on its own. */
function inLinkDestination(text: string, index: number): boolean {
  const before = text.slice(0, index)
  const open = before.lastIndexOf('](')
  return open >= 0 && before.slice(0, open).includes('[') && !/[\s)]/.test(before.slice(open + 2))
}

/** Links (a code span in the address leaves the link text), **bold** / __bold__, ~~strike~~, *italic* (no space just
 * inside its stars, so `*.js and *.ts` stay as they are), _italic_ between words. */
const pattern = /\[([^\]]+)\]\(([^)\s\uE000\uE001]+)\)|\*\*([^*]+)\*\*|__([^_]+)__|~~([^~]+)~~|\*(?!\s)([^*\n]+)(?<!\s)\*|(?<![\w])_([^_\n]+)_(?![\w])/
function emphasis(text: string, codes: string[], linkable = true): Inline[] {
  const out: Inline[] = []
  let rest = text
  while (rest) {
    const m = pattern.exec(rest)
    const bare = linkable ? bareMatch(rest) : null
    if (!m && !bare) {
      out.push(...withCode(rest, codes))
      break
    }
    // The earlier construct wins; a Markdown link's own `[` always starts before the bare URL inside it.
    if (bare && (!m || bare.index < m.index)) {
      if (bare.index > 0) out.push(...withCode(rest.slice(0, bare.index), codes))
      const length = bareUrlLength(bare.scanned)
      const url = bare.scanned.slice(0, length)
      if (isBareWebUrl(url) && !inLinkDestination(rest, bare.index)) {
        out.push({ kind: 'link', url, children: [url] })
        rest = rest.slice(bare.index + length)
      } else {
        out.push(...withCode(bare.scanned, codes))
        rest = rest.slice(bare.index + bare.scanned.length)
      }
      continue
    }
    if (!m) {
      out.push(...withCode(rest, codes))
      break
    }
    if (m.index > 0) out.push(...withCode(rest.slice(0, m.index), codes))
    if (m[1] !== undefined) out.push({ kind: 'link', url: m[2]!, children: emphasis(m[1], codes, false) })
    else if (m[3] !== undefined || m[4] !== undefined) out.push({ kind: 'strong', children: emphasis(m[3] ?? m[4]!, codes, linkable) })
    else if (m[5] !== undefined) out.push({ kind: 'strike', children: emphasis(m[5], codes, linkable) })
    else out.push({ kind: 'em', children: emphasis(m[6] ?? m[7]!, codes, linkable) })
    rest = rest.slice(m.index + m[0].length)
  }
  return mergePlain(out)
}
