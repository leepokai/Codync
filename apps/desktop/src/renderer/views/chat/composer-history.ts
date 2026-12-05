// The message box's own undo and redo. The browser's stack can't follow the box: drawing a chip replaces the element's
// children, which it can't undo, so ComposerField takes Undo and Redo and steps through these snapshots instead.
import type { Caret } from './command-capsules.ts'

/** The box at one moment: its draft and its selection. */
export interface Snapshot {
  text: string
  caret: Caret
}

/** How many steps back the box keeps. */
const LIMIT = 200

/** Undo and redo steps. Characters typed in a row are one step, as in a text field; whitespace ends the run. */
export class EditHistory {
  private undos: Snapshot[] = []
  private redos: Snapshot[] = []
  /** Where the caret stands after the run of letters being typed; null when no run is going on. */
  private typing: number | null = null

  /**
   * An edit just replaced `before`; `typed` is what a key typed (null for any other edit: a paste, a pick, a cut). A run
   * goes on only from where it left the caret with nothing selected: typing elsewhere, or over a selection, starts a step.
   */
  record(before: Snapshot, typed: string | null) {
    const collapsed = before.caret.start === before.caret.end
    const letter = typed !== null && !/\s/.test(typed) && collapsed
    if (!(letter && this.typing === before.caret.start)) this.undos = [...this.undos, before].slice(-LIMIT)
    this.typing = letter ? before.caret.start + typed.length : null
    this.redos = []
  }

  /** The snapshot to go back to from `current`, if any. */
  undo(current: Snapshot): Snapshot | null {
    return this.step(this.undos, this.redos, current)
  }

  /** The snapshot an undo left, from `current`, if any. */
  redo(current: Snapshot): Snapshot | null {
    return this.step(this.redos, this.undos, current)
  }

  /** Forgets every step: the draft was replaced from outside (a send, dictation). */
  clear() {
    this.undos = []
    this.redos = []
    this.typing = null
  }

  private step(from: Snapshot[], to: Snapshot[], current: Snapshot): Snapshot | null {
    const next = from.pop()
    if (!next) return null
    to.push(current)
    this.typing = null
    return next
  }
}
