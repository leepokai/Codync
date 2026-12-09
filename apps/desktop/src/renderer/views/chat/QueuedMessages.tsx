import { useEffect, useRef, useState } from 'react'
import { hidingCalls } from '@shared/calls'
import { canRecall } from '@shared/recall'
import { isWorking, quoteOf, type Entry, type ReplyQuote } from '@shared/models'
import { IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { usePresence } from '../../components/Overlay'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { afterExit } from '../../lib/exit-delay'
import { messagePreview } from '../../lib/message-preview'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { ComposerReveal } from './Composer'
import { canSchedule, canSteer, heldOutside, inlineEditEntry, scheduleSheetMount, waitingMessages } from './queued-messages'
import { sheetStaysMounted } from './schedule-sheet'
import { ScheduleSheet } from './ScheduleSheet'
import './queued-messages.css'
import './schedule-sheet.css'

const EXIT_MS = 300

/**
 * The user's pending messages in a tray tucked under the composer's top edge: the live queue (while the bot works,
 * oldest first — each can come back to the box to edit (`recallQueued`), go out now (`steer`) or be taken back
 * (`unqueue`)) and the scheduled ones (a clock icon, their fire time, editable and cancelable). A host older than
 * steering only lists them; one older than recalling has no Edit. A recalled quote goes to `restoreReply`.
 */
export function QueuedMessages({ botId, restoreReply }: { botId: string; restoreReply: (quote: ReplyQuote) => void }) {
  const store = useStore()
  const bot = store.bots.get(botId)
  // A held message can sit far behind the loaded window (`hello.held` carries it), so the tray reads both; a row
  // the chat has taken back is not re-added from that snapshot.
  const entries = hidingCalls(store.allEntries(botId))
  const waiting = waitingMessages(
    [...entries, ...heldOutside(entries, botId, store.hello?.held, store.takenBack(botId))],
    !!bot && isWorking(bot),
  )
  const rows = useLeaving(waiting)
  const list = useRevealSent(waiting.at(-1), store.lastSentNonce)
  const tray = usePresence(waiting.length > 0, EXIT_MS)
  const actions = canSteer(store.hostVersion?.version)
  const edits = canRecall(store.hostVersion?.version)
  const scheduling = canSchedule(store.hello)
  const [editing, setEditing] = useState<Entry | null>(null)
  /** The clock that opened the sheet, so closing it returns focus to that row. */
  const scheduleOpener = useRef<HTMLButtonElement | null>(null)
  // The row the sheet was opened on. Closing sets `editing` back to null, and the sheet stays mounted on this
  // copy so its exit transition still has the draft it was showing.
  const retained = useRef<Entry | null>(null)
  if (editing) retained.current = editing
  const sheetOpen = editing !== null
  const place = scheduleSheetMount(tray.mounted, sheetOpen)
  const keepSheet = sheetStaysMounted(sheetOpen, retained.current !== null)
  if (place === 'hidden' && !keepSheet) return null
  const sheet = retained.current ? (
    <ScheduleSheet
      open={sheetOpen}
      botId={botId}
      entry={retained.current}
      openerRef={scheduleOpener}
      onClose={() => setEditing(null)}
    />
  ) : null
  return (
    <>
      {place === 'tray' ? (
        <div className={`queued-tray ${tray.shown ? 'shown' : ''}`} inert={waiting.length === 0}>
          <div>
            <div ref={list} className="queued-list" role="list" aria-label="Queued messages">
              {rows.map(({ entry, leaving }) => (
                <QueuedRow
                  key={entry.id}
                  entry={entry}
                  leaving={leaving}
                  actions={actions}
                  scheduling={scheduling}
                  onSchedule={(button) => {
                    scheduleOpener.current = button
                    setEditing(entry)
                  }}
                  onRecall={
                    edits && entry.data.notBefore === undefined
                      ? () => {
                          void store.recallQueued(entry, { draftKey: botId, restoreReply })
                        }
                      : null
                  }
                />
              ))}
            </div>
          </div>
        </div>
      ) : null}
      {sheet}
    </>
  )
}

function QueuedRow({
  entry,
  leaving,
  actions,
  scheduling,
  onSchedule,
  onRecall,
}: {
  entry: Entry
  leaving: boolean
  actions: boolean
  scheduling: boolean
  onSchedule: (button: HTMLButtonElement) => void
  onRecall: (() => void) | null
}) {
  const store = useStore()
  const tr = useTr()
  const answering = store.answering.has(entry.id) || !!entry.data.steering
  const fireAt = entry.data.notBefore
  const scheduled = fireAt !== undefined
  const text = quoteOf(entry).text
  // The preview clips to a quote; the expanded row and the editor work on the whole stored message.
  const whole = typeof entry.data.text === 'string' ? entry.data.text : text
  // Click shows the whole message; a second click folds it back; a double-click edits it in place.
  const [expanded, setExpanded] = useState(false)
  const [editing, setEditing] = useState(false)
  const [draft, setDraft] = useState(text)
  const doneRef = useRef(false)
  // True from the moment a save is sent until it settles. Keystrokes in that gap are not part of the draft.
  const pendingRef = useRef(false)
  const [pending, setPending] = useState(false)
  // A cancel during a save makes the result a no-op, so it cannot reopen the editor.
  const generation = useRef(0)
  const composing = useRef(false)
  // Pastes made while this box is open. The host unions them onto the row's existing marks.
  const pastedRef = useRef<string[]>([])
  // The revision the box opened on. A newer row that arrives while it is open is not the one this draft may overwrite.
  const startedRef = useRef<Entry | null>(null)
  const wholeRef = useRef('')
  const startEdit = () => {
    startedRef.current = entry
    wholeRef.current = whole
    pastedRef.current = []
    setDraft(whole)
    setEditing(true)
    doneRef.current = false
  }
  // One commit per edit: Enter commits and the unmount's blur arrives too, and Escape leaves without
  // saving — the blur it triggers must not turn the escape into a save.
  const closeEdit = () => {
    setEditing(false)
    setPending(false)
    pendingRef.current = false
    startedRef.current = null
    wholeRef.current = ''
    pastedRef.current = []
  }
  const commit = async () => {
    if (doneRef.current) return
    doneRef.current = true
    const started = startedRef.current
    const wholeAtStart = wholeRef.current
    const pasted = pastedRef.current
    const change = started ? inlineEditEntry(started, draft, wholeAtStart, pasted) : null
    if (!change) {
      closeEdit()
      return
    }
    const mine = generation.current
    pendingRef.current = true
    setPending(true)
    const accepted = await store.updateScheduled(change.entry, { text: change.text, pasted: change.pasted })
    if (generation.current !== mine) return
    pendingRef.current = false
    setPending(false)
    if (accepted) closeEdit()
    else doneRef.current = false
  }
  const cancelEdit = () => {
    if (pendingRef.current) return
    generation.current += 1
    doneRef.current = true
    closeEdit()
  }
  return (
    <div className="queued-row" role="listitem">
      <ComposerReveal open={!leaving}>
        {editing ? (
          <textarea
            className="queued-edit"
            autoFocus
            rows={1}
            value={draft}
            disabled={pending}
            aria-label={tr('Edit')}
            onCompositionStart={() => {
              composing.current = true
            }}
            onCompositionEnd={() => {
              composing.current = false
            }}
            onChange={(e) => {
              if (pendingRef.current) return
              setDraft(e.target.value)
            }}
            onPaste={(e) => {
              if (pendingRef.current) return
              // Pasted text is saved marked as pasted, the same way the schedule sheet marks it.
              if (e.clipboardData.types.includes('text/plain') && !e.clipboardData.files.length) {
                pastedRef.current.push(e.clipboardData.getData('text/plain'))
              }
            }}
            onBlur={commit}
            onKeyDown={(e) => {
              // Enter picks an input-method candidate; it neither saves the partial text nor closes the editor.
              if (composing.current || e.nativeEvent.isComposing || e.keyCode === 229) return
              if (e.key === 'Enter') {
                e.preventDefault()
                commit()
              }
              if (e.key === 'Escape') {
                if (pendingRef.current) return
                cancelEdit()
              }
            }}
          />
        ) : (
          <HStack gap={2} className="queued-row-body">
            {scheduling ? (
              // The row's one time control: it sets a waiting message's time, edits a held one's.
              <IconButton
                title={tr(scheduled ? 'Edit schedule' : 'Schedule send…')}
                icon="clock"
                size={26}
                disabled={answering}
                onClick={(e) => {
                  if (e.currentTarget instanceof HTMLButtonElement) onSchedule(e.currentTarget)
                }}
              />
            ) : scheduled ? (
              <span className="queued-scheduled" title={tr('Scheduled')}>
                <Icon name="clock" size={11} color="var(--secondary)" />
              </span>
            ) : null}
            <Text
              size="callout"
              tone="secondary"
              truncate={!expanded}
              grow
              className="queued-preview"
              onClick={() => setExpanded(!expanded)}
              onDoubleClick={scheduled && scheduling && !answering ? startEdit : undefined}
            >
              {expanded ? whole : messagePreview(text)}
            </Text>
            {fireAt !== undefined ? (
              <Text size="callout" tone="secondary" className="queued-fire-time">
                ·{' '}
                {tr('Fires {time}').replaceAll('{time}', () =>
                  new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(fireAt)),
                )}
              </Text>
            ) : null}
            <IconButton
              title={tr('Copy')}
              icon="doc.on.doc"
              size={26}
              disabled={answering}
              onClick={() => window.codync.app.copy(whole)}
            />
            {scheduled && scheduling ? (
              <IconButton title={tr('Edit')} icon="pencil" size={26} disabled={answering} onClick={startEdit} />
            ) : null}
            {!scheduled && onRecall ? (
              <IconButton title={tr('Edit')} icon="pencil" size={26} disabled={answering} onClick={onRecall} />
            ) : null}
            {actions && !scheduled ? (
              <>
                <IconButton
                  title="Send now"
                  icon="arrow.turn.down.right"
                  size={26}
                  disabled={answering}
                  onClick={() => store.steer(entry)}
                />
                <IconButton title="Remove" icon="trash" size={26} disabled={answering} onClick={() => store.unqueue(entry)} />
              </>
            ) : null}
            {scheduled && scheduling ? (
              <>
                <IconButton
                  title={tr('Send now')}
                  icon="arrow.turn.down.right"
                  size={26}
                  disabled={answering}
                  onClick={() => store.sendScheduledNow(entry)}
                />
                <IconButton
                  title={tr('Remove')}
                  icon="trash"
                  size={26}
                  disabled={answering}
                  onClick={() => store.cancelScheduled(entry)}
                />
              </>
            ) : null}
          </HStack>
        )}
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
