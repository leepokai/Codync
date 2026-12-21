import { Action } from '../components/Primitives'
import { useRef, useState, type ReactNode, type RefObject } from 'react'
import { createPortal } from 'react-dom'
import { runningAgent } from '@shared/fallbacks'
import { rosterTip } from '@shared/model-path'
import { isGroup, type Bot } from '@shared/models'
import type { BotStatusGroup } from '@shared/work'
import { moveInOrder } from '../lib/computer-roster'
import { MERGED } from '../lib/merged-roster'
import { pointerDrag, type Point } from '../lib/pointer-drag'
import { prefs, usePref, type AgentPortrait } from '../lib/prefs'
import { chatsDot } from '../lib/notification-dot'
import { sameRosterGroup } from '../lib/roster-sections'
import { reduceMotion } from '../lib/theme'
import { useSlide } from '../lib/slide'
import { sameRef, refKey } from '../lib/bot-ref'
import type { RosterItem } from '../store/app-model'
import type { BotStore } from '../store/bot-store'
import { analytics } from '../store/analytics'
import type { useComputerRoster } from '../store/computer-roster'
import { StoreContext, useApp } from '../store/context'
import { BotRow } from './BotRow'
import { ComputerHeadingLabel, ComputerRosterSection } from './ComputerRosterSection'
import { SectionRoster } from './SectionRoster'
import { RosterSection } from './RosterSection'
import { useTr } from '../lib/use-language'
import { AppFloorCard, UpdateNeededCard } from './UpdateNeededCard'
import { canOpenWorkflows } from './workflows/pins'
import { WorkflowPins } from './workflows/WorkflowPins'
import { computerReconnect } from '../store/computer-reconnect'
import { useSSH } from './settings/ssh-model'

/** A bot being dragged among its block's bots (its computer's, or the merged list's), and the order (`refKey`s) it has made so far. */
interface BotDrag {
  item: RosterItem
  scope: string
  keys: string[]
  /** With Group by status on, the status group of each of `keys` when the drag began. */
  groups?: ReadonlyMap<string, BotStatusGroup | null>
  /** The pointer is over a row it can't join: another computer's (`bot_drag_refused` when dropped there). */
  refused?: boolean
}

/** A computer heading being dragged, and the section order it has made so far. */
interface SectionDrag {
  id: string
  ids: string[]
}

/** The lifted copy of a dragged row or computer heading: its width, and where in it the pointer holds it. */
interface Lift {
  held: { item: RosterItem } | { store: BotStore }
  width: number
  grab: Point
  at: Point
  seq: number
}

export function BotRoster({ roster, onContext, onSectionContext, openExtensions, openWorkflows }: {
  roster: ReturnType<typeof useComputerRoster>
  onContext: (bot: Bot, store: BotStore, x: number, y: number) => void
  onSectionContext: (section: string, store: BotStore, x: number, y: number) => void
  /** A computer's own Extensions, from its heading. */
  openExtensions: (computerId: string) => void
  /** Opens that computer's workflows, optionally on one pinned workflow. */
  openWorkflows: (computerId: string, workflowId?: string) => void
}) {
  const app = useApp()
  const ssh = useSSH()
  /** Its heading's Reconnect while it reads Offline (`computer_heading_tapped` reconnect). */
  const headingReconnect = (store: BotStore) => {
    const { reconnect, connecting } = computerReconnect(store, ssh.state, (id) => window.codync.ssh.connect(id))
    return { connecting, reconnect: reconnect && (() => { analytics.track({ event: 'computer_heading_tapped', target: 'reconnect' }); reconnect() }) }
  }
  const tr = useTr()
  const selected = app.selection
  const [agentLogos] = usePref(prefs.agentLogos)
  const [agentPortrait] = usePref(prefs.agentPortrait)
  const [hovered, setHovered] = useState<string | null>(null)
  const [botDrag, setBotDragState] = useState<BotDrag | null>(null)
  // The drag's handlers outlive the render that started it, so they read the latest drag here.
  const drag = useRef<BotDrag | null>(null)
  const setBotDrag = (next: BotDrag | null) => {
    drag.current = next
    setBotDragState(next)
  }
  // While a heading is dragged every section folds to it (as on the iPhone) and the order follows the pointer.
  const [sectionDrag, setSectionDragState] = useState<SectionDrag | null>(null)
  const headingDrag = useRef<SectionDrag | null>(null)
  const setSectionDrag = (next: SectionDrag | null) => {
    headingDrag.current = next
    setSectionDragState(next)
  }
  const [lift, setLift] = useState<Lift | null>(null)
  const ghost = useRef<HTMLDivElement>(null)
  const grab = useRef<Point>({ x: 0, y: 0 })
  const settle = useRef<ReturnType<typeof setTimeout> | null>(null)
  // Near the roster's top or bottom edge a drag scrolls it, from the last point the pointer was at.
  const pointer = useRef<Point>({ x: 0, y: 0 })
  const edgeScroll = useRef(0)
  const itemsByKey = useRef(new Map<string, RosterItem>())
  itemsByKey.current = new Map(roster.items.map((item) => [refKey(item.ref), item]))

  /** A block's rows, in the order a drag in progress has them. */
  const ordered = (scope: string, items: RosterItem[]) => {
    if (botDrag?.scope !== scope) return items
    const byKey = new Map(items.map((item) => [refKey(item.ref), item]))
    return botDrag.keys.flatMap((key) => byKey.get(key) ?? [])
  }

  // The held element lifts: a copy follows the pointer from where it was grabbed; its slot stays open.
  const startLift = (held: Lift['held'], element: HTMLElement | null, from: Point) => {
    // A lift during the last one's settle takes over from it.
    if (settle.current) clearTimeout(settle.current)
    settle.current = null
    const rect = element?.getBoundingClientRect()
    if (!rect) return
    grab.current = { x: from.x - rect.left, y: from.y - rect.top }
    setLift((last) => ({ held, width: rect.width, grab: grab.current, at: from, seq: (last?.seq ?? 0) + 1 }))
  }

  const liftRow = (item: RosterItem, scope: string, siblings: RosterItem[], from: Point) => {
    setBotDrag({ item, scope, keys: siblings.map((s) => refKey(s.ref)), groups: roster.statusGroups(siblings) })
    startLift({ item }, rowElement(item), from)
  }

  const liftHeading = (store: BotStore, from: Point) => {
    setSectionDrag({ id: store.computer.id, ids: roster.sections.map((s) => s.computer.id) })
    startLift({ store }, headingElement(store.computer.id), from)
  }

  // Passing over another section moves the held one to its place. Folded, the list is short, so
  // it doesn't scroll at the edges like a bot drag.
  const headingOver = (at: Point, under: Element | null) => {
    if (ghost.current) ghost.current.style.translate = ghostTranslate(at, grab.current)
    const current = headingDrag.current
    const section = under?.closest<HTMLElement>('[data-computer-section]')
    const target = section?.dataset.computerSection
    // A section still sliding out of the way would be hit again where it was.
    if (!current || !section || !target || target === current.id || section.getAnimations().length) return
    setSectionDrag({ ...current, ids: moveInOrder(current.ids, current.id, target) })
  }

  const dropHeading = () => {
    const current = headingDrag.current
    if (!current) return endDrag()
    const target = roster.sections[current.ids.indexOf(current.id)]?.computer.id
    if (target && target !== current.id) roster.move(current.id, target)
    const section = headingElement(current.id)?.closest<HTMLElement>('[data-computer-section]')
    for (const animation of section?.getAnimations() ?? []) animation.finish()
    settleInto(headingElement(current.id))
  }

  const dragOver = (at: Point, under: Element | null) => {
    pointer.current = at
    if (ghost.current) ghost.current.style.translate = ghostTranslate(at, grab.current)
    makeRoom(under)
    if (!edgeScroll.current) scrollAtEdge()
  }

  const scrollAtEdge = () => {
    const current = drag.current
    const scroller = current && rowElement(current.item)?.closest<HTMLElement>('.roster')
    if (!scroller) return void (edgeScroll.current = 0)
    const box = scroller.getBoundingClientRect()
    const { x, y } = pointer.current
    const reach = Math.max(0, box.top + EDGE - y) - Math.max(0, y - (box.bottom - EDGE))
    if (!reach) return void (edgeScroll.current = 0)
    scroller.scrollTop -= Math.round((reach / EDGE) * EDGE_SPEED)
    makeRoom(document.elementFromPoint(x, y))
    edgeScroll.current = requestAnimationFrame(scrollAtEdge)
  }

  // Any row of the same block (its computer's, or the merged list's) is a target; only rows in the same band (pinned, the rest) and, for the rest, the same section make room.
  const makeRoom = (under: Element | null) => {
    const current = drag.current
    const row = under?.closest<HTMLElement>('[data-roster-row]')
    const key = row?.dataset.rosterRow
    const item = key && itemsByKey.current.get(key)
    if (!current || !row || !key || !item) return
    const refused = !current.keys.includes(key)
    if (current.refused !== refused) drag.current = { ...current, refused }
    if (refused) return
    // A row still sliding out of the way would be hit again where it was.
    if (sameRef(item.ref, current.item.ref) || !sameRosterGroup(item.bot, current.item.bot, roster.statusOf) || row.getAnimations().length) return
    setBotDrag({ ...current, refused, keys: moveInOrder(current.keys, refKey(current.item.ref), key) })
  }

  const endDrag = () => {
    cancelAnimationFrame(edgeScroll.current)
    edgeScroll.current = 0
    settle.current = null
    setBotDrag(null)
    setSectionDrag(null)
    setLift(null)
  }

  const drop = () => {
    const current = drag.current
    if (!current) return endDrag()
    cancelAnimationFrame(edgeScroll.current)
    if (current.refused) analytics.track({ event: 'bot_drag_refused', grouped: roster.grouped })
    roster.reorder(current.scope, current.keys, current.groups)
    const row = rowElement(current.item)
    for (const animation of row?.getAnimations() ?? []) animation.finish()
    settleInto(row)
  }

  // The copy settles into the held element's new slot (when it's in view), then the element shows
  // again. Measured where it ends up, so callers finish its slide first.
  const settleInto = (element: HTMLElement | null) => {
    const slot = element?.getBoundingClientRect()
    const view = element?.closest('.roster')?.getBoundingClientRect()
    const visible = slot && view && slot.bottom > view.top && slot.top < view.bottom
    if (!slot || !visible || !ghost.current || reduceMotion()) return endDrag()
    ghost.current.classList.add('settling')
    ghost.current.style.translate = `${slot.left}px ${slot.top}px`
    settle.current = setTimeout(endDrag, SETTLE_MS)
  }

  const row = (item: RosterItem, scope: string, siblings: RosterItem[]) => {
    // A hidden bot's row (the Hidden section's) shows dimmed and doesn't drag.
    const hidden = item.bot.hidden
    const key = refKey(item.ref)
    const isSelected = sameRef(item.ref, selected)
    // The held row shows as hovered, or as an empty slot while its lifted copy follows the pointer.
    const held = sameRef(botDrag?.item.ref ?? null, item.ref)
    const many = roster.sections.length > 1
    const mark = rosterMark(item, agentLogos, agentPortrait)
    const name = mark.agent ? `${item.bot.name}, ${item.store.backendName(mark.agent)}` : item.bot.name
    const heading = many ? `${item.bot.name} · ${item.store.hostName}` : item.bot.name
    const tip = rosterTip(item.bot, heading, item.store.hello?.backends ?? [], (id) => item.store.backendName(id))
    return (
      <RosterRow
        key={key}
        hovered={hovered === key || held}
        label={many ? `${name}, on ${item.store.hostName}` : name}
        title={tip}
        selected={isSelected}
        dragKey={key}
        flipKey={key}
        onHover={(on) => setHovered((h) => (on ? key : h === key ? null : h))}
        onClick={() => app.select(item.ref)}
        onContext={(x, y) => onContext(item.bot, item.store, x, y)}
        lifted={held && lift !== null}
        dimmed={hidden}
        drag={hidden ? undefined : pointerDrag({ start: (from) => liftRow(item, scope, siblings, from), over: dragOver, drop, cancel: endDrag })}
      >
        <RosterBotRow item={item} agent={mark.agent} portrait={mark.portrait} />
      </RosterRow>
    )
  }

  // The bots hidden from the list, at the bottom of their block under a heading folded by default.
  const hiddenRows = (scope: string) => {
    const section = roster.hidden(scope)
    if (!section.items.length) return null
    return <RosterSection name={tr('Hidden')} count={section.items.length} dot={null} folded={!section.open}
      toggle={() => roster.toggleHidden(scope)}>
      {section.items.map((item) => row(item, scope, []))}
    </RosterSection>
  }

  const sectionOrder = sectionDrag ? sectionDrag.ids.flatMap((id) => roster.sections.find((s) => s.computer.id === id) ?? []) : roster.sections
  const sections = sectionOrder.map(({ computer, store, items }) => {
    const index = roster.sections.findIndex((s) => s.computer.id === computer.id)
    const notice = store.mismatch ? <StoreContext.Provider value={store}><UpdateNeededCard /></StoreContext.Provider> : null
    const pins = canOpenWorkflows(store) ? <WorkflowPins store={store} onOpen={(id) => openWorkflows(computer.id, id)} /> : null
    const rows = <SectionRoster computerId={computer.id} items={ordered(computer.id, items)} statusOf={roster.statusOf}
      folded={roster.folded} order={roster.sectionOrders[computer.id] ?? []}
      save={(names) => roster.orderSections(computer.id, names)} toggle={roster.toggleFold}
      onContext={(name, x, y) => onSectionContext(name, store, x, y)} row={(item) => row(item, computer.id, items)} />
    // Merged, each computer keeps its pins and notice here; its bots are in the one list below.
    if (roster.merged) return <div key={computer.id}>{pins}{notice}</div>
    if (!roster.grouped) return <div key={computer.id}>{pins}{notice}{rows}{hiddenRows(computer.id)}</div>
    return (
      <ComputerRosterSection key={computer.id} store={store} dot={chatsDot(items.map((item) => item.bot))}
        {...headingReconnect(store)}
        openExtensions={store.shownConnection.kind === 'online' && !store.mismatch ? () => openExtensions(computer.id) : undefined}
        openScreen={app.canOpenScreen(store) ? () => app.openScreen(computer.id) : undefined}
        openWorkflows={canOpenWorkflows(store) ? () => openWorkflows(computer.id) : undefined}
        collapsed={sectionDrag !== null || roster.collapsed.includes(computer.id)} toggle={() => roster.toggle(computer.id)}
        previous={roster.sections[index - 1]?.computer.id} next={roster.sections[index + 1]?.computer.id}
        lifted={sectionDrag?.id === computer.id && lift !== null}
        drag={pointerDrag({ start: (from) => liftHeading(store, from), over: headingOver, drop: dropHeading, cancel: endDrag })}
        move={roster.move}>
        {/* The notice folds with its computer's bots; the heading still reads "Needs update". */}
        {pins}
        {notice}
        {rows}
        {hiddenRows(computer.id)}
        {!items.length && !roster.hidden(computer.id).items.length && !store.mismatch ? <div className="computer-roster-empty tw:[padding:8px_10px_12px] tw:text-tertiary tw:[font-size:var(--text-caption)]">{store.shownConnection.kind === 'online' ? 'No bots yet' : store.connectionLabel}</div> : null}
      </ComputerRosterSection>
    )
  })
  // With Group by computer off, every computer's bots are one list: rows move across computers, same-named sections are one.
  const all = roster.merged
  const merged = all ? <SectionRoster computerId={MERGED} items={ordered(MERGED, all)} statusOf={roster.statusOf}
    folded={roster.folded} order={roster.sectionOrders[MERGED] ?? []}
    save={(names) => roster.orderSections(MERGED, names)} toggle={roster.toggleFold}
    onContext={(name, x, y) => {
      const store = all.find((item) => item.bot.section === name)?.store
      if (store) onSectionContext(name, store, x, y)
    }} row={(item) => row(item, MERGED, all)} /> : null
  return (
    <>
      <AppFloorCard />
      {sections}
      {merged}
      {all ? hiddenRows(MERGED) : null}
      {lift ? <RosterGhost key={lift.seq} lift={lift} ghost={ghost} logos={agentLogos} portrait={agentPortrait} /> : null}
    </>
  )
}

/** The lifted row or heading under the pointer (iOS's lifted cell): a smaller, translucent copy that follows it. */
function RosterGhost({ lift, ghost, logos, portrait }: { lift: Lift; ghost: RefObject<HTMLDivElement | null>; logos: boolean; portrait: AgentPortrait }) {
  const card = 'item' in lift.held ? 'roster-row' : 'computer-roster-toggle'
  return createPortal(
    <div ref={ghost} className="roster-ghost tw:fixed tw:top-0 tw:left-0 tw:z-400 tw:pointer-events-none tw:[&.settling]:[transition:translate_var(--morph)] tw:[&.settling_.roster-ghost-card]:[scale:1] tw:[&.settling_.roster-ghost-card]:opacity-100 tw:[&.settling_.roster-ghost-card]:[box-shadow:none]" style={{ width: lift.width, translate: ghostTranslate(lift.at, lift.grab) }}>
      <div className={`${card} roster-ghost-card tw:[background:var(--roster-selected)] tw:[box-shadow:var(--shadow-l)] tw:[scale:0.94] tw:opacity-85 tw:[transition:scale_var(--morph),_opacity_var(--morph)]`} style={{ transformOrigin: `${lift.grab.x}px ${lift.grab.y}px` }}>
        {'item' in lift.held ? <RosterBotRow item={lift.held.item} {...rosterMark(lift.held.item, logos, portrait)} /> : <ComputerHeadingLabel store={lift.held.store} collapsed />}
      </div>
    </div>,
    document.body,
  )
}

/** The agent named on a bot, and whether its picture replaces the icon. A logo marks the avatar only while the
 * computer's bots mix agents, and never a group's. Original picture still names the agent when logos are off. */
function rosterMark(item: RosterItem, logos: boolean, style: AgentPortrait): { agent: string | null; portrait: boolean } {
  const portrait = style === 'original'
  if (isGroup(item.bot)) return { agent: null, portrait }
  const running = runningAgent(item.bot)
  return { agent: portrait || (logos && item.store.mixesAgents) ? running : null, portrait }
}

function RosterBotRow({ item, agent, portrait }: { item: RosterItem; agent: string | null; portrait: boolean }) {
  return <BotRow bot={item.bot} store={item.store} usingComputer={item.store.screen?.agentBot === item.bot.id} members={isGroup(item.bot) ? item.store.members(item.bot) : noMembers} agent={agent} portrait={portrait} />
}

/** One roster button: drags to reorder, and slides when the others move. */
function RosterRow({ hovered, lifted, dimmed = false, label, title, selected, dragKey, flipKey, onHover, onClick, onContext, drag, children }: {
  hovered: boolean
  /** Its copy is under the pointer: the row keeps its slot empty. */
  lifted: boolean
  /** A hidden bot's row: shown faded. */
  dimmed?: boolean
  label: string
  title: string
  selected: boolean
  dragKey: string
  /** Its id for the slide when the list is laid out another way (`useListFlip`). */
  flipKey: string
  onHover: (on: boolean) => void
  onClick: () => void
  onContext: (x: number, y: number) => void
  drag?: ReturnType<typeof pointerDrag>
  children: ReactNode
}) {
  const ref = useRef<HTMLButtonElement>(null)
  useSlide(ref)
  return (
    <Action
      ref={ref}
      className={`roster-row tw:w-full tw:py-0 tw:px-2 tw:[border-radius:var(--radius-m)] tw:flex tw:[transition:background-color_var(--hover)] tw:flex-none tw:[&.hovered]:[background:var(--bubble-agent)] tw:[&.selected]:[background:var(--roster-selected)] tw:[&.dimmed_>_*]:opacity-50 tw:[&.lifted]:opacity-0 ${hovered ? 'hovered' : ''} ${selected ? 'selected' : ''} ${lifted ? 'lifted' : ''} ${dimmed ? 'dimmed' : ''}`}
      aria-label={label}
      aria-current={selected || undefined}
      data-flip={flipKey}
      title={title}
      data-roster-row={dragKey}
      onMouseEnter={() => onHover(true)}
      onMouseLeave={() => onHover(false)}
      onClick={onClick}
      onContextMenu={(e) => {
        e.preventDefault()
        onContext(e.clientX, e.clientY)
      }}
      {...drag}
    >
      {children}
    </Action>
  )
}

const noMembers: Bot[] = []

/** How long the lifted copy takes to settle into its slot (`--morph`). */
const SETTLE_MS = 200

/** How close to the roster's edge a drag starts scrolling it, and how fast (points per frame). */
const EDGE = 36
const EDGE_SPEED = 12

function rowElement(item: RosterItem): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[data-roster-row="${CSS.escape(refKey(item.ref))}"]`)
}

function headingElement(computerId: string): HTMLElement | null {
  return document.querySelector<HTMLElement>(`[data-computer-heading="${CSS.escape(computerId)}"]`)
}

/** The lifted copy's `translate` that keeps the point it was grabbed by under the pointer. */
function ghostTranslate(at: Point, grab: Point): string {
  return `${at.x - grab.x}px ${at.y - grab.y}px`
}
