import { FilterInput } from './FilterList'
import { Progress } from '@base-ui/react/progress'
import { Collapsible } from '@base-ui/react/collapsible'
import { Separator } from '@base-ui/react/separator'
import { Action, TextInput } from './Primitives'
import { ScrollPage } from './PageFrame'
import { Radio as BaseRadio } from '@base-ui/react/radio'
import { RadioGroup as BaseRadioGroup } from '@base-ui/react/radio-group'
import { Switch as BaseSwitch } from '@base-ui/react/switch'
import { Tabs as BaseTabs } from '@base-ui/react/tabs'
import { Children, Fragment, isValidElement, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react'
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

/** The filled call-to-action (`.primary`), the quieter filled one (`.secondary`), or words alone in the accent ink
 * (`.link`, a text link inside a line: a failed message's Try again). */
export function Button({ kind = 'primary', children, onClick, disabled, className, title, label }: {
  kind?: 'primary' | 'secondary' | 'destructive' | 'link'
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
    <Action className={`styled-button ${kind} ${className ?? ''}`} onClick={onClick} disabled={disabled} title={title ? tr(title) : title} aria-label={label ? tr(label) : label}>
      {typeof children === 'string' ? tr(children) : children}
    </Action>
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

/** On/off switch (Base UI `Switch`): label on the left, a flat capsule track on the right. `label` names a switch whose
 * visible label sits outside it (beside an info button, say). */
export function Switch({ on, onChange, children, label, disabled, className }: { on: boolean; onChange: (on: boolean) => void; children?: ReactNode; label?: string; disabled?: boolean; className?: string }) {
  const tr = useTr()
  return (
    <BaseSwitch.Root nativeButton render={<button />} className={`switch ${className ? ` ${className}` : ''}`} checked={on} onCheckedChange={onChange} aria-label={label ? tr(label) : label} disabled={disabled}>
      {children !== undefined ? <span className="switch-label">{typeof children === 'string' ? tr(children) : children}</span> : null}
      <span className="switch-track">
        <BaseSwitch.Thumb className="switch-knob" />
      </span>
    </BaseSwitch.Root>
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
      <Action ref={ref} className={className} style={style} title={title} disabled={disabled} aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((o) => !o)}>
        {children}
      </Action>
      <AnchoredMenu open={open} onClose={() => setOpen(false)} anchor={ref} items={items} search={search} />
    </>
  )
}

/** Picks one value: the current choice in a pill with a chevron, opening a Codync menu. */
export function ChoicePicker<T extends string | number>({ selection, options, onChange, fill, fits = false, verbatim = false }: {
  selection: T
  /** `leading`: a picture before the label, in the menu and on the picker (an agent's logo). `disabled`: not to be
   * picked now, the `detail` saying why. */
  options: { id: T; label: string; detail?: string; leading?: ReactNode; disabled?: boolean }[]
  onChange: (id: T) => void
  fill?: string
  fits?: boolean
  /** The labels are names: shown as they are, never translated. */
  verbatim?: boolean
}) {
  const tr = useTr()
  const shown = (label: string) => (verbatim ? label : tr(label))
  const chosen = options.find((o) => o.id === selection)
  const label = chosen ? shown(chosen.label) : tr('Choose')
  return (
    <DropdownMenu
      title={label}
      className={`choice-picker${fill ? '' : ' outlined'}${fits ? ' fits' : ''}`}
      style={{ background: fill }}
      items={() => options.map((o) => ({ title: shown(o.label), verbatim: true, detail: o.detail, leading: o.leading, disabled: o.disabled, selected: o.id === selection, action: () => onChange(o.id) }))}
    >
      {chosen?.leading}
      <Text lines={2} grow className="choice-label">{label}</Text>
      <Icon name="chevron.down" size={10} weight="semibold" color="var(--secondary)" />
    </DropdownMenu>
  )
}

/** Picks one of a few values side by side: the replacement for `.segmented`. Base UI `Tabs` (← and → move between
 * them, Enter or Space picks: a value on the way would be saved, and could clear what the last one held); its
 * indicator is the capsule, following the chosen label since the labels are not the same width. */
export function SegmentedChoice<T extends string>({ selection, options, onChange }: { selection: T; options: { id: T; label: string }[]; onChange: (id: T) => void }) {
  const tr = useTr()
  return (
    <BaseTabs.Root value={selection} onValueChange={(id: T) => onChange(id)}>
      <BaseTabs.List className="segmented">
        <BaseTabs.Indicator className="segmented-thumb" />
        {options.map((o) => (
          <BaseTabs.Tab key={o.id} value={o.id} className="segmented-option">
            {tr(o.label)}
          </BaseTabs.Tab>
        ))}
      </BaseTabs.List>
    </BaseTabs.Root>
  )
}

/** Grok Bot's page tabs (Base UI `Tabs`): plain labels, the chosen one on a light capsule; ← and → show the page beside it. */
export function TabChoice<T extends string>({ label, selection, options, onChange }: { label: string; selection: T; options: { id: T; label: string }[]; onChange: (id: T) => void }) {
  const tr = useTr()
  return (
    <BaseTabs.Root value={selection} onValueChange={(id: T) => onChange(id)}>
      <BaseTabs.List activateOnFocus className="tab-choice" aria-label={tr(label)}>
        {options.map((o) => (
          <BaseTabs.Tab key={o.id} value={o.id} className="tab-choice-option">
            {tr(o.label)}
          </BaseTabs.Tab>
        ))}
      </BaseTabs.List>
    </BaseTabs.Root>
  )
}

/** Picks one of a few values as wrapping plain labels (Base UI `RadioGroup`: ← → ↑ ↓ move the choice), the chosen one
 * on a light capsule; `title` names a short label in full. */
export function ChipChoice<T extends string | number>({ label, selection, options, onChange }: {
  label: string
  selection: T
  options: readonly { id: T; label: string; title?: string }[]
  onChange: (id: T) => void
}) {
  const tr = useTr()
  return (
    <BaseRadioGroup value={selection} onValueChange={(id: T) => onChange(id)} aria-label={tr(label)} render={<HStack gap={2} wrap />}>
      {options.map((o) => (
        <BaseRadio.Root key={o.id} value={o.id} nativeButton render={<button />} aria-label={o.title ? tr(o.title) : undefined} title={o.title ? tr(o.title) : undefined} className="chip-choice">
          {tr(o.label)}
        </BaseRadio.Root>
      ))}
    </BaseRadioGroup>
  )
}

/** A list of choices, one per row with a checkmark: the replacement for `.inline` pickers (Base UI `RadioGroup`). A
 * `disabled` one says why in its `detail`; `label` names the group where nothing above it does. */
export function ChoiceList<T extends string>({ label, selection, options, onChange }: {
  label?: string
  selection: T
  options: { id: T; label: string; detail?: string | null; disabled?: boolean }[]
  onChange: (id: T) => void
}) {
  const tr = useTr()
  return (
    <BaseRadioGroup value={selection} onValueChange={(id: T) => onChange(id)} aria-label={label ? tr(label) : undefined} render={<VStack gap={10} />}>
      {options.map((o) => (
        <BaseRadio.Root key={o.id} value={o.id} disabled={o.disabled} nativeButton render={<button />} className="choice-row">
          <VStack gap={2} className="choice-row-label">
            <Text tone="text">{tr(o.label)}</Text>
            {o.detail ? <Text size="compactSecondary" tone="secondary">{tr(o.detail)}</Text> : null}
          </VStack>
          <span className={`check-slot${o.id === selection ? ' on' : ''}`}>
            <Icon name="checkmark" size={10} weight="semibold" />
          </span>
        </BaseRadio.Root>
      ))}
    </BaseRadioGroup>
  )
}

/** A scrolling page of cards: the replacement for `Form` / grouped `List`. */
export function CardForm({ children }: { children: ReactNode }) {
  return (
    <ScrollPage className="card-form">
      <div className="card-form-content">{children}</div>
    </ScrollPage>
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
          // By its own key, so a row that comes or goes takes nothing from the others: the cursor in a field, a fade.
          <Fragment key={isValidElement(row) ? row.key : i}>
            <div className="card-row">{row}</div>
            {i < rows.length - 1 ? <Separator className="hairline inset" /> : null}
          </Fragment>
        ))}
      </div>
      {note ? <div className="card-section-footer">{typeof footer === 'string' ? <Text size="caption" tone="secondary">{note}</Text> : footer}</div> : null}
    </>
  )
  return (
    <Collapsible.Root render={<section />} open={!folded} onOpenChange={toggle} className={folded ? `card-section folded` : 'card-section'}>
      {heading || accessory ? (
        <div className="card-section-title">
          {fold ? (
            <Collapsible.Trigger className="card-section-fold">
              <Text as="h3" size="body" weight="semibold" tone="text">{heading}</Text>
              <Icon name="chevron.down" size={9} weight="semibold" color="var(--tertiary)" className="card-section-chevron" />
            </Collapsible.Trigger>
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
    </Collapsible.Root>
  )
}

/** A 1-pixel separator line in the border color. */
export function Hairline({ className, style }: { className?: string; style?: CSSProperties }) {
  return <Separator className={`hairline ${className ? ` ${className}` : ''}`} style={style} />
}

/** A row's title with an optional note under it (rows, fields and switches share it). */
export function RowLabel({ label, detail, labelId, detailId, grow = false }: { label: ReactNode; detail?: string | null; labelId?: string; detailId?: string; grow?: boolean | 'words' }) {
  const tr = useTr()
  const heading = typeof label === 'string' ? tr(label) : label
  const note = detail ? tr(detail) : detail
  return (
    <VStack as="span" gap={2} grow={grow}>
      <Text id={labelId} tone="text">{heading}</Text>
      {note ? <span id={detailId} className="detail-note" title={note}>{note}</span> : null}
    </VStack>
  )
}

/** Label on the left, value on the right: the replacement for `LabeledContent`. Text goes in `value`, where a long one
 * wraps beside the label (or ends in an ellipsis, `truncate`); controls go in `children`, after the text if any. What
 * would leave the label less than a few words' room stands under it. */
export function ValueRow({ label, detail, value, truncate = false, children }: { label: string; detail?: string | null; value?: string; truncate?: boolean; children?: ReactNode }) {
  const text = value === undefined ? null : <Text tone="secondary" truncate={truncate} className="value-row-text">{value}</Text>
  return (
    <div className="value-row">
      <RowLabel label={label} detail={detail} grow="words" />
      {text && !children ? text : <HStack as="span" className="value-row-value">{text}{children}</HStack>}
    </div>
  )
}

/** A search box: the replacement for `.searchable`. */
export function SearchField({
  filter = false,
  value,
  onChange,
  prompt = 'Search',
  inputRef,
  onKeyDown,
}: {
  value: string
  onChange: (v: string) => void
  prompt?: string
  filter?: boolean
  inputRef?: React.RefObject<HTMLInputElement | null>
  onKeyDown?: (e: KeyboardEvent<HTMLInputElement>) => void
}) {
  const tr = useTr()
  const clear = tr('Clear search')
  return (
    <div className="search-field">
      <Icon name="magnifyingglass" size={12} color="var(--secondary)" />
      {filter ? <FilterInput autoFocus placeholder={tr(prompt)} aria-label={tr(prompt)} spellCheck={false} /> : <TextInput ref={inputRef} value={value} placeholder={tr(prompt)} aria-label={tr(prompt)} spellCheck={false} onChange={(e) => onChange(e.target.value)} onKeyDown={onKeyDown} />}
      {value ? (
        <Action aria-label={clear} title={clear} className="search-clear" onClick={() => onChange('')}>
          <Icon name="xmark.circle.fill" size={12} />
        </Action>
      ) : null}
    </div>
  )
}

/** A row that expands to show more, folding open and shut (`Reveal`): the replacement for `DisclosureGroup`. An
 * `accessory` sits at the row's end, before the chevron. */
export function Disclosure({ expanded, onToggle, label, accessory, children }: { expanded: boolean; onToggle: () => void; label: ReactNode; accessory?: ReactNode; children: ReactNode }) {
  return (
    <Collapsible.Root className="disclosure" open={expanded} onOpenChange={onToggle}>
      <Collapsible.Trigger className="disclosure-label">
        {label}
        <Spacer min={8} />
        {accessory}
        <span className={`disclosure-chevron${expanded ? ' open' : ''}`}>
          <Icon name="chevron.right" size={10} weight="semibold" />
        </span>
      </Collapsible.Trigger>
      <Reveal show={expanded}><VStack gap={8}>{children}</VStack></Reveal>
    </Collapsible.Root>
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
    <span className={`pill ${outlined ? ' outlined' : ''}${className ? ` ${className}` : ''}`} style={{ background: outlined ? undefined : fill }}>
      {children}
    </span>
  )
}

/** Determinate progress (`value` 0...1): a thin capsule track that fills from the left. */
export function ProgressBar({ value, label, fill, className }: { value: number; label: string; fill?: string; className?: string }) {
  return (
    <Progress.Root className={`progress-track ${className ? ` ${className}` : ''}`} aria-label={label} value={value * 100}>
      <Progress.Indicator className="progress-fill" style={{ background: fill }} />
    </Progress.Root>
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

/** A quiet "Beta" pill beside a feature still in beta. */
export function BetaTag() {
  const tr = useTr()
  return <Text as="span" size="caption" weight="semibold" className="beta-tag">{tr('Beta')}</Text>
}
