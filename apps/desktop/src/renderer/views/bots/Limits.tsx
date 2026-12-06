import type { Bot, BotDraft } from '@shared/models'
import { GROUP, NEAR_USAGE, PAUSE, SLOW, WITHOUT_YOU, shown, type Limit, type LimitSpec } from '@shared/limits'
import { fill } from '@shared/fill'
import { CardSection, Reveal, Stepper, ValueRow } from '../../components/Controls'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { SwitchRow } from './parts'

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
  if (!usage && without.length === 0) return null
  const setLimit = (key: string, limit: Limit) => set('limits', { ...draft.limits, [key]: limit })
  return (
    <CardSection title="Limits" fold="bot.limits">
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
      {without.length ? <GroupLabel title="Work without you" /> : null}
      {without.map((spec) => <LimitRow key={spec.key} spec={spec} limit={limitOf(draft, saved, spec.key)} set={setLimit} />)}
    </CardSection>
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

/** A group of brakes' heading inside the card. */
function GroupLabel({ title }: { title: string }) {
  const tr = useTr()
  return <Text as="div" size="footnote" weight="semibold" tone="secondary">{tr(title)}</Text>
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
