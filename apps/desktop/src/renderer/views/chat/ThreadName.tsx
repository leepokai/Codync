import { Action } from '../../components/Primitives'
import { useContext, type CSSProperties } from 'react'
import type { Entry } from '@shared/models'
import { threadSource } from '@shared/threads'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { OpenBeside } from './panel-opener'

type Thread = NonNullable<Entry['data']['fromThread']>

/** A thread as the author of a message, where a bot's name stands: its title in its bot's color, then small the app that
 * started it or `owner`, its bot's name on a page with two bots'. Opens it, unless its bot isn't on this computer. */
export function ThreadName({ from, owner, style }: { from: Thread; owner?: string; style?: CSSProperties }) {
  const tr = useTr()
  const store = useStore()
  const beside = useContext(OpenBeside)
  const { botId, taskId, title, app } = from
  const small = app?.label ?? owner
  const line = <>
    <Text size="subheadline" weight="medium" tone="secondary" truncate style={style}>{title}</Text>
    {small ? <Text size="caption" tone="tertiary" className="thread-name-owner">{small}</Text> : null}
  </>
  if (!beside || !botId || !store.bots.has(botId)) return <span className="thread-name">{line}</span>
  return (
    <Action
      className="press thread-name"
      title={tr('Open thread')}
      onClick={() => {
        void beside.thread(botId, taskId).then((found) => {
          if (found) analytics.track({ event: 'outside_thread_opened', kind: 'question' })
        })
      }}
    >
      {line}
      <Icon name="chevron.right" size={9} color="var(--tertiary)" />
    </Action>
  )
}

/** After its bot's name: a thread whose title the host hides, in words that say nothing of it. */
export function HiddenThread({ from }: { from: Thread }) {
  return <Text size="caption" tone="tertiary" truncate>{threadSource(from, useTr())}</Text>
}
