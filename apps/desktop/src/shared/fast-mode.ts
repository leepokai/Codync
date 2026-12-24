// Fast mode in the chat's run options and bot settings; the host reports what the agent
// offers (`fastModeSupport`, `fastModeIssue`): docs/features/marketplace.md, "Fast mode".
import { fill } from './fill.ts'
import type { Bot } from './models'

export type FastModeState = 'on' | 'off' | 'refused'

/**
 * An agent bot unless its agent said it has no Fast mode (an unknown one may: its first session
 * settles it), or one that has it on (so it can be turned off).
 */
export function fastModeShown(bot: Bot | null): boolean {
  if (!bot || bot.kind === 'group') return false
  return bot.fastMode || bot.fastModeSupport !== 'unsupported'
}

export function fastModeState(bot: Bot): FastModeState {
  if (!bot.fastMode) return 'off'
  return bot.fastModeSupport === 'refused' ? 'refused' : 'on'
}

/** Why it isn't in effect, when the agent turned it off itself, looked up with `tr`. */
export function fastModeRefusal(bot: Bot, tr: (text: string) => string): string | null {
  if (fastModeState(bot) !== 'refused') return null
  return fill(tr('The agent turned it off: {reason}. Switch it off and on to try again.'), { reason: bot.fastModeIssue ?? tr('not available') })
}
