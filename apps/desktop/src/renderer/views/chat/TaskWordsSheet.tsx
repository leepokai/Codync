import { useEffect, useRef, useState } from 'react'
import type { Bot } from '@shared/models'
import { saidBy, type Said } from '@shared/task-words'
import type { WorkTask } from '@shared/work'
import { Button, CardForm, CardSection, Spinner } from '../../components/Controls'
import { ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useFetched } from '../../lib/use-fetched'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { relativeTime } from './chat-items'
import './work.css'

/** A task's details: what it was handed out with, and what was said about it since, each with who and when. From a
 * thread's title and from the row of a task that waits (the phones' `TaskWordsSheet`). Closed while `task` is null. */
export function TaskWordsSheet({ bot, task, onClose }: { bot: Bot; task: WorkTask | null; onClose: () => void }) {
  const [attempt, setAttempt] = useState(0)
  return (
    <Sheet open={task !== null} onClose={onClose} width={480} maxHeight="80vh" dismissOnDim>
      {task ? <Words key={attempt} bot={bot} task={task} retry={() => setAttempt(attempt + 1)} /> : null}
    </Sheet>
  )
}

function Words({ bot, task, retry }: { bot: Bot; task: WorkTask; retry: () => void }) {
  const tr = useTr()
  const store = useStore()
  // Counted once, as it opens; read again as more is said meanwhile.
  const opened = useRef(false)
  const { fetched, error } = useFetched(() => store.taskWords(bot.id, task.id, !opened.current), [store, bot.id, task.id, task.later])
  useEffect(() => {
    opened.current = true
  }, [])
  return (
    <SheetPage>
      <ModalHeader title={task.title} />
      <CardForm>
        {fetched ? (
          <div data-testid="task-brief"><CardSection title="Brief"><OneSaid said={fetched.brief} bot={bot} /></CardSection></div>
        ) : error ? (
          <VStack gap={8} align="center">
            <Text size="footnote" tone="danger">{tr(error)}</Text>
            <Button kind="secondary" onClick={retry}>Try again</Button>
          </VStack>
        ) : <HStack justify="center"><Spinner /></HStack>}
        {fetched?.later.length ? (
          <div data-testid="task-later"><CardSection title="Added later">{fetched.later.map((one, at) => <OneSaid key={at} said={one} bot={bot} />)}</CardSection></div>
        ) : null}
      </CardForm>
    </SheetPage>
  )
}

/** Who said it and when, over the words. */
function OneSaid({ said, bot }: { said: Said; bot: Bot }) {
  const tr = useTr()
  const when = said.at === null ? null : relativeTime.separator(said.at, tr)
  return (
    <VStack gap={4} align="stretch">
      <Text size="caption" tone="tertiary">{[saidBy(said, bot.name, tr), when].filter(Boolean).join(' · ')}</Text>
      <Text as="div" size="body" tone="text" className="selectable task-words">{said.text}</Text>
    </VStack>
  )
}
