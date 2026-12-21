import { FilterInput } from './FilterList'
import { Progress } from '@base-ui/react/progress'
import { Collapsible } from '@base-ui/react/collapsible'
import { Separator } from '@base-ui/react/separator'
import { Action, TextInput } from './Primitives'
import { Radio as BaseRadio } from '@base-ui/react/radio'
import { RadioGroup as BaseRadioGroup } from '@base-ui/react/radio-group'
import { Switch as BaseSwitch } from '@base-ui/react/switch'
import { Tabs as BaseTabs } from '@base-ui/react/tabs'
import { Children, Fragment, useEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react'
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
    <Action className={`styled-button tw:[font-size:var(--text-body)] tw:font-medium tw:[min-height:calc(32px_*_var(--scale))] tw:py-0 tw:px-3.5 tw:rounded-full tw:inline-flex tw:items-center tw:justify-center tw:gap-1.5 tw:[transition:transform_var(--press),_opacity_var(--press)] tw:[&.primary]:bg-accent-fill tw:[&.primary]:text-on-accent tw:[&.secondary]:bg-field tw:[&.secondary]:text-text tw:[&.destructive]:bg-danger-fill tw:[&.destructive]:text-on-danger tw:[&.link]:min-h-0 tw:[&.link]:py-0.5 tw:[&.link]:px-0 tw:[&.link]:[border-radius:0] tw:[&.link]:[font-size:inherit] tw:[&.link]:font-semibold tw:[&.link]:text-accent tw:[&:active:not(:disabled)]:[transform:scale(0.98)] tw:[&:active:not(:disabled)]:opacity-85 tw:disabled:opacity-40 tw:[&.welcome-button]:w-full tw:[&.welcome-button]:min-h-12.5 tw:[&.welcome-button]:[font-size:var(--text-body)] tw:[&.welcome-button]:font-bold tw:[&.work-row-button]:flex-none tw:[&.work-row-button]:[min-height:calc(24px_*_var(--scale))] tw:[&.work-row-button]:py-0 tw:[&.work-row-button]:px-2.5 tw:[&.work-row-button]:[font-size:var(--text-callout)] ${kind} ${className ?? ''}`} onClick={onClick} disabled={disabled} title={title ? tr(title) : title} aria-label={label ? tr(label) : label}>
      {typeof children === 'string' ? tr(children) : children}
    </Action>
  )
}

/** Loading indicator: the app's own thinking orb, working, in the quiet ink unless `color` says otherwise. */
export function Spinner({ size = 14, color = 'var(--secondary)' }: { size?: number; color?: string }) {
  return (
    // eslint-disable-next-line no-restricted-syntax -- Spinner is the app's one loading mark; its class sizes the orb
    <span className="spinner tw:inline-flex tw:flex-none" role="img" aria-label={useTr()('Loading')}>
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
    <svg className="progress-ring tw:flex-none tw:[&_circle]:[fill:none] tw:[&_circle]:[stroke:currentColor]" width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden>
      <circle className="progress-ring-track tw:opacity-30" cx={center} cy={center} r={r} strokeWidth={w} />
      <circle
        className="progress-ring-fill tw:[stroke-linecap:round] tw:[transition:stroke-dashoffset_var(--hover)] tw:motion-reduce:[transition:none]"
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
    <BaseSwitch.Root nativeButton render={<button />} className={`switch tw:flex tw:items-center tw:gap-3 tw:w-full tw:disabled:opacity-40 tw:[&.memory-harness-switch]:flex-1 tw:[&.memory-harness-switch]:justify-end tw:[&.settings-privacy-switch]:flex-1 tw:[&.settings-privacy-switch]:justify-end ${className ? ` ${className}` : ''}`} checked={on} onCheckedChange={onChange} aria-label={label ? tr(label) : label} disabled={disabled}>
      {children !== undefined ? <span className="switch-label tw:flex-1 tw:min-w-0">{typeof children === 'string' ? tr(children) : children}</span> : null}
      <span className="switch-track tw:relative tw:w-8.5 tw:h-5 tw:rounded-full tw:[background:var(--bubble-user)] tw:flex-none tw:[transition:background-color_var(--hover)]">
        <BaseSwitch.Thumb className="switch-knob tw:absolute tw:top-0.5 tw:left-0.5 tw:w-4 tw:h-4 tw:rounded-full tw:[background:#fff] tw:[transition:transform_var(--hover),_background-color_var(--hover)] tw:[&[data-checked]]:[transform:translateX(14px)] tw:[&[data-checked]]:bg-on-accent" />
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
      <Text tone="text" tabular className="stepper-value tw:[min-width:2ch] tw:text-center" aria-live="polite">{format(value)}</Text>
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
export function ChoicePicker<T extends string | number>({ selection, options, onChange, fill, fits = false }: {
  selection: T
  /** `leading`: a picture before the label, in the menu and on the picker (an agent's logo). */
  options: { id: T; label: string; detail?: string; leading?: ReactNode }[]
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
      className={`choice-picker tw:inline-flex tw:items-center tw:gap-1.5 tw:[font-size:var(--text-callout)] tw:text-text tw:[padding:5px_9px] tw:[border-radius:var(--radius-s)] tw:max-w-full tw:[&.outlined]:[box-shadow:inset_0_0_0_1px_var(--border)] tw:[&.fits]:w-full ${fill ? '' : ' outlined'}${fits ? ' fits' : ''}`}
      style={{ background: fill }}
      items={() => options.map((o) => ({ title: tr(o.label), detail: o.detail, leading: o.leading, selected: o.id === selection, action: () => onChange(o.id) }))}
    >
      {chosen?.leading}
      <span className="choice-label tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis tw:flex-1 tw:min-w-0">{label}</span>
      <Icon name="chevron.down" size={10} weight="semibold" color="var(--secondary)" />
    </DropdownMenu>
  )
}

/** Picks one of a few values side by side: the replacement for `.segmented`. Base UI `Tabs` (← and → move between
 * them); its indicator is the capsule, following the chosen label since the labels are not the same width. */
export function SegmentedChoice<T extends string>({ selection, options, onChange }: { selection: T; options: { id: T; label: string }[]; onChange: (id: T) => void }) {
  const tr = useTr()
  return (
    <BaseTabs.Root value={selection} onValueChange={(id: T) => onChange(id)}>
      <BaseTabs.List className="segmented tw:relative tw:flex tw:gap-0.5 tw:[padding:3px] tw:[background:var(--bubble-user)] tw:rounded-full">
        <BaseTabs.Indicator className="segmented-thumb tw:absolute tw:[top:3px] tw:[bottom:3px] tw:[left:3px] tw:[width:var(--active-tab-width)] tw:[transform:translateX(calc(var(--active-tab-left)_-_3px))] tw:rounded-full tw:[background:var(--chip-on)] tw:[box-shadow:var(--chip-shadow)] tw:[transition:transform_var(--morph),_width_var(--morph)]" />
        {options.map((o) => (
          <BaseTabs.Tab key={o.id} value={o.id} className="segmented-option tw:relative tw:flex-1 tw:text-center tw:[font-size:var(--text-callout)] tw:font-medium tw:text-secondary tw:[padding:5px_14px] tw:whitespace-nowrap tw:[transition:color_var(--hover)] tw:hover:text-text tw:[&[data-active]]:text-text">
            {tr(o.label)}
          </BaseTabs.Tab>
        ))}
      </BaseTabs.List>
    </BaseTabs.Root>
  )
}

/** Grok Bot's page tabs (Base UI `Tabs`): plain labels, the chosen one on a light capsule. */
export function TabChoice<T extends string>({ label, selection, options, onChange }: { label: string; selection: T; options: { id: T; label: string }[]; onChange: (id: T) => void }) {
  const tr = useTr()
  return (
    <BaseTabs.Root value={selection} onValueChange={(id: T) => onChange(id)}>
      <BaseTabs.List className="tab-choice tw:flex tw:shrink-0 tw:[justify-content:safe_center] tw:overflow-x-auto tw:gap-0.5" aria-label={tr(label)}>
        {options.map((o) => (
          <BaseTabs.Tab key={o.id} value={o.id} className="tab-choice-option tw:[height:calc(24px_*_var(--scale))] tw:[padding:0_calc(10px_*_var(--scale))] tw:rounded-full tw:[font-size:var(--text-body)] tw:text-secondary tw:whitespace-nowrap tw:[transition:background-color_var(--hover),_color_var(--hover)] tw:hover:text-text tw:[&[data-active]]:[background:var(--chat-button)] tw:[&[data-active]]:text-text">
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
        <BaseRadio.Root key={o.id} value={o.id} nativeButton render={<button />} aria-label={o.title ? tr(o.title) : undefined} title={o.title ? tr(o.title) : undefined} className="chip-choice tw:[font-size:var(--text-callout)] tw:font-medium tw:text-secondary tw:[padding:5px_10px] tw:rounded-full tw:whitespace-nowrap tw:[transition:background-color_var(--hover),_color_var(--hover),_transform_var(--press)] tw:hover:text-text tw:active:[transform:scale(0.96)] tw:[&[data-checked]]:[background:var(--chip-on)] tw:[&[data-checked]]:[box-shadow:var(--chip-shadow)] tw:[&[data-checked]]:text-text">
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
        <BaseRadio.Root key={o.id} value={o.id} disabled={o.disabled} nativeButton render={<button />} className="choice-row tw:flex tw:items-center tw:gap-2.5 tw:w-full">
          <VStack gap={2} className="choice-row-label tw:flex-1">
            <Text tone="text">{tr(o.label)}</Text>
            {o.detail ? <Text size="compactSecondary" tone="secondary">{tr(o.detail)}</Text> : null}
          </VStack>
          <span className={`check-slot tw:flex tw:opacity-0 tw:[&.on]:opacity-100 ${o.id === selection ? ' on' : ''}`}>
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
    <div className="card-form tw:h-full tw:overflow-y-auto tw:bg-background scroll-edges">
      <div className="card-form-content tw:flex tw:flex-col tw:gap-7 tw:p-3.5 tw:[font-size:var(--text-callout)]">{children}</div>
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
      <div className="card-section-rows tw:bg-surface tw:[border-radius:var(--radius-l)] tw:flex tw:flex-col">
        {rows.map((row, i) => (
          <Fragment key={i}>
            <div className="card-row tw:min-h-13 tw:py-3 tw:px-4 tw:flex tw:items-center tw:[&_>_*]:flex-1 tw:[&_>_*]:min-w-0">{row}</div>
            {i < rows.length - 1 ? <Separator className="hairline tw:[height:1px] tw:bg-border tw:flex-none tw:[&.inset]:my-0 tw:[&.inset]:mx-4 inset" /> : null}
          </Fragment>
        ))}
      </div>
      {note ? <div className="card-section-footer tw:[font-size:var(--text-caption)] tw:text-secondary tw:[line-height:1.4] tw:py-0 tw:px-0.5">{typeof footer === 'string' ? <Text size="caption" tone="secondary">{note}</Text> : footer}</div> : null}
    </>
  )
  return (
    <Collapsible.Root render={<section />} open={!folded} onOpenChange={toggle} className={folded ? 'card-section tw:flex tw:flex-col tw:gap-2.5 tw:w-full tw:[&.folded_.card-section-chevron]:[transform:rotate(-90deg)] tw:[&.folded_.card-section-body]:[grid-template-rows:0fr] tw:[&.folded_.card-section-body]:opacity-0 tw:[&.folded_.card-section-body]:[margin-top:-10px] folded' : 'card-section tw:flex tw:flex-col tw:gap-2.5 tw:w-full tw:[&.folded_.card-section-chevron]:[transform:rotate(-90deg)] tw:[&.folded_.card-section-body]:[grid-template-rows:0fr] tw:[&.folded_.card-section-body]:opacity-0 tw:[&.folded_.card-section-body]:[margin-top:-10px]'}>
      {heading || accessory ? (
        <div className="card-section-title tw:flex tw:items-center tw:gap-2 tw:pl-0.5">
          {fold ? (
            <Collapsible.Trigger className="card-section-fold tw:flex tw:items-center tw:gap-1.5">
              <Text as="h3" size="body" weight="semibold" tone="text">{heading}</Text>
              <Icon name="chevron.down" size={9} weight="semibold" color="var(--tertiary)" className="card-section-chevron tw:[transition:transform_var(--layout)]" />
            </Collapsible.Trigger>
          ) : heading ? <Text as="h3" size="body" weight="semibold" tone="text">{heading}</Text> : null}
          <Spacer />
          {folded ? null : accessory}
        </div>
      ) : null}
      {fold ? (
        <div className="card-section-body tw:grid tw:[grid-template-rows:1fr] tw:opacity-100 tw:[transition:grid-template-rows_var(--layout),_opacity_var(--layout),_margin_var(--layout)]" inert={folded} aria-hidden={folded}>
          <div className="card-section-inner tw:min-h-0 tw:overflow-hidden tw:flex tw:flex-col tw:gap-2.5">{body}</div>
        </div>
      ) : body}
    </Collapsible.Root>
  )
}

/** A 1-pixel separator line in the border color. */
export function Hairline({ className, style }: { className?: string; style?: CSSProperties }) {
  return <Separator className={`hairline tw:[height:1px] tw:bg-border tw:flex-none tw:[&.inset]:my-0 tw:[&.inset]:mx-4 ${className ? ` ${className}` : ''}`} style={style} />
}

/** A row's title with an optional note under it (rows, fields and switches share it). */
export function RowLabel({ label, detail, labelId, detailId, grow = false }: { label: ReactNode; detail?: string | null; labelId?: string; detailId?: string; grow?: boolean }) {
  const tr = useTr()
  const heading = typeof label === 'string' ? tr(label) : label
  const note = detail ? tr(detail) : detail
  return (
    <VStack as="span" gap={3} grow={grow} shrink>
      <Text id={labelId} tone="text">{heading}</Text>
      {note ? <span id={detailId} className="detail-note tw:[font-size:var(--text-caption)] tw:text-secondary tw:[line-height:1.35]" title={note}>{note}</span> : null}
    </VStack>
  )
}

/** Label on the left, value on the right: the replacement for `LabeledContent`. */
export function ValueRow({ label, detail, children }: { label: string; detail?: string | null; children?: ReactNode }) {
  return (
    <div className="value-row tw:flex tw:items-center tw:w-full">
      <RowLabel label={label} detail={detail} />
      <Spacer min={12} />
      <HStack as="span" className="value-row-value tw:text-secondary">{children}</HStack>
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
    <div className="search-field tw:flex tw:items-center tw:gap-2 tw:h-8 tw:py-0 tw:px-3 tw:[border:1px_solid_var(--stroke-strong)] tw:[border-radius:var(--radius-s)] tw:[font-size:var(--text-body)] tw:[transition:border-color_var(--hover)] tw:[&_input]:flex-1 tw:[&_input]:min-w-0 tw:focus-within:[border-color:rgba(var(--text-rgb),_0.5)]">
      <Icon name="magnifyingglass" size={12} color="var(--secondary)" />
      {filter ? <FilterInput autoFocus placeholder={tr(prompt)} aria-label={tr(prompt)} spellCheck={false} /> : <TextInput ref={inputRef} value={value} placeholder={tr(prompt)} aria-label={tr(prompt)} spellCheck={false} onChange={(e) => onChange(e.target.value)} onKeyDown={onKeyDown} />}
      {value ? (
        <Action aria-label={clear} title={clear} className="search-clear tw:grid tw:[place-items:center] tw:w-6 tw:h-6 tw:[margin:-6px_-6px_-6px_0] tw:text-tertiary" onClick={() => onChange('')}>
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
    <Collapsible.Root open={expanded} onOpenChange={onToggle} className="tw:flex tw:flex-col tw:gap-2">
      <Collapsible.Trigger className="disclosure-label tw:flex tw:items-center tw:gap-1.5 tw:w-full">
        {label}
        <Spacer min={8} />
        {accessory}
        <span className={`disclosure-chevron tw:flex tw:text-secondary tw:[transition:transform_var(--layout)] tw:[&.open]:[transform:rotate(90deg)] ${expanded ? ' open' : ''}`}>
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
    <div className={`reveal tw:grid tw:[grid-template-rows:0fr] tw:opacity-0 tw:[transform:translateY(-4px)] tw:[transition:grid-template-rows_var(--layout),_opacity_var(--layout),_transform_var(--layout)] tw:[&.shown]:[grid-template-rows:1fr] tw:[&.shown]:opacity-100 tw:[&.shown]:[transform:none] tw:[&_>_div]:min-h-0 tw:[&_>_div]:overflow-hidden ${shown ? 'shown' : ''}`}>
      <div>{children}</div>
    </div>
  )
}

/** A filled rounded value box, or outlined (outline or fill, never both). */
export function Pill({ children, fill = 'var(--background)', outlined = false, className }: { children: ReactNode; fill?: string; outlined?: boolean; className?: string }) {
  return (
    <span className={`pill tw:inline-flex tw:items-center tw:[padding:5px_9px] tw:[border-radius:var(--radius-s)] tw:[&.outlined]:[box-shadow:inset_0_0_0_1px_var(--border)] ${outlined ? ' outlined' : ''}${className ? ` ${className}` : ''}`} style={{ background: outlined ? undefined : fill }}>
      {children}
    </span>
  )
}

/** Determinate progress (`value` 0...1): a thin capsule track that fills from the left. */
export function ProgressBar({ value, label, fill, className }: { value: number; label: string; fill?: string; className?: string }) {
  return (
    <Progress.Root className={`progress-track tw:w-full tw:h-1 tw:rounded-full tw:[background:var(--bubble-user)] tw:overflow-hidden tw:[&.usage-ticks]:h-2.5 tw:[&.usage-ticks]:[border-radius:1px] tw:[&.usage-ticks]:text-text tw:[&.usage-ticks]:[background:color-mix(in_srgb,_currentColor_16%,_transparent)] tw:[&.usage-ticks.near]:[color:var(--attention)] tw:[&.usage-ticks.exhausted]:[color:var(--dot-failed)] tw:[&.usage-bar]:flex-1 tw:[&.usage-bar]:min-w-0 tw:[&.usage-bar]:h-1.5 tw:[&.usage-bar]:[background:var(--bubble-agent)] ${className ? ` ${className}` : ''}`} aria-label={label} value={value * 100}>
      <Progress.Indicator className="progress-fill tw:h-full tw:bg-accent-fill tw:[transition:width_var(--layout)]" style={{ background: fill }} />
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
      className="resize-handle tw:[width:1px] tw:flex-none tw:bg-border tw:relative tw:z-7 tw:touch-none"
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
  return <Text as="span" size="caption" weight="semibold" className="beta-tag tw:[padding:1px_7px] tw:rounded-full tw:bg-field tw:text-secondary">{tr('Beta')}</Text>
}
