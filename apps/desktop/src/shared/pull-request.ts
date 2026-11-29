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

/** Each state's symbol and word. */
export const PULL_STATE: Record<PullState, { icon: string; word: string }> = {
  open: { icon: 'arrow.triangle.pull', word: 'In review' },
  draft: { icon: 'arrow.triangle.pull', word: 'Draft' },
  merged: { icon: 'arrow.triangle.merge', word: 'Merged' },
  closed: { icon: 'xmark.circle', word: 'Closed' },
}

/** Its checks' symbol and words; failing ones read in `danger`. */
export const PULL_CHECKS: Record<PullChecks, { icon: string; word: string }> = {
  passing: { icon: 'checkmark', word: 'Checks passing' },
  failing: { icon: 'xmark', word: 'Checks failing' },
  pending: { icon: 'clock', word: 'Checks running' },
}

const REVIEW_WORD: Record<PullReview, string> = {
  approved: 'Approved',
  changesRequested: 'Changes requested',
  reviewRequired: 'Review required',
}

/** What it says to a screen reader and in its tooltip: "Pull request #12, Merged, Checks passing, Approved". */
export function pullLabel(pr: PullRequest, tr: (text: string) => string): string {
  const status = [PULL_STATE[pr.state].word, pr.checks && PULL_CHECKS[pr.checks].word, pr.review && REVIEW_WORD[pr.review]]
    .filter((w): w is string => !!w)
    .map(tr)
    .join(', ')
  return fill(tr('Pull request #{number}, {status}'), { number: String(pr.number), status })
}
