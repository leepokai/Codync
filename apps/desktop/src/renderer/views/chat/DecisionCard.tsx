import { Action, TextInput } from '../../components/Primitives'
import { useEffect, useRef, useState } from 'react'
import type { DecisionStatus, Entry } from '@shared/models'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { useTr } from '../../lib/use-language'
import { ThreadLine } from './PermissionCard'
import { decisionChoice, decisionQuestion } from './requests'
import './permission-card.css'

/** The card a bot's `request_decision` puts in the chat: its question, a numbered row per option (the suggested one
 *  marked), a last row for the user's own words, and what was picked. The bot's call returned when it asked: a press
 *  (`respondDecision`) reaches the bot as the user's next message; own words go as an ordinary message, which the
 *  computer takes as the answer. The card stays open past the bot's turn until it is answered. An answer that waits for
 *  the running turn to end says so here (`answerWaits`), and a press on it is in no queue: `sendNow` hands it over. A
 *  thread's card says which task it comes from and has no row for own words: a message typed in the chat goes to the
 *  bot, and words are written to it in the thread. A plan thread's own cards live in that thread, where own words go to
 *  the thread; its start card (`planStart`) is answered in words by its message box. */
export function DecisionCard({ entry, answering, respond, reply, sendNow }: {
  entry: Entry
  answering: string | null
  respond: (choice: string) => void
  reply: (text: string) => void
  sendNow: () => void
}) {
  const tr = useTr()
  const d = entry.data
  const status = d.status as DecisionStatus | undefined
  const question = useRef<HTMLElement>(null)
  const { expanded, height, toggle, settle } = useExpand(question)
  const clamped = useClamped(question, expanded)
  const pending = status === 'pending'
  const choices = d.choices ?? []
  const chosen = d.selected ? decisionChoice(d, d.selected, tr) : null
  const suggested = d.recommended ?? null
  return (
    // The task's row on the bot's Details finds its card by this.
    <div className="agent-inset">
      <VStack gap={12} className="permission-card decision-card">
        <HStack gap={8} align="flex-start">
          <div className="decision-card-question-box" style={{ maxHeight: height ?? undefined }} onTransitionEnd={settle}>
            <Text ref={question} as="div" size="headline" weight="semibold" tone="text" lines={expanded ? undefined : 4} className="selectable permission-card-title decision-card-question">
              {decisionQuestion(d, tr)}
            </Text>
          </div>
          {expanded || clamped ? (
            <IconButton title={expanded ? 'Collapse' : 'Expand'} icon={expanded ? 'chevron.up' : 'chevron.down'} size={24} className="decision-card-more" onClick={toggle} />
          ) : null}
        </HStack>
        <ThreadLine entry={entry} />
        {pending ? (
          <VStack gap={2} className="decision-options">
            {choices.map((choice, i) => (
              <Action
                key={`${i}-${choice}`}
                className={answering === null || answering === choice ? 'decision-option' : 'decision-option dimmed'}
                disabled={answering !== null}
                onClick={() => respond(choice)}
              >
                <OptionBadge>{answering === choice ? <Spinner size={12} /> : i + 1}</OptionBadge>
                <HStack gap={10} wrap grow>
                  <Text size="body" weight={suggested === i ? 'semibold' : 'regular'} tone="text" grow="words" className="decision-option-label">{decisionChoice(d, choice, tr)}</Text>
                  {suggested === i ? <Text size="caption" tone="tertiary">{tr('Suggested')}</Text> : null}
                </HStack>
              </Action>
            ))}
            {/* A plan's start card is answered in words by the plan thread's own message box. */}
            {d.thread || d.planStart || d.ownWords === false ? null : <OwnAnswer disabled={answering !== null} reply={reply} />}
          </VStack>
        ) : (
          <HStack gap={8}>
            <VStack gap={4} grow>
              <HStack gap={6}>
                <Icon name={status === 'answered' ? 'checkmark' : 'clock'} size={10} color="var(--secondary)" />
                <Text as="div" size="caption" weight="medium" tone="secondary" className="decision-outcome">
                  {status === 'answered' && chosen
                    ? (d.forUser ? `${chosen} · ${tr('Answered for you')}` : chosen)
                    : d.askedAgain ? tr('Asked again below') : tr('No answer — the bot moved on')}
                </Text>
              </HStack>
              {d.answerWaits ? <Text as="div" size="caption" tone="tertiary">{tr('The bot reads it once this turn ends')}</Text> : null}
            </VStack>
            {d.answerWaits ? <IconButton title="Send now" icon="arrow.turn.down.right" disabled={answering !== null} onClick={sendNow} /> : null}
          </HStack>
        )}
      </VStack>
    </div>
  )
}

/** A row's number, or the own answer's pencil: a screen reader reads the row itself. The approval card's rows have it
 *  too. */
export function OptionBadge({ children }: { children: React.ReactNode }) {
  return (
    <span className="decision-badge" aria-hidden>
      <Text size="caption" weight="semibold" tone="secondary" tabular>{children}</Text>
    </span>
  )
}

/** The last row: the user's own answer, sent with Return or the send button. A pencil marks it, not a number: a typed
 *  number only ever picks an option. */
function OwnAnswer({ disabled, reply }: { disabled: boolean; reply: (text: string) => void }) {
  const tr = useTr()
  const [text, setText] = useState('')
  const send = () => {
    if (!text.trim() || disabled) return
    reply(text.trim())
    setText('')
  }
  const prompt = tr('Something else')
  return (
    <div className={disabled ? 'decision-option decision-own dimmed' : 'decision-option decision-own'}>
      <OptionBadge><Icon name="pencil" size={11} /></OptionBadge>
      <TextInput
        value={text}
        placeholder={prompt}
        aria-label={prompt}
        disabled={disabled}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
            e.preventDefault()
            send()
          }
        }}
      />
      {text.trim() ? <IconButton title="Send" icon="arrow.up" size={24} disabled={disabled} onClick={send} /> : null}
    </div>
  )
}

/** Expands and collapses the clamped question with an animated height (`--layout`): the box's max-height runs from the
 *  height it has to the height it will have, and is lifted once it settles so the text can reflow. */
function useExpand(ref: React.RefObject<HTMLElement | null>) {
  const [expanded, setExpanded] = useState(false)
  const [collapsing, setCollapsing] = useState(false)
  const [height, setHeight] = useState<number | null>(null)
  const toggle = () => {
    const el = ref.current
    if (!el) return
    // Reduced motion (`--layout: 0s`) fires no transitionend: switch straight away.
    if (el.parentElement && getComputedStyle(el.parentElement).transitionDuration === '0s') {
      setExpanded(!expanded)
      return
    }
    const from = el.getBoundingClientRect().height
    if (!expanded) {
      setHeight(from)
      setExpanded(true)
      requestAnimationFrame(() => setHeight(el.scrollHeight))
    } else {
      setHeight(from)
      setCollapsing(true)
      requestAnimationFrame(() => setHeight(Number.parseFloat(getComputedStyle(el).lineHeight) * 4))
    }
  }
  const settle = () => {
    if (collapsing) {
      setCollapsing(false)
      setExpanded(false)
    }
    setHeight(null)
  }
  return { expanded, height, toggle, settle }
}

/** Whether the clamped question hides lines, so the expand button only shows when there is more to read. */
function useClamped(ref: React.RefObject<HTMLElement | null>, expanded: boolean) {
  const [clamped, setClamped] = useState(false)
  useEffect(() => {
    const el = ref.current
    if (!el || expanded) return
    const observer = new ResizeObserver(() => setClamped(el.scrollHeight > el.clientHeight + 1))
    observer.observe(el)
    return () => observer.disconnect()
  }, [ref, expanded])
  return clamped
}
