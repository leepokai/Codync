import { computerSections, moveInOrder, orderedComputers } from '../lib/computer-roster'
import { computerOrders, MERGED, mergedRoster, savedOrder } from '../lib/merged-roster'
import { renamedSectionOrder } from '../lib/roster-section-order'
import { prefs, toggled, usePref } from '../lib/prefs'
import { useModel } from '../lib/observable'
import { foldsAfterRename, rosterGroups, rosterLines, rosterRows, sameRosterGroup, sectionRename, shownRows, shownSection } from '../lib/roster-sections'
import type { BotStore } from './bot-store'
import { refKey, sameRef, type BotRef } from '../lib/bot-ref'
import type { AppModel, RosterItem } from './app-model'
import { rosterRank } from '@shared/work'

/** Device-local section ordering and folding, matching the iPhone roster. */
export function useComputerRoster(app: AppModel, shown: Set<string>) {
  const order = useModel(app.computerOrder).ids
  const [collapsed, setCollapsed] = usePref(prefs.collapsedComputers)
  const [sectionOrders, setSectionOrders] = usePref(prefs.rosterSectionOrder)
  const [folded, setFolded] = usePref(prefs.collapsedRosterSections)
  const [byComputer] = usePref(prefs.botsByComputer)
  const [byStatus] = usePref(prefs.botsByStatus)
  const [mergedOrder, setMergedOrder] = usePref(prefs.mergedBotOrder)
  const computers = orderedComputers(app.computers, order)
  const sections = computerSections(computers.filter((c) => shown.has(c.id)), app.roster)
    .map((section) => ({ ...section, store: app.store(section.computer.id) }))
    .filter((section): section is typeof section & { store: BotStore } => section.store !== null)
  // Sorted by status, bots stand by what they do (the sort keeps their own order within each).
  const sorted = (items: RosterItem[]) => (byStatus ? [...items].sort((a, b) => rosterRank(a.bot) - rosterRank(b.bot)) : items)
  // Several computers each get a heading, unless the list is asked for as one: then every computer's
  // bots are one list (pins on top, same-named sections together) in this device's interleaving.
  const grouped = sections.length > 1 && byComputer
  const merged = sections.length > 1 && !byComputer ? sorted(mergedRoster(sections.flatMap((s) => s.items), mergedOrder)) : null
  const shownSections = sections.map((section) => ({ ...section, items: sorted(section.items) }))
  /** The roster's blocks: each computer's, or the one merged list (`MERGED`). */
  const blocks = merged ? [{ scope: MERGED, items: merged }] : shownSections.map((s) => ({ scope: s.computer.id, items: s.items }))
  const sectionStores = (name: string) => sections.filter((s) => s.items.some((item) => item.bot.section === name)).map((s) => s.store)
  /** Puts block `scope`'s bots in the order of `keys` (`refKey`s): a computer's goes to its host; the merged list's interleaving stays on this device and each host gets its own bots' order. */
  const reorder = (scope: string, keys: string[]) => {
    const block = blocks.find((b) => b.scope === scope)
    if (!block) return
    const byKey = new Map(block.items.map((item) => [refKey(item.ref), item]))
    const items = keys.flatMap((key) => byKey.get(key) ?? [])
    if (scope === MERGED) setMergedOrder(savedOrder(mergedOrder, items.map((item) => refKey(item.ref))))
    const current = (computerId: string) => app.store(computerId)?.roster.map((bot) => bot.id) ?? []
    for (const [computerId, ids] of computerOrders(items, current)) app.store(computerId)?.reorder(ids)
  }
  return {
    sections: shownSections,
    grouped,
    /** Sorted by status: the list shows no order to drag. */
    byStatus,
    /** Every computer's bots as one list, with Group by computer off and several computers; else null. */
    merged,
    collapsed,
    folded,
    sectionOrders,
    /** Saves the order of a block's sections: a computer's, or the merged list's (`MERGED`). */
    orderSections(scope: string, names: string[]) {
      setSectionOrders({ ...prefs.rosterSectionOrder.get(), [scope]: names })
    },
    items: blocks.flatMap((block) => block.items),
    /** Every bot in the order the roster puts them on screen, whether or not its section or computer is folded. */
    ordered: blocks.flatMap((block) => rosterRows(block.items, sectionOrders[block.scope])),
    /** The rows on screen, top to bottom, for ↑/↓. */
    navigable: blocks.flatMap((block) => grouped && collapsed.includes(block.scope) ? [] : shownRows(rosterLines(block.items, folded, sectionOrders[block.scope]))),
    toggle(id: string) {
      setCollapsed(toggled(collapsed, id))
    },
    /** Folds or unfolds roster section `name` on this device. */
    toggleFold(name: string) {
      setFolded(toggled(folded, name))
    },
    /**
     * Renames or removes (null) a section on `store`'s computer (merged: on every computer that has it); a
     * folded one stays folded under its new name, on this device, unless the host refuses.
     */
    renameSection(store: BotStore, from: string, to: string | null) {
      const scope = merged ? MERGED : store.computer.id
      const stores = merged ? sectionStores(from) : [store]
      const renamed = sectionRename(from, to).to
      const orders = prefs.rosterSectionOrder.get()
      const displayed = rosterGroups(merged ?? store.roster.map((bot) => ({ bot })), [], orders[scope]).map((group) => group.name)
      // The section keeps its place in the merged list's order and in each renamed computer's, whichever shows.
      const scopes = [...new Set([MERGED, ...stores.map((each) => each.computer.id)])]
      const renamedOrders = Object.fromEntries(scopes.map((key) => [key, renamedSectionOrder(key === scope ? displayed : orders[key] ?? [], from, renamed)]))
      setSectionOrders({ ...orders, ...renamedOrders })
      // Read now: a name dialog saves after the render that built its menu.
      const before = prefs.collapsedRosterSections.get()
      const after = foldsAfterRename(before, from, renamed)
      setFolded(after)
      // Refused: the orders and folds go back with the bots (one render, no open-then-fold), unless they changed while the host answered.
      for (const each of stores) {
        void each.sections.rename(from, to, () => {
          const current = prefs.rosterSectionOrder.get()
          const back = scopes.filter((key) => current[key] === renamedOrders[key]).map((key) => [key, orders[key] ?? []])
          setSectionOrders({ ...current, ...Object.fromEntries(back) })
          if (prefs.collapsedRosterSections.get() === after) setFolded(before)
        })
      }
    },
    move(id: string, target: string) {
      app.computerOrder.move(id, target, computers.map((c) => c.id))
    },
    reorder,
    /** One place up (-1) or down (+1) among its block's bots in the same band (pinned, the rest) and, for the rest, the same section. */
    moveBot(ref: BotRef, offset: number) {
      const block = blocks.find((b) => b.items.some((item) => sameRef(item.ref, ref)))
      const moved = block?.items.find((item) => sameRef(item.ref, ref))
      const shown = moved && shownSection(moved.bot)
      // A folded section, or a status sort, shows no order to change.
      if (!block || !moved || byStatus || (shown && folded.includes(shown))) return
      const keys = block.items.map((item) => refKey(item.ref))
      const group = block.items.filter((item) => sameRosterGroup(item.bot, moved.bot))
      const target = group[group.indexOf(moved) + offset]
      if (target) reorder(block.scope, moveInOrder(keys, refKey(ref), refKey(target.ref)))
    },
  }
}
