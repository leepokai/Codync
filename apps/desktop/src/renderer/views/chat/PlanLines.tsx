import { Action } from '../../components/Primitives'
import { useState } from 'react'
import { isPlan, PLAN_HOLD, PLAN_READ_ONLY, planLinks } from '@shared/plans'
import type { WorkTask } from '@shared/work'
import { Reveal } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'

/**
 * Under a thread's title: on a plan thread, `Planning · read only`, which explains on a click that the OS sandbox holds
 * its agent (no click where the host doesn't say it does), and a `Working · <title>` line per working thread started
 * from it; on a working thread, `From plan · <title> · v3`. A link opens its thread (`open`, absent where nothing can). Nothing
 * for any other thread.
 */
export function PlanLines({ task, work, open }: { task: WorkTask; work: readonly WorkTask[]; open?: (taskId: string) => void }) {
  const tr = useTr()
  const [explained, setExplained] = useState(false)
  const plan = isPlan(task)
  const held = task.hold === 'sandbox'
  const links = planLinks(task, work, tr)
  if (!plan && !links.length) return null
  return (
    <VStack gap={4} align="center" className="thread-plan-lines">
      {plan ? (
        <>
          <Action className="thread-option tw:[flex:0_1_auto] tw:min-w-0 tw:flex tw:items-center tw:gap-1.5 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] tw:[&_>_:not(.truncate)]:flex-none thread-plan-line tw:max-w-full tw:[background:var(--chrome-fill)] tw:rounded-full tw:[box-shadow:var(--shadow-s)] tw:disabled:cursor-default" disabled={!held} aria-expanded={held ? explained : undefined} title={held ? tr(PLAN_HOLD) : undefined} onClick={() => setExplained((e) => !e)}>
            <Icon name="lock" size={10} />
            <Text size="caption" tone="secondary">{tr(PLAN_READ_ONLY)}</Text>
          </Action>
          <Reveal show={held && explained}>
            <Text as="div" size="caption" tone="secondary" className="thread-plan-hold tw:max-w-90 tw:py-1.5 tw:px-3 tw:text-center tw:[line-height:1.4] tw:[background:var(--chrome-fill)] tw:[border-radius:var(--radius-m)] tw:[box-shadow:var(--shadow-s)]">{tr(PLAN_HOLD)}</Text>
          </Reveal>
        </>
      ) : null}
      {links.map((link) => (
        <Action key={link.taskId} className="thread-option tw:[flex:0_1_auto] tw:min-w-0 tw:flex tw:items-center tw:gap-1.5 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] tw:[&_>_:not(.truncate)]:flex-none thread-plan-line tw:max-w-full tw:[background:var(--chrome-fill)] tw:rounded-full tw:[box-shadow:var(--shadow-s)] tw:disabled:cursor-default" disabled={!open} title={link.text} onClick={() => open?.(link.taskId)}>
          <Icon name={plan ? 'arrow.triangle.branch' : 'list.bullet.clipboard'} size={10} />
          <Text size="caption" tone="secondary" truncate>{link.text}</Text>
        </Action>
      ))}
    </VStack>
  )
}
