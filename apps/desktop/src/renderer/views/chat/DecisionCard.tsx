import { Action, TextInput } from '../../components/Primitives'
import { useEffect, useRef, useState } from 'react'
import type { DecisionStatus, Entry } from '@shared/models'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { trNow } from '../../lib/tr-now.ts'
import { ThreadLine } from './PermissionCard'
import './permission-card.css'

/** The card a bot's `request_decision` puts in the chat: its question, a numbered row per option (the suggested one
 *  marked), a last row for the user's own words, and what was picked. The bot's call returned when it asked: a press
 *  (`respondDecision`) reaches the bot as the user's next message; own words go as an ordinary message, which the
 *  computer takes as the answer. The card stays open past the bot's turn until it is answered. A thread's card
 *  says which task it comes from and has no row for own words: a typed message goes to the bot in the chat, and only
 *  a press answers the thread. A plan thread's start card (`planStart`) lives in that thread, whose message box answers
 *  it in words. */
export function DecisionCard({ entry, answering, respond, reply }: {
  entry: Entry
  answering: string | null
  respond: (choice: string) => void
  reply: (text: string) => void
}) {
  const d = entry.data
  const status = d.status as DecisionStatus | undefined
  const question = useRef<HTMLElement>(null)
  const { expanded, height, toggle, settle } = useExpand(question)
  const clamped = useClamped(question, expanded)
  const pending = status === 'pending'
  const choices = d.choices ?? []
  const chosen = d.selected ?? null
  const suggested = d.recommended ?? null
  return (
    // The task's row on the bot's Details finds its card by this.
    <div className="agent-inset tw:pr-10">
      <VStack gap={12} className="permission-card tw:[width:fit-content] tw:[min-width:min(100%,_300px)] tw:[max-width:min(100%,_420px)] tw:p-3.5 tw:[background:var(--bubble-agent)] tw:[border-radius:var(--radius-xl)] tw:[&.decision-card]:w-full tw:[&.approval-card]:w-full decision-card">
        <HStack gap={8} align="flex-start">
          <div className="decision-card-question-box tw:flex-1 tw:min-w-0 tw:overflow-hidden tw:[transition:max-height_var(--layout)]" style={{ maxHeight: height ?? undefined }} onTransitionEnd={settle}>
            <Text ref={question} as="div" size="headline" weight="semibold" tone="text" lines={expanded ? undefined : 4} className="selectable permission-card-title tw:wrap-anywhere decision-card-question tw:whitespace-pre-wrap">
              {d.question ?? ''}
            </Text>
          </div>
          {expanded || clamped ? (
            <IconButton title={expanded ? 'Collapse' : 'Expand'} icon={expanded ? 'chevron.up' : 'chevron.down'} size={24} className="decision-card-more tw:flex-none" onClick={toggle} />
          ) : null}
        </HStack>
        <ThreadLine entry={entry} />
        {pending ? (
          <VStack gap={2} className="decision-options tw:[margin-inline:-8px]">
            {choices.map((choice, i) => (
              <Action
                key={`${i}-${choice}`}
                className={answering === null || answering === choice ? 'decision-option tw:flex tw:items-center tw:gap-2.5 tw:w-full tw:min-h-9 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-start tw:[transition:background_var(--hover),_opacity_var(--fade)] tw:[&.dimmed]:opacity-40' : 'decision-option tw:flex tw:items-center tw:gap-2.5 tw:w-full tw:min-h-9 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-start tw:[transition:background_var(--hover),_opacity_var(--fade)] tw:[&.dimmed]:opacity-40 dimmed'}
                disabled={answering !== null}
                onClick={() => respond(choice)}
              >
                <OptionBadge>{answering === choice ? <Spinner size={12} /> : i + 1}</OptionBadge>
                <Text size="body" weight={suggested === i ? 'semibold' : 'regular'} tone="text" className="decision-option-label tw:flex-1 tw:min-w-0 tw:wrap-anywhere">{choice}</Text>
                {suggested === i ? <Text size="caption" tone="tertiary">{trNow('Suggested')}</Text> : null}
              </Action>
            ))}
            {/* A plan's start card is answered in words by the plan thread's own message box. */}
            {d.thread || d.planStart || d.ownWords === false ? null : <OwnAnswer disabled={answering !== null} reply={reply} />}
          </VStack>
        ) : (
          <HStack gap={6}>
            <Icon name={status === 'answered' ? 'checkmark' : 'clock'} size={10} color="var(--secondary)" />
            <Text as="div" size="caption" weight="medium" tone="secondary" className="decision-outcome tw:min-w-0 tw:wrap-anywhere">
              {status === 'answered' && chosen
                ? (d.forUser ? `${chosen} · ${trNow('Answered for you')}` : chosen)
                : d.askedAgain ? trNow('Asked again below') : trNow('No answer — the bot moved on')}
            </Text>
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
    <span className="decision-badge tw:flex-none tw:grid tw:[place-items:center] tw:w-5.5 tw:h-5.5 tw:[border-radius:var(--radius-xs)] tw:bg-field" aria-hidden>
      <Text size="caption" weight="semibold" tone="secondary" tabular>{children}</Text>
    </span>
  )
}

/** The last row: the user's own answer, sent with Return or the send button. A pencil marks it, not a number: a typed
 *  number only ever picks an option. */
function OwnAnswer({ disabled, reply }: { disabled: boolean; reply: (text: string) => void }) {
  const [text, setText] = useState('')
  const send = () => {
    if (!text.trim() || disabled) return
    reply(text.trim())
    setText('')
  }
  const prompt = trNow('Something else')
  return (
    <div className={disabled ? 'decision-option tw:flex tw:items-center tw:gap-2.5 tw:w-full tw:min-h-9 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-start tw:[transition:background_var(--hover),_opacity_var(--fade)] tw:[&.dimmed]:opacity-40 decision-own tw:[&_input]:flex-1 tw:[&_input]:min-w-0 tw:[&_input]:[font-size:var(--text-body)] dimmed' : 'decision-option tw:flex tw:items-center tw:gap-2.5 tw:w-full tw:min-h-9 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-start tw:[transition:background_var(--hover),_opacity_var(--fade)] tw:[&.dimmed]:opacity-40 decision-own tw:[&_input]:flex-1 tw:[&_input]:min-w-0 tw:[&_input]:[font-size:var(--text-body)]'}>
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
