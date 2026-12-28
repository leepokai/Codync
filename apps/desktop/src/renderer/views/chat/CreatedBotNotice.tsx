import { useContext } from 'react'
import type { Entry } from '@shared/models'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { OpenBot } from '../NavRail'
import { PlanNotice } from './PlanNotice'

/** `Created bot …` in a manager's chat: it opens the new bot's chat (`data.createdBotId`); plain text once that bot is gone. */
export function CreatedBotNotice({ entry, botId }: { entry: Entry; botId: string }) {
  const tr = useTr()
  const store = useStore()
  const openBot = useContext(OpenBot)
  const open = openBot && store.bots.has(botId) ? () => {
    analytics.track({ event: 'created_bot_opened' })
    openBot({ computerId: store.computer.id, botId })
  } : undefined
  return <PlanNotice icon="text.bubble" text={tr(entry.data.text ?? '')} open={open} />
}
