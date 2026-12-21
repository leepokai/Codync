import { Action } from '../../components/Primitives'
import { useEffect, useState } from 'react'
import { needsYou, type Bot, type Entry } from '@shared/models'
import { Reveal } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { prefs, usePref } from '../../lib/prefs'
import { useTr } from '../../lib/use-language'
import { useFollowEnd } from './follow-end'
import { Nested, TraceRow } from './TraceView'
import { nestedSteps } from './trace-turns'

/** The bot's current activity and elapsed time; with thinking details on (Settings), a click unfolds the turn's steps. */
export function WorkingIndicator({ bot, steps }: { bot: Bot; steps: Entry[] }) {
  const tr = useTr()
  const [details] = usePref(prefs.thinkingDetails)
  const waiting = needsYou(bot)
  const [expanded, setExpanded] = useState(false)
  const open = details && expanded
  const status = (
    <HStack as="span" gap={8} className="working-status tw:min-w-0 tw:max-w-full">
      <ThinkingOrb state={waiting ? 'listening' : 'working'} size={16} color={waiting ? 'var(--warning)' : 'var(--secondary)'} />
      <Text size="subheadline" tone={waiting ? 'attention' : 'secondary'} truncate grow>{tr(bot.activity || 'Working…')}</Text>
      {bot.startedAt ? <Timer since={bot.startedAt} /> : null}
      {details ? (
        <span className={`disclosure-chevron tw:flex tw:text-secondary tw:[transition:transform_var(--layout)] tw:[&.open]:[transform:rotate(90deg)] ${open ? ' open' : ''}`}>
          <Icon name="chevron.right" size={10} weight="semibold" />
        </span>
      ) : null}
    </HStack>
  )
  return (
    <VStack align="flex-start" className="agent-inset tw:pr-10">
      <div className={open ? 'working tw:flex tw:flex-col tw:[width:fit-content] tw:[max-width:var(--agent-bubble-max)] tw:p-3 tw:[border-radius:var(--radius-xl)] tw:[background:var(--bubble-agent)] tw:text-left tw:min-w-0 tw:overflow-hidden tw:[interpolate-size:allow-keywords] tw:[transition:width_var(--layout)] tw:[&.expanded]:w-full tw:[&_.reveal]:[contain:inline-size] expanded' : 'working tw:flex tw:flex-col tw:[width:fit-content] tw:[max-width:var(--agent-bubble-max)] tw:p-3 tw:[border-radius:var(--radius-xl)] tw:[background:var(--bubble-agent)] tw:text-left tw:min-w-0 tw:overflow-hidden tw:[interpolate-size:allow-keywords] tw:[transition:width_var(--layout)] tw:[&.expanded]:w-full tw:[&_.reveal]:[contain:inline-size]'}>
        {details ? (
          <Action className="working-toggle tw:min-w-0 tw:max-w-full tw:flex tw:text-left" onClick={() => setExpanded((x) => !x)} aria-expanded={open} title={tr(open ? 'Hide steps' : 'Show steps')}>
            {status}
          </Action>
        ) : (
          status
        )}
        <Reveal show={open}>
          <WorkingSteps steps={steps} />
        </Reveal>
      </div>
    </VStack>
  )
}

/** The turn's thinking, narration, tool calls and plan in a bounded box that follows new steps until the reader scrolls
 * up. A turn can have none yet: Claude's thinking text arrives as its thinking ends. */
function WorkingSteps({ steps }: { steps: Entry[] }) {
  const tr = useTr()
  const follow = useFollowEnd()
  return (
    <div ref={follow.ref} className="working-steps tw:max-h-70 tw:overflow-y-auto tw:pt-3 tw:[font-size:var(--text-callout)]" onScroll={follow.onScroll}>
      <VStack gap={10}>
        {steps.length === 0 ? <Text tone="tertiary">{tr('Nothing yet.')}</Text> : null}
        {nestedSteps(steps).map(({ entry, depth }) => (
          <Nested key={entry.id} depth={depth}>
            <TraceRow entry={entry} unfolded />
          </Nested>
        ))}
      </VStack>
    </div>
  )
}

/** `Text(date, style: .timer)`: 0:42, 12:05, 1:02:33. `until` holds it at a time that has passed. */
export function Timer({ since, until }: { since: number; until?: number }) {
  const [now, setNow] = useState(Date.now())
  useEffect(() => {
    if (until !== undefined) return
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [until])
  const s = Math.max(0, Math.floor(((until ?? now) - since) / 1000))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const sec = String(s % 60).padStart(2, '0')
  return <Text size="footnote" tone="tertiary" tabular>{h ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`}</Text>
}
