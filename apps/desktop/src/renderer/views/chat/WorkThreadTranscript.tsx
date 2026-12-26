import { Action } from '../../components/Primitives'
import { useEffect, useMemo, useRef, useState } from 'react'
import { canRecall } from '@shared/recall'
import type { Entry } from '@shared/models'
import { toldLine } from '@shared/threads'
import { isLive, threadEntries, type WorkTask } from '@shared/work'
import { Button, IconButton, Reveal } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useFetched } from '../../lib/use-fetched'
import { useTr } from '../../lib/use-language'
import type { ThreadRef } from '../../store/bot-store'
import { useStore } from '../../store/context'
import { AttachmentList } from './Attachments'
import { Bubble } from './ChatRows'
import { SentText } from './CommandText'
import { FailedSendLine, failedDeleteItem } from './FailedSendLine'
import { REWIND_ACTION, rewindItem } from './rewind'
import { sentText } from './requests'
import { textCopyItem } from './use-image-actions'
import './work.css'

/**
 * A thread's transcript from the computer, read as it opens and kept current while its task works: the task's own
 * `entries`, and of them what it was `told` first and the `rest` in order with what it put in the bot's chat
 * (`threadEntries`), the card it waits on last. `fetched`: the computer has answered once; `failed`: its latest answer was an `error`.
 */
export function useThreadEntries(thread: ThreadRef, task: WorkTask) {
  const store = useStore()
  const threadId = task.thread ?? ''
  const live = isLive(task)
  const [attempt, setAttempt] = useState(0)
  // Read again when the link comes back: its catch-up carries no thread entries. Not as it drops: a read wakes the link.
  const online = store.connection.kind === 'online'
  const wasOnline = useRef(online)
  useEffect(() => {
    if (online && !wasOnline.current) setAttempt((n) => n + 1)
    wasOnline.current = online
  }, [online])
  // Read again once it ends, for how it ended.
  const { fetched, error } = useFetched(() => store.loadThread(thread.botId, threadId), [store, thread.botId, threadId, live, attempt])
  const entries = store.threadEntriesOf(threadId)
  const chat = store.allEntries(thread.botId)
  const cardId = task.card?.id
  const { told, rest } = useMemo(() => threadEntries(entries, chat, threadId, cardId), [entries, chat, threadId, cardId])
  // The latest attempt's outcome: a read that failed shows until the next one answers.
  const failed = error !== null && fetched === null
  return { entries, told, rest, fetched: fetched !== null, failed, error, retry: () => setAttempt((n) => n + 1) }
}

/** A thread that couldn't be read, and a button to read it again. */
export function ThreadReadFailed({ error, retry }: { error: string | null; retry: () => void }) {
  const tr = useTr()
  return (
    <VStack gap={10} align="center" className="work-thread-note">
      <Text size="footnote" tone="danger">{tr(error ?? '')}</Text>
      <Button kind="secondary" onClick={retry}>Try again</Button>
    </VStack>
  )
}

/** What the host told the thread (its task and brief), folded under one line. */
export function Told({ entry }: { entry: Entry }) {
  return <Folded label="What it was told" text={entry.data.text ?? ''} />
}

/** What the thread was told later (a new brief, the chat's answer, another thread's or an outside app's message): a
 * quote, not something the user typed, under a small line saying whose words they are (`toldLine`). */
export function ToldQuote({ entry }: { entry: Entry }) {
  const line = toldLine(entry, useTr())
  return (
    <VStack align="stretch" gap={4} className="chat-row group-start">
      {line.length ? (
        <div className="work-thread-source">
          <Icon name="arrow.turn.down.right" size={11} />
          <div className="work-thread-source-words">
            {line.map((part, i) => <Text key={part} size="caption" tone="tertiary" truncate={i === 0}>{i ? `· ${part}` : part}</Text>)}
          </div>
        </div>
      ) : null}
      <Text as="div" size="footnote" tone="secondary" className="selectable work-thread-quote">{entry.data.text ?? ''}</Text>
    </VStack>
  )
}

/** Text the thread started with but nobody typed to it here, folded under `label` (a phrase to look up). */
export function Folded({ label, text }: { label: string; text: string }) {
  const tr = useTr()
  const [open, setOpen] = useState(false)
  return (
    <div className="work-thread-told">
      <Action className="work-thread-told-label" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        <Text size="subheadline" tone="secondary">{tr(label)}</Text>
        <span className={`disclosure-chevron${open ? ' open' : ''}`}>
          <Icon name="chevron.right" size={8} weight="semibold" />
        </span>
      </Action>
      <Reveal show={open}>
        <Text as="div" size="footnote" tone="secondary" className="selectable work-thread-told-text">{text}</Text>
      </Reveal>
    </div>
  )
}

/** One of the user's messages to the thread: the chat's bubble, with what can be done while it waits or failed. */
export function Mine({ entry, thread, draftKey, rewind }: { entry: Entry; thread: ThreadRef; draftKey?: string; rewind?: () => void }) {
  const store = useStore()
  const tr = useTr()
  const status = entry.data.status
  // One that didn't go and can go again is deleted from its menu, not from a button under it.
  const deletes = () => (status === 'failed' && resendable(entry) ? [failedDeleteItem(() => store.discardFromThread(entry))] : [])
  return (
    <VStack align="flex-end" gap={4} className={status === 'queued' ? 'work-thread-mine queued' : 'work-thread-mine'} data-message-status={status}>
      {entry.data.attachments?.length ? <AttachmentList attachments={entry.data.attachments} botId={entry.botId} menu={{ items: deletes }} /> : null}
      {entry.data.text ? (
        <Bubble className="bubble user selectable" items={(selection) => [textCopyItem(sentText(entry.data, tr), selection), ...(rewind ? [rewindItem(rewind)] : []), ...deletes()]}>
          <SentText entry={entry} botId={thread.botId} />
        </Bubble>
      ) : null}
      <MineStatus entry={entry} thread={thread} draftKey={draftKey} />
      {/* Beside the bubble on hover, as in the chat. */}
      {rewind ? <div className="message-actions leading work-thread-mine-actions"><IconButton {...REWIND_ACTION} size={26} onClick={rewind} /></div> : null}
    </VStack>
  )
}

/** Only one that never arrived can go again; one the host failed (a restart) is its record. */
function resendable(entry: Entry): boolean {
  return entry.rev === 0 && !!entry.data.clientNonce
}

/** Under a message that isn't simply sent: it waits behind the thread's turn (Edit back in the box `draftKey`, Send now,
 * Remove), is on its way, didn't arrive (Try again; Delete in its menu), or was dropped by Stop. */
function MineStatus({ entry, thread, draftKey }: { entry: Entry; thread: ThreadRef; draftKey?: string }) {
  const tr = useTr()
  const store = useStore()
  const busy = store.answering.has(entry.id) || !!entry.data.steering || store.isOffline
  switch (entry.data.status) {
    case 'queued':
      return (
        <HStack as="span" gap={2}>
          <Text size="caption2" tone="tertiary" className="work-thread-mine-status">{tr('Queued')}</Text>
          {draftKey && canRecall(store.hostVersion?.version) ? (
            <IconButton title="Edit" icon="pencil" size={24} disabled={busy} onClick={() => store.recallQueued(entry, { thread, draftKey })} />
          ) : null}
          <IconButton title="Send now" icon="arrow.turn.down.right" size={24} disabled={busy} onClick={() => store.steer(entry, thread)} />
          <IconButton title="Remove" icon="trash" size={24} disabled={busy} onClick={() => store.unqueue(entry, thread)} />
        </HStack>
      )
    case 'sending':
      return <Text size="caption2" tone="tertiary">{tr('Sending…')}</Text>
    case 'failed':
      return <FailedSendLine retry={resendable(entry) ? () => store.resendToThread(thread, entry) : undefined} disabled={store.isOffline} />
    case 'cancelled':
      return <Text size="caption2" tone="tertiary">{tr('Not sent — stopped')}</Text>
    default:
      return null
  }
}
