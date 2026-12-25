/** What the one button at the end of a message box's row does. */
export type ComposerButton = 'call' | CallReplaced
/** The buttons Call can take the place of. */
type CallReplaced = 'interrupt' | 'stop' | 'send'

/**
 * How long Call takes no press after it took another button's place: about what a person needs to see that the button
 * changed and hold back a finger already on its way, and what Chromium and Firefox give a dialog that opens under the
 * pointer. The same on the phones (iOS `CallGuard.quiet`, Android `CallGuard.QUIET_MS`).
 */
export const CALL_QUIET_MS = 500

/**
 * Keeps a press meant for the button that was there from starting a call. One button is Stop, Send and Call in turn, so
 * a press lands on Call when a reply ends just before it. A call starts only from a press that began on Call, once Call
 * has been there for `CALL_QUIET_MS`. A press without a beginning, as a screen reader's, counts from when it acts.
 */
export class CallGuard {
  private shown: ComposerButton | null = null
  /** What Call took the place of; null when the box opened with it. */
  private replaced: CallReplaced | null = null
  private quietUntil = -Infinity
  /** The press under way: whether it began on Call, past the quiet time; null between presses. */
  private isForCall: boolean | null = null
  private readonly ignored: (replaced: CallReplaced) => void
  private readonly now: () => number

  constructor(ignored: (replaced: CallReplaced) => void, now: () => number = () => performance.now()) {
    this.ignored = ignored
    this.now = now
  }

  /** The button on screen now. */
  shows(button: ComposerButton) {
    if (button === 'call' && this.shown && this.shown !== 'call') {
      this.replaced = this.shown
      this.quietUntil = this.now() + CALL_QUIET_MS
    }
    this.shown = button
  }

  pressBegan() {
    this.isForCall = this.takesPress()
  }

  /** The press is over, whether it acted or not. */
  pressEnded() {
    this.isForCall = null
  }

  /** A press on Call acts: whether it starts the call. One that doesn't starts the quiet time again, for taps in a row. */
  startsCall(): boolean {
    if (this.isForCall ?? this.takesPress()) return true
    this.quietUntil = this.now() + CALL_QUIET_MS
    if (this.replaced) this.ignored(this.replaced)
    return false
  }

  private takesPress() {
    return this.shown === 'call' && this.now() >= this.quietUntil
  }
}
