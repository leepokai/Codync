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
