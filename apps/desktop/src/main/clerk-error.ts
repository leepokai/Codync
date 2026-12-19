import type { SignInCause } from '../shared/analytics'

/** An error from Clerk's Frontend API, or from talking to it; `kind` says what a sign-in that ends on it ran into. */
export class ClerkError extends Error {
  readonly status: number
  readonly code?: string
  readonly kind?: SignInCause

  constructor(status: number, message: string, code?: string, kind?: SignInCause) {
    super(message)
    this.status = status
    this.code = code
    this.kind = kind
  }
}

/** What a sign-in that ended in `error` ran into (`sign_in_failed`'s `cause`): never the error's text. */
export function signInCause(error: unknown): SignInCause {
  if (error instanceof ClerkError) return error.kind ?? (error.status >= 400 ? 'refused' : 'other')
  // `fetch` rejects with a TypeError when the network fails, and with the signal's TimeoutError after 20 seconds.
  if (error instanceof TypeError || (error instanceof DOMException && ['TimeoutError', 'AbortError'].includes(error.name))) return 'network'
  return 'other'
}
