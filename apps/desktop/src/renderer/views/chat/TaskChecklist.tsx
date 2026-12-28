import { useState } from 'react'
import { isGroup, isWorkingIn } from '@shared/models'
import { Icon } from '../../components/Icon'
import { Action } from '../../components/Primitives'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { currentChecklist } from './task-checklist'
import './task-checklist.css'

/**
 * Above the message box: the checklist the bot is working through, with how far it is. A click folds it to the
 * step under way. It leaves once every step is done and the bot is idle; the full conversation keeps it.
 */
export function TaskChecklist({ botId }: { botId: string }) {
  const store = useStore()
  const tr = useTr()
  const bot = store.bots.get(botId) ?? null
  const [folded, setFolded] = useState(false)
  if (!bot || isGroup(bot)) return null
  const list = currentChecklist(store.allEntries(botId), isWorkingIn(bot, botId))
  if (!list) return null
  const active = list.items.find((i) => i.status === 'in_progress') ?? list.items.find((i) => i.status !== 'completed')
  return (
    <div className="task-checklist">
      <Action className="task-checklist-head" aria-expanded={!folded} onClick={() => setFolded((f) => !f)}>
        <HStack as="span" gap={6}>
          <Icon name="checklist" size={12} weight="bold" />
          <Text size="footnote" weight="semibold" className="task-checklist-title">{tr('Tasks')}</Text>
          <Text size="footnote" tabular className="task-checklist-count">{list.done}/{list.items.length}</Text>
          <Text size="footnote" tone="tertiary" truncate grow className="task-checklist-active">{folded ? active?.content : null}</Text>
          <Icon name={folded ? 'chevron.down' : 'chevron.up'} size={10} />
        </HStack>
      </Action>
      {folded ? null : (
        <ul className="task-checklist-list">
          {list.items.map((item, i) => (
            <li key={i}>
              <HStack align="start" gap={6}>
                <Icon
                  name={item.status === 'completed' ? 'checkmark.circle.fill' : item.status === 'in_progress' ? 'circle.dotted' : 'circle'}
                  size={11}
                  color={item.status === 'completed' ? 'var(--accent)' : 'var(--tertiary)'}
                />
                <Text
                  size="footnote"
                  weight={item.status === 'in_progress' ? 'medium' : undefined}
                  tone={item.status === 'completed' ? 'tertiary' : item.status === 'in_progress' ? 'text' : 'secondary'}
                  className={item.status === 'completed' ? 'task-checklist-done' : undefined}
                >
                  {item.content}
                </Text>
              </HStack>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
