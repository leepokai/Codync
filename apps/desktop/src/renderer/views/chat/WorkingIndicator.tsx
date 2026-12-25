import { Action } from '../../components/Primitives'
import { useEffect, useState } from 'react'
import type { Entry } from '@shared/models'
import { Reveal } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { clock } from '../../lib/clock'
import { prefs, usePref } from '../../lib/prefs'
import { useTr } from '../../lib/use-language'
import { useFollowEnd } from './follow-end'
import { Nested, StepRow } from './StepRow'
import { nestedSteps } from './steps'

/** What a turn does right now, since when, and whether it waits for the user. */
export interface Now { activity?: string; startedAt?: number | null; needsYou?: boolean }

/** A turn's current activity and elapsed time; with thinking details on (Settings), a click unfolds its steps. */
export function WorkingIndicator({ now, steps }: { now: Now; steps: Entry[] }) {
  const tr = useTr()
  const [details] = usePref(prefs.thinkingDetails)
  const waiting = !!now.needsYou
  const [expanded, setExpanded] = useState(false)
  const open = details && expanded
  const status = (
    <HStack as="span" gap={8} className="working-status">
      <ThinkingOrb state={waiting ? 'listening' : 'working'} size={16} color={waiting ? 'var(--warning)' : 'var(--secondary)'} />
      <Text size="subheadline" tone={waiting ? 'attention' : 'secondary'} truncate grow>{tr(now.activity || 'Working…')}</Text>
      {now.startedAt ? <Timer since={now.startedAt} /> : null}
      {details ? (
        <span className={`disclosure-chevron${open ? ' open' : ''}`}>
          <Icon name="chevron.right" size={10} weight="semibold" />
        </span>
      ) : null}
    </HStack>
  )
  return (
    <VStack align="flex-start" className="working-room">
      <div className={open ? 'working expanded' : 'working'}>
        {details ? (
          <Action className="working-toggle" onClick={() => setExpanded((x) => !x)} aria-expanded={open} title={tr(open ? 'Hide steps' : 'Show steps')}>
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
    <div ref={follow.ref} className="working-steps" onScroll={follow.onScroll}>
      <VStack gap={10}>
        {steps.length === 0 ? <Text tone="tertiary">{tr('Nothing yet.')}</Text> : null}
        {nestedSteps(steps).map(({ entry, depth }) => (
          <Nested key={entry.id} depth={depth}>
            <StepRow entry={entry} />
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
  return <Text size="footnote" tone="tertiary" tabular>{clock(Math.max(0, (until ?? now) - since) / 1000)}</Text>
}
