import type { RoundState } from '@shared/models'
import { Icon } from '../../components/Icon'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useTr } from '../../lib/use-language'
import { STATE_WORDS } from './conversation-state'

/** How the answer of one of several stands, beside its name; nothing for one that wasn't asked, or that the user stopped. */
export function AnswerMark({ state }: { state?: RoundState }) {
  const tr = useTr()
  if (!state || state === 'stopped') return null
  return (
    <span className="answer-mark" role="img" aria-label={tr(STATE_WORDS[state])} title={tr(STATE_WORDS[state])}>
      {state === 'waiting' ? <ThinkingOrb size={13} color="var(--secondary)" />
        : state === 'failed' ? <Icon name="exclamationmark.triangle.fill" size={10} color="var(--danger)" />
          : state === 'passed' ? <Icon name="minus.circle" size={11} color="var(--tertiary)" />
            : <Icon name="checkmark" size={10} weight="semibold" color="var(--secondary)" />}
    </span>
  )
}
