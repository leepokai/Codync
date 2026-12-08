import { useCallback, useEffect, useReducer, useRef } from 'react'
import {
  EMPTY_SIDE_ASK,
  latestConclusion,
  sideAskReducer,
  sideErrorDetail,
  sideHistory,
  sideQuoteParam,
  type SideAskTurn,
  type SideContextLine,
  type SideQuote,
} from '@shared/side-ask'
import type { ReplyQuote } from '@shared/models'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'

export interface SideAskSession {
  turns: SideAskTurn[]
  draft: string
  setDraft: (draft: string) => void
  asking: boolean
  /** Asks `overrideQuestion` at once (a typed `/side …`), or what is in the box; `quote` anchors the question. */
  ask: (overrideQuestion?: string, quote?: ReplyQuote | null) => boolean
  clear: () => void
  conclusion: string | null
}

/**
 * One side conversation's state. It lives beside the chat rather than in the host: questions, answers and the
 * draft never become entries in the main conversation. `context` is the snapshot a question carries.
 */
export function useSideAsk(botId: string, context: SideContextLine[]): SideAskSession {
  const store = useStore()
  const [state, dispatch] = useReducer(sideAskReducer, EMPTY_SIDE_ASK)
  // Clear or close starts a new run: an answer that lands late must not reopen an old conversation.
  const run = useRef(0)
  const busy = useRef(false)
  const turnsRef = useRef<SideAskTurn[]>(EMPTY_SIDE_ASK.turns)
  const draftRef = useRef(EMPTY_SIDE_ASK.draft)
  const anchorRef = useRef<SideQuote | null>(null)

  const clear = useCallback(() => {
    run.current += 1
    busy.current = false
    turnsRef.current = []
    draftRef.current = ''
    anchorRef.current = null
    dispatch({ type: 'clear' })
  }, [])

  const mountedBot = useRef(botId)
  useEffect(() => {
    if (mountedBot.current === botId) return
    mountedBot.current = botId
    clear()
  }, [botId, clear])

  const setDraft = useCallback((draft: string) => {
    draftRef.current = draft
    dispatch({ type: 'draft', draft })
  }, [])

  const ask = useCallback((overrideQuestion?: string, quote?: ReplyQuote | null): boolean => {
    const question = (overrideQuestion ?? draftRef.current).trim()
    if (!question || busy.current) return false
    busy.current = true
    const id = crypto.randomUUID()
    const current = ++run.current
    if (quote) {
      const authorName = quote.author === 'user' ? 'User' : (store.bots.get(quote.author)?.name ?? quote.author)
      anchorRef.current = sideQuoteParam(quote, authorName)
    }
    const activeQuote = anchorRef.current
    const history = sideHistory(turnsRef.current)
    turnsRef.current = [...turnsRef.current, { id, question, status: 'asking', answer: null }]
    draftRef.current = ''
    dispatch({ type: 'ask', id, question })
    analytics.track({ event: 'side_question_asked' })
    void (async () => {
      try {
        const client = await store.ready()
        const answer = (await client.sideAsk(botId, question, context, history, activeQuote)).answer.trim()
        if (run.current !== current) return
        if (!answer) {
          turnsRef.current = turnsRef.current.map((turn) => (turn.id === id ? { id: turn.id, question: turn.question, status: 'error', answer: null, error: 'failed' } : turn))
          dispatch({ type: 'error', id, failure: 'failed' })
          analytics.track({ event: 'side_question_answered', outcome: 'failed' })
          return
        }
        turnsRef.current = turnsRef.current.map((turn) => (turn.id === id ? { id: turn.id, question: turn.question, status: 'done', answer } : turn))
        dispatch({ type: 'answer', id, answer })
        analytics.track({ event: 'side_question_answered', outcome: 'answered' })
      } catch (error) {
        if (run.current !== current) return
        const { failure, detail } = sideErrorDetail(error)
        turnsRef.current = turnsRef.current.map((turn) => (turn.id === id ? {
          id: turn.id, question: turn.question, status: 'error', answer: null, error: failure, ...(detail ? { detail } : {}),
        } : turn))
        dispatch({ type: 'error', id, failure, detail })
        analytics.track({ event: 'side_question_answered', outcome: failure === 'unsupported-host' || failure === 'unsupported-agent' ? 'unsupported' : 'failed' })
      } finally {
        // Clear increments `run` and resets `busy`; an older answer landing later must not re-enable this box.
        if (run.current === current) busy.current = false
      }
    })()
    return true
  }, [botId, context, store])

  return { ...state, setDraft, ask, clear, conclusion: latestConclusion(state.turns) }
}
