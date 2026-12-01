// The message box's own undo and redo. The browser's stack can't follow the box: drawing a chip replaces the element's
// children, which it can't undo, so ComposerField takes Undo and Redo and steps through these snapshots instead.
import type { Caret } from './skill-chips.ts'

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
  private typing = false

  /** An edit just replaced `before`; `typed` is what a key typed (null for any other edit: a paste, a pick, a cut). */
  record(before: Snapshot, typed: string | null) {
    const typingOn = typed !== null && !/\s/.test(typed)
    if (!(typingOn && this.typing)) this.undos = [...this.undos, before].slice(-LIMIT)
    this.typing = typingOn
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
    this.typing = false
  }

  private step(from: Snapshot[], to: Snapshot[], current: Snapshot): Snapshot | null {
    const next = from.pop()
    if (!next) return null
    to.push(current)
    this.typing = false
    return next
  }
}
