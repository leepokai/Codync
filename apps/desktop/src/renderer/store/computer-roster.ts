import { computerSections, movePreservingFrozenLeads, orderedComputers } from '../lib/computer-roster'
import { computerOrders, MERGED, mergedRoster, savedOrder } from '../lib/merged-roster'
import { prefs, toggled, usePref } from '../lib/prefs'
import { useModel } from '../lib/observable'
import { byStatusGroup, foldsAfterRename, hiddenSection, keepPlaces, rosterLines, rosterRows, rosterStatus, sameRosterGroup, sectionOrderAfterMove, sectionOrderAfterRename, sectionRename, shownRows, shownSection } from '../lib/roster-sections'
import type { BotStore } from './bot-store'
import { analytics } from './analytics'
import { refKey, sameRef, type BotRef } from '../lib/bot-ref'
import { rosterItem, type AppModel, type RosterItem } from './app-model'
import type { BotStatusGroup } from '@shared/work'

/** Device-local section ordering and folding, matching the iPhone roster. */
export function useComputerRoster(app: AppModel, shown: Set<string>) {
  const order = useModel(app.computerOrder).ids
  const [collapsed, setCollapsed] = usePref(prefs.collapsedComputers)
  const [sectionOrders, setSectionOrders] = usePref(prefs.rosterSectionOrder)
  const [folded, setFolded] = usePref(prefs.collapsedRosterSections)
  const [byComputer] = usePref(prefs.botsByComputer)
  const [byStatus] = usePref(prefs.botsByStatus)
  const [freezeLead] = usePref(prefs.freezeLeadAtTop)
  const [mergedOrder, setMergedOrder] = usePref(prefs.mergedBotOrder)
  const [openHidden, setOpenHidden] = usePref(prefs.openHiddenSections)
  const computers = orderedComputers(app.computers, order)
  const sections = computerSections(computers.filter((c) => shown.has(c.id)), app.roster)
    .map((section) => ({ ...section, store: app.store(section.computer.id) }))
    .filter((section): section is typeof section & { store: BotStore } => section.store !== null)
  // Grouped by status, the bots in no section stand by what they do, each group in the user's order.
  const sorted = (items: RosterItem[]) => (byStatus ? byStatusGroup(items) : items)
  const statusOf = byStatus ? rosterStatus : undefined
  // Several computers each get a heading, unless the list is asked for as one: then every computer's
  // bots are one list (pins on top, same-named sections together) in this device's interleaving.
  const grouped = sections.length > 1 && byComputer
  const mergedManual = sections.length > 1 && !byComputer ? mergedRoster(sections.flatMap((s) => s.items), mergedOrder) : null
  const merged = mergedManual && sorted(mergedManual)
  const shownSections = sections.map((section) => ({ ...section, items: sorted(section.items) }))
  /** The roster's blocks: each computer's, or the one merged list (`MERGED`), as shown and in the user's order. */
  const blocks = mergedManual && merged ? [{ scope: MERGED, items: merged, manual: mergedManual }]
    : sections.map((s, i) => ({ scope: s.computer.id, items: shownSections[i]!.items, manual: s.items }))
  /** Each block's Hidden section (`hiddenSection`), by scope: the shown computers' hidden bots, never in its order. */
  const hiddenOf = (stores: BotStore[]): RosterItem[] => stores.flatMap((store) => store.hiddenBots.map((bot) => rosterItem(store, bot)))
  const hidden = new Map(blocks.map((block) => [block.scope, hiddenSection(
    hiddenOf(block.scope === MERGED ? sections.map((s) => s.store) : sections.filter((s) => s.computer.id === block.scope).map((s) => s.store)),
    openHidden.includes(block.scope))]))
  const botsFor = (scope: string) => scope === MERGED ? app.roster.map((item) => item.bot) : app.store(scope)?.roster ?? []
  const frozenKeys = new Set(freezeLead ? app.roster.filter((item) => item.bot.lead).map((item) => refKey(item.ref)) : [])
  const moveKeys = (keys: string[], from: string, to: string) => movePreservingFrozenLeads(keys, from, to, frozenKeys)
  const sectionStores = (name: string) => sections.filter((s) => s.items.some((item) => item.bot.section === name)).map((s) => s.store)
  /** With Group by status on, each of `items`' bots' status group by `refKey`, for `reorder`; else undefined. */
  const statusGroups = (items: RosterItem[]) => statusOf && new Map(items.map((item) => [refKey(item.ref), statusOf(item.bot)]))
  /**
   * Puts block `scope`'s bots in the order of `keys` (`refKey`s): a computer's goes to its host; the merged list's
   * interleaving stays on this device and each host gets its own bots' order. `groups` (`statusGroups`, taken when the
   * move began): the status groups `keys` stand by.
   */
  const reorder = (scope: string, keys: string[], groups?: ReadonlyMap<string, BotStatusGroup | null>) => {
    const block = blocks.find((b) => b.scope === scope)
    if (!block) return
    const byKey = new Map(block.items.map((item) => [refKey(item.ref), item]))
    // Grouped by status, the groups only show: the move put a bot among its group's places in the user's order.
    const kept = groups ? keepPlaces(block.manual.map((item) => refKey(item.ref)), keys, (key) => groups.get(key)) : keys
    const items = kept.flatMap((key) => byKey.get(key) ?? [])
    if (scope === MERGED) setMergedOrder(savedOrder(mergedOrder, items.map((item) => refKey(item.ref))))
    const current = (computerId: string) => app.store(computerId)?.roster.map((bot) => bot.id) ?? []
    for (const [computerId, ids] of computerOrders(items.filter((item) => !frozenKeys.has(refKey(item.ref))), current)) app.store(computerId)?.reorder(ids)
  }
  return {
    sections: shownSections,
    grouped,
    freezeLead,
    moveKeys,
    /** With Group by status on, the status group a bot shows under and is dragged within (`sameRosterGroup`). */
    statusOf,
    statusGroups,
    /** Every computer's bots as one list, with Group by computer off and several computers; else null. */
    merged,
    collapsed,
    folded,
    sectionOrders,
    /** Saves the order of a block's sections: a computer's, or the merged list's (`MERGED`). */
    orderSections(scope: string, names: string[]) {
      const orders = prefs.rosterSectionOrder.get()
      setSectionOrders({ ...orders, [scope]: sectionOrderAfterMove(botsFor(scope), orders[scope] ?? [], names) })
    },
    items: blocks.flatMap((block) => block.items),
    /** Every bot in the order the roster puts them on screen, whether or not its section or computer is folded. */
    ordered: blocks.flatMap((block) => rosterRows(block.items, sectionOrders[block.scope], freezeLead)),
    /** The rows on screen, top to bottom, for ↑/↓. */
    navigable: blocks.flatMap((block) => grouped && collapsed.includes(block.scope) ? []
      : [...shownRows(rosterLines(block.items, folded, sectionOrders[block.scope], freezeLead)), ...hidden.get(block.scope)?.shown ?? []]),
    /** Block `scope`'s Hidden section (a computer's id, or `MERGED`): its bots and whether it's unfolded. */
    hidden(scope: string) {
      return hidden.get(scope) ?? hiddenSection([], false)
    },
    /** Whether any block has a Hidden section. */
    hasHidden: [...hidden.values()].some((section) => section.items.length > 0),
    /** Unfolds or folds block `scope`'s Hidden section on this device. */
    toggleHidden(scope: string) {
      analytics.track({ event: 'hidden_section_toggled', open: !openHidden.includes(scope) })
      setOpenHidden(toggled(openHidden, scope))
    },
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
      const stores = merged ? sectionStores(from) : [store]
      const renamed = sectionRename(from, to).to
      const orders = prefs.rosterSectionOrder.get()
      // The section keeps its place in the merged list's order and in each renamed computer's, whichever shows.
      const scopes = [...new Set([MERGED, ...stores.map((each) => each.computer.id)])]
      const renamedOrders = Object.fromEntries(scopes.map((key) => [key, sectionOrderAfterRename(botsFor(key), orders[key] ?? [], from, renamed)]))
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
    /** One place up (-1) or down (+1) among its block's bots in the same band (pinned, the rest) and, for the rest, the same section (and status group). */
    moveBot(ref: BotRef, offset: number) {
      const block = blocks.find((b) => b.items.some((item) => sameRef(item.ref, ref)))
      const moved = block?.items.find((item) => sameRef(item.ref, ref))
      const shown = moved && shownSection(moved.bot, freezeLead)
      // A folded section shows no order to change.
      if (!block || !moved || (shown && folded.includes(shown))) return
      const keys = block.items.map((item) => refKey(item.ref))
      const group = block.items.filter((item) => sameRosterGroup(item.bot, moved.bot, statusOf, freezeLead))
      const target = group[group.indexOf(moved) + offset]
      if (target) reorder(block.scope, moveKeys(keys, refKey(ref), refKey(target.ref)), statusGroups(block.items))
    },
  }
}
