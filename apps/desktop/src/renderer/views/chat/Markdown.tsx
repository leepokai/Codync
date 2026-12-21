import { memo, type ReactNode } from 'react'
import { isWebLink } from '@shared/links'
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

function draw(piece: Inline, key: string): ReactNode {
  if (typeof piece === 'string') return piece
  if (piece.kind === 'code') return <code key={key} className="md-code-span tw:[font-family:var(--mono)] tw:[background:rgba(var(--text-rgb),_0.08)]">{piece.text}</code>
  const children = piece.children.map((child, i) => draw(child, `${key}-${i}`))
  switch (piece.kind) {
    case 'strong':
      return <strong key={key} className="md-strong tw:font-semibold">{children}</strong>
    case 'em':
      return <em key={key}>{children}</em>
    case 'strike':
      return <s key={key}>{children}</s>
    case 'link': {
      const url = piece.url
      // A path or other address on the computer can't open from here: its label stays plain text.
      return isWebLink(url) ? (
        <a key={key} href={url} title={url} className="md-link tw:text-accent tw:underline tw:[text-underline-offset:0.15em] tw:cursor-pointer" onClick={(e) => { e.preventDefault(); openLink(url, 'markdown') }}>
          {children}
        </a>
      ) : <span key={key}>{children}</span>
    }
  }
}

const MarkdownBlock = memo(function MarkdownBlock({ block }: { block: Block }) {
  switch (block.kind) {
    case 'paragraph':
      return <div className="md-text tw:text-text tw:whitespace-pre-wrap tw:wrap-anywhere md-spaced tw:[line-height:calc(1.2em_+_4px_*_var(--md-scale))] tw:[margin:calc(-2px_*_var(--md-scale))_0] md-body tw:[font-size:var(--conversation)]">{inline(block.text)}</div>
    case 'heading':
      return (
        <div className={`md-text tw:text-text tw:whitespace-pre-wrap tw:wrap-anywhere md-spaced tw:[line-height:calc(1.2em_+_4px_*_var(--md-scale))] tw:[margin:calc(-2px_*_var(--md-scale))_0] md-heading-${Math.min(block.level, 3)}`}>
          {inline(block.text)}
        </div>
      )
    case 'bullet':
      return (
        <HStack align="baseline" gap={6} className="md-spaced tw:[line-height:calc(1.2em_+_4px_*_var(--md-scale))] tw:[margin:calc(-2px_*_var(--md-scale))_0] md-body tw:[font-size:var(--conversation)]" style={{ paddingLeft: block.depth * 16 }}>
          <Text tone="secondary" className="md-marker tw:tabular-nums tw:flex-none">{block.marker}</Text>
          <span className="md-text tw:text-text tw:whitespace-pre-wrap tw:wrap-anywhere md-bullet-text tw:min-w-0">{inline(block.text)}</span>
        </HStack>
      )
    case 'rule':
      return <Hairline className="md-rule tw:my-1 tw:mx-0" />
    case 'table': {
      const columns = Math.max(block.header.length, ...block.rows.map((r) => r.length))
      const cols = Array.from({ length: columns }, (_, i) => i)
      return (
        <div className="md-table-scroll tw:overflow-x-auto">
          {/* Each cell is its own block to find in: a match never runs from one cell into the next. */}
          <div className="md-table tw:[line-height:calc(1.2em_+_4px_*_var(--md-scale))] tw:grid tw:gap-x-4 tw:[row-gap:7px] tw:text-text tw:py-0.5 tw:px-0 tw:[width:max-content] md-body tw:[font-size:var(--conversation)]" style={{ gridTemplateColumns: `repeat(${columns}, max-content)` }}>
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
      return <div className="md-text tw:text-text tw:whitespace-pre-wrap tw:wrap-anywhere md-spaced tw:[line-height:calc(1.2em_+_4px_*_var(--md-scale))] tw:[margin:calc(-2px_*_var(--md-scale))_0] md-body tw:[font-size:var(--conversation)] md-quote tw:text-secondary tw:pl-2.5 tw:[box-shadow:inset_3px_0_0_var(--border)]">{inline(block.text)}</div>
    case 'code':
      return (
        <div className="md-code tw:[background:var(--code-background)] tw:[border-radius:8px] tw:overflow-x-auto">
          <pre className="md-code-text tw:[line-height:calc(1.2em_+_4px_*_var(--md-scale))] tw:m-0 tw:p-2.5 tw:[font-family:var(--mono)] tw:[font-size:calc(10px_*_var(--md-scale))] tw:text-text tw:[width:max-content]">{block.text}</pre>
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
