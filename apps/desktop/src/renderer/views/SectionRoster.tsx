import { useRef, useState, type ReactNode } from 'react'
import { createPortal } from 'react-dom'
import { moveInOrder } from '../lib/computer-roster'
import { pointerDrag, type Point } from '../lib/pointer-drag'
import { rosterGroups, statusRuns } from '../lib/roster-sections'
import { useSlide } from '../lib/slide'
import type { RosterItem } from '../store/app-model'
import { RosterLabel, RosterSection, StatusLabel } from './RosterSection'
import type { Bot } from '@shared/models'
import type { BotStatusGroup } from '@shared/work'

interface Drag { name: string; order: string[]; at: Point; grab: Point; width: number }

/** Sections move as blocks within one computer, including the unsectioned Bots group; with Group by status on
 * (`statusOf`), that group's bots show under a heading per status group. */
export function SectionRoster({ computerId, items, folded, order, save, toggle, onContext, row, statusOf }: {
  computerId: string
  items: RosterItem[]
  folded: string[]
  order: string[]
  save: (names: string[]) => void
  toggle: (name: string) => void
  onContext: (name: string, x: number, y: number) => void
  row: (item: RosterItem) => ReactNode
  statusOf?: (bot: Bot) => BotStatusGroup | null
}) {
  const [drag, setDrag] = useState<Drag | null>(null)
  const current = useRef<Drag | null>(null)
  const container = useRef<HTMLDivElement>(null)
  const ghost = useRef<HTMLDivElement>(null)
  const groups = rosterGroups(items, folded, order)
  const byName = new Map(groups.map((group) => [group.name, group]))
  const custom = groups.some((group) => group.name !== '')
  const names = groups.map((group) => group.name)
  const shown = drag?.order ?? names
  const update = (next: Drag | null) => { current.current = next; setDrag(next) }
  const heading = (name: string) => [...container.current?.querySelectorAll<HTMLElement>('[data-roster-group]') ?? []]
    .find((element) => element.dataset.rosterGroup === name)?.querySelector<HTMLElement>('[data-section-heading]')
  const move = (name: string, offset: number) => {
    const target = names[names.indexOf(name) + offset]
    if (target !== undefined) save(moveInOrder(names, name, target))
  }
  const handlers = (name: string) => pointerDrag({
    start(at) {
      const box = heading(name)?.getBoundingClientRect()
      if (box) update({ name, order: names, at, grab: { x: at.x - box.left, y: at.y - box.top }, width: box.width })
    },
    over(at, under) {
      const held = current.current
      if (!held) return
      if (ghost.current) ghost.current.style.translate = `${at.x - held.grab.x}px ${at.y - held.grab.y}px`
      const target = under?.closest<HTMLElement>('[data-roster-group]')
      if (!target || !container.current?.contains(target) || target.getAnimations().length) return
      const name = target.dataset.rosterGroup!
      if (name !== held.name) update({ ...held, at, order: moveInOrder(held.order, held.name, name) })
    },
    drop() { if (current.current) save(current.current.order); update(null) },
    cancel() { update(null) },
  })
  const label = (name: string, preview = false) => {
    const group = byName.get(name)
    if (!group) return null
    const props = preview ? {} : { drag: handlers(name), move: (offset: number) => move(name, offset) }
    return name === '' ? <RosterLabel {...props} /> : <RosterSection name={name} count={group.count}
      dot={group.dot}
      folded={drag !== null || folded.includes(name)} toggle={() => toggle(name)}
      onContext={(x, y) => onContext(name, x, y)} {...props}>
      {preview ? null : group.items.map(row)}
    </RosterSection>
  }
  return <div ref={container} data-section-computer={computerId}>
    {items.filter((item) => item.bot.pinned).map(row)}
    {shown.map((name) => <SectionBlock key={name} name={name} lifted={drag?.name === name}>
      {name === '' && !custom ? null : label(name)}
      {name === '' ? <div className={`computer-roster-content tw:grid tw:[grid-template-rows:1fr] tw:opacity-100 tw:[transition:grid-template-rows_var(--layout),_opacity_var(--layout)] tw:[&.collapsed]:[grid-template-rows:0fr] tw:[&.collapsed]:opacity-0 tw:[&_>_div]:min-h-0 tw:[&_>_div]:overflow-hidden ${drag ? 'collapsed' : ''}`} inert={drag !== null} aria-hidden={drag !== null}>
        <div>{statusRows(byName.get('')?.items ?? [], row, statusOf)}</div>
      </div> : null}
    </SectionBlock>)}
    {drag ? createPortal(<div ref={ghost} className="roster-ghost tw:fixed tw:top-0 tw:left-0 tw:z-400 tw:pointer-events-none tw:[&.settling]:[transition:translate_var(--morph)] tw:[&.settling_.roster-ghost-card]:[scale:1] tw:[&.settling_.roster-ghost-card]:opacity-100 tw:[&.settling_.roster-ghost-card]:[box-shadow:none]" style={{ width: drag.width,
      translate: `${drag.at.x - drag.grab.x}px ${drag.at.y - drag.grab.y}px` }}>
      <div className="roster-ghost-card tw:[background:var(--roster-selected)] tw:[box-shadow:var(--shadow-l)] tw:[scale:0.94] tw:opacity-85 tw:[transition:scale_var(--morph),_opacity_var(--morph)]">{label(drag.name, true)}</div>
    </div>, document.body) : null}
  </div>
}

/** The rows of the bots in no section, with Group by status on under each status group's heading. */
function statusRows(items: RosterItem[], row: (item: RosterItem) => ReactNode, statusOf?: (bot: Bot) => BotStatusGroup | null): ReactNode[] {
  if (!statusOf) return items.map(row)
  return statusRuns(items, statusOf).flatMap((run) => [<StatusLabel key={`status:${run.group}`} group={run.group} count={run.items.length} />, ...run.items.map(row)])
}

function SectionBlock({ name, lifted, children }: { name: string; lifted: boolean; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null)
  useSlide(ref)
  return <div ref={ref} data-roster-group={name} className={`computer-roster-section tw:flex-none tw:min-w-0 tw:[transition:opacity_var(--layout)] tw:[&.lifted]:opacity-0 ${lifted ? 'lifted' : ''}`}>{children}</div>
}
