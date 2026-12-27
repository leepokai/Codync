import type { AnalyticsEvent } from '../shared/analytics'

/** What a full Quit needs from the host controller (`HostController`). */
export interface QuitHost {
  readonly local: object | null
  readonly ownsService: boolean
  quit(): Promise<boolean>
}

export interface FullQuitDeps {
  host: QuitHost
  /** Asks the person to confirm, in plain words; true to quit. */
  confirm: () => Promise<boolean>
  /** Resolves once the host has it. */
  track: (event: AnalyticsEvent) => Promise<void>
  /** Quits the app (`app.quit`): a staged update still installs on the way out. */
  quit: () => void
}

/**
 * The app's Quit (the menu bar or tray menu's Quit, ⌘Q): Codync stops whole, its host, bots, routines and
 * phone access with it, and stays stopped until it opens again (docs/guides/updates.md#quit). Closing the window
 * keeps everything running. Other ways the app ends (shutting down, logging out) leave the host as Open at login
 * says: it starts at the next login only with the app (`HostController.syncLoginStart`).
 */
export class FullQuit {
  private running: Promise<void> | null = null
  private readonly deps: FullQuitDeps

  constructor(deps: FullQuitDeps) {
    this.deps = deps
  }

  request(): Promise<void> {
    this.running ??= this.run().finally(() => (this.running = null))
    return this.running
  }

  private async run() {
    const { host, confirm, track, quit } = this.deps
    if (!host.ownsService) return quit()
    // Tracking waits for an attached host. A failed startup must never prevent Quit.
    const report = (event: AnalyticsEvent) => host.local ? track(event) : Promise.resolve()
    if (!(await confirm())) return report({ event: 'app_quit', outcome: 'canceled' })
    // Sent first: the host carries the event, and a host that stops sends nothing after.
    await report({ event: 'app_quit', outcome: 'quit' })
    // A host that couldn't stop still leaves with the app: the person asked to quit.
    if (!(await host.quit())) await report({ event: 'app_quit', outcome: 'stop_failed' })
    quit()
  }
}
