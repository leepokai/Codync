/**
 * Whether the row menu and the editor offer Pause.
 *
 * Only an explicit `hello.botPause: true`. A version number is not enough: a host can report 2.58.1 and
 * still ignore `paused`.
 */
export function offersBotPause(_version: string | null, botPause?: boolean): boolean {
  return botPause === true
}

/**
 * What an `updateBot` answer says about a pause or resume the client just asked for.
 *
 * A current host echoes `bot.paused` as a boolean. An older host ignores the field and still returns
 * success, with `paused` absent. A missing or non-boolean flag was not applied.
 */
export type PauseEcho = { applied: boolean; paused: boolean }

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

export function pauseEcho(requested: boolean, answer: unknown): PauseEcho {
  const echoed = isRecord(answer) && isRecord(answer.bot) ? answer.bot.paused : undefined
  if (typeof echoed !== 'boolean') return { applied: false, paused: false }
  return { applied: echoed === requested, paused: echoed }
}
