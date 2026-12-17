import { memo, type ReactNode } from 'react'
import { bareLinkPattern, bareUrlLength, isBareWebUrl, isWebLink } from '@shared/links'
import { parseMarkdown, type Block } from './markdown-blocks.ts'
import { boldMarkerBesideCode, parseInline, type Inline } from './markdown-inline.ts'
import { openLink, reportMarkdownMarker } from '../../store/analytics'
import { Hairline } from '../../components/Controls'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import './markdown.css'

// The Mac's Markdown for messages: the blocks from `markdown-blocks.ts`, with inline styling like
// `AttributedString(markdown:)`.

/** Inline Markdown (`markdown-inline.ts`): `code` (tinted), **bold**, *italic*, ~~strike~~, [links](url) when they open on
 * the web or in mail. */
export function inline(text: string, key = 'i'): ReactNode[] {
  const pieces = parseInline(text)
  if (boldMarkerBesideCode(pieces)) reportMarkdownMarker()
  return pieces.map((piece, i) => draw(piece, `${key}${i}`))
}

/** A link in a reply opens in the browser, counted as `markdown` whichever Markdown shape wrote it. */
function linkNode(url: string, label: ReactNode, key: string): ReactNode {
  return (
    <a key={key} href={url} title={url} className="md-link" onClick={(e) => { e.preventDefault(); openLink(url, 'markdown') }}>
      {label}
    </a>
  )
}

/** A plain run of text with its bare URLs linkified: trailing punctuation stays outside the address. */
function bareLinks(text: string, key: string): ReactNode {
  const out: ReactNode[] = []
  let rest = text
  let n = 0
  while (rest) {
    const bare = bareLinkPattern.exec(rest)
    if (!bare) {
      out.push(rest)
      break
    }
    if (bare.index > 0) out.push(rest.slice(0, bare.index))
    const scanned = bare[0]
    const length = bareUrlLength(scanned)
    const url = scanned.slice(0, length)
    const valid = isBareWebUrl(url)
    out.push(valid ? linkNode(url, url, `${key}b${n++}`) : scanned)
    rest = rest.slice(bare.index + (valid ? length : scanned.length))
  }
  return out.length === 1 ? out[0] : out
}

function draw(piece: Inline, key: string, inLink = false): ReactNode {
  // No nested links: a bare URL in a link's label stays text inside it.
  if (typeof piece === 'string') return inLink ? piece : bareLinks(piece, key)
  if (piece.kind === 'code') return <code key={key} className="md-code-span">{piece.text}</code>
  const children = piece.children.map((child, i) => draw(child, `${key}-${i}`, inLink || piece.kind === 'link'))
  switch (piece.kind) {
    case 'strong':
      return <strong key={key} className="md-strong">{children}</strong>
    case 'em':
      return <em key={key}>{children}</em>
    case 'strike':
      return <s key={key}>{children}</s>
    case 'link': {
      const url = piece.url
      // A path or other address on the computer can't open from here: its label stays plain text.
      return isWebLink(url) ? (
        <a key={key} href={url} title={url} className="md-link" onClick={(e) => { e.preventDefault(); openLink(url, 'markdown') }}>
          {children}
        </a>
      ) : <span key={key}>{children}</span>
    }
  }
}

const MarkdownBlock = memo(function MarkdownBlock({ block }: { block: Block }) {
  switch (block.kind) {
    case 'paragraph':
      return <div className="md-text md-spaced md-body">{inline(block.text)}</div>
    case 'heading':
      return (
        <div className={`md-text md-spaced md-heading-${Math.min(block.level, 3)}`}>
          {inline(block.text)}
        </div>
      )
    case 'bullet':
      return (
        <HStack align="baseline" gap={6} className="md-spaced md-body" style={{ paddingLeft: block.depth * 16 }}>
          <Text tone="secondary" className="md-marker">{block.marker}</Text>
          <span className="md-text md-bullet-text">{inline(block.text)}</span>
        </HStack>
      )
    case 'rule':
      return <Hairline className="md-rule" />
    case 'table': {
      const columns = Math.max(block.header.length, ...block.rows.map((r) => r.length))
      const cols = Array.from({ length: columns }, (_, i) => i)
      return (
        <div className="md-table-scroll">
          {/* Each cell is its own block to find in: a match never runs from one cell into the next. */}
          <div className="md-table md-body" style={{ gridTemplateColumns: `repeat(${columns}, max-content)` }}>
            {cols.map((i) => (
              <Text key={`h${i}`} weight="semibold" data-find-block>{inline(block.header[i] ?? '', `h${i}`)}</Text>
            ))}
            {block.rows.map((row, r) => [
              <Hairline key={`l${r}`} style={{ gridColumn: `1 / span ${columns}` }} />,
              ...cols.map((i) => <span key={`${r}-${i}`} data-find-block>{inline(row[i] ?? '', `${r}-${i}`)}</span>),
            ])}
          </div>
        </div>
      )
    }
    case 'quote':
      return <div className="md-text md-spaced md-body md-quote">{inline(block.text)}</div>
    case 'code':
      return (
        <div className="md-code">
          <pre className="md-code-text">{block.text}</pre>
        </div>
      )
  }
}, (a, b) => JSON.stringify(a.block) === JSON.stringify(b.block))

/** The desktop's Markdown for messages; a block that didn't change keeps its rendering. */
/** `findable`: a message's text, which find in the conversation searches. */
export const MarkdownText = memo(function MarkdownText({ text, findable = false }: { text: string; findable?: boolean }) {
  const blocks = parseMarkdown(text)
  return (
    <VStack gap={10} shrink className="markdown selectable" data-find-text={findable || undefined}>
      {blocks.map((b, i) => (
        <MarkdownBlock key={i} block={b} />
      ))}
    </VStack>
  )
})
