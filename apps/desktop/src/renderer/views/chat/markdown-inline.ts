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

/** Where a bare web address ends: before punctuation that ends its sentence or wraps it, and a closing bracket only
 * when more opened than closed inside it. A trailing Markdown marker (`*`, `_`, `~`) is not part of the address. */
function trimBareUrl(raw: string): string {
  const count = (text: string, ch: string) => text.split(ch).length - 1
  let end = raw.length
  while (end > 0) {
    const ch = raw[end - 1]!
    if ('.,;:!?\'"*_~'.includes(ch)) {
      end -= 1
      continue
    }
    const inside = raw.slice(0, end)
    if (
      (ch === ')' && count(inside, '(') < count(inside, ')')) ||
      (ch === ']' && count(inside, '[') < count(inside, ']')) ||
      (ch === '}' && count(inside, '{') < count(inside, '}'))
    ) {
      end -= 1
      continue
    }
    break
  }
  return raw.slice(0, end)
}

/** Links (a code span in the address leaves the link text), **bold** / __bold__, ~~strike~~, *italic* (no space just
 * inside its stars, so `*.js and *.ts` stay as they are), _italic_ between words, and a bare web address an agent
 * returns (`http://localhost:18186`, #1012). `inLink`: a link's label, where a bare address is already a link's text
 * and gets none of its own. */
const pattern = /\[([^\]]+)\]\(([^)\s\uE000\uE001]+)\)|\*\*([^*]+)\*\*|__([^_]+)__|~~([^~]+)~~|\*(?!\s)([^*\n]+)(?<!\s)\*|(?<![\w])_([^_\n]+)_(?![\w])|(https?:\/\/[^\s<>"'`\uE000\uE001]+)/i
function emphasis(text: string, codes: string[], inLink = false): Inline[] {
  const out: Inline[] = []
  let rest = text
  while (rest) {
    const m = pattern.exec(rest)
    if (!m) {
      out.push(...withCode(rest, codes))
      break
    }
    if (m.index > 0) out.push(...withCode(rest.slice(0, m.index), codes))
    if (m[1] !== undefined) out.push({ kind: 'link', url: m[2]!, children: emphasis(m[1], codes, true) })
    else if (m[3] !== undefined || m[4] !== undefined) out.push({ kind: 'strong', children: emphasis(m[3] ?? m[4]!, codes, inLink) })
    else if (m[5] !== undefined) out.push({ kind: 'strike', children: emphasis(m[5], codes, inLink) })
    else if (m[6] !== undefined || m[7] !== undefined) out.push({ kind: 'em', children: emphasis(m[6] ?? m[7]!, codes, inLink) })
    else {
      // A bare address, without the punctuation that ended it (`see https://x.dev.` keeps its dot as text); in a
      // link's label it is already the label's text, so it stays as it is.
      const raw = m[8]!
      const url = trimBareUrl(raw)
      // An address that is only its scheme (`https://`) opens nothing and stays text.
      if (!inLink && url.length > url.indexOf('://') + 3) {
        out.push({ kind: 'link', url, children: [url] })
        if (url.length < raw.length) out.push(raw.slice(url.length))
      } else {
        out.push(raw)
      }
    }
    rest = rest.slice(m.index + m[0].length)
  }
  // A label's bare address reads as the text it is, joined to what came before it.
  return inLink ? joined(out) : out
}

/** `pieces` as they read with each run of plain text beside the next run of it one piece. */
function joined(pieces: Inline[]): Inline[] {
  const out: Inline[] = []
  for (const piece of pieces) {
    const last = out.at(-1)
    if (typeof piece === 'string' && typeof last === 'string') out[out.length - 1] = last + piece
    else out.push(piece)
  }
  return out
}
