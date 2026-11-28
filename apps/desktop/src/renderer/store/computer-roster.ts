import { computerSections, movePreservingFrozenLead, orderedComputers } from '../lib/computer-roster'
import { prefs, toggled, usePref } from '../lib/prefs'
import { useModel } from '../lib/observable'
import { foldsAfterRename, rosterLines, rosterRows, sameRosterGroup, sectionOrderAfterMove, sectionOrderAfterRename, sectionRename, shownRows, shownSection } from '../lib/roster-sections'
import type { BotStore } from './bot-store'
import type { AppModel, BotRef } from './app-model'
import { rosterRank } from '@shared/work'

/** Device-local section ordering and folding, matching the iPhone roster. */
export function useComputerRoster(app: AppModel, shown: Set<string>) {
  const order = useModel(app.computerOrder).ids
  const [collapsed, setCollapsed] = usePref(prefs.collapsedComputers)
  const [sectionOrders, setSectionOrders] = usePref(prefs.rosterSectionOrder)
  const [folded, setFolded] = usePref(prefs.collapsedRosterSections)
  const [byComputer] = usePref(prefs.botsByComputer)
  const [byStatus] = usePref(prefs.botsByStatus)
  const [freezeLead] = usePref(prefs.freezeLeadAtTop)
  const computers = orderedComputers(app.computers, order)
  const sections = computerSections(computers.filter((c) => shown.has(c.id)), app.roster)
    .map((section) => ({ ...section, store: app.store(section.computer.id) }))
    .filter((section): section is typeof section & { store: BotStore } => section.store !== null)
    // Sorted by status, a computer's bots stand by what they do (the sort keeps their own order within each).
    .map((section) => (byStatus ? { ...section, items: [...section.items].sort((a, b) => rosterRank(a.bot) - rosterRank(b.bot)) } : section))
  // Several computers each get a heading, unless the list is asked for as one.
  const grouped = sections.length > 1 && byComputer
  return {
    sections,
    grouped,
    collapsed,
    folded,
    sectionOrders,
    freezeLead,
    orderSections(computerId: string, names: string[]) {
      const store = app.store(computerId)
      const orders = prefs.rosterSectionOrder.get()
      // Every section, not only the ones on screen: a frozen lead's or a pinned bot's section keeps its slot.
      const order = store ? sectionOrderAfterMove(store.roster, orders[computerId] ?? [], names) : names
      setSectionOrders({ ...orders, [computerId]: order })
    },
    items: sections.flatMap((section) => section.items),
    /** Every bot in the order the roster puts them on screen, whether or not its section or computer is folded. */
    ordered: sections.flatMap((section) => rosterRows(section.items, sectionOrders[section.computer.id], freezeLead)),
    /** The rows on screen, top to bottom, for ↑/↓. */
    navigable: sections.flatMap((section) => grouped && collapsed.includes(section.computer.id) ? [] : shownRows(rosterLines(section.items, folded, sectionOrders[section.computer.id], freezeLead))),
    toggle(id: string) {
      setCollapsed(toggled(collapsed, id))
    },
    /** Folds or unfolds roster section `name` on this device. */
    toggleFold(name: string) {
      setFolded(toggled(folded, name))
    },
    /** Renames or removes (null) a section on `store`'s computer; a folded one stays folded under its new name, on this device, unless the host refuses. */
    renameSection(store: BotStore, from: string, to: string | null) {
      const orders = prefs.rosterSectionOrder.get()
      const oldOrder = orders[store.computer.id] ?? []
      const renamed = sectionRename(from, to).to
      // Every section, not only the ones on screen: a frozen lead's keeps its place through the rename.
      const newOrder = sectionOrderAfterRename(store.roster, oldOrder, from, renamed)
      setSectionOrders({ ...orders, [store.computer.id]: newOrder })
      // Read now: a name dialog saves after the render that built its menu.
      const before = prefs.collapsedRosterSections.get()
      const after = foldsAfterRename(before, from, renamed)
      setFolded(after)
      // Refused: the folds go back with the bots (one render, no open-then-fold), unless they were toggled while the host answered.
      void store.sections.rename(from, to, () => {
        const current = prefs.rosterSectionOrder.get()
        if (current[store.computer.id] === newOrder) setSectionOrders({ ...current, [store.computer.id]: oldOrder })
        if (prefs.collapsedRosterSections.get() === after) setFolded(before)
      })
    },
    move(id: string, target: string) {
      app.computerOrder.move(id, target, computers.map((c) => c.id))
    },
    /** One place up (-1) or down (+1) among its computer's bots in the same band (lead, pinned, the rest) and, for the rest, the same section. Frozen, the lead moves for nothing. */
    moveBot(ref: BotRef, offset: number) {
      const section = sections.find((s) => s.computer.id === ref.computerId)
      const items = section?.items ?? []
      const moved = items.find((item) => item.bot.id === ref.botId)
      const shown = moved && shownSection(moved.bot, freezeLead)
      // A folded section shows no order to change.
      if (!section || !moved || (shown && folded.includes(shown))) return
      const group = items.filter((item) => sameRosterGroup(item.bot, moved.bot, freezeLead))
      const target = group[group.indexOf(moved) + offset]
      if (target) {
        // Frozen, the lead keeps its slot: a move across it never rewrites the lead's host position.
        const leadId = freezeLead ? items.find((item) => item.bot.lead)?.bot.id : undefined
        section.store.reorder(movePreservingFrozenLead(items.map((item) => item.bot.id), ref.botId, target.bot.id, leadId))
      }
    },
  }
}
