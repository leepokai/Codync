import { Action } from '../components/Primitives'
import type { ReactNode } from 'react'
import { IconButton } from '../components/Controls'
import { Icon } from '../components/Icon'
import { HStack } from '../components/Stack'
import { Text } from '../components/Text'
import './computer-roster.css'
import './threads-page.css'

/** The chevron at the end of a heading that folds: it turns when `folded`. */
export function FoldChevron({ folded }: { folded: boolean }) {
  return <span className={`computer-roster-chevron tw:flex-none tw:flex tw:[transition:transform_var(--layout)] tw:[&.collapsed]:[transform:rotate(-90deg)] ${folded ? 'collapsed' : ''}`}><Icon name="chevron.down" size={9} /></span>
}

/** The rows a heading folds: hidden and out of the tab order while `folded`. */
export function Folding({ folded, children }: { folded: boolean; children: ReactNode }) {
  return <div className={`computer-roster-content tw:grid tw:[grid-template-rows:1fr] tw:opacity-100 tw:[transition:grid-template-rows_var(--layout),_opacity_var(--layout)] tw:[&.collapsed]:[grid-template-rows:0fr] tw:[&.collapsed]:opacity-0 tw:[&_>_div]:min-h-0 tw:[&_>_div]:overflow-hidden ${folded ? 'collapsed' : ''}`} inert={folded} aria-hidden={folded}>{children}</div>
}

/**
 * A group's heading in a page's list (Threads, Workflows): what it is and a mark at its end, with `onFold` a click
 * that folds the group (a chevron at its end, like the sidebar's computer headings), and with `add` a `+` on hover for a new item in it.
 */
export function ListSectionHeading({ leading, title, mark, folded, onFold, add }: {
  leading: ReactNode
  title: string
  mark?: ReactNode
  folded?: boolean
  onFold?: () => void
  add?: { title: string; action: () => void } | null
}) {
  const chevron = onFold ? <FoldChevron folded={!!folded} /> : null
  const content = <>{leading}<Text tone="text" truncate grow>{title}</Text>{mark}{chevron}</>
  return (
    <HStack gap={2} className="thread-section-heading tw:pr-1 tw:[&:hover_.thread-section-new]:opacity-100">
      {onFold ? (
        <Action className="thread-row tw:w-full tw:min-h-7.5 tw:flex tw:items-center tw:gap-2 tw:py-1 tw:px-2.5 tw:[font-size:var(--text-body)] tw:text-left tw:[border-radius:var(--radius-s)] tw:[transition:background-color_var(--hover)] tw:[&:hover:not(:disabled)]:bg-field tw:[&.selected]:[background:var(--roster-selected)] thread-section-toggle tw:flex-1 tw:min-w-0" aria-expanded={!folded} onClick={onFold}>{content}</Action>
      ) : (
        <div className="thread-row tw:w-full tw:min-h-7.5 tw:flex tw:items-center tw:gap-2 tw:py-1 tw:px-2.5 tw:[font-size:var(--text-body)] tw:text-left tw:[border-radius:var(--radius-s)] tw:[transition:background-color_var(--hover)] tw:[&:hover:not(:disabled)]:bg-field tw:[&.selected]:[background:var(--roster-selected)] thread-section-toggle tw:flex-1 tw:min-w-0">{content}</div>
      )}
      {add ? <IconButton title={add.title} icon="plus" size={24} className="thread-section-new tw:opacity-0 tw:[transition:opacity_var(--hover)] tw:focus-visible:opacity-100" onClick={add.action} /> : null}
    </HStack>
  )
}
