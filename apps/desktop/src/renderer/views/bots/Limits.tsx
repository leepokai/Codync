import { TextInput } from '../../components/Primitives'
import type { Bot, BotDraft } from '@shared/models'
import { AGENT_MESSAGING, GROUP, NEAR_USAGE, PAUSE, SLOW, WITHOUT_YOU, shown, type Limit, type LimitSpec } from '@shared/limits'
import { fill } from '@shared/fill'
import { useEffect, useState } from 'react'
import { CardSection, Reveal, SegmentedChoice, Stepper, ValueRow } from '../../components/Controls'
import { VStack } from '../../components/Stack'
import { SEEDED_THREADS } from '@shared/work'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { GroupLabel, SwitchRow } from './parts'

type Set = <K extends keyof BotDraft>(key: K, value: BotDraft[K]) => void

/** A limit as the form shows it: what was changed here, else the host's. */
const limitOf = (draft: { limits?: Record<string, Limit> }, saved: Bot, key: string): Limit | undefined =>
  draft.limits?.[key] ?? saved.limits?.[key]

/** A bot's Limits section: its brakes, each off by default, in two groups (docs/features/usage-limits.md#usage-brakes).
 * Only the ones the host has (its bots say). */
export function LimitsSection({ draft, saved, set }: { draft: BotDraft; saved: Bot; set: Set }) {
  const near = shown(NEAR_USAGE, saved.limits)
  const without = shown(WITHOUT_YOU, saved.limits)
  const usage = saved.slowNearLimit !== null || saved.pauseNearLimit !== null || near.length > 0
  const threads = saved.maxThreads !== null
  const messaging = saved.agentMessaging !== null
  if (!threads && !usage && without.length === 0 && !messaging) return null
  const setLimit = (key: string, limit: Limit) => set('limits', { ...draft.limits, [key]: limit })
  return (
    <CardSection title="Limits" fold="bot.limits">
      {/* Only from a host that has the box (its bots say). */}
      {threads ? <ThreadsAtOnce draft={draft} saved={saved} set={set} /> : null}
      {usage ? <GroupLabel title="Near usage limit" /> : null}
      {saved.slowNearLimit !== null ? (
        <Brake
          spec={SLOW}
          on={draft.slowNearLimit ?? saved.slowNearLimit}
          at={draft.slowNearLimitPercent ?? saved.slowNearLimitPercent}
          setOn={(on) => set('slowNearLimit', on)}
          setAt={(at) => set('slowNearLimitPercent', at)}
        />
      ) : null}
      {saved.pauseNearLimit !== null ? (
        <Brake
          spec={PAUSE}
          on={draft.pauseNearLimit ?? saved.pauseNearLimit}
          at={draft.pauseNearLimitPercent ?? saved.pauseNearLimitPercent}
          setOn={(on) => set('pauseNearLimit', on)}
          setAt={(at) => set('pauseNearLimitPercent', at)}
        />
      ) : null}
      {near.map((spec) => <LimitRow key={spec.key} spec={spec} limit={limitOf(draft, saved, spec.key)} set={setLimit} />)}
      {without.length || messaging ? <GroupLabel title="Work without you" /> : null}
      {without.map((spec) => <LimitRow key={spec.key} spec={spec} limit={limitOf(draft, saved, spec.key)} set={setLimit} />)}
      {/* Only for an agent with its own session messaging Codync can close (its bot says). */}
      {messaging ? (
        <SwitchRow
          title={AGENT_MESSAGING.title}
          detail={AGENT_MESSAGING.detail}
          on={draft.agentMessaging ?? saved.agentMessaging ?? false}
          onChange={(on) => set('agentMessaging', on)}
        />
      ) : null}
    </CardSection>
  )
}

/** Threads at once: Unlimited or a specific number typed in (1 to the host's limit), applied on blur or Return; an empty,
 * zero or out-of-range entry goes back to the number it was. */
function ThreadsAtOnce({ draft, saved, set }: { draft: BotDraft; saved: Bot; set: Set }) {
  const store = useStore()
  const tr = useTr()
  const current = draft.maxThreads === undefined ? (saved.maxThreads === 'unlimited' ? null : saved.maxThreads) : draft.maxThreads
  const [text, setText] = useState('')
  useEffect(() => setText(current === null ? '' : String(current)), [current])
  const apply = () => {
    const n = Number(text)
    if (/^\d+$/.test(text.trim()) && n >= 1 && n <= store.maxThreadsLimit) set('maxThreads', n)
    else setText(current === null ? '' : String(current))
  }
  return (
    <VStack gap={16}>
      <ValueRow label="Threads at once" detail={current === null ? "Every task starts as soon as it's handed over" : 'At most this many run at once; the rest wait'}>
        {store.unlimitedThreads ? (
          <SegmentedChoice
            selection={current === null ? 'unlimited' : 'number'}
            options={[{ id: 'unlimited', label: 'Unlimited' }, { id: 'number', label: 'Specific number' }]}
            onChange={(id) => set('maxThreads', id === 'unlimited' ? null : Math.min(SEEDED_THREADS, store.maxThreadsLimit))}
          />
        ) : null}
      </ValueRow>
      <Reveal show={current !== null}>
        <ValueRow label="At most">
          <TextInput
            className="field-box tw:block tw:w-full tw:py-2 tw:px-2.5 tw:bg-background tw:[border-radius:var(--radius-m)] tw:text-text tw:select-text tw:[cursor:text] tw:focus:[outline:2px_solid_var(--secondary)] threads-input tw:w-16 tw:text-right tw:tabular-nums"
            inputMode="numeric"
            aria-label={tr('At most')}
            value={text}
            onChange={(e) => setText(e.target.value)}
            // Focusing selects the number, so what's typed replaces it (as on the phones); the click's mouseup would
            // otherwise drop the selection for a caret.
            onFocus={(e) => e.currentTarget.select()}
            onMouseUp={(e) => e.preventDefault()}
            onBlur={apply}
            onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
          />
        </ValueRow>
      </Reveal>
    </VStack>
  )
}

/** A group's Limits section: how far its room turns go. */
export function GroupLimitsSection({ limits, saved, set }: { limits: Record<string, Limit> | undefined; saved: Bot; set: (key: string, limit: Limit) => void }) {
  const specs = shown(GROUP, saved.limits)
  if (specs.length === 0) return null
  return (
    <CardSection title="Limits" fold="group.limits">
      {specs.map((spec) => <LimitRow key={spec.key} spec={spec} limit={limitOf({ limits }, saved, spec.key)} set={set} />)}
    </CardSection>
  )
}

/** One limit of the host's `limits` map. */
export function LimitRow({ spec, limit, set }: { spec: LimitSpec; limit: Limit | undefined; set: (key: string, limit: Limit) => void }) {
  if (!limit) return null
  return <Brake spec={spec} on={limit.on} at={limit.at} setOn={(on) => set(spec.key, { ...limit, on })} setAt={(at) => set(spec.key, { ...limit, at })} />
}

/** One brake: its switch, and while it's on, the number it holds to (one row, so the card draws no line inside). */
function Brake({ spec, on, at, setOn, setAt }: {
  spec: LimitSpec
  on: boolean
  at: number | null
  setOn: (on: boolean) => void
  setAt: (at: number) => void
}) {
  const tr = useTr()
  const format = (n: number) => spec.unit === 'percent' ? `${n}%` : spec.unit === 'minutes' ? fill(tr('{count} min'), { count: String(n) }) : String(n)
  return (
    <VStack gap={16}>
      <SwitchRow title={spec.title} detail={spec.detail} on={on} onChange={setOn} />
      {at !== null ? (
        <Reveal show={on}>
          <ValueRow label={spec.label}>
            <Stepper
              label={spec.label}
              value={at / spec.step}
              min={spec.min / spec.step}
              max={spec.max / spec.step}
              format={(step) => format(step * spec.step)}
              onChange={(step) => setAt(step * spec.step)}
            />
          </ValueRow>
        </Reveal>
      ) : null}
    </VStack>
  )
}
