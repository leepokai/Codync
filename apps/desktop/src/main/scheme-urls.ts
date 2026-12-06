/** A URL on one of the app's schemes reached it (an `open-url`, or another instance's argv). */
export function urlFromArgv(argv: string[], schemes: string[]) {
  return argv.find((a) => schemes.some((s) => a.toLowerCase().startsWith(`${s.toLowerCase()}:`)))
}

/** `codync://pair?...`: a computer to connect to, not a sign-in callback. */
export function isPairURL(url: string, schemes: string[]) {
  try {
    const parsed = new URL(url)
    return schemes.some((s) => parsed.protocol.replace(/:$/, '').toLowerCase() === s.toLowerCase()) && parsed.host.toLowerCase() === 'pair'
  } catch {
    return false
  }
}

/**
 * Holds the first pairing link that reaches the app before the app can act on it, and hands it over once it can.
 *
 * macOS delivers `open-url` while the app is still starting, well before the handler below is installed, and the
 * window's renderer isn't listening yet either; a link dropped there never reaches the Connect field. So the link
 * waits, one deep — the newest wins, since a second link is the one the user just opened.
 */
export class PairLinkQueue {
  private handler: ((url: string) => boolean) | null = null
  private waiting: string | null = null

  private readonly schemes: string[]

  constructor(schemes: string[]) {
    this.schemes = schemes
  }

  /** Installs the handler; a link held before this runs is handed to it now. */
  install(handler: (url: string) => boolean) {
    this.handler = handler
    const held = this.waiting
    this.waiting = null
    if (held !== null) handler(held)
  }

  /** Offers a URL: taken if a handler wants it, else held until one is installed. */
  offer(url: string): boolean {
    if (this.handler) return this.handler(url)
    if (!isPairURL(url, this.schemes)) return false
    this.waiting = url
    return true
  }

  /** Whether a link is waiting for a handler (the tests' read). */
  get held(): string | null {
    return this.waiting
  }
}
