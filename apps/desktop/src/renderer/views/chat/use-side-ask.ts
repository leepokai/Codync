import { useCallback, useReducer, useRef } from 'react'
import { EMPTY_SIDE_ASK, latestConclusion, sideAskReducer, sideErrorKind, sideHistory, sideQuoteLine, type SideAskTurn, type SideContextLine } from '@shared/side-ask'
import { shouldRetryLocally, sideAskFallbackBody } from '@shared/side-ask-route'
import type { ReplyQuote } from '@shared/models'
import { analytics } from '../../store/analytics'
import { useApp, useStore } from '../../store/context'

export interface SideAskSession {
  turns: SideAskTurn[]
  draft: string
  setDraft: (draft: string) => void
  asking: boolean
  /** Asks `overrideQuestion` at once (a typed `/side …`), or what is in the box; `quote` joins its context. */
  ask: (overrideQuestion?: string, quote?: ReplyQuote | null) => Promise<void>
  clear: () => void
  conclusion: string | null
}

/**
 * One side conversation's state. It lives beside the chat rather than in the host: questions, answers and the
 * draft never become entries in the main conversation. `context` is the snapshot a question carries; `group` says
 * the host has no single bot to ask.
 */
export function useSideAsk(botId: string, context: SideContextLine[], group: boolean): SideAskSession {
  const store = useStore()
  const app = useApp()
  const [state, dispatch] = useReducer(sideAskReducer, EMPTY_SIDE_ASK)
  // Clear or close starts a new run: an answer that lands late must not reopen an old conversation.
  const run = useRef(0)
  const busy = useRef(false)

  const ask = useCallback(async (overrideQuestion?: string, quote?: ReplyQuote | null) => {
    const question = (overrideQuestion ?? state.draft).trim()
    if (!question || busy.current) return
    busy.current = true
    const id = crypto.randomUUID()
    const current = ++run.current
    const asked = quote ? [...context, sideQuoteLine(quote)] : context
    dispatch({ type: 'ask', id, question })
    analytics.track({ event: 'side_question_asked' })
    try {
      const client = await store.ready()
      const history = sideHistory(state.turns)
      let answer = ''
      try {
        answer = (await client.sideAsk(botId, question, asked, history)).answer.trim()
      } catch (error) {
        const remote = !store.bots.has(botId) && /@/.test(botId)
        // An SSH-managed computer's bot is in that computer's store, not this Mac's: its 2.55 host has no `sideAsk`.
        const foreignHost = !!app.local && store !== app.local
        const local = app.local
        if (!local || !shouldRetryLocally(error, { botId, remote, group, foreignHost })) throw error
        // The snapshot is already in the app: ask this computer's host with it, so a remote node that doesn't
        // implement `sideAsk` (and a group with no bot of its own) still gets a tool-free answer.
        const localClient = await local.ready()
        answer = (await localClient.call<{ answer: string }>(
          'sideAsk',
          sideAskFallbackBody(botId, question, asked, history),
          240_000,
        )).answer.trim()
      }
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
  }, [app, botId, context, group, state.draft, state.turns, store])

  const clear = useCallback(() => {
    run.current += 1
    busy.current = false
    dispatch({ type: 'clear' })
  }, [])

  return { ...state, setDraft: (draft: string) => dispatch({ type: 'draft', draft }), ask, clear, conclusion: latestConclusion(state.turns) }
}
