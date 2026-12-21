import { Action } from './Primitives'
import { Menu as BaseMenu } from '@base-ui/react/menu'
import { Popover as BasePopover } from '@base-ui/react/popover'
import { Fragment, useCallback, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import { useTr } from '../lib/use-language'
import { Icon } from './Icon'
import { claimEscape, closeRequest, SuspendWindowDrag } from './layer'
import { HStack, IconSlot } from './Stack'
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
            className={`reaction-button tw:grid tw:[place-items:center] tw:[transition:background-color_var(--hover),_transform_var(--press)] tw:[&_span]:[transition:transform_var(--hover)] tw:hover:[background:rgba(var(--text-rgb),_0.06)] tw:[&:hover_span]:[transform:scale(1.15)] tw:[&:active_span]:[transform:scale(0.85)] tw:[&.chosen]:[background:rgba(var(--text-rgb),_0.12)] ${chosen ? 'chosen' : ''}`}
            style={{ width: size, height: size, borderRadius: size * 0.28 }}
            title={chosen ? tr('Remove {emoji}').replaceAll('{emoji}', () => emoji) : tr('React {emoji}').replaceAll('{emoji}', () => emoji)}
            aria-label={chosen ? tr('Remove reaction {emoji}').replaceAll('{emoji}', () => emoji) : tr('React {emoji}').replaceAll('{emoji}', () => emoji)}
            onClick={() => {
              dismiss?.()
              pick.toggle(emoji)
            }}
          >
            <Text size={14}>{emoji}</Text>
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
      <Part className={`panel-row tw:flex tw:items-center tw:gap-2 tw:w-full tw:h-7.5 tw:py-0 tw:px-2.5 tw:[border-radius:var(--radius-s)] tw:text-text tw:outline-none tw:[&.destructive]:text-danger tw:[&[data-highlighted]]:[background:rgba(var(--text-rgb),_0.08)] tw:[&[data-popup-open]]:[background:rgba(var(--text-rgb),_0.08)] tw:[&[data-disabled]]:opacity-40 ${item.destructive ? ' destructive' : ''}`} {...shared}>
        <IconSlot width={20}><Icon name={item.icon ?? 'circle'} size={14} /></IconSlot>
        <Text size="callout" truncate grow>{title}</Text>
        {item.detail ? <Text size="body" tone="secondary">{item.detail}</Text> : null}
        {item.submenu ? <Icon name="chevron.right" size={11} color="var(--secondary)" /> : null}
      </Part>
    )
  }
  return (
    <Part
      className={`menu-row tw:flex-none tw:flex tw:items-center tw:gap-1.5 tw:w-full tw:[padding:5px_8px] tw:min-h-7.5 tw:[line-height:1.35] tw:[border-radius:var(--radius-l)] tw:[font-size:var(--text-callout)] tw:text-text tw:[transition:background-color_var(--hover)] tw:[&.destructive]:text-danger tw:[&[data-highlighted]]:bg-field tw:[&.highlight]:bg-field tw:[&[data-highlighted]]:outline-none tw:[&.highlight]:outline-none tw:[&.unavailable_>_*]:opacity-40 tw:[&[data-disabled]]:text-secondary tw:[&[data-disabled]]:cursor-default tw:[&[data-disabled]]:opacity-40 tw:[&[data-disabled]]:[background:none] ${item.destructive ? ' destructive' : ''}`}
      role={item.selected === undefined ? 'menuitem' : 'menuitemradio'}
      aria-checked={item.selected}
      {...shared}
    >
      {item.leading || item.icon ? (
        <span className="menu-icon tw:min-w-4.5 tw:flex tw:justify-center tw:flex-none">
          {item.leading ?? (item.icon ? <Icon name={item.icon} size={12} /> : null)}
        </span>
      ) : null}
      <span className={`menu-title tw:flex-1 tw:min-w-0 tw:mr-2 tw:text-left tw:wrap-anywhere tw:[&.with-detail]:flex tw:[&.with-detail]:flex-col tw:[&.with-detail]:gap-0.5 tw:[&.with-detail.beside]:flex-row tw:[&.with-detail.beside]:items-baseline tw:[&.with-detail.beside]:justify-between tw:[&.with-detail.beside]:gap-4 tw:[&.with-detail.beside_.menu-detail]:whitespace-nowrap ${item.detail ? ' with-detail' : ''}${item.detailBeside ? ' beside' : ''}`}>
        <span>{title}</span>
        {item.detail && <span className="menu-detail tw:[font-size:var(--text-caption)] tw:text-secondary">{tr(item.detail)}</span>}
      </span>
      {item.submenu ? (
        <Icon name="chevron.right" size={10} weight="semibold" color="var(--secondary)" />
      ) : item.selected !== undefined ? (
        <span className={`check-slot tw:flex tw:opacity-0 tw:[&.on]:opacity-100 ${item.selected ? ' on' : ''}`}>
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
      {item.divider ? <BaseMenu.Separator className={kind === 'actions' ? 'panel-divider tw:[height:0.5px] tw:[background:rgba(var(--text-rgb),_0.13)] tw:[margin:5px_10px]' : 'menu-divider tw:[height:1px] tw:bg-border tw:my-1 tw:mx-2'} /> : null}
      {item.heading ? <div className="menu-heading tw:[padding:8px_8px_2px]"><Text size="caption" tone="secondary">{tr(item.heading)}</Text></div> : null}
      {item.submenu && (kind === 'actions' || item.beside || !openInPlace) ? (
        <BaseMenu.SubmenuRoot>
          <Row item={item} kind={kind} trigger />
          <BaseMenu.Portal>
            <BaseMenu.Positioner className="anchored tw:z-300" sideOffset={4} alignOffset={kind === 'actions' ? -7 : -4} collisionPadding={8}>
              <BaseMenu.Popup className={`anchored-panel tw:[&[data-ending-style]]:pointer-events-none tw:relative tw:flex tw:flex-col tw:[max-height:var(--available-height)] tw:bg-panel tw:[border-radius:var(--radius-xl)] tw:[box-shadow:var(--shadow-m)] tw:overflow-hidden tw:[transform-origin:var(--transform-origin)] tw:[transition:opacity_var(--fade),_transform_var(--layout)] tw:[&[data-starting-style]]:opacity-0 tw:[&[data-ending-style]]:opacity-0 tw:[&[data-starting-style]]:[transform:scale(0.98)] tw:[&[data-ending-style]]:[transform:scale(0.98)] tw:[&[data-ending-style]]:[transition:opacity_var(--fade),_transform_var(--fade)] tw:focus:outline-none tw:[&.action-menu]:w-65 tw:[&.action-menu]:[padding:7px] tw:[&.action-menu]:[border-radius:var(--radius-l)] tw:[&.action-menu]:[box-shadow:var(--shadow-l)] ${kind === 'actions' ? ' action-menu' : ''}`} onKeyDown={claimEscape}>
                <BaseMenu.List className={kind === 'actions' ? 'action-menu-rows tw:[max-height:calc(100vh_-_30px)] tw:overflow-y-auto' : 'menu-panel tw:[max-height:min(420px,_var(--available-height))] tw:p-1 tw:flex tw:flex-col tw:[gap:1px] tw:overflow-y-auto'}><RowList items={item.submenu} kind={kind} /></BaseMenu.List>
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
    <label className={`menu-search tw:sticky tw:[top:-4px] tw:z-1 tw:flex tw:items-center tw:gap-2 tw:flex-none tw:h-8 tw:[margin:-4px_-4px_4px] tw:py-0 tw:px-3 tw:bg-panel tw:[box-shadow:inset_0_-1px_0_var(--border)] tw:[font-size:var(--text-callout)] tw:[&.at-end]:top-auto tw:[&.at-end]:[bottom:-4px] tw:[&.at-end]:[margin:4px_-4px_-4px] tw:[&.at-end]:[box-shadow:inset_0_1px_0_var(--border)] tw:[&_input]:flex-1 tw:[&_input]:min-w-0 ${fromEnd ? ' at-end' : ''}`}>
      <Icon name="magnifyingglass" size={12} color="var(--tertiary)" />
      <BaseMenu.Input placeholder={tr(search)} aria-label={tr(search)} spellCheck={false} />
    </label>
  ) : null
  return (
    <div ref={panel} className="menu-panel tw:[max-height:min(420px,_var(--available-height))] tw:p-1 tw:flex tw:flex-col tw:[gap:1px] tw:overflow-y-auto" onKeyDown={(e) => {
      if (e.key !== 'ArrowLeft' || !opened) return
      e.preventDefault()
      setOpened(null)
    }}>
      {fromEnd ? null : field}
      {reactions && !opened ? (
        <div className={items.length ? 'menu-reactions tw:pb-1' : undefined}>
          <ReactionStrip pick={reactions} dismiss={dismiss} />
        </div>
      ) : null}
      <BaseMenu.List className="menu-list tw:contents">
        <RowList key={opened?.title ?? ''} items={rows} kind="menu" openInPlace={setOpened} />
      </BaseMenu.List>
      {needle && rows.length === 0 ? <div className="menu-empty tw:py-2 tw:px-3 tw:[font-size:var(--text-callout)] tw:text-secondary">{tr('No matches')}</div> : null}
      {fromEnd ? field : null}
    </div>
  )
}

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
    const target = point ? { getBoundingClientRect: () => new DOMRect(point.x, point.y, 0, 0) } : anchor?.current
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
    collisionPadding: 8,
    collisionAvoidance: { side: actions ? 'shift' as const : 'none' as const, align: 'shift' as const },
  }
}

const panelClass = (className?: string, actions = false) => `anchored-panel${actions ? ' action-menu' : ''}${className ? ` ${className}` : ''}`

/**
 * Presents menu rows (Base UI `Menu`) next to `anchor` (or at `point`, for right-clicks), kept on screen; a click
 * anywhere else or Escape closes it (`.codyncMenu` / `.contextActions`).
 */
export function AnchoredMenu({ open, onClose, anchor, point, side, items, kind = 'menu', reactions, className, width = 320, search }: Anchoring & {
  onClose: () => void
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
      <BaseMenu.Portal>
        <SuspendWindowDrag />
        <BaseMenu.Positioner {...positionerProps(placed, actions)}>
          <BaseMenu.Popup
            className={panelClass(className, actions)}
            style={actions ? undefined : { maxWidth: `min(${width}px, 100vw - 16px)`, width: search ? width : undefined }}
            ref={takeFocus} finalFocus={giveFocusBack} onKeyDown={claimEscape}
            onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); onClose() }}
          >
            {actions
              ? <BaseMenu.List className="action-menu-rows tw:[max-height:calc(100vh_-_30px)] tw:overflow-y-auto"><RowList items={frozen.current} kind="actions" /></BaseMenu.List>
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
