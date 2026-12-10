// Who is at this app, for the host's sender profiles (docs/features/sender-profiles.md): the
// host labels a message with the profile its owner set for this login, when they set any.

/** The header that names the login on every loopback call. */
export const CODYNC_USER_HEADER = 'Codync-User'

const LOGIN = /^[A-Za-z0-9._@-]{1,64}$/

/** `CODYNC_USER` when set, else the OS user; `null` when neither is a login the host accepts. */
export function codyncUser(env: string | undefined, osUser: string | undefined): string | null {
  const login = (env?.trim() || osUser?.trim()) ?? ''
  return LOGIN.test(login) ? login : null
}
