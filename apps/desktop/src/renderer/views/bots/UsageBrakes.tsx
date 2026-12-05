import type { Bot, BotDraft } from '@shared/models'
import { BRAKE_PERCENTS, BRAKE_STEP } from '@shared/work'
import { CardSection, Reveal, Stepper, ValueRow } from '../../components/Controls'
import { VStack } from '../../components/Stack'
import { SwitchRow } from './parts'

type Set = <K extends keyof BotDraft>(key: K, value: BotDraft[K]) => void

/** A bot's Usage limits section: its usage brakes, each off by default, with the usage percent it starts at
 * (docs/features/usage-limits.md#usage-brakes). Only the brakes the host has (its bots say). */
export function UsageBrakes({ draft, saved, set }: { draft: BotDraft; saved: Bot; set: Set }) {
  if (saved.slowNearLimit === null && saved.pauseNearLimit === null) return null
  return (
    <CardSection title="Usage limits" fold="bot.usage">
      {saved.slowNearLimit !== null ? (
        <Brake
          title="Slow down near usage limit"
          detail="Near the agent's usage limit, run one thread at a time. Off: up to Threads at once."
          on={draft.slowNearLimit ?? saved.slowNearLimit}
          percent={draft.slowNearLimitPercent ?? saved.slowNearLimitPercent}
          setOn={(on) => set('slowNearLimit', on)}
          setPercent={(at) => set('slowNearLimitPercent', at)}
        />
      ) : null}
      {saved.pauseNearLimit !== null ? (
        <Brake
          title="Pause bot-to-bot work near usage limit"
          detail="Near an agent's usage limit, work bots hand each other without you pauses until you press Continue."
          on={draft.pauseNearLimit ?? saved.pauseNearLimit}
          percent={draft.pauseNearLimitPercent ?? saved.pauseNearLimitPercent}
          setOn={(on) => set('pauseNearLimit', on)}
          setPercent={(at) => set('pauseNearLimitPercent', at)}
        />
      ) : null}
    </CardSection>
  )
}

/** One brake: its switch, and while it's on, the percent it starts at (one row, so the card draws no line inside). */
function Brake({ title, detail, on, percent, setOn, setPercent }: {
  title: string
  detail: string
  on: boolean
  percent: number | null
  setOn: (on: boolean) => void
  setPercent: (percent: number) => void
}) {
  return (
    <VStack gap={16}>
      <SwitchRow title={title} detail={detail} on={on} onChange={setOn} />
      {percent !== null ? (
        <Reveal show={on}>
          <ValueRow label="Starts at">
            <Stepper
              label="Starts at"
              value={percent / BRAKE_STEP}
              min={BRAKE_PERCENTS.min / BRAKE_STEP}
              max={BRAKE_PERCENTS.max / BRAKE_STEP}
              format={(step) => `${step * BRAKE_STEP}%`}
              onChange={(step) => setPercent(step * BRAKE_STEP)}
            />
          </ValueRow>
        </Reveal>
      ) : null}
    </VStack>
  )
}
