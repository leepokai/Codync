import type { Entry } from './models.ts'

/** A line of the main conversation sent beside a side question; it is a snapshot, never a saved entry. */
export interface SideContextLine {
  who: string
  text: string
}

/** One answered side question, kept for the next question in this side conversation. */
export interface SideHistoryTurn {
  question: string
  answer: string
}

/** Where a side question stands: sent, waiting for its answer, answered, or failed. */
export type SideAskTurn =
  | { id: string; question: string; status: 'asking'; answer: null }
  | { id: string; question: string; status: 'done'; answer: string }
  | { id: string; question: string; status: 'error'; answer: null; error: SideAskFailure }

export type SideAskFailure = 'group' | 'unsupported-host' | 'unsupported-agent' | 'failed'

export interface SideAskState {
  turns: SideAskTurn[]
  draft: string
  asking: boolean
}

export const EMPTY_SIDE_ASK: SideAskState = { turns: [], draft: '', asking: false }

export type SideAskAction =
  | { type: 'draft'; draft: string }
  | { type: 'ask'; id: string; question: string }
  | { type: 'group'; id: string; question: string }
  | { type: 'answer'; id: string; answer: string }
  | { type: 'error'; id: string; failure: SideAskFailure }
  | { type: 'clear' }

/** The side conversation's state: its own turns, draft and waiting flag, never an entry in the main chat. */
export function sideAskReducer(state: SideAskState, action: SideAskAction): SideAskState {
  switch (action.type) {
    case 'draft':
      return { ...state, draft: action.draft }
    case 'ask':
      return { turns: [...state.turns, { id: action.id, question: action.question, status: 'asking', answer: null }], draft: '', asking: true }
    case 'group':
      return { turns: [...state.turns, { id: action.id, question: action.question, status: 'error', answer: null, error: 'group' }], draft: '', asking: false }
    case 'answer':
      return {
        ...state,
        turns: state.turns.map((turn) => (turn.id === action.id ? { id: turn.id, question: turn.question, status: 'done', answer: action.answer } : turn)),
        asking: false,
      }
    case 'error':
      return {
        ...state,
        turns: state.turns.map((turn) => (turn.id === action.id ? { id: turn.id, question: turn.question, status: 'error', answer: null, error: action.failure } : turn)),
        asking: false,
      }
    case 'clear':
      return EMPTY_SIDE_ASK
  }
}

/** Messages a side question sees from the main conversation, and how much of each. */
export const SIDE_CONTEXT_MESSAGES = 24
export const SIDE_CONTEXT_CHARS = 1_200
/** Earlier side questions a follow-up carries. */
export const SIDE_HISTORY_TURNS = 8

/**
 * The main conversation as a side question sees it: deliberate messages only, oldest first. Tool calls, notices,
 * voice calls and anything already marked as an aside stay out, and long paste-ins are clipped.
 */
export function sideContext(
  entries: readonly Entry[],
  botName: string,
  limit = SIDE_CONTEXT_MESSAGES,
  chars = SIDE_CONTEXT_CHARS,
): SideContextLine[] {
  const name = botName.trim() || 'Bot'
  return entries
    .filter((entry) => {
      if (entry.kind !== 'user' && entry.kind !== 'agent') return false
      if (entry.data.side || entry.data.call) return false
      return !!entry.data.text?.trim()
    })
    .slice(-limit)
    .map((entry) => ({
      who: entry.kind === 'user' ? 'User' : name,
      text: entry.data.text!.trim().replace(/\s+/g, ' ').slice(0, chars),
    }))
}

/** The answered turns a follow-up carries, newest last. */
export function sideQuoteLine(quote: { author: string; text: string }, chars = SIDE_CONTEXT_CHARS): SideContextLine {
  const author = quote.author.trim()
  return {
    who: author && author !== 'user' ? author : 'User',
    text: quote.text.trim().replace(/\s+/g, ' ').slice(0, chars),
  }
}

/** Whether the side conversation has anything to act on yet: its actions wait for the first answer. */
export function sideActionsShown(turnCount: number): boolean {
  return turnCount > 0
}

export function sideHistory(turns: readonly SideAskTurn[]): SideHistoryTurn[] {
  return turns
    .flatMap((turn) => (turn.status === 'done' && turn.answer.trim() ? [{ question: turn.question, answer: turn.answer }] : []))
    .slice(-SIDE_HISTORY_TURNS)
}

/** The newest answered question's conclusion, or nothing while no answer exists. */
export function latestConclusion(turns: readonly SideAskTurn[]): string | null {
  for (let at = turns.length - 1; at >= 0; at -= 1) {
    const turn = turns[at]
    if (turn?.status === 'done' && turn.answer.trim()) return turn.answer.trim()
  }
  return null
}

/** The request one look at the current conversation and this side conversation's answered turns. */
export function sideAskBody(botId: string, question: string, context: readonly SideContextLine[], turns: readonly SideAskTurn[]) {
  return { botId, question, context: [...context], history: sideHistory(turns) }
}

/** How a failed side question reads: the host may be old, the agent may need tools, or the call may simply fail. */
export function sideErrorKind(error: unknown): SideAskFailure {
  const status = typeof error === 'object' && error !== null && 'status' in error ? (error as { status?: unknown }).status : null
  if (status === 404) return 'unsupported-host'
  const message = error instanceof Error ? error.message : String(error)
  if (/tool-free endpoint|Claude Code or CodeBuddy|without tools|cannot run without tools/i.test(message)) return 'unsupported-agent'
  return 'failed'
}
