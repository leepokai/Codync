import { Action } from '../../components/Primitives'
import type { MouseEvent } from 'react'
import { pullLabel, pullTip, type PullRequest } from '@shared/pull-request'
import { useTr } from '../../lib/use-language'
import { openLink } from '../../store/analytics'
import { PULL_GLYPHS } from './pull-glyphs'
import './pull-chip.css'

/** The pull request a thread is tied to, after its status in the window's bar: its state's Octicon in the state's
 * color, nothing else. Hovering it says "#12 · Merged"; a click opens it in the browser. */
export function PullChip({ pr }: { pr: PullRequest }) {
  const tr = useTr()
  return (
    <Action className="pull-chip tw:flex-none tw:inline-flex tw:items-center tw:py-1 tw:px-1.5 tw:[border-radius:var(--radius-s)] tw:[transition:background-color_var(--hover)] tw:hover:bg-field tw:focus-visible:bg-field" data-pr-state={pr.state} title={pullTip(pr, tr)} aria-label={pullLabel(pr, tr)} onClick={() => openLink(pr.url, 'pull_request')}>
      <PullGlyph pr={pr} size={14} />
    </Action>
  )
}

/** In a Threads row, before its mark: the state's Octicon, as small as the row's text. Hovering it says "#12 ·
 * Merged"; a click opens the pull request (not the thread). The keyboard and screen readers reach it through the
 * row's menu (Open pull request). */
export function PullRowMark({ pr }: { pr: PullRequest }) {
  const tr = useTr()
  const open = (e: MouseEvent) => {
    e.stopPropagation()
    openLink(pr.url, 'pull_request')
  }
  return (
    <span className="pull-row-mark tw:flex-none tw:inline-flex tw:items-center tw:[padding:2px_3px] tw:[border-radius:var(--radius-xs)] tw:cursor-pointer tw:hover:bg-field" data-pr-state={pr.state} title={pullTip(pr, tr)} aria-hidden onClick={open}>
      <PullGlyph pr={pr} size={13} />
    </span>
  )
}

/** The state's Octicon; its color is pull-chip.css's, by the parent's `data-pr-state`. */
function PullGlyph({ pr, size }: { pr: PullRequest; size: number }) {
  return (
    <svg className="pull-state" width={size} height={size} viewBox="0 0 16 16" fill="currentColor" aria-hidden>
      <path d={PULL_GLYPHS[pr.state]} />
    </svg>
  )
}
