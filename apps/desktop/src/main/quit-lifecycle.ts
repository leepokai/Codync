import type { EventEmitter } from 'node:events'

/** Keeps ordinary window closes in the background, but lets installers exit. */
export class QuitLifecycle {
  private quitting = false

  constructor(app: Pick<EventEmitter, 'on'>, updater: Pick<EventEmitter, 'on'>) {
    app.on('before-quit', () => this.beginQuit())
    // Native macOS updates close windows BEFORE app's before-quit event.
    updater.on('before-quit-for-update', () => this.beginQuit())
  }

  beginQuit() {
    this.quitting = true
  }

  /** A Quit something stopped (a staged update whose host couldn't stop): the app goes on running. */
  cancelQuit() {
    this.quitting = false
  }

  /** The app (or an update installing) began to quit: helpers it ends on the way out aren't crashes. */
  get isQuitting() {
    return this.quitting
  }

  closeToBackground(event: { preventDefault(): void }, hide: () => void) {
    if (this.quitting) return
    event.preventDefault()
    hide()
  }
}
