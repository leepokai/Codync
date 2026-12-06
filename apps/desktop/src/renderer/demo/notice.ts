import { Observable } from '../lib/observable'

// The web demo's one calm answer to what only the installed app can do (sign in, pair a phone, create a network…):
// a short notice at the bottom of the window, never an error dialog. The call that asked for it goes on as a no-op.

const SHOWN_MS = 3200

class DemoNotice extends Observable {
  /** Bumped per notice, so a second one restarts the timer and the notice's entrance. */
  shown = 0
  visible = false
  private timer: ReturnType<typeof setTimeout> | undefined

  show() {
    this.shown++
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
