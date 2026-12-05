import { useContext } from 'react'
import type { Entry } from '@shared/models'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { OpenThread } from '../NavRail'

/** A plan's line in a conversation, which opens what it names (a plan thread, a version of the plan, a working
 * thread); plain text where nothing can open it. */
export function PlanNotice({ icon, text, open }: { icon: string; text: string; open?: () => void }) {
  if (!open) return <Text as="div" size="footnote" tone="secondary" className="chat-notice">{text}</Text>
  return (
    <button className="chat-plan-notice" onClick={open}>
      <Icon name={icon} size={10} />
      <Text size="footnote" tone="secondary" truncate>{text}</Text>
    </button>
  )
}

/** `Planning · …` and `Working from plan · …` in a bot's chat: they open the plan thread (`data.planThread`). */
export function PlanThreadNotice({ entry, text }: { entry: Entry; text: string }) {
  const store = useStore()
  const openThread = useContext(OpenThread)
  const plan = entry.data.planThread
  const open = plan && openThread ? () => openThread({ computerId: store.computer.id, botId: entry.botId }, plan.id) : undefined
  return <PlanNotice icon="list.bullet.clipboard" text={text} open={open} />
}
