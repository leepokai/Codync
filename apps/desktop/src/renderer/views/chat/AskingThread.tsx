import { Action } from '../../components/Primitives'
import { useContext } from 'react'
import type { Entry } from '@shared/models'
import { threadSource } from '@shared/threads'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { OpenThread } from '../NavRail'

/** After the author's name in a conversation between bots: the thread of theirs that asked. Opens it, unless the host
 * hides which it is or its bot isn't on this computer. */
export function AskingThread({ from }: { from: NonNullable<Entry['data']['fromThread']> }) {
  const tr = useTr()
  const store = useStore()
  const openThread = useContext(OpenThread)
  const { botId, taskId } = from
  const line = <>
    <Icon name="arrow.turn.down.right" size={10} />
    <Text size="caption" tone="tertiary" truncate>{threadSource(from, tr)}</Text>
  </>
  if (!openThread || !botId || from.titleHidden || !store.bots.has(botId)) return <span className="asking-thread tw:[flex:1_1_0] tw:flex tw:items-center tw:gap-1 tw:min-w-0 tw:text-tertiary">{line}</span>
  return (
    <Action
      className="press asking-thread tw:[flex:1_1_0] tw:flex tw:items-center tw:gap-1 tw:min-w-0 tw:text-tertiary"
      title={tr('Open thread')}
      onClick={() => {
        void openThread({ computerId: store.computer.id, botId }, taskId).then((found) => {
          if (found) analytics.track({ event: 'outside_thread_opened', kind: 'question' })
        })
      }}
    >
      {line}
      <Icon name="chevron.right" size={9} />
    </Action>
  )
}
