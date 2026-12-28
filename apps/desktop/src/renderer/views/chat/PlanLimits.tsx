import { useEffect } from 'react'
import { fill } from '@shared/fill'
import { isGroup } from '@shared/models'
import { ProgressBar } from '../../components/Controls'
import { HStack } from '../../components/Stack'
import { Text, type Tone } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useMinuteClock } from '../../lib/use-minute-clock'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { botPlanLimits, type LimitLevel, type PlanLimit } from './plan-limits'
import './plan-limits.css'

const LEVEL_TONE: Record<LimitLevel, Tone> = { ok: 'accent', warn: 'attention', over: 'danger' }

/**
 * Above the message box: the plan limits of the login the bot answers on (its fallback's while it runs on one), as a
 * terminal's status line shows them. The week carries its day and a mark where a steady pace would be. Nothing while the
 * login has no reading. The countdowns move every minute.
 */
export function PlanLimits({ botId }: { botId: string }) {
  const store = useStore()
  const tr = useTr()
  const bot = store.bots.get(botId) ?? null
  const hasLimits = !!bot && !isGroup(bot) && botPlanLimits(store.usage, bot).length > 0
  const now = useMinuteClock(hasLimits)
  useEffect(() => {
    if (hasLimits) analytics.track({ event: 'plan_limits_shown' })
  }, [hasLimits])
  if (!bot || isGroup(bot) || !hasLimits) return null
  return (
    <HStack className="plan-limits" gap={14} wrap role="group" aria-label={tr('Usage limits')}>
      {botPlanLimits(store.usage, bot, now)
        .slice(0, 3)
        .map((l) => (
          <LimitItem key={l.id} limit={l} />
        ))}
    </HStack>
  )
}

function LimitItem({ limit }: { limit: PlanLimit }) {
  const tr = useTr()
  const pct = Math.min(100, Math.max(0, limit.percent))
  const detail = [
    `${tr(limit.title)} ${Math.round(limit.percent * 10) / 10}%`,
    limit.reset ? fill(tr('resets in {time}'), { time: limit.reset }) : null,
    limit.day !== null ? `${tr('Day')} ${limit.day}/7 · ${limit.pace}%` : null,
  ]
    .filter(Boolean)
    .join(' · ')
  return (
    <HStack className={`plan-limit ${limit.level}`} gap={6} title={detail}>
      <Text size="callout" tone="tertiary" className="plan-limit-title">
        {tr(limit.title)}
      </Text>
      <Text size="callout" weight="semibold" tone={LEVEL_TONE[limit.level]} tabular className="plan-limit-value">
        {Math.round(limit.percent)}%
      </Text>
      <span className="plan-limit-bar" aria-hidden="true">
        <ProgressBar value={pct / 100} label={tr(limit.title)} className="plan-limit-track" />
        {limit.pace !== null ? <span className="plan-limit-pace" style={{ left: `${limit.pace}%` }} /> : null}
      </span>
      {limit.reset ? (
        <Text size="callout" tone="tertiary" tabular className="plan-limit-reset">
          ↻ {limit.reset}
        </Text>
      ) : null}
      {limit.day !== null ? (
        <Text size="callout" tone="tertiary" tabular className="plan-limit-day">
          {limit.day}/7
        </Text>
      ) : null}
    </HStack>
  )
}
