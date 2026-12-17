import { useContext } from 'react'
import type { Entry } from '@shared/models'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { OpenThread } from '../NavRail'
import { OpenPanelThread } from './DetailsPanel'
import { openPlanThread } from './plan-notice-open'
import { threadAskLine } from './thread-ask'

/** The compact line a thread's question leaves in the bot's chat (`data.threadAsk`): who asked, never what. Opens the
 * thread beside the chat, or on the Threads page once it has left the bot's work. */
export function ThreadAskRow({ entry }: { entry: Entry }) {
  const tr = useTr()
  const store = useStore()
  const openInPanel = useContext(OpenPanelThread)
  const openThread = useContext(OpenThread)
  const ask = entry.data.threadAsk!
  const { failed, details } = threadAskLine(ask, tr)
  return (
    <button
      className={failed ? 'press conversation-link failed' : 'press conversation-link'}
      title={tr('Open thread')}
      onClick={() => {
        const opened = () => analytics.track({ event: 'outside_thread_opened', kind: 'question' })
        const onPage = openThread && (() => void openThread({ computerId: store.computer.id, botId: entry.botId }, ask.taskId).then((found) => found && opened()))
        if (openPlanThread(ask.taskId, openInPanel, onPage)) opened()
      }}
    >
      {failed ? <Icon name="exclamationmark.triangle.fill" size={10} color="var(--danger)" /> : null}
      <Text size="footnote">{tr('Message from')}</Text>
      <Icon name="arrow.turn.down.right" size={11} />
      <Text size="footnote" weight="semibold" tone={failed ? 'danger' : 'text'} truncate>{ask.title}</Text>
      {details.map((part) => <Text key={part} size="footnote" tone="secondary">· {part}</Text>)}
      <Icon name="chevron.right" size={10} color="var(--tertiary)" />
    </button>
  )
}
