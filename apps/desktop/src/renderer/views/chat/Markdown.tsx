import { memo, useContext, type ReactNode } from 'react'
import { isWebLink } from '@shared/links'
import { linkPreview } from '@shared/panel-layout'
import { parseMarkdown, type Block } from './markdown-blocks.ts'
import { boldMarkerBesideCode, parseInline, type Inline } from './markdown-inline.ts'
import { openLink, reportMarkdownMarker } from '../../store/analytics'
import { Hairline } from '../../components/Controls'
import { AnchoredMenu, useContextMenu, type MenuItem } from '../../components/Menu'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { OpenBeside } from './panel-opener'
import { ReplyAuthor } from './reply-author'
import './markdown.css'

// The Mac's Markdown for messages: the blocks from `markdown-blocks.ts`, with inline styling like
// `AttributedString(markdown:)`. Each block reads the way its first letter does (`dir="auto"`): Arabic or Hebrew from
// the right, with its list marker and quote bar on that side. Code always reads from the left, and doesn't count.

/** Inline Markdown (`markdown-inline.ts`): `code` (tinted), **bold**, *italic*, ~~strike~~, [links](url) when they open on
 * the web or in mail, and bare web addresses. */
export function inline(text: string, key = 'i'): ReactNode[] {
  const pieces = parseInline(text)
  if (boldMarkerBesideCode(pieces)) reportMarkdownMarker()
  return pieces.map((piece, i) => draw(piece, `${key}${i}`))
}

/**
 * A reply's web or mail link: a click opens it in the browser (`link_opened` as `markdown`, or `bare_url` for an address
 * written out bare); its menu also opens a web page in a Browser tab beside the bot's chat, and copies the address.
 */
function LinkAnchor({ url, bare, children }: { url: string; bare: boolean; children: ReactNode }) {
  const menu = useContextMenu()
  const beside = useContext(OpenBeside)
  const author = useContext(ReplyAuthor)
  const open = () => openLink(url, bare ? 'bare_url' : 'markdown')
  const items = (): MenuItem[] => [
    // Only what the Browser tab may show: a web page, never mail or the app's own page.
    ...(beside && author && linkPreview(url, location.origin) ? [{ title: 'Open in Codync', icon: 'globe', action: () => void beside.browser(author, url) }] : []),
    { title: 'Open in browser', icon: 'safari', action: open },
    { title: 'Copy link', icon: 'link', action: () => window.codync.app.copy(url) },
  ]
  return (
    <>
      <a href={url} title={url} className="md-link" onClick={(e) => { e.preventDefault(); open() }} onContextMenu={menu.onContextMenu}>
        {children}
      </a>
      <AnchoredMenu open={menu.open} onClose={menu.close} point={menu.point} items={items} />
    </>
  )
}

function draw(piece: Inline, key: string): ReactNode {
  if (typeof piece === 'string') return piece
  if (piece.kind === 'code') return <code key={key} dir="ltr" className="md-code-span">{piece.text}</code>
  const children = piece.children.map((child, i) => draw(child, `${key}-${i}`))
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
      return isWebLink(url) ? <LinkAnchor key={key} url={url} bare={!!piece.bare}>{children}</LinkAnchor> : <span key={key}>{children}</span>
    }
  }
}

const MarkdownBlock = memo(function MarkdownBlock({ block }: { block: Block }) {
  switch (block.kind) {
    case 'paragraph':
      return <div dir="auto" className="md-text md-spaced md-body">{inline(block.text)}</div>
    case 'heading':
      return (
        <div dir="auto" className={`md-text md-spaced md-heading-${Math.min(block.level, 3)}`}>
          {inline(block.text)}
        </div>
      )
    case 'bullet':
      return (
        <HStack dir="auto" align="baseline" gap={6} className="md-spaced md-body" style={{ paddingInlineStart: block.depth * 16 }}>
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
        <div dir="auto" className="md-table-scroll">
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
      return <div dir="auto" className="md-text md-spaced md-body md-quote">{inline(block.text)}</div>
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
    <VStack gap={10} className="markdown selectable" data-find-text={findable || undefined}>
      {blocks.map((b, i) => (
        <MarkdownBlock key={i} block={b} />
      ))}
    </VStack>
  )
})
