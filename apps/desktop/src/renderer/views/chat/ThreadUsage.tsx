import { useEffect, useState } from 'react'
import { windowTitle, type Bot, type UsageWindow } from '@shared/models'
import { cacheLine, normalizeSessionContext, type SessionContext } from '@shared/context-insight'
import { fill } from '@shared/fill'
import { compactCount } from '@shared/compact-count'
import { agentOf, contextPercent, heldForUsage, planLevel, type WorkTask } from '@shared/work'
import { CardForm, CardSection, ProgressBar } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useResetLine, useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import { useStore } from '../../store/context'
import { isLimit, isOutOfDate, planLogin } from '../usage/usage-logins'
import { resetDescription, windowReading } from '../usage/usage-model'
import './usage-ring.css'

/** What the thread's ring stands for, from a click on it: the phones' Usage sheet (iOS `ThreadUsageSheet`, Android
 * `ThreadUsageSheet`) part for part. Every window of the plan the thread's login runs on with when each resets (Out of
 * date under them when the computer couldn't refresh them), then how full its conversation is, and whether the
 * computer holds the bot to one thread at a time for it. */
export function ThreadUsage({ bot, task }: { bot: Bot; task: WorkTask }) {
  const tr = useTr()
  const store = useStore()
  useScreenViewed('thread_usage')
  const agent = agentOf(task, bot)
  const plan = agent ? planLogin(store.usage.providers, agent, task.loginProfile) : undefined
  const limits = plan?.login.windows.filter(isLimit) ?? []
  const [insight, setInsight] = useState<SessionContext | null>(null)
  useEffect(() => {
    const thread = task.thread
    const client = store.client
    if (!thread || !client) return
    let current = true
    void client.call('sessionContext', { botId: bot.id, threadId: thread, detail: false }).then(
      (raw) => {
        if (current) setInsight(normalizeSessionContext(raw))
      },
      () => {},
    )
    return () => {
      current = false
    }
  }, [bot.id, task.thread, store.client])
  const context = task.context ?? insight?.occupancy
  const rate = insight ? (insight.sessionHitRate ?? insight.lastTurn?.hitRate ?? null) : null
  return (
    <SheetPage>
      <ModalHeader title={tr('Usage')} />
      <CardForm>
        {plan && limits.length ? (
          <div data-testid="thread-usage-plan">
            <CardSection title={fill(tr('{agent} plan'), { agent: plan.provider.name })} footer={isOutOfDate(plan.login) ? 'Out of date' : undefined}>
              {limits.map((w) => <PlanWindow key={w.id} window={w} />)}
            </CardSection>
          </div>
        ) : null}
        {context ? (
          <div data-testid="thread-usage-context">
            <CardSection title="Context">
              <HStack gap={8}>
                <Text weight="medium" tone="text" grow>{fill(tr('{percent}% full'), { percent: String(contextPercent(context)) })}</Text>
                <Text size="footnote" tone="secondary" tabular>{fill(tr('{used} of {size} tokens'), { used: compactCount(context.used), size: compactCount(context.size) })}</Text>
              </HStack>
            </CardSection>
          </div>
        ) : null}
        {insight ? (
          <div data-testid="thread-usage-cache">
            <CardSection title="Cache">
              <VStack gap={6} align="stretch">
                <Text weight="medium" tone="text">{tr(cacheLine(insight.lastTurn?.cache ?? insight.cache))}</Text>
                {rate != null ? <Text size="footnote" tone="secondary" tabular>{fill(tr('{percent}% cache hit'), { percent: String(Math.round(rate * 100)) })}</Text> : null}
              </VStack>
            </CardSection>
          </div>
        ) : null}
        {bot.work.some(heldForUsage) ? (
          <HStack gap={6} data-testid="thread-usage-held">
            <Icon name="pause.circle" size={13} color="var(--secondary)" />
            <Text size="footnote" tone="secondary">{tr('Running one thread at a time: near the usage limit')}</Text>
          </HStack>
        ) : null}
      </CardForm>
    </SheetPage>
  )
}

/** One plan window: its name and how much is used, the ticks in the ring's colors, and when it resets. */
function PlanWindow({ window: w }: { window: UsageWindow }) {
  const tr = useTr()
  const resetLine = useResetLine()
  const reset = resetDescription(w)
  return (
    <VStack gap={6} align="stretch">
      <HStack gap={8}>
        <Text weight="medium" tone="text" grow truncate>{tr(windowTitle(w))}</Text>
        <Text size="footnote" tone="secondary" tabular>{windowReading(w, tr)}</Text>
      </HStack>
      <ProgressBar className={`usage-ticks ${planLevel(w.percent)}`} value={Math.min(1, Math.max(0, w.percent / 100))} label={windowReading(w, tr)} />
      {reset ? <Text size="caption" tone="tertiary">{resetLine(reset)}</Text> : null}
    </VStack>
  )
}
