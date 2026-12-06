import type { CallError } from '@shared/ipc'
import { Observable } from '../lib/observable'

// The web demo's one calm answer to what only the installed app can do (sign in, pair a phone, create a network…):
// a short notice at the bottom of the window, never an error dialog.

const SHOWN_MS = 3200

/** What the notice says, and the sentence a refused call carries for the screen that shows its error. */
export const DEMO_NOTICE = 'Install Codync to do this. The web demo only shows it.'

class DemoNotice extends Observable {
  visible = false
  private timer: ReturnType<typeof setTimeout> | undefined

  show() {
    this.visible = true
    clearTimeout(this.timer)
    this.timer = setTimeout(() => this.hide(), SHOWN_MS)
    this.changed()
  }

  hide() {
    this.visible = false
    this.changed()
  }
}

export const demoNotice = new DemoNotice()

/** Shows the notice and answers like a call that did nothing: `value`, or an empty answer. */
export function demoOnly<T = Record<string, never>>(value: T = {} as T): T {
  demoNotice.show()
  return value
}

/** Shows the notice and refuses the call, for a caller that reads the answer: it stops on a readable sentence. */
export function demoRefusal(): CallError {
  demoNotice.show()
  return { status: 400, message: DEMO_NOTICE }
}
