import { useState } from 'react'
import { holdText, isPlan, PLAN_READ_ONLY, planLinks, unisolatedText } from '@shared/plans'
import type { WorkTask } from '@shared/work'
import { Reveal } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'

/**
 * Under a thread's title: on a plan thread, `Planning · read only`, which explains on a click what holds its agent
 * (`hold`), and a `Working · <title>` line per working thread started from it; on a working thread, `From plan · <title>
 * · v3`. A link opens its thread (`open`, absent where nothing can). Nothing for any other thread.
 */
export function PlanLines({ task, work, open }: { task: WorkTask; work: readonly WorkTask[]; open?: (taskId: string) => void }) {
  const tr = useTr()
  const [explained, setExplained] = useState(false)
  const plan = isPlan(task)
  const links = planLinks(task, work, tr)
  const unisolated = unisolatedText(task, tr)
  if (!plan && !links.length) return null
  return (
    <VStack gap={4} align="center" className="thread-plan-lines">
      {plan ? (
        <>
          <button className="thread-option thread-plan-line" aria-expanded={explained} title={tr(holdText(task.hold))} onClick={() => setExplained((e) => !e)}>
            <Icon name="lock" size={10} />
            <Text size="caption" tone="secondary">{tr(PLAN_READ_ONLY)}</Text>
          </button>
          <Reveal show={explained}>
            <Text as="div" size="caption" tone="secondary" className="thread-plan-hold">{tr(holdText(task.hold))}</Text>
            {unisolated ? <Text as="div" size="caption" tone="secondary" className="thread-plan-hold">{unisolated}</Text> : null}
          </Reveal>
        </>
      ) : null}
      {links.map((link) => (
        <button key={link.taskId} className="thread-option thread-plan-line" disabled={!open} title={link.text} onClick={() => open?.(link.taskId)}>
          <Icon name={plan ? 'arrow.triangle.branch' : 'list.bullet.clipboard'} size={10} />
          <Text size="caption" tone="secondary" truncate>{link.text}</Text>
        </button>
      ))}
    </VStack>
  )
}
