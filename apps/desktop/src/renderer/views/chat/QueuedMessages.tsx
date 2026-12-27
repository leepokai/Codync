import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { hidingCalls } from '@shared/calls'
import { fill } from '@shared/fill'
import { isUndelivered } from '@shared/groups-across'
import { canRecall } from '@shared/recall'
import { isWorking, quoteOf, type Entry, type ReplyQuote } from '@shared/models'
import { IconButton } from '../../components/Controls'
import { usePresence } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { afterExit } from '../../lib/exit-delay'
import { messagePreview } from '../../lib/message-preview'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { ComposerReveal } from './Composer'
import { waitingMessages } from './queued-messages'
import './queued-messages.css'

const EXIT_MS = 300

/**
 * The user's messages waiting while the bot works, oldest first, in a tray tucked under the composer's top edge: each
 * can come back to the box to edit (`recallQueued`), go out now (`steer`) or be taken back (`unqueue`). A host older
 * than steering only lists them; one older than recalling has no Edit. A recalled quote goes to `restoreReply`.
 */
export function QueuedMessages({ botId, restoreReply }: { botId: string; restoreReply: (quote: ReplyQuote) => void }) {
  const store = useStore()
  const bot = store.bots.get(botId)
  const waiting = waitingMessages(hidingCalls(store.allEntries(botId)), !!bot && isWorking(bot))
  const rows = useLeaving(waiting)
  const list = useRevealSent(waiting.at(-1), store.lastSentNonce)
  const tray = usePresence(waiting.length > 0, EXIT_MS)
  const tr = useTr()
  const [edge, setEdge] = useState<'fits' | 'more' | 'end'>('fits')
  useLayoutEffect(() => {
    const el = list.current
    const content = el?.firstElementChild
    if (!el || !content) return
    const measure = () => {
      const range = el.scrollHeight - el.clientHeight
      setEdge(range <= 1 ? 'fits' : el.scrollTop < range - 1 ? 'more' : 'end')
    }
    const observer = new ResizeObserver(measure)
    observer.observe(el)
    observer.observe(content)
    el.addEventListener('scroll', measure)
    return () => {
      observer.disconnect()
      el.removeEventListener('scroll', measure)
    }
  }, [list, tray.mounted])
  const count = `${tr('Queued')} · ${waiting.length}`
  const actions = store.hostSupported
  const edits = canRecall(store.hostVersion?.version)
  if (!tray.mounted) return null
  return (
    <div className={`queued-tray ${tray.shown ? 'shown' : ''}`} inert={waiting.length === 0}>
      <div>
        {edge !== 'fits' && (
          <HStack justify="center" className="queued-count" aria-hidden>
            <Text size="caption" tone="secondary">{count}{edge === 'more' ? ' ↓' : ''}</Text>
          </HStack>
        )}
        <div ref={list} className="queued-list">
          <div role="list" aria-label={count}>
            {rows.map(({ entry, leaving }) => (
              <QueuedRow key={entry.id} entry={entry} leaving={leaving} actions={actions}
                edit={edits ? () => store.recallQueued(entry, { draftKey: botId, restoreReply }) : null} />
            ))}
          </div>
        </div>
      </div>
    </div>
  )
}

function QueuedRow({ entry, leaving, actions, edit }: { entry: Entry; leaving: boolean; actions: boolean; edit: (() => void) | null }) {
  const store = useStore()
  const tr = useTr()
  // Also while Send now waits on the agent (`steering`).
  const answering = store.answering.has(entry.id) || !!entry.data.steering
  // For a group on another computer: it goes once that one answers, a bot's of this computer too, which isn't the user's to edit.
  const elsewhere = isUndelivered(entry)
  const author = entry.kind === 'agent' ? `${store.authorName(entry.data.author)}: ` : ''
  const detail = !elsewhere ? null : entry.data.error ? tr(entry.data.error) : fill(tr('Waits for {computer}'), { computer: entry.data.waitsFor! })
  return (
    <div className="queued-row" role="listitem">
      <ComposerReveal open={!leaving}>
        <HStack gap={2} className="queued-row-body">
          <VStack grow>
            <Text size="callout" tone="secondary" truncate>{author + messagePreview(quoteOf(entry).text)}</Text>
            {detail ? <Text size="caption" tone={entry.data.error ? 'danger' : 'tertiary'} truncate title={detail}>{detail}</Text> : null}
          </VStack>
          {actions ? (
            <>
              {edit && entry.kind === 'user' ? <IconButton title="Edit" icon="pencil" size={26} disabled={answering} onClick={edit} /> : null}
              {elsewhere ? null : <IconButton title="Send now" icon="arrow.turn.down.right" size={26} disabled={answering} onClick={() => store.steer(entry)} />}
              <IconButton title="Remove" icon="trash" size={26} disabled={answering} onClick={() => store.unqueue(entry)} />
            </>
          ) : null}
        </HStack>
      </ComposerReveal>
    </div>
  )
}

/** The list stays where it is, the oldest (next to go) in view; a message sent from here shows that it arrived. */
function useRevealSent(newest: Entry | undefined, lastSentNonce: string | null) {
  const list = useRef<HTMLDivElement>(null)
  useEffect(() => {
    if (!newest?.data.clientNonce || newest.data.clientNonce !== lastSentNonce) return
    // Once its row has opened, so the scroll takes it in.
    return afterExit(EXIT_MS, () => list.current?.scrollTo({ top: list.current.scrollHeight, behavior: 'smooth' }))
  }, [newest?.id])
  return list
}

/** `items` plus the ones that just left, kept in their places until their row has folded away. */
function useLeaving(items: Entry[]): { entry: Entry; leaving: boolean }[] {
  const [previous, setPrevious] = useState(items)
  const [leaving, setLeaving] = useState<{ entry: Entry; index: number }[]>([])
  const keys = items.map((e) => e.id)
  // Worked out while rendering, so a row that leaves never unmounts before it folds away.
  if (keys.join('\n') !== previous.map((e) => e.id).join('\n')) {
    const gone = previous.flatMap((entry, index) => (keys.includes(entry.id) ? [] : [{ entry, index }]))
    setPrevious(items)
    setLeaving((list) => [...list.filter((x) => !keys.includes(x.entry.id)), ...gone])
  }
  useEffect(() => (leaving.length ? afterExit(EXIT_MS, () => setLeaving([])) : undefined), [leaving])
  const rows = items.map((entry) => ({ entry, leaving: false }))
  for (const { entry, index } of leaving) {
    if (!keys.includes(entry.id)) rows.splice(Math.min(index, rows.length), 0, { entry, leaving: true })
  }
  return rows
}
