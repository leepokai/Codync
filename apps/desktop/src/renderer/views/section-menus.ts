import type { Bot } from '@shared/models'
import type { MenuItem } from '../components/Menu'
import { sectionNames } from '../lib/roster-sections.ts'
import type { BotStore } from '../store/bot-store'
import type { Naming } from './NameDialog'

/**
 * A bot row's "Move to section": the sections `among` (its computer's; in the merged list every shown
 * computer's); none while its computer runs a host without sections.
 */
export function moveToSectionItems(bot: Bot, store: BotStore, askName: (naming: Naming) => void, among: Iterable<{ section?: string }> = store.bots.values()): MenuItem[] {
  if (!store.hasRosterSections) return []
  const others = sectionNames(among).filter((name) => name !== bot.section)
  const submenu: MenuItem[] = [
    ...others.map((name) => ({ title: name, icon: 'tray', verbatim: true, action: () => store.sections.move(bot, name) })),
    { title: 'New section…', icon: 'plus', divider: others.length > 0, action: () => askName({ title: 'New section', name: '', save: (name) => store.sections.move(bot, name) }) },
    ...(bot.section ? [{ title: 'Remove from section', icon: 'minus.circle', action: () => store.sections.move(bot, null) }] : []),
  ]
  return [{ title: 'Move to section', icon: 'tray', submenu }]
}

/** A section header's right-click menu, `rename` taking the new name (null: remove it, its bots staying without one). None while the computer runs a host without sections. */
export function sectionHeaderItems(section: string, store: BotStore, askName: (naming: Naming) => void, rename: (to: string | null) => void): MenuItem[] {
  if (!store.hasRosterSections) return []
  return [
    { title: 'Rename section…', icon: 'pencil', action: () => askName({ title: 'Rename section', name: section, save: rename }) },
    { title: 'Remove section', icon: 'xmark.circle', action: () => rename(null) },
  ]
}
