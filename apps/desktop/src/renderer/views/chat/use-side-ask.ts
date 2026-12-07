import { useCallback, useReducer, useRef } from 'react'
import { EMPTY_SIDE_ASK, latestConclusion, sideAskReducer, sideErrorKind, sideHistory, sideQuoteLine, type SideAskTurn, type SideContextLine } from '@shared/side-ask'
import type { ReplyQuote } from '@shared/models'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'

export interface SideAskSession {
  turns: SideAskTurn[]
  draft: string
  setDraft: (draft: string) => void
  asking: boolean
  /** Asks `overrideQuestion` at once (a typed `/side …`), or what is in the box; `quote` joins its context. */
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

  const ask = useCallback((overrideQuestion?: string, quote?: ReplyQuote | null): boolean => {
    const question = (overrideQuestion ?? state.draft).trim()
    if (!question || busy.current) return false
    busy.current = true
    const id = crypto.randomUUID()
    const current = ++run.current
    const asked = quote ? [...context, sideQuoteLine(quote)] : context
    const history = sideHistory(state.turns)
    dispatch({ type: 'ask', id, question })
    analytics.track({ event: 'side_question_asked' })
    void (async () => {
      try {
        const client = await store.ready()
        const answer = (await client.sideAsk(botId, question, asked, history)).answer.trim()
        if (run.current !== current) return
        if (!answer) {
          dispatch({ type: 'error', id, failure: 'failed' })
          analytics.track({ event: 'side_question_answered', outcome: 'failed' })
          return
        }
        dispatch({ type: 'answer', id, answer })
        analytics.track({ event: 'side_question_answered', outcome: 'answered' })
      } catch (error) {
        if (run.current !== current) return
        const failure = sideErrorKind(error)
        dispatch({ type: 'error', id, failure })
        analytics.track({ event: 'side_question_answered', outcome: failure === 'unsupported-host' || failure === 'unsupported-agent' ? 'unsupported' : 'failed' })
      } finally {
        // Clear increments `run` and resets `busy`; an older answer landing later must not re-enable this box.
        if (run.current === current) busy.current = false
      }
    })()
    return true
  }, [botId, context, state.draft, state.turns, store])

  const clear = useCallback(() => {
    run.current += 1
    busy.current = false
    dispatch({ type: 'clear' })
  }, [])

  return { ...state, setDraft: (draft: string) => dispatch({ type: 'draft', draft }), ask, clear, conclusion: latestConclusion(state.turns) }
}
