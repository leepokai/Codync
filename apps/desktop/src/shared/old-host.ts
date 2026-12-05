// A host that answers `updateBot` without `paused` did not apply the pause. Bot Manager reads that here.
// The older task/thread name shim that used to live in this file went when the desktop stopped speaking to those hosts.

type Fields = Record<string, unknown>

const isFields = (value: unknown): value is Fields =>
  typeof value === 'object' && value !== null && !Array.isArray(value)

/**
 * What an `updateBot` answer says about a pause or resume the client just asked for.
 *
 * A current host echoes `bot.paused` as a boolean: it always serializes the flag. An older host
 * ignores the unknown field and still returns success, with `paused` absent. A missing flag is not
 * an applied pause — the client must not show Paused, or count it as applied, on that success.
 */
export type PauseEcho = { applied: boolean; paused: boolean }

export function pauseEcho(requested: boolean, answer: unknown): PauseEcho {
  const echoed = isFields(answer) && isFields(answer.bot) ? answer.bot.paused : undefined
  if (typeof echoed !== 'boolean') return { applied: false, paused: false }
  return { applied: echoed === requested, paused: echoed }
}
