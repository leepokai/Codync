import { Action } from '../../components/Primitives'
import { useContext } from 'react'
import type { Entry } from '@shared/models'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { analytics } from '../../store/analytics'
import { OpenThread } from '../NavRail'
import { OpenPanelThread } from './DetailsPanel'
import { openPlanThread } from './plan-notice-open'

/** A plan's line in a conversation, which opens what it names (a plan thread, a version of the plan, a working
 * thread); plain text where nothing can open it. */
export function PlanNotice({ icon, text, open }: { icon: string; text: string; open?: () => void }) {
  if (!open) return <Text as="div" size="footnote" tone="secondary" className="chat-notice tw:text-center">{text}</Text>
  return (
    <Action className="chat-plan-notice tw:flex tw:items-center tw:gap-1.5 tw:max-w-full tw:my-0 tw:mx-auto tw:[padding:3px_8px] tw:[border-radius:var(--radius-xs)] tw:text-secondary tw:[transition:background-color_var(--hover)] tw:hover:[background:rgba(var(--text-rgb),_0.06)]" onClick={open}>
      <Icon name={icon} size={10} />
      <Text size="footnote" tone="secondary" truncate>{text}</Text>
    </Action>
  )
}

/** `Planning · …` and `Working from plan · …` in a bot's chat: they open the plan thread (`data.planThread`) as a tab
 * of the panel beside the chat, or on the Threads page once it has left the bot's work (or outside a chat). */
export function PlanThreadNotice({ entry, text }: { entry: Entry; text: string }) {
  const store = useStore()
  const openInPanel = useContext(OpenPanelThread)
  const openThread = useContext(OpenThread)
  const plan = entry.data.planThread
  const open = plan && (openInPanel || openThread) ? () => {
    const panel = openPlanThread(plan.id, openInPanel, openThread && (() => openThread({ computerId: store.computer.id, botId: entry.botId }, plan.id)))
    analytics.track({ event: 'plan_notice_opened', panel })
  } : undefined
  return <PlanNotice icon="list.bullet.clipboard" text={text} open={open} />
}
