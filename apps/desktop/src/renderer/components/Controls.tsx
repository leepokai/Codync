import { Children, Fragment, useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react'
import { Icon } from './Icon'
import { IconButtonBase, usePresence } from './Overlay'
import { AnchoredMenu, type MenuItem } from './Menu'
import { HStack, Spacer, VStack } from './Stack'
import { prefs, usePref } from '../lib/prefs'
import { useTr } from '../lib/use-language'
import { Text } from './Text'
import { ThinkingOrb } from './ThinkingOrb'
import './controls.css'

// Codync's own controls (kit Controls.swift): never the stock ones.

export const IconButton = IconButtonBase

/** The filled call-to-action (`.primary`) or the quieter filled one (`.secondary`). */
export function Button({ kind = 'primary', children, onClick, disabled, className, title, label }: {
  kind?: 'primary' | 'secondary' | 'destructive'
  children: ReactNode
  onClick?: () => void
  disabled?: boolean
  className?: string
  title?: string
  /** The accessible name, for a button whose text can be hidden. */
  label?: string
}) {
  const tr = useTr()
  return (
    <button className={`styled-button ${kind} ${className ?? ''}`} onClick={onClick} disabled={disabled} title={title ? tr(title) : title} aria-label={label ? tr(label) : label}>
      {typeof children === 'string' ? tr(children) : children}
    </button>
  )
}

/** Loading indicator: the app's own thinking orb, working, in the quiet ink unless `color` says otherwise. */
export function Spinner({ size = 14, color = 'var(--secondary)' }: { size?: number; color?: string }) {
  return (
    // eslint-disable-next-line no-restricted-syntax -- Spinner is the app's one loading mark; its class sizes the orb
    <span className="spinner" role="img" aria-label={useTr()('Loading')}>
      <ThinkingOrb size={size} color={color} />
    </span>
  )
}

/** Determinate progress (`value` 0...1): a ring that fills clockwise, in the color around it. */
export function ProgressRing({ value, size = 14 }: { value: number; size?: number }) {
  const w = Math.max(1.5, size / 9)
  const r = (size - w) / 2
  const c = 2 * Math.PI * r
  const center = size / 2
  return (
    <svg className="progress-ring" width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden>
      <circle className="progress-ring-track" cx={center} cy={center} r={r} strokeWidth={w} />
      <circle
        className="progress-ring-fill"
        cx={center}
        cy={center}
        r={r}
        strokeWidth={w}
        strokeDasharray={c}
        strokeDashoffset={c * (1 - value)}
        transform={`rotate(-90 ${center} ${center})`}
      />
    </svg>
  )
}

/** On/off switch: label on the left, a flat capsule track on the right. */
/** `label` names a switch whose visible label sits outside it (beside an info button, say). */
export function Switch({ on, onChange, children, label, disabled, className }: { on: boolean; onChange: (on: boolean) => void; children?: ReactNode; label?: string; disabled?: boolean; className?: string }) {
  const tr = useTr()
  return (
    <button className={`switch${className ? ` ${className}` : ''}`} role="switch" aria-checked={on} aria-label={label ? tr(label) : label} disabled={disabled} onClick={() => onChange(!on)}>
      {children !== undefined ? <span className="switch-label">{typeof children === 'string' ? tr(children) : children}</span> : null}
      <span className={`switch-track ${on ? 'on' : ''}`}>
        <span className="switch-knob" />
      </span>
    </button>
  )
}

/** A whole number stepped between `min` and `max`: less, the number, more. `label` names what it counts; `format` is
 * what a step shows instead of its number (Unlimited past six threads). */
export function Stepper({ label, value, min, max, onChange, format = String }: { label: string; value: number; min: number; max: number; onChange: (value: number) => void; format?: (value: number) => string }) {
  const tr = useTr()
  return (
    <HStack as="span" gap={2} role="group" aria-label={tr(label)}>
      <IconButton title="Decrease" icon="minus.circle" size={24} disabled={value <= min} onClick={() => onChange(value - 1)} />
      <Text tone="text" tabular className="stepper-value" aria-live="polite">{format(value)}</Text>
      <IconButton title="Increase" icon="plus.circle" size={24} disabled={value >= max} onClick={() => onChange(value + 1)} />
    </HStack>
  )
}

/** A button that opens a Codync menu. */
export function DropdownMenu({ items, children, className, style, title, disabled, search }: { items: () => MenuItem[]; children: ReactNode; className?: string; style?: CSSProperties; title?: string; disabled?: boolean; search?: string }) {
  const [open, setOpen] = useState(false)
  const ref = useRef<HTMLButtonElement>(null)
  return (
    <>
      <button ref={ref} className={className} style={style} title={title} disabled={disabled} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        {children}
      </button>
      <AnchoredMenu open={open} onClose={() => setOpen(false)} anchor={ref} items={items} search={search} />
    </>
  )
}

/** Picks one value: the current choice in a pill with a chevron, opening a Codync menu. */
export function ChoicePicker<T extends string | number>({ selection, options, onChange, fill, fits = false }: {
  selection: T
  /** `leading`: a picture before the label, in the menu and on the picker (an agent's logo). */
  options: { id: T; label: string; leading?: ReactNode }[]
  onChange: (id: T) => void
  fill?: string
  fits?: boolean
}) {
  const tr = useTr()
  const chosen = options.find((o) => o.id === selection)
  const label = tr(chosen?.label ?? 'Choose')
  return (
    <DropdownMenu
      title={label}
      className={`choice-picker${fill ? '' : ' outlined'}${fits ? ' fits' : ''}`}
      style={{ background: fill }}
      items={() => options.map((o) => ({ title: tr(o.label), leading: o.leading, selected: o.id === selection, action: () => onChange(o.id) }))}
    >
      {chosen?.leading}
      <span className="choice-label">{label}</span>
      <Icon name="chevron.down" size={10} weight="semibold" color="var(--secondary)" />
    </DropdownMenu>
  )
}

/** Picks one of a few values side by side: the replacement for `.segmented`. The capsule follows the chosen button: the labels are not the same width, so a slice of the track would miss the word. */
export function SegmentedChoice<T extends string>({ selection, options, onChange }: { selection: T; options: { id: T; label: string }[]; onChange: (id: T) => void }) {
  const tr = useTr()
  const root = useRef<HTMLDivElement>(null)
  const [thumb, setThumb] = useState<{ x: number; width: number } | null>(null)
  const shown = options.map((o) => `${o.id}\0${tr(o.label)}`).join('\n')

  useLayoutEffect(() => {
    const el = root.current
    if (!el) return
    const place = () => {
      const chosen = el.querySelector<HTMLElement>(':scope > .segmented-option.on')
      if (!chosen) {
        setThumb((prev) => (prev === null ? prev : null))
        return
      }
      // The thumb's `left` is the track's padding, so the slide starts from the button's own edge.
      const pad = Number.parseFloat(getComputedStyle(el).paddingLeft) || 0
      const x = chosen.offsetLeft - pad
      const width = chosen.offsetWidth
      setThumb((prev) => (prev && prev.x === x && prev.width === width ? prev : { x, width }))
    }
    place()
    const observer = new ResizeObserver(place)
    observer.observe(el)
    return () => observer.disconnect()
  }, [shown, selection])

  return (
    <div className="segmented" ref={root}>
      {thumb ? <div className="segmented-thumb" style={{ width: thumb.width, transform: `translateX(${thumb.x}px)` }} /> : null}
      {options.map((o) => (
        <button key={o.id} className={`segmented-option${o.id === selection ? ' on' : ''}`} onClick={() => onChange(o.id)} aria-pressed={o.id === selection}>
          {tr(o.label)}
        </button>
      ))}
    </div>
  )
}

/** Grok Bot's page tabs: plain labels, the chosen one on a light capsule. */
export function TabChoice<T extends string>({ label, selection, options, onChange }: { label: string; selection: T; options: { id: T; label: string }[]; onChange: (id: T) => void }) {
  const tr = useTr()
  return (
    <div className="tab-choice" role="tablist" aria-label={tr(label)}>
      {options.map((o) => (
        <button key={o.id} role="tab" aria-selected={o.id === selection} className={`tab-choice-option ${o.id === selection ? 'on' : ''}`} onClick={() => onChange(o.id)}>
          {tr(o.label)}
        </button>
      ))}
    </div>
  )
}

/** Picks one of a few values as wrapping plain labels, the chosen one on a light capsule; `title` names a short label in full. */
export function ChipChoice<T extends string | number>({ label, selection, options, onChange }: {
  label: string
  selection: T
  options: readonly { id: T; label: string; title?: string }[]
  onChange: (id: T) => void
}) {
  const tr = useTr()
  return (
    <HStack gap={2} wrap role="radiogroup" aria-label={tr(label)}>
      {options.map((o) => (
        <button key={o.id} role="radio" aria-checked={o.id === selection} aria-label={o.title ? tr(o.title) : undefined} title={o.title ? tr(o.title) : undefined} className={`chip-choice${o.id === selection ? ' on' : ''}`} onClick={() => onChange(o.id)}>
          {tr(o.label)}
        </button>
      ))}
    </HStack>
  )
}

/** A list of choices, one per row with a checkmark: the replacement for `.inline` pickers. */
export function ChoiceList<T extends string>({ selection, options, onChange }: { selection: T; options: { id: T; label: string; detail?: string | null }[]; onChange: (id: T) => void }) {
  const tr = useTr()
  return (
    <VStack gap={10}>
      {options.map((o) => (
        <button key={o.id} className="choice-row" onClick={() => onChange(o.id)}>
          <VStack gap={2} className="choice-row-label">
            <Text tone="text">{tr(o.label)}</Text>
            {o.detail ? <Text size="compactSecondary" tone="secondary">{tr(o.detail)}</Text> : null}
          </VStack>
          <span className={`check-slot${o.id === selection ? ' on' : ''}`}>
            <Icon name="checkmark" size={10} weight="semibold" />
          </span>
        </button>
      ))}
    </VStack>
  )
}

/** A scrolling page of cards: the replacement for `Form` / grouped `List`. */
export function CardForm({ children }: { children: ReactNode }) {
  return (
    <div className="card-form">
      <div className="card-form-content">{children}</div>
    </div>
  )
}

/**
 * A titled group of rows (ChatGPT's desktop settings): a small bold heading over a filled,
 * rounded group whose rows are split by inset hairlines. Each direct child is one row: a component
 * that renders several rows (a fragment) lands in a single row, so put such rows here directly.
 */
export function CardSection({ title, footer, accessory, fold, children }: { title?: ReactNode; footer?: ReactNode; accessory?: ReactNode; fold?: string; children: ReactNode }) {
  const tr = useTr()
  const [foldedKeys, setFoldedKeys] = usePref(prefs.foldedCardSections)
  const rows = Children.toArray(children)
  const heading = typeof title === 'string' ? tr(title) : title
  const note = typeof footer === 'string' ? tr(footer) : footer
  const folded = !!fold && foldedKeys.includes(fold)
  const toggle = () => fold && setFoldedKeys(folded ? foldedKeys.filter((k) => k !== fold) : [...foldedKeys, fold])
  const body = (
    <>
      <div className="card-section-rows">
        {rows.map((row, i) => (
          <Fragment key={i}>
            <div className="card-row">{row}</div>
            {i < rows.length - 1 ? <div className="hairline inset" /> : null}
          </Fragment>
        ))}
      </div>
      {note ? <div className="card-section-footer">{typeof footer === 'string' ? <Text size="caption" tone="secondary">{note}</Text> : footer}</div> : null}
    </>
  )
  return (
    <section className={folded ? 'card-section folded' : 'card-section'}>
      {heading || accessory ? (
        <div className="card-section-title">
          {fold ? (
            <button className="card-section-fold" aria-expanded={!folded} onClick={toggle}>
              <Text as="h3" size="body" weight="semibold" tone="text">{heading}</Text>
              <Icon name="chevron.down" size={9} weight="semibold" color="var(--tertiary)" className="card-section-chevron" />
            </button>
          ) : heading ? <Text as="h3" size="body" weight="semibold" tone="text">{heading}</Text> : null}
          <Spacer />
          {folded ? null : accessory}
        </div>
      ) : null}
      {fold ? (
        <div className="card-section-body" inert={folded} aria-hidden={folded}>
          <div className="card-section-inner">{body}</div>
        </div>
      ) : body}
    </section>
  )
}

/** A 1-pixel separator line in the border color. */
export function Hairline({ className, style }: { className?: string; style?: CSSProperties }) {
  return <div className={`hairline${className ? ` ${className}` : ''}`} style={style} />
}

/** A row's title with an optional note under it (rows, fields and switches share it). */
export function RowLabel({ label, detail, labelId, detailId, grow = false }: { label: ReactNode; detail?: string | null; labelId?: string; detailId?: string; grow?: boolean }) {
  const tr = useTr()
  const heading = typeof label === 'string' ? tr(label) : label
  const note = detail ? tr(detail) : detail
  return (
    <VStack as="span" gap={3} grow={grow} shrink>
      <Text id={labelId} tone="text">{heading}</Text>
      {note ? <span id={detailId} className="detail-note" title={note}>{note}</span> : null}
    </VStack>
  )
}

/** Label on the left, value on the right: the replacement for `LabeledContent`. */
export function ValueRow({ label, detail, children }: { label: string; detail?: string | null; children?: ReactNode }) {
  return (
    <div className="value-row">
      <RowLabel label={label} detail={detail} />
      <Spacer min={12} />
      <HStack as="span" className="value-row-value">{children}</HStack>
    </div>
  )
}

/** A search box: the replacement for `.searchable`. */
export function SearchField({
  value,
  onChange,
  prompt = 'Search',
  inputRef,
  onKeyDown,
}: {
  value: string
  onChange: (v: string) => void
  prompt?: string
  inputRef?: React.RefObject<HTMLInputElement | null>
  onKeyDown?: (e: KeyboardEvent<HTMLInputElement>) => void
}) {
  const tr = useTr()
  const clear = tr('Clear search')
  return (
    <div className="search-field">
      <Icon name="magnifyingglass" size={12} color="var(--secondary)" />
      <input ref={inputRef} value={value} placeholder={tr(prompt)} aria-label={tr(prompt)} spellCheck={false} onChange={(e) => onChange(e.target.value)} onKeyDown={onKeyDown} />
      {value ? (
        <button aria-label={clear} title={clear} className="search-clear" onClick={() => onChange('')}>
          <Icon name="xmark.circle.fill" size={12} />
        </button>
      ) : null}
    </div>
  )
}

/** A row that expands to show more, folding open and shut (`Reveal`): the replacement for `DisclosureGroup`. An
 * `accessory` sits at the row's end, before the chevron. */
export function Disclosure({ expanded, onToggle, label, accessory, children }: { expanded: boolean; onToggle: () => void; label: ReactNode; accessory?: ReactNode; children: ReactNode }) {
  return (
    <VStack gap={8}>
      <button className="disclosure-label" onClick={onToggle} aria-expanded={expanded}>
        {label}
        <Spacer min={8} />
        {accessory}
        <span className={`disclosure-chevron${expanded ? ' open' : ''}`}>
          <Icon name="chevron.right" size={10} weight="semibold" />
        </span>
      </button>
      <Reveal show={expanded}><VStack gap={8}>{children}</VStack></Reveal>
    </VStack>
  )
}

/** Keeps `children` mounted while it fades and folds away. */
export function Reveal({ show, animateOnMount, children }: { show: boolean; animateOnMount?: boolean; children: ReactNode }) {
  const { mounted, shown } = usePresence(show, undefined, animateOnMount)
  if (!mounted) return null
  return (
    <div className={`reveal ${shown ? 'shown' : ''}`}>
      <div>{children}</div>
    </div>
  )
}

/** A filled rounded value box, or outlined (outline or fill, never both). */
export function Pill({ children, fill = 'var(--background)', outlined = false, className }: { children: ReactNode; fill?: string; outlined?: boolean; className?: string }) {
  return (
    <span className={`pill${outlined ? ' outlined' : ''}${className ? ` ${className}` : ''}`} style={{ background: outlined ? undefined : fill }}>
      {children}
    </span>
  )
}

/** Determinate progress (`value` 0...1): a thin capsule track that fills from the left. */
export function ProgressBar({ value, label, fill, className }: { value: number; label: string; fill?: string; className?: string }) {
  return (
    // eslint-disable-next-line no-restricted-syntax -- ProgressBar is the app's one determinate bar
    <div className={`progress-track${className ? ` ${className}` : ''}`} role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(value * 100)}>
      <div className="progress-fill" style={{ transform: `scaleX(${value})`, background: fill }} />
    </div>
  )
}

/**
 * A panel's resizable edge: a hairline that drags the panel's width, or steps it with ←/→ while
 * focused. `edge` is the side of the panel it sits on; `onResize` gets the proposed width.
 */
export function ResizeHandle({ label, width, min, max, edge, onResize, onDragging }: {
  label: string
  width: number
  min: number
  max: number
  edge: 'leading' | 'trailing'
  onResize: (width: number) => void
  onDragging?: (dragging: boolean) => void
}) {
  const start = useRef<{ x: number; width: number } | null>(null)
  useEffect(() => () => {
    if (start.current) document.documentElement.classList.remove('col-resizing')
  }, [])
  // Dragging toward the panel's outside grows it.
  const grow = edge === 'trailing' ? 1 : -1
  const end = () => {
    if (!start.current) return
    start.current = null
    document.documentElement.classList.remove('col-resizing')
    onDragging?.(false)
  }
  const onPointerDown = (e: PointerEvent) => {
    if (e.button !== 0) return
    e.currentTarget.setPointerCapture(e.pointerId)
    start.current = { x: e.clientX, width }
    // While dragging, the resize cursor stays wherever the pointer goes.
    document.documentElement.classList.add('col-resizing')
    onDragging?.(true)
  }
  const onPointerMove = (e: PointerEvent) => {
    if (start.current) onResize(start.current.width + grow * (e.clientX - start.current.x))
  }
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
    e.preventDefault()
    onResize(width + grow * (e.key === 'ArrowRight' ? 16 : -16))
  }
  return (
    <div
      className="resize-handle"
      role="separator"
      tabIndex={0}
      aria-label={label}
      aria-orientation="vertical"
      aria-valuenow={Math.round(width)}
      aria-valuemin={min}
      aria-valuemax={Math.round(max)}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={end}
      onPointerCancel={end}
      onLostPointerCapture={end}
      onKeyDown={onKeyDown}
    />
  )
}

/** A quiet "Beta" pill beside a feature still in beta (Network, Codync Cloud). */
export function BetaTag() {
  const tr = useTr()
  return <Text as="span" size="caption" weight="semibold" className="beta-tag">{tr('Beta')}</Text>
}
