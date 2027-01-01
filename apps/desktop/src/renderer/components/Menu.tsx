import { Action } from './Primitives'
import { Menu as BaseMenu } from '@base-ui/react/menu'
import { Popover as BasePopover } from '@base-ui/react/popover'
import { Fragment, useCallback, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import type { Dot } from '@shared/dot'
import { tileRadius } from '../lib/design-values'
import { useTr } from '../lib/use-language'
import { Icon } from './Icon'
import { claimEscape, closeMenuOnly, closeRequest, layerOf, SuspendWindowDrag } from './layer'
import { NotificationDot } from './NotificationDot'
import { HStack, IconSlot, VStack } from './Stack'
import { Text } from './Text'

/** What every row in a Codync menu has. */
interface MenuRow {
  title: string
  /** Secondary context below the main label, or beside it when `detailBeside` is set. */
  detail?: string
  /** A shortcut or status on the same line as the title (a chord), rather than under it. */
  detailBeside?: boolean
  icon?: string
  /** A picture in the icon's place (an agent's logo). */
  leading?: ReactNode
  /** The notification dot of what it leads to, after the title. */
  dot?: Dot | null
  selected?: boolean
  destructive?: boolean
  divider?: boolean
  /** The title is a name the user gave (a section): shown as typed, never translated. */
  verbatim?: boolean
  /** Picking it leaves the menu open, for choices made several at a time (iOS `.menuActionDismissBehavior(.disabled)`). */
  keepsOpen?: boolean
  /** A line that only says something: dimmed, and can't be picked. */
  disabled?: boolean
  /** The name of the group this row starts, shown small above it (left out while a search filters the rows). */
  heading?: string
  /** Its submenu opens in a panel beside the row (as every submenu of an `actions` menu does), not in its place. */
  beside?: boolean
}

/**
 * One row in a Codync menu: an action (a choice when `selected` is set), or the rows of a submenu, one level deep. An
 * anchored menu opens them in its place behind a back row ("Set a size ›"), the roster's right-click menu beside it.
 */
export type MenuItem = MenuRow & ({ action: () => void; submenu?: undefined } | { submenu: MenuItem[]; action?: undefined })

/** A row of emoji above a message's menu (Slack's quick reactions). */
export interface ReactionPick {
  emoji: string[]
  chosen: string[]
  toggle: (emoji: string) => void
}

export function ReactionStrip({ pick, dismiss, size = 26 }: { pick: ReactionPick; dismiss?: () => void; size?: number }) {
  const tr = useTr()
  return (
    <HStack align="stretch">
      {pick.emoji.map((emoji) => {
        const chosen = pick.chosen.includes(emoji)
        return (
          <Action
            key={emoji}
            className={`reaction-button ${chosen ? 'chosen' : ''}`}
            style={{ width: size, height: size, borderRadius: tileRadius(size) }}
            title={chosen ? tr('Remove {emoji}').replaceAll('{emoji}', () => emoji) : tr('React {emoji}').replaceAll('{emoji}', () => emoji)}
            aria-label={chosen ? tr('Remove reaction {emoji}').replaceAll('{emoji}', () => emoji) : tr('React {emoji}').replaceAll('{emoji}', () => emoji)}
            onClick={() => {
              dismiss?.()
              pick.toggle(emoji)
            }}
          >
            <Text size="body">{emoji}</Text>
          </Action>
        )
      })}
    </HStack>
  )
}

/**
 * How a menu looks: `menu`, the compact rows whose submenu replaces them behind a back row; `actions`, the roster's
 * right-click menu, with taller rows and its submenus opening beside it.
 */
export type MenuKind = 'menu' | 'actions'

/** One row: Base UI's `Item` (highlighted by the arrow keys, typing and the pointer; Return or a click runs it), or the
 * `SubmenuTrigger` of a submenu that opens beside it. */
function Row({ item, kind, trigger, onClick }: { item: MenuItem; kind: MenuKind; trigger: boolean; onClick?: () => void }) {
  const tr = useTr()
  const title = item.verbatim ? item.title : tr(item.title)
  const detail = item.detail && tr(item.detail)
  const Part = trigger ? BaseMenu.SubmenuTrigger : BaseMenu.Item
  const shared = {
    disabled: item.disabled,
    label: title,
    title,
    'aria-haspopup': item.submenu ? 'menu' as const : undefined,
    ...(trigger ? {} : { onClick, closeOnClick: !item.keepsOpen && !item.submenu }),
  }
  if (kind === 'actions') {
    return (
      <Part className={`panel-row${item.destructive ? ' destructive' : ''}`} {...shared}>
        <IconSlot width={20}><Icon name={item.icon ?? 'circle'} size={14} /></IconSlot>
        <VStack as="span" gap={2} grow>
          <Text size="callout">{title}</Text>
          {detail ? <Text size="caption" tone="secondary">{detail}</Text> : null}
        </VStack>
        {item.submenu ? <Icon name="chevron.right" size={11} color="var(--secondary)" /> : null}
      </Part>
    )
  }
  return (
    <Part
      className={`menu-row${item.destructive ? ' destructive' : ''}`}
      role={item.selected === undefined ? 'menuitem' : 'menuitemradio'}
      aria-checked={item.selected}
      {...shared}
    >
      {item.leading || item.icon ? (
        <span className="menu-icon">
          {item.leading ?? (item.icon ? <Icon name={item.icon} size={12} /> : null)}
        </span>
      ) : null}
      <span className={`menu-title${detail ? ' with-detail' : ''}${item.detailBeside ? ' beside' : ''}`}>
        <span>{title}</span>
        {detail && <span className="menu-detail">{detail}</span>}
      </span>
      {item.dot ? <NotificationDot dot={item.dot} /> : null}
      {item.submenu ? (
        <Icon name="chevron.right" size={10} weight="semibold" color="var(--secondary)" />
      ) : item.selected !== undefined ? (
        <span className={`check-slot${item.selected ? ' on' : ''}`}>
          <Icon name="checkmark" size={10} weight="semibold" />
        </span>
      ) : null}
    </Part>
  )
}

/** Rows with their dividers and headings. A submenu opens beside its row in a panel of its own (Base UI's
 * `SubmenuRoot`: on hover, →, Return or a click; ← or Escape closes it) in an `actions` menu or when `beside` is set;
 * otherwise `openInPlace` shows its rows in this menu's place. */
function RowList({ items, kind, openInPlace }: { items: MenuItem[]; kind: MenuKind; openInPlace?: (item: MenuItem) => void }) {
  const tr = useTr()
  return items.map((item, i) => (
    <Fragment key={`${item.title}-${i}`}>
      {item.divider ? <BaseMenu.Separator className={kind === 'actions' ? 'panel-divider' : 'menu-divider'} /> : null}
      {item.heading ? <div className="menu-heading"><Text size="caption" tone="secondary">{tr(item.heading)}</Text></div> : null}
      {item.submenu && (kind === 'actions' || item.beside || !openInPlace) ? (
        <BaseMenu.SubmenuRoot>
          <Row item={item} kind={kind} trigger />
          <BaseMenu.Portal>
            <BaseMenu.Positioner className="anchored" sideOffset={4} alignOffset={kind === 'actions' ? -7 : -4} collisionPadding={EDGE}>
              <BaseMenu.Popup className={`anchored-panel${kind === 'actions' ? ' action-menu' : ''}`} onKeyDown={claimEscape}>
                <BaseMenu.List className={kind === 'actions' ? 'action-menu-rows' : 'menu-panel'}><RowList items={item.submenu} kind={kind} /></BaseMenu.List>
              </BaseMenu.Popup>
            </BaseMenu.Positioner>
          </BaseMenu.Portal>
        </BaseMenu.SubmenuRoot>
      ) : <Row item={item} kind={kind} trigger={false} onClick={item.submenu ? () => openInPlace?.(item) : item.action} />}
    </Fragment>
  ))
}

/** A `menu`'s rows. A submenu replaces the rows behind a back row (← returns too); a search field filters them. */
function MenuRows({ items, reactions, dismiss, search, query, fromEnd }: {
  items: MenuItem[]
  reactions?: ReactionPick
  dismiss: () => void
  /** A search field's prompt: the rows are filtered by what is typed in it (a long list of names). */
  search?: string
  query: string
  /** Opened above its anchor: it starts scrolled to its last rows, the ones beside the anchor, with its search there. */
  fromEnd: boolean
}) {
  const tr = useTr()
  const [opened, setOpened] = useState<MenuItem | null>(null)
  const panel = useRef<HTMLDivElement>(null)
  const needle = query.trim().toLowerCase()
  const listed = opened
    ? [{ title: opened.title, verbatim: opened.verbatim, icon: 'chevron.left', keepsOpen: true, action: () => setOpened(null) }, ...(opened.submenu ?? [])]
    : items
  const rows: MenuItem[] = needle
    ? listed.filter((item) => [item.title, item.verbatim ? '' : tr(item.title), item.detail ?? ''].some((t) => t.toLowerCase().includes(needle))).map((item) => ({ ...item, divider: false, heading: undefined }))
    : listed
  // A long submenu opens at its checked row; a menu above its anchor opens at its end, beside the anchor.
  useLayoutEffect(() => {
    if (opened) panel.current?.querySelector('[aria-checked="true"]')?.scrollIntoView({ block: 'center' })
    else if (fromEnd && panel.current) panel.current.scrollTop = panel.current.scrollHeight
  }, [opened, fromEnd])
  const field = search ? (
    <label className={`menu-search${fromEnd ? ' at-end' : ''}`}>
      <Icon name="magnifyingglass" size={12} color="var(--tertiary)" />
      <BaseMenu.Input placeholder={tr(search)} aria-label={tr(search)} spellCheck={false} />
    </label>
  ) : null
  return (
    <div ref={panel} className="menu-panel" onKeyDown={(e) => {
      if (e.key !== 'ArrowLeft' || !opened) return
      e.preventDefault()
      setOpened(null)
    }}>
      {fromEnd ? null : field}
      {reactions && !opened ? (
        <div className={items.length ? 'menu-reactions' : undefined}>
          <ReactionStrip pick={reactions} dismiss={dismiss} />
        </div>
      ) : null}
      <BaseMenu.List className="menu-list">
        <RowList key={opened?.title ?? ''} items={rows} kind="menu" openInPlace={setOpened} />
      </BaseMenu.List>
      {needle && rows.length === 0 ? <div className="menu-empty">{tr('No matches')}</div> : null}
      {fromEnd ? field : null}
    </div>
  )
}

/** What an anchored layer keeps free between itself and the window's edges. */
const EDGE = 8

/** Where a panel opens beside its anchor: on the side with more room (it never flips after), growing from the
 * anchor's leading edge unless the anchor is in the window's trailing part. */
function openingSide(rect: DOMRect, side?: 'leading' | 'trailing') {
  const below = window.innerHeight - rect.bottom >= rect.top
  const leading = side ? side === 'leading' : rect.left + rect.width / 2 < window.innerWidth * 0.6
  return { below, leading }
}

/** Where an anchored layer is, from `anchor` (or `point`, for right-clicks); `openings` counts its openings. */
interface Anchoring {
  open: boolean
  anchor?: RefObject<HTMLElement | null>
  point?: { x: number; y: number } | null
  /** Which way the panel grows from the anchor's edge: leading starts there, trailing ends there (default: by where the anchor is). */
  side?: 'leading' | 'trailing'
}

/** Places a layer beside its anchor, measured at each opening, and remembers what had the focus then. */
function useAnchoredPlacement({ open, anchor, point, side }: Anchoring) {
  const [placed, setPlaced] = useState<{ anchor: Element | { getBoundingClientRect: () => DOMRect }; below: boolean; leading: boolean } | null>(null)
  const opener = useRef<HTMLElement | null>(null)
  // Each opening is a layer of its own: Base UI's state from the last one (a submenu shown in place) never carries over.
  const [openings, setOpenings] = useState(0)
  useLayoutEffect(() => {
    if (!open) return
    opener.current = document.activeElement instanceof HTMLElement ? document.activeElement : null
    setOpenings((n) => n + 1)
    // A window made smaller takes the point along, or the menu would hang out of it.
    const target = point
      ? { getBoundingClientRect: () => new DOMRect(Math.min(point.x, window.innerWidth - EDGE), Math.min(point.y, window.innerHeight - EDGE), 0, 0) }
      : anchor?.current
    if (target) setPlaced({ anchor: target, ...openingSide(target.getBoundingClientRect(), side) })
  }, [open, point, anchor, side])
  return { placed, openings, opener }
}

/** The Base UI positioner props for a placed layer. An `actions` menu opens below and after the pointer, moved back
 * into the window where it would leave it. */
function positionerProps(placed: NonNullable<ReturnType<typeof useAnchoredPlacement>['placed']>, actions: boolean) {
  return {
    className: 'anchored',
    anchor: placed.anchor,
    side: placed.below || actions ? 'bottom' as const : 'top' as const,
    align: placed.leading || actions ? 'start' as const : 'end' as const,
    sideOffset: actions ? 0 : 6,
    collisionPadding: EDGE,
    collisionAvoidance: { side: actions ? 'shift' as const : 'none' as const, align: 'shift' as const },
  }
}

const panelClass = (className?: string, actions = false) => `anchored-panel${actions ? ' action-menu' : ''}${className ? ` ${className}` : ''}`

/**
 * Presents menu rows (Base UI `Menu`) next to `anchor` (or at `point`, for right-clicks), kept on screen; a click
 * anywhere else or Escape closes it (`.codyncMenu` / `.contextActions`).
 */
export function AnchoredMenu({ open, onClose, anchor, point, side, over, items, kind = 'menu', reactions, className, width = 320, search }: Anchoring & {
  onClose: () => void
  /** The field the menu is for, when it isn't rendered inside that field's own layer (a dialog, a panel): it joins that
   * layer, and a press outside it only closes it, moving no focus. */
  over?: HTMLElement
  items: () => MenuItem[]
  kind?: MenuKind
  reactions?: ReactionPick
  className?: string
  /** How wide the menu may be (an `actions` menu sizes itself). */
  width?: number
  /** A search field over the rows, with this prompt. */
  search?: string
}) {
  const { placed, openings, opener } = useAnchoredPlacement({ open, anchor, point, side })
  const [query, setQuery] = useState('')
  const frozen = useRef<MenuItem[]>([])
  const popup = useRef<HTMLDivElement>(null)
  if (open) frozen.current = items()
  // The menu opens from our own buttons, not Base UI's trigger, so it takes the focus itself (its search field when it
  // has one): the arrow keys, Return and Escape go to it.
  const takeFocus = useCallback((el: HTMLDivElement | null) => {
    popup.current = el
    if (el && !el.contains(document.activeElement)) (el.querySelector<HTMLElement>('input') ?? el).focus({ preventScroll: true })
  }, [])
  // Closing hands the focus back to the opener, unless it has moved on (a dialog a row opened has its own control
  // focused by the time the menu's fade-out ends) or there is no opener to return to.
  const giveFocusBack = () => {
    const active = document.activeElement
    if (active && active !== document.body && !popup.current?.contains(active)) return false
    return opener.current?.isConnected ? opener.current : false
  }
  if (!placed) return null
  const actions = kind === 'actions'
  const menu = (
    <BaseMenu.Root key={openings} open={open} onOpenChange={closeRequest(onClose)}>
      <BaseMenu.Portal {...(over && { container: layerOf(over), className: 'joined-layer', onMouseDown: closeMenuOnly })}>
        <SuspendWindowDrag />
        <BaseMenu.Positioner {...positionerProps(placed, actions)}>
          <BaseMenu.Popup
            className={panelClass(className, actions)}
            style={actions ? undefined : { maxWidth: `min(${width}px, 100vw - 16px)`, width: search ? width : undefined }}
            ref={takeFocus} finalFocus={giveFocusBack} onKeyDown={claimEscape}
            onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); onClose() }}
          >
            {actions
              ? <BaseMenu.List className="action-menu-rows"><RowList items={frozen.current} kind="actions" /></BaseMenu.List>
              : <MenuRows items={frozen.current} reactions={reactions} dismiss={onClose} search={search} query={query} fromEnd={!placed.below} />}
          </BaseMenu.Popup>
        </BaseMenu.Positioner>
      </BaseMenu.Portal>
    </BaseMenu.Root>
  )
  // A searchable menu is a dialog holding the search field and the rows: the field keeps the focus while ↑ ↓ move.
  return search ? <BaseMenu.FilterProvider filter={null} value={query} onValueChange={setQuery} autoHighlight="always">{menu}</BaseMenu.FilterProvider> : menu
}

/** A panel of its own (Base UI `Popover`, modal) next to `anchor`, placed like a menu; focus goes to its
 * `data-autofocus` control, and a click anywhere else or Escape closes it. */
export function AnchoredPanel({ open, onClose, anchor, point, side, children, className, width }: Anchoring & {
  onClose: () => void
  children: ReactNode
  className?: string
  /** How wide the panel may be (it sizes itself unless this is set). */
  width?: number
}) {
  const { placed, openings } = useAnchoredPlacement({ open, anchor, point, side })
  const popup = useRef<HTMLDivElement>(null)
  if (!placed) return null
  return (
    <BasePopover.Root key={openings} open={open} onOpenChange={closeRequest(onClose)} modal>
      <BasePopover.Portal>
        <SuspendWindowDrag />
        <BasePopover.Positioner {...positionerProps(placed, false)}>
          <BasePopover.Popup
            className={panelClass(className)}
            style={width === undefined ? undefined : { maxWidth: `min(${width}px, 100vw - 16px)` }}
            ref={popup} onKeyDown={claimEscape}
            initialFocus={() => popup.current?.querySelector<HTMLElement>('[data-autofocus]') ?? popup.current}
          >
            {children}
          </BasePopover.Popup>
        </BasePopover.Positioner>
      </BasePopover.Portal>
    </BasePopover.Root>
  )
}

/** Right-click opens a Codync menu at the pointer (kit's `.contextActions`); `openAt` opens it from the keyboard. */
export function useContextMenu() {
  const [point, setPoint] = useState<{ x: number; y: number } | null>(null)
  return {
    point,
    open: point !== null,
    onContextMenu: (e: React.MouseEvent) => {
      e.preventDefault()
      e.stopPropagation()
      setPoint({ x: e.clientX, y: e.clientY })
    },
    openAt: setPoint,
    close: () => setPoint(null),
  }
}
