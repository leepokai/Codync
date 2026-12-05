import { useContext } from 'react'
import type { GroupTask } from '@shared/group-task'
import { groupTaskLines } from '@shared/group-task'
import { Icon } from '../../components/Icon'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { OpenBot, OpenThread } from '../NavRail'
import { MarkdownText } from './Markdown'
import { analytics } from '../../store/analytics'

/** A member's message in a group about a task it started there (`data.groupTask`): how the task stands, which opens
 * its thread (the member's chat once the task left its box), and the thread's summary under it. */
export function GroupTaskMessage({ task }: { task: GroupTask }) {
  const tr = useTr()
  const store = useStore()
  const openThread = useContext(OpenThread)
  const openBot = useContext(OpenBot)
  const { head, summary } = groupTaskLines(task, tr)
  const member = store.bots.get(task.bot)
  const ref = { computerId: store.computer.id, botId: task.bot }
  const found = member?.work.some((t) => t.id === task.task) ?? false
  const go = found && openThread ? () => openThread(ref, task.task) : member && openBot ? () => openBot(ref) : undefined
  const open = go && (() => {
    analytics.track({ event: 'group_task_opened', found })
    go()
  })
  const line = (
    <HStack gap={6} align="baseline">
      <Icon name="checklist" size={11} />
      <Text weight="medium">{head}</Text>
    </HStack>
  )
  return (
    <>
      {open ? <button className="group-task-line" onClick={open}>{line}</button> : line}
      {summary ? <MarkdownText text={summary} findable /> : null}
    </>
  )
}
