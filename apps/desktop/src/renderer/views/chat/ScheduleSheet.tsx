import { useRef, useState, type RefObject } from 'react'
import { ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import {
  localMinute,
  nextSheetGeneration,
  savedTime,
  scheduleCommandError,
  scheduleFinalFocus,
  scheduleRowConflict,
  scheduleTimeError,
  sheetAfter,
  sheetDialogTitle,
  sheetEscapeAction,
  sheetInputsLocked,
  sheetNonce,
  type SheetAnswer,
} from './schedule-sheet'
import { builtInCommand } from './slash-commands'
import type { Entry, ReplyQuote } from '@shared/models'

/**
 * Pick a time for "Schedule send…": a new message's, a waiting one's (a time holds it out of the live
 * queue), or the schedule of one already held (`entry`). The input is the browser's local-time picker; the
 * store keeps UTC epoch-ms. New or changed times must be more than half a minute out. A text edit keeps
 * the stored instant right up until delivery.
 */
export function ScheduleSheet({
  open,
  botId,
  entry = null,
  draft = '',
  replyTo = null,
  pasted = [],
  returnFocus,
  openerRef,
  onClose,
  onScheduled,
}: {
  /** False keeps the sheet mounted so Base UI can run the exit transition. */
  open: boolean
  botId: string
  /** A message that hasn't gone out: one waiting in the live queue (a time holds it), or one already held. */
  entry?: Entry | null
  /** New schedule: the draft to hold. */
  draft?: string
  /** New schedule: the message it quotes, as a send would. */
  replyTo?: ReplyQuote | null
  /** New schedule: text the composer already marked as pasted, plus what is pasted in this sheet. */
  pasted?: string[]
  /** Composer only: the message field to focus once a schedule lands and the exit transition ends. */
  returnFocus?: RefObject<HTMLElement | null>
  /** The button that opened the sheet. Cancel and Escape return focus to it. */
  openerRef?: RefObject<HTMLElement | null>
  onClose: () => void
  /** New schedule only: the composer's cleanup once the message is scheduled. */
  onScheduled?: () => void
}) {
  const entryId = entry?.id ?? null
  const [tracked, setTracked] = useState({ open, id: entryId, generation: 0 })
  const generation = nextSheetGeneration(open, tracked.open, entryId, tracked.id, tracked.generation)
  const acceptClose = useRef(false)
  const busyRef = useRef(false)
  if (generation !== tracked.generation || open !== tracked.open || entryId !== tracked.id) {
    if (generation !== tracked.generation) acceptClose.current = false
    setTracked({ open, id: entryId, generation })
  }
  return (
    <Sheet
      open={open}
      onClose={() => {
        // A refusal dialog is its own layer, so Escape reaches this sheet only when that dialog is not the one open.
        if (sheetEscapeAction(busyRef.current, false) === 'close-sheet') onClose()
      }}
      finalFocus={() => scheduleFinalFocus(acceptClose.current, returnFocus?.current ?? null, openerRef?.current ?? null)}
    >
      <ScheduleForm
        key={generation}
        botId={botId}
        entry={entry}
        draft={draft}
        replyTo={replyTo}
        pasted={pasted}
        busyRef={busyRef}
        onClose={onClose}
        onScheduled={onScheduled}
        onAccepted={() => { acceptClose.current = true }}
      />
    </Sheet>
  )
}

function ScheduleForm({
  botId,
  entry,
  draft,
  replyTo,
  pasted,
  busyRef,
  onClose,
  onScheduled,
  onAccepted,
}: {
  botId: string
  entry: Entry | null
  draft: string
  replyTo: ReplyQuote | null
  pasted: string[]
  busyRef: { current: boolean }
  onClose: () => void
  onScheduled?: () => void
  onAccepted: () => void
}) {
  const store = useStore()
  const tr = useTr()
  const pastedRef = useRef<string[]>(pasted)
  // One new Schedule send, including a press after the link dropped. An edit names the row instead.
  const attemptNonce = useRef<string | null>(null)
  // The revision the host returned for this attempt. Undefined until that row was shown. Never read from the store.
  const baseRev = useRef<number | undefined>(undefined)
  const [conflict, setConflict] = useState(false)
  const held = entry !== null && entry.data.status === 'scheduled'
  const original = held ? entry.data.notBefore : undefined
  const [text, setText] = useState(entry?.data.text ?? draft)
  const [picked, setPicked] = useState<string | null>(null)
  // Check on open, picker changes and Save. The deadline can pass while the sheet stays open.
  const [checkedAt, setCheckedAt] = useState(Date.now)
  const time = picked ?? localMinute(original ?? checkedAt + 60 * 60_000)
  const at = savedTime(time, original)
  // The host's answer to the last Save, Clear the time or Schedule send: the sheet waits for it, and a refusal
  // leaves the sheet and its words where they are instead of closing over them.
  const [answer, setAnswer] = useState<SheetAnswer>({ pending: false, accepted: null })
  const busy = sheetInputsLocked(answer)
  busyRef.current = busy
  const invalid = scheduleTimeError(at, original, checkedAt)
  const hasTime = picked !== null || original !== undefined
  // A bare `/new` is a session command: sent now it starts a fresh session, and a time would only deliver the
  // words to the agent. The sheet says so and keeps its Save resting; the host refuses the row as well.
  const commandError = scheduleCommandError(builtInCommand(store.bots.get(botId) ?? null, text, store.hasPlanThreads))
  const ready =
    text.trim().length > 0 && hasTime && !invalid && !commandError && !store.answering.has(entry?.id ?? '')
  /** Hands `action` to the host: the sheet closes only once the host took it, and stays - words intact - when
   *  it refused (a stale revision, the link down). */
  const settle = (action: Promise<boolean>) => {
    setAnswer({ pending: true, accepted: null })
    void action.then((accepted) => {
      setAnswer({ pending: false, accepted })
      if (sheetAfter({ pending: false, accepted }) !== 'close') return
      onAccepted()
      onScheduled?.()
      onClose()
    })
  }
  return (
    <SheetPage className="schedule-sheet">
      <ModalHeader title={tr(sheetDialogTitle(held))} />
      <VStack gap={3} className="card-form-content">
        <textarea
          className="schedule-text"
          value={text}
          disabled={busy}
          placeholder={tr('Message')}
          onChange={(e) => setText(e.target.value)}
          onPaste={(e) => {
            // Pasted text is scheduled marked as pasted, the same way a send marks it.
            if (e.clipboardData.types.includes('text/plain') && !e.clipboardData.files.length) {
              pastedRef.current.push(e.clipboardData.getData('text/plain'))
            }
          }}
        />
        <input
          className="schedule-time"
          type="datetime-local"
          data-autofocus
          aria-label={tr('Schedule for')}
          value={time}
          disabled={busy}
          onChange={(e) => {
            setPicked(e.target.value)
            setCheckedAt(Date.now())
          }}
        />
        {invalid ? <Text size="caption" tone="danger">{tr(invalid)}</Text> : null}
        {commandError ? <Text size="caption" tone="danger">{tr(commandError)}</Text> : null}
        {conflict ? <Text size="caption" tone="danger">{tr('Already scheduled with different words')}</Text> : null}
        <div className="schedule-actions">
          {held ? (
            // Back to an ordinary queued message: it goes out as one typed now would.
            <button
              className="press schedule-cancel"
              disabled={!text.trim() || busy}
              onClick={() => {
                // Clearing the time is a send now: it carries the edit in the sheet, not the saved draft.
                settle(store.sendScheduledNow(entry, text.trim(), pastedRef.current))
              }}
            >
              {tr('Clear the time')}
            </button>
          ) : null}
          <button className="press schedule-cancel" disabled={busy} onClick={onClose}>
            {tr('Cancel')}
          </button>
          <button
            className="press schedule-confirm"
            disabled={!ready || busy}
            onClick={() => {
              const now = Date.now()
              setCheckedAt(now)
              if (at === null || scheduleTimeError(at, original, now)) return
              // An existing row is named by its id. A new send reuses this sheet's nonce, so a retry cannot
              // schedule a second message when the first ask had already landed. A draft changed after that
              // answer was lost is written onto the same row by the store, not sent as a second nonce.
              if (entry) {
                settle(store.updateScheduled(entry, {
                  text: text.trim(), pasted: pastedRef.current, ...(at === original ? {} : { notBefore: at }),
                }))
                return
              }
              const nonce = sheetNonce(attemptNonce.current, () => crypto.randomUUID())
              attemptNonce.current = nonce
              const attemptBase = typeof baseRev.current === 'number' ? baseRev.current : undefined
              settle(store.scheduleSend(text, botId, at, {
                nonce, replyTo, pasted: pastedRef.current, baseRev: attemptBase,
              }).then((result) => {
                const row = scheduleRowConflict({ text, notBefore: at, pasted: pastedRef.current }, result.entry)
                if (row.notice) {
                  baseRev.current = row.baseRev
                  setConflict(true)
                } else if (result.accepted) setConflict(false)
                return result.accepted
              }))
            }}
          >
            {held ? tr('Save') : tr('Schedule send')}
          </button>
        </div>
      </VStack>
    </SheetPage>
  )
}
