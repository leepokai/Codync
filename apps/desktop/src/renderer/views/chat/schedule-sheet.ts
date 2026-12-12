/** Where a schedule sheet's Save, Clear the time or Schedule send stands: with the host, or answered by it. */
export type SheetAnswer = { pending: boolean; accepted: boolean | null }

/**
 * What the sheet does with an answer. It rests - buttons disabled, words in the box - while the host has the
 * action, closes only once the host accepted it, and stays open when the host refused it: a refused sheet is
 * the stale one (another window saved newer words), so closing it would throw away what the user typed.
 */
export function sheetAfter({ pending, accepted }: SheetAnswer): 'busy' | 'close' | 'stay' {
  if (pending) return 'busy'
  return accepted === true ? 'close' : 'stay'
}

/** Escape and any other dismiss leave the sheet alone while the host has the action. */
export function sheetDismiss(busy: boolean): boolean {
  return !busy
}

/**
 * One new Schedule send keeps the nonce it first minted. The host saves one message per nonce, so a press
 * after a dropped link, or a second press before the sheet has rendered busy, is the same attempt.
 */
export function sheetNonce(current: string | null, mint: () => string): string {
  return current ?? mint()
}

/** The words and the time are the draft the save is made of, so they rest with the buttons while the host has it. */
export function sheetInputsLocked(answer: SheetAnswer): boolean {
  return sheetAfter(answer) === 'busy'
}

/**
 * Why this draft cannot be scheduled, or null. A bare `/new` starts a fresh session when it is sent now; a time
 * would only deliver its words to the agent as an ordinary turn, so the host refuses the row and the sheet says
 * so instead of offering the time.
 */
export function scheduleCommandError(command: { action: { kind: string } } | null): string | null {
  return command?.action.kind === 'new' ? 'Send /new now; it can\u2019t be scheduled' : null
}

/**
 * The pasted blocks a schedule carries: what a recalled message brought back to the box, then what was pasted in
 * it. Recalled blocks are only peeked here, so cancelling the sheet leaves them for a later send.
 */
export function schedulePasted(recalled: string[], typed: string[]): string[] {
  return [...recalled, ...typed]
}

/**
 * A `datetime-local` value as epoch milliseconds in this machine's zone.
 * Null while the picker value is incomplete, not a real time, or a time the clocks skip: a zone that moves forward
 * loses an hour, and `new Date` reads such a minute back as the one after it. Saving it would deliver at a time the
 * sheet does not show, so the sheet asks for another one instead.
 */
export function parseLocal(value: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})/.exec(value)
  if (!m) return null
  const at = new Date(value).getTime()
  if (!Number.isFinite(at)) return null
  const back = new Date(at)
  const [year, month, day, hour, minute] = m.slice(1).map(Number)
  const same =
    back.getFullYear() === year &&
    back.getMonth() + 1 === month &&
    back.getDate() === day &&
    back.getHours() === hour &&
    back.getMinutes() === minute
  return same ? at : null
}

/** The local minute shown by the desktop time picker. */
export function localMinute(atMs: number): string {
  const at = new Date(atMs)
  const pad = (n: number) => String(n).padStart(2, '0')
  return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())}T${pad(at.getHours())}:${pad(at.getMinutes())}`
}

/** Keeping or returning to the original picker minute preserves the exact stored instant. */
export function savedTime(picked: string, original?: number): number | null {
  if (original !== undefined && picked === localMinute(original)) return original
  return parseLocal(picked)
}

export function scheduleTimeError(at: number | null, original: number | undefined, now: number) {
  if (at === null) return 'Pick a time'
  const lead = at === original ? 0 : 30_000
  return at <= now + lead ? 'Pick a time at least 30 seconds out' : null
}

/**
 * A host row that is still scheduled, but is not this draft. The sheet stays open and may bind that row's
 * revision for the next submit. A row that already fired or was cancelled is not this case.
 */
export function scheduleRowConflict(
  draft: { text: string; notBefore: number; pasted: string[] },
  entry: { rev: number; data: { status?: string; text?: string; notBefore?: number; pasted?: string[] } } | null,
): { notice: 'Already scheduled with different words' | null; baseRev: number | undefined } {
  if (!entry || entry.data.status !== 'scheduled') return { notice: null, baseRev: undefined }
  const text = draft.text.trim()
  const blocks = draft.pasted.map((block) => block.trim()).filter((block) => block.length > 0 && text.includes(block))
  const pasted = entry.data.pasted ?? []
  const matches =
    entry.data.text === text &&
    entry.data.notBefore === draft.notBefore &&
    blocks.every((block) => pasted.includes(block))
  if (matches) return { notice: null, baseRev: undefined }
  return { notice: 'Already scheduled with different words', baseRev: entry.rev }
}

/** Each opening, and a different message while the sheet is already up, starts a new form and nonce. */
export function nextSheetGeneration(
  open: boolean,
  wasOpen: boolean,
  entryId: string | null,
  wasEntryId: string | null,
  generation: number,
): number {
  return open && (!wasOpen || entryId !== wasEntryId) ? generation + 1 : generation
}

/** The sheet stays in the tree after it closes, so Base UI can play the exit transition. */
export function sheetStaysMounted(open: boolean, held: boolean): boolean {
  return open || held
}

/** The dialog's accessible name. `ModalHeader` puts this on the title `Sheet` points at with `aria-labelledby`. */
export function sheetDialogTitle(held: boolean): 'Edit schedule' | 'Schedule send…' {
  return held ? 'Edit schedule' : 'Schedule send…'
}

/**
 * A schedule that landed from the composer returns focus to the message field once the exit
 * transition ends. Cancel and Escape return to the control that opened the sheet.
 */
export function scheduleCloseFocus(accepted: boolean, hasField: boolean): 'field' | 'opener' {
  return accepted && hasField ? 'field' : 'opener'
}

/**
 * The element Base UI focuses when the sheet's exit transition ends. A landed schedule from the
 * composer returns to the message field. Cancel, Escape, and a tray edit return to the button
 * that opened the sheet, while it is still in the page.
 */
export function scheduleFinalFocus(
  accepted: boolean,
  field: HTMLElement | null,
  opener: HTMLElement | null,
): HTMLElement | null {
  if (scheduleCloseFocus(accepted, field !== null) === 'field') return field
  return opener?.isConnected ? opener : null
}

/**
 * Escape while a refusal dialog is up belongs to that dialog. Escape while the host still has
 * the action leaves the sheet open. Otherwise the sheet closes.
 */
export function sheetEscapeAction(busy: boolean, refusalOpen: boolean): 'close-refusal' | 'refuse' | 'close-sheet' {
  if (refusalOpen) return 'close-refusal'
  if (!sheetDismiss(busy)) return 'refuse'
  return 'close-sheet'
}

/**
 * The clock during dictation. The sheet copies the draft when it opens, so a click while words are still
 * on their way finishes dictation first and opens on the render that holds them (`openAfterRender`). An
 * idle click opens now. An empty draft or a file is not a schedule, and it does not stop the dictation.
 */
export function scheduleClick(
  busy: boolean,
  canOpen: boolean,
  finish: (done: () => void) => void,
  openAfterRender: () => void,
  openNow: () => void,
): void {
  if (!canOpen) return
  if (busy) {
    finish(openAfterRender)
    return
  }
  openNow()
}
