import { fill } from './fill.ts'

/** The pull request a thread is tied to (`work[].pr`), as its host looked it up with the user's `gh`: the newest for
 * its worktree's branch, else one its thread reported. */
export interface PullRequest {
  number: number
  url: string
  state: PullState
  /** Its checks all told; null when it has none, or the host didn't say. */
  checks: PullChecks | null
  /** Its reviews, as GitHub decides them; null when none is asked for. */
  review: PullReview | null
}

export type PullState = 'open' | 'draft' | 'merged' | 'closed'
export type PullChecks = 'passing' | 'failing' | 'pending'
export type PullReview = 'approved' | 'changesRequested' | 'reviewRequired'

const STATES: readonly string[] = ['open', 'draft', 'merged', 'closed']
const CHECKS: readonly string[] = ['passing', 'failing', 'pending']
const REVIEWS: readonly string[] = ['approved', 'changesRequested', 'reviewRequired']

/** `work[].pr`; null when it has none, from an older host, or one this app can't read (an unknown state, a link that
 * isn't https). */
export function normalizePullRequest(raw: unknown): PullRequest | null {
  if (!raw || typeof raw !== 'object') return null
  const p = raw as Partial<Record<keyof PullRequest, unknown>>
  if (typeof p.number !== 'number' || typeof p.url !== 'string' || !p.url.startsWith('https://')) return null
  if (typeof p.state !== 'string' || !STATES.includes(p.state)) return null
  return {
    number: p.number,
    url: p.url,
    state: p.state as PullState,
    checks: typeof p.checks === 'string' && CHECKS.includes(p.checks) ? (p.checks as PullChecks) : null,
    review: typeof p.review === 'string' && REVIEWS.includes(p.review) ? (p.review as PullReview) : null,
  }
}

/** Each state's word; its glyph and color are the renderer's (pull-glyphs.ts, pull-chip.css). */
const STATE_WORD: Record<PullState, string> = {
  open: 'In review',
  draft: 'Draft',
  merged: 'Merged',
  closed: 'Closed',
}

/** Its checks' words. */
const CHECKS_WORD: Record<PullChecks, string> = {
  passing: 'Checks passing',
  failing: 'Checks failing',
  pending: 'Checks running',
}

const REVIEW_WORD: Record<PullReview, string> = {
  approved: 'Approved',
  changesRequested: 'Changes requested',
  reviewRequired: 'Review required',
}

/** What it says to a screen reader: "Pull request #12, Merged, Checks passing, Approved". */
export function pullLabel(pr: PullRequest, tr: (text: string) => string): string {
  const status = [STATE_WORD[pr.state], pr.checks && CHECKS_WORD[pr.checks], pr.review && REVIEW_WORD[pr.review]]
    .filter((w): w is string => !!w)
    .map(tr)
    .join(', ')
  return fill(tr('Pull request #{number}, {status}'), { number: String(pr.number), status })
}

/** Its tooltip: "#12 · Merged", then its checks when it has them ("#12 · Merged · Checks passing"). */
export function pullTip(pr: PullRequest, tr: (text: string) => string): string {
  return [`#${pr.number}`, tr(STATE_WORD[pr.state]), ...(pr.checks ? [tr(CHECKS_WORD[pr.checks])] : [])].join(' · ')
}
