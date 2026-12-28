import { Action } from '../../components/Primitives'
import { useContext } from 'react'
import type { Entry } from '@shared/models'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { analytics } from '../../store/analytics'
import { OpenBeside } from './panel-opener'

/** A line in a conversation that opens what it names (a plan thread, a version of the plan, a working thread, a bot just
 * created); plain text where nothing can open it. */
export function PlanNotice({ icon, text, open }: { icon: string; text: string; open?: () => void }) {
  if (!open) return <Text as="div" size="footnote" tone="secondary" className="chat-notice">{text}</Text>
  return (
    <Action className="chat-plan-notice" onClick={open}>
      <Icon name={icon} size={10} />
      <Text size="footnote" tone="secondary" truncate>{text}</Text>
    </Action>
  )
}

/** `Planning · …` and `Working from plan · …` in a bot's chat: they open the plan thread (`data.planThread`). */
export function PlanThreadNotice({ entry, text }: { entry: Entry; text: string }) {
  const beside = useContext(OpenBeside)
  const plan = entry.data.planThread
  const open = plan && beside ? () => {
    void beside.thread(entry.botId, plan.id).then((panel) => analytics.track({ event: 'plan_notice_opened', panel }))
  } : undefined
  return <PlanNotice icon="list.bullet.clipboard" text={text} open={open} />
}
