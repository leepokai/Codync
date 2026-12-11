import { isGroup, type Bot } from '../../shared/models.ts'
import type { MenuItem } from '../components/Menu'
import type { BotStore } from '../store/bot-store'

/** A bot row's "Make lead agent"; none for the lead, a group, or until its computer answered (`hasLeadChoice`). */
export function makeLeadItems(bot: Bot, store: BotStore): MenuItem[] {
  if (bot.lead || isGroup(bot) || !store.hasLeadChoice) return []
  return [{ title: 'Make lead agent', icon: 'star', action: () => store.setLead(bot) }]
}

/** A bot row's Pause/Resume: none for a group, which has no agent to pause, and none while its computer runs a
 *  host that ignores `paused`. A paused bot answers nothing and spends nothing until it is resumed. */
export function pauseItems(bot: Bot, store: BotStore): MenuItem[] {
  if (isGroup(bot) || !store.hasBotPause) return []
  return [
    {
      title: bot.paused ? 'Resume bot' : 'Pause bot',
      // `pause` and `play` are not icon names. On Windows the fallback is an empty circle.
      // `pause.circle` and `play.circle` are the circled glyphs (bars, or the play triangle).
      icon: bot.paused ? 'play.circle' : 'pause.circle',
      action: () => store.setPaused(bot, !bot.paused),
    },
  ]
}

/** Whether a bot row offers Delete: the lead's waits for its computer's answer (`hasLeadChoice`). */
export function offersDelete(bot: Bot, store: BotStore): boolean {
  return !bot.lead || store.hasLeadChoice
}

/** Who the voice shortcut talks to when no chat is open: the lead, or the top bot where no computer has one. */
export function voiceTarget<T extends { bot: Bot }>(roster: { items: T[]; navigable: T[] }): T | undefined {
  return roster.items.find((i) => i.bot.lead) ?? roster.navigable[0] ?? roster.items[0]
}
