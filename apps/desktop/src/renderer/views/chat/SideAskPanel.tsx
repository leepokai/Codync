import { useEffect, useRef } from 'react'
import { fill } from '@shared/fill'
import type { ReplyQuote } from '@shared/models'
import { sideActionsShown, type SideAskFailure } from '@shared/side-ask'
import { IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { useTr } from '../../lib/use-language'
import { ComposerReveal } from './Composer'
import type { SideAskSession } from './use-side-ask'
import './side-ask.css'

/**
 * The side conversation: a title, what it is reading, its own turns and message box, and the action that puts its
 * newest conclusion back into the main composer through the window's back button. In the floating window the window's
 * own bar carries the title and the back action, the panel keeps only the conversation, and its actions appear once
 * there is an answer.
 */
export function SideAskPanel({ name, contextCount, session, onClose, onClear, quote = null, onClearQuote, focusRequest = 0, floating = false }: {
  name: string
  contextCount: number
  session: SideAskSession
  onClose: () => void
  onClear: () => void
  /** The message this question quotes, shown above the box until it is asked or cleared. */
  quote?: ReplyQuote | null
  onClearQuote?: () => void
  /** A rising number asks the box to take the focus (the window opened for a new question). */
  focusRequest?: number
  floating?: boolean
}) {
  const tr = useTr()
  const turns = useRef<HTMLDivElement>(null)
  const input = useRef<HTMLInputElement>(null)
  const submitting = session.asking
  const disabled = submitting
  useEffect(() => {
    const el = turns.current
    if (el) el.scrollTop = el.scrollHeight
  }, [session.turns, session.asking])
  // Opening the window (or a new question picked in the chat) puts the caret where the question is typed.
  useEffect(() => {
    if (floating) input.current?.focus()
  }, [floating, focusRequest])
  const empty = !session.turns.length
  return (
    <section className="side-ask" aria-label={tr('Side question')}>
      {floating ? null : (
        <>
          <header className="side-ask-header">
            <div className="side-ask-heading">
              <h2 className="side-ask-title">{tr('Side question')}</h2>
              <span className="side-ask-subtitle">{tr('Based on the current context · Not written to the main chat')}</span>
            </div>
            <IconButton title="Close side question" icon="xmark" size={26} onClick={onClose} />
          </header>
          <div className="side-ask-context">
            <span className="side-ask-context-chip">
              {fill(tr('Referenced {count} messages · {name}'), { count: String(contextCount), name })}
            </span>
          </div>
        </>
      )}
      <div className="side-ask-turns" ref={turns} aria-live="polite">
        {session.turns.map((turn) => (
          <div className="side-ask-turn" key={turn.id}>
            <div className="side-ask-bubble question">
              <p className="side-ask-text">{turn.question}</p>
            </div>
            {turn.status === 'asking' ? (
              <div className="side-ask-bubble answer asking">
                <Spinner size={12} />
                <span>{tr('Thinking…')}</span>
              </div>
            ) : turn.status === 'done' ? (
              <div className="side-ask-bubble answer">
                <p className="side-ask-text">{turn.answer}</p>
              </div>
            ) : (
              <div className="side-ask-bubble answer error">
                <p className="side-ask-text">{failureText(turn.error, turn.detail, tr)}</p>
              </div>
            )}
          </div>
        ))}
      </div>
      <footer className="side-ask-footer">
        <ComposerReveal open={sideActionsShown(session.turns.length)}>
          <div className="side-ask-actions">
            <button className="side-ask-clear press" onClick={onClear} disabled={!session.turns.length && !session.draft}>{tr('Clear')}</button>
          </div>
        </ComposerReveal>
        <ComposerReveal open={!!quote}>
          <div className="side-ask-quote">
            <span className="side-ask-quote-text">{quote?.text ?? ''}</span>
            <IconButton title={tr('Clear')} icon="xmark" size={20} onClick={() => onClearQuote?.()} />
          </div>
        </ComposerReveal>
        <form className="side-ask-composer" onSubmit={(event) => {
          event.preventDefault()
          if (session.ask(undefined, quote)) onClearQuote?.()
        }}>
          <input
            ref={input}
            className="side-ask-input"
            value={session.draft}
            onChange={(event) => session.setDraft(event.target.value)}
            placeholder={empty ? tr('Ask a question about this conversation…') : tr("Keep asking, won't write to the main chat…")}
            aria-label={tr('Side question')}
            disabled={disabled}
          />
          <button className="side-ask-send" type="submit" aria-label={tr('Send')} disabled={disabled || !session.draft.trim()}>
            {submitting ? <Spinner size={13} /> : <Icon name="arrow.up" size={14} weight="medium" />}
          </button>
        </form>
      </footer>
    </section>
  )
}

function failureText(failure: SideAskFailure, detail: string | undefined, tr: (text: string) => string): string {
  switch (failure) {
    case 'group':
      return tr('The side question failed. Try again.')
    case 'unsupported-host':
      return tr("This computer doesn't support side questions yet. Update Codync and try again.")
    case 'unsupported-agent':
      return tr('Side question needs Claude Code or CODYNC_SIDE_FALLBACK_URL.')
    case 'timeout':
      return tr('The side question timed out. Try again.')
    case 'unreachable':
      return tr('Could not reach the side question endpoint. Check that it is running and try again.')
    case 'http-error':
      return detail ? fill(tr('The side question endpoint returned an error ({detail}).'), { detail }) : tr('The side question failed. Try again.')
    case 'failed':
      return tr('The side question failed. Try again.')
  }
}
