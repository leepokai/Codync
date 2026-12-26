import { isGroup, type Bot } from '../../shared/models.ts'
import type { MenuItem } from '../components/Menu'
import type { BotStore } from '../store/bot-store'

/**
 * A bot row's "Make lead agent", or the lead's "Remove as lead agent"; none for a group, until its computer answered
 * (`hasLeadChoice`), or for the lead of a computer too old to go without one (`canRemoveLead`).
 */
export function leadItems(bot: Bot, store: BotStore): MenuItem[] {
  if (bot.lead) {
    if (!store.canRemoveLead) return []
    return [{ title: 'Remove as lead agent', detail: 'Its routines, like Check in, keep running', icon: 'star.slash', action: () => store.lead.take(bot) }]
  }
  if (isGroup(bot) || !store.hasLeadChoice) return []
  return [{ title: 'Make lead agent', icon: 'star', action: () => store.lead.give(bot) }]
}

/** Whether a bot row offers Delete: the lead's waits for its computer's answer (`hasLeadChoice`). */
export function offersDelete(bot: Bot, store: BotStore): boolean {
  return !bot.lead || store.hasLeadChoice
}

/** Who the voice shortcut talks to when no chat is open: the lead, or the top bot where no computer has one. */
export function voiceTarget<T extends { bot: Bot }>(roster: { items: T[]; navigable: T[] }): T | undefined {
  return roster.items.find((i) => i.bot.lead) ?? roster.navigable[0] ?? roster.items[0]
}
