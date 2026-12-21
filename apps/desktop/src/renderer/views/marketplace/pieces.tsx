import { Tab, TabStrip } from '../../components/Choices'
import { Action, TextArea, TextInput } from '../../components/Primitives'
import { useEffect, useEffectEvent, useRef, useState, type CSSProperties, type ReactNode } from 'react'
import { IconButton } from '../../components/Controls'
import { Sheet, usePresence } from '../../components/Overlay'
import { Icon } from '../../components/Icon'
import { HStack, IconSlot, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { EXTENSION_SECTIONS, errorText, type ExtensionSection } from './market-models'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import './marketplace.css'
import './extensions-layout.css'

// Building blocks the Marketplace's screens share (kit MarketplaceView.swift "Pieces").

export function MarketSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="market-section tw:flex tw:flex-col tw:gap-3">
      <Text as="div" size="headline" tone="text" className="market-section-title tw:pl-1">{title}</Text>
      {children}
    </section>
  )
}

/** Two columns on wide screens, one on a narrow one. */
export function ItemGrid({ children }: { children: ReactNode }) {
  return <div className="item-grid tw:grid tw:[grid-template-columns:repeat(auto-fill,_minmax(300px,_1fr))] tw:gap-x-2.5 tw:gap-y-1">{children}</div>
}

export function MarketRow({ title, subtitle, added, busy = false, addLabel = 'Add', icon, onAdd, onOpen }: {
  title: string
  subtitle: string
  added: boolean
  busy?: boolean
  addLabel?: string
  icon: ReactNode
  onAdd: () => void
  /** The whole row opens the item's details; without it the row does what its button does. */
  onOpen?: () => void
}) {
  const tr = useTr()
  const addedLabel = tr('Added')
  return (
    <ItemRow
      title={title}
      subtitle={subtitle}
      icon={icon}
      onOpen={onOpen ?? (added || busy ? undefined : onAdd)}
      trailing={busy ? (
        <HStack as="span" align="stretch" justify="center" className="market-row-status tw:w-15 tw:flex-none">
          <ThinkingOrb size={18} color="var(--secondary)" />
        </HStack>
      ) : added ? (
        <HStack as="span" align="stretch" justify="center" className="market-row-status tw:w-15 tw:flex-none market-row-added tw:text-secondary" aria-label={addedLabel} title={addedLabel}>
          <Icon name="checkmark" size={11} weight="semibold" />
        </HStack>
      ) : (
        <Action
          className="capsule-action tw:[font-size:var(--text-caption)] tw:font-semibold tw:text-text tw:[padding:7px_16px] tw:[background:var(--bubble-agent)] tw:rounded-full tw:whitespace-nowrap tw:flex-none tw:[transition:transform_var(--press),_opacity_var(--press)] tw:[&:active:not(:disabled)]:[transform:scale(0.98)] tw:[&:active:not(:disabled)]:opacity-85"
          onClick={(e) => {
            e.stopPropagation()
            onAdd()
          }}
        >
          {tr(addLabel)}
        </Action>
      )}
    />
  )
}

/** An `ItemGrid` row: icon, title and subtitle, then `trailing`; `onOpen` makes the whole row a button. */
export function ItemRow({ title, subtitle, icon, trailing, onOpen }: {
  title: string
  subtitle: string
  icon: ReactNode
  /** Buttons here stop the click so it doesn't also open the row. */
  trailing?: ReactNode
  onOpen?: () => void
}) {
  return (
    <div
      className={`market-row tw:relative tw:flex tw:items-center tw:gap-3.5 tw:py-2.5 tw:px-3 tw:[border-radius:var(--radius-l)] tw:min-w-0 tw:[transition:background-color_var(--hover)] tw:[&.openable:hover]:[background:color-mix(in_srgb,_var(--bubble-agent)_60%,_transparent)] ${onOpen ? 'openable' : ''}`}
    >
      {onOpen ? <Action className="tw:absolute tw:inset-0 tw:rounded-[inherit]" aria-label={title} onClick={onOpen} /> : null}
      <div className="market-row-icon tw:w-11.5 tw:h-11.5 tw:flex-none tw:grid">{icon}</div>
      <VStack gap={2} grow>
        <Text size="body" weight="medium" tone="text" truncate title={title}>{title}</Text>
        <Text size="subheadline" tone="secondary" truncate title={subtitle}>{subtitle}</Text>
      </VStack>
      {trailing ? <div className="tw:relative">{trailing}</div> : null}
    </div>
  )
}

/** Placeholder rows while a list loads, shaped like the real ones. */
export function SkeletonGrid() {
  const tr = useTr()
  return (
    <VStack gap={8} aria-busy="true" aria-label={tr('Loading…')}>
      <Text size="footnote" tone="secondary">{tr('Loading…')}</Text>
      <div className="item-grid tw:grid tw:[grid-template-columns:repeat(auto-fill,_minmax(300px,_1fr))] tw:gap-x-2.5 tw:gap-y-1 skeleton">
        {[0, 1, 2, 3].map((i) => (
          <HStack key={i} gap={14} className="skeleton-row tw:py-2.5 tw:px-3">
            <div className="skeleton-icon tw:w-11.5 tw:h-11.5 tw:flex-none tw:[border-radius:var(--radius-m)] tw:[background:var(--bubble-agent)]" />
            <VStack gap={8}>
              <div className="skeleton-title tw:[background:var(--bubble-agent)] tw:w-30 tw:h-3 tw:[border-radius:var(--radius-xs)]" />
              <div className="skeleton-subtitle tw:[background:var(--bubble-agent)] tw:w-47.5 tw:h-2.5 tw:[border-radius:5px]" />
            </VStack>
          </HStack>
        ))}
      </div>
    </VStack>
  )
}

/**
 * The end of a list the registry continues (kit `LoadMoreRow`). In view, it asks for the page at
 * `cursor`, and again each time the cursor moves on while it stays in view. After a failure it shows
 * Try again, and asks again once it scrolls back into view.
 */
export function LoadMoreRow({ cursor, failed, onLoad }: { cursor: string; failed: boolean; onLoad: () => void }) {
  const end = useRef<HTMLDivElement>(null)
  const [inView, setInView] = useState(false)
  const load = useEffectEvent(onLoad)
  useEffect(() => {
    const seen = new IntersectionObserver(([e]) => setInView(e!.isIntersecting))
    seen.observe(end.current!)
    return () => seen.disconnect()
  }, [])
  useEffect(() => {
    if (inView) load()
  }, [inView, cursor])
  return (
    <div ref={end} className="load-more tw:mt-2">
      {failed ? (
        <HStack justify="center">
          <IconButton title="Try again" icon="arrow.clockwise" onClick={onLoad} />
        </HStack>
      ) : <SkeletonGrid />}
    </div>
  )
}

/** A loaded image, or nothing until (and unless) it loads. */
function RemoteImage({ src, className, style }: { src: string; className: string; style: CSSProperties }) {
  const [loaded, setLoaded] = useState(false)
  return <img src={src} alt="" draggable={false} onLoad={() => setLoaded(true)} className={`${className}${loaded ? ' loaded' : ''}`} style={style} />
}

function serviceDomain(website: string | null | undefined, name: string, registryName: string | null | undefined) {
  if (website && URL.canParse(website)) {
    const host = new URL(website).hostname
    if (host && host !== 'github.com') return host
  }
  // MCP Registry names are reverse-DNS ("com.notion/mcp"): the owner's domain.
  const owner = registryName?.split('/')[0]
  if (!owner) return null
  const labels = owner.split('.').filter(Boolean)
  // io.github.<user> is a GitHub account, not the service's own site.
  if (labels.length < 2 || (labels[0] === 'io' && labels[1] === 'github')) return name.toLowerCase().includes('github') ? 'github.com' : null
  return `${labels[1]}.${labels[0]}`
}

/** A service's logo from its website favicon, on a white tile; its initial otherwise. `site`: the
 *  service's own domain when it's known (a login's site), even github.com. */
export function ServiceLogo({ website, site, name, registryName, size = 46 }: { website?: string | null; site?: string | null; name: string; registryName?: string | null; size?: number }) {
  const domain = site ?? serviceDomain(website, name, registryName)
  const radius = size * 0.26
  return (
    <div className="market-logo tw:relative tw:flex-none tw:grid tw:[place-items:center] tw:[background:var(--bubble-agent)] service-logo tw:overflow-hidden" style={{ width: size, height: size, borderRadius: radius }}>
      <Text size={size * 0.4} weight="semibold" tone="text" className="service-logo-initial tw:[font-family:ui-rounded,_var(--font)]">{name.slice(0, 1).toUpperCase() || '?'}</Text>
      {domain ? (
        <RemoteImage
          src={`https://www.google.com/s2/favicons?domain=${encodeURIComponent(domain)}&sz=128`}
          className="market-logo-image tw:absolute tw:inset-0 tw:hidden tw:w-full tw:h-full tw:object-contain tw:box-border tw:[&.loaded]:block service-logo-image tw:[background:#fff]"
          style={{ padding: size * 0.2 }}
        />
      ) : null}
    </div>
  )
}

/** An app's logo from Composio, a letter tile until it loads. */
export function AppLogo({ url, name, size = 46 }: { url?: string | null; name: string; size?: number }) {
  const [loaded, setLoaded] = useState(false)
  return (
    <div aria-hidden className="market-logo tw:relative tw:flex-none tw:grid tw:[place-items:center] tw:[background:var(--bubble-agent)]" style={{ width: size, height: size, borderRadius: size * 0.28 }}>
      {!loaded ? <Text size={size * 0.4} weight="semibold" tone="secondary">{name.slice(0, 1).toUpperCase()}</Text> : null}
      {url ? (
        <img
          src={url}
          alt=""
          draggable={false}
          onLoad={() => setLoaded(true)}
          className={`market-logo-image tw:absolute tw:inset-0 tw:hidden tw:w-full tw:h-full tw:object-contain tw:box-border tw:[&.loaded]:block ${loaded ? ' loaded' : ''}`}
          style={{ padding: size * 0.18 }}
        />
      ) : null}
    </div>
  )
}

export function TileIcon({ name }: { name: string }) {
  return (
    <div className="market-tile tw:w-full tw:h-full tw:[border-radius:var(--radius-m)] tw:[background:var(--bubble-agent)] tw:grid tw:[place-items:center] tw:text-text">
      <Icon name={name} size={18} weight="medium" />
    </div>
  )
}

export function SkillGlyph() {
  return (
    <div className="market-tile tw:w-full tw:h-full tw:[border-radius:var(--radius-m)] tw:[background:var(--bubble-agent)] tw:grid tw:[place-items:center] tw:text-text">
      <Icon name="book.pages" size={13} />
    </div>
  )
}

/** Text that opens a web page (replaces the system `Link`). */
export function WebLink({ title, url, className }: { title: string; url: string; className?: string }) {
  const tr = useTr()
  return (
    <Action className={`plain-link tw:text-text tw:underline tw:text-left tw:[&.small]:[font-size:var(--text-caption)] tw:[&.small]:font-normal ${className ? ` ${className}` : ''}`} title={url} onClick={() => window.codync.app.openExternal(url)}>
      {tr(title)}
    </Action>
  )
}

/** A full screen's top bar (kit `ScreenHeader`): back on the leading side, centered title, trailing. */
export function ScreenHeader({ title, onBack, trailing }: { title: string; onBack: () => void; trailing?: ReactNode }) {
  const tr = useTr()
  return (
    <HStack gap={6} className="market-screen-header tw:relative tw:h-11 tw:py-0 tw:px-3 tw:flex-none tw:bg-background">
      <Text as="div" size="compactBody" weight="semibold" tone="text" truncate className="market-screen-title tw:absolute tw:left-15 tw:right-15 tw:text-center">{tr(title)}</Text>
      <IconButton title="Back" icon="chevron.left" onClick={onBack} />
      <Spacer min={8} />
      {trailing}
    </HStack>
  )
}

/**
 * A screen pushed over another inside one modal: the base slides out leading as `top` slides
 * in from the trailing edge (kit's `.move(edge:)` + opacity transitions), and back.
 */
export function SlideStack({ base, top }: { base: ReactNode; top: ReactNode | null }) {
  const { mounted, shown } = usePresence(top !== null)
  const last = useRef(top)
  if (top !== null) last.current = top
  return (
    <div className="market-stack tw:relative tw:h-full tw:overflow-hidden tw:flex tw:flex-col tw:bg-background">
      <div className={`market-layer tw:absolute tw:inset-0 tw:flex tw:flex-col tw:[transition:transform_var(--layout),_opacity_var(--layout)] tw:[&:first-child]:relative tw:[&:first-child]:[flex:1_1_auto] tw:[&:first-child]:min-h-0 tw:[&.off-leading]:[transform:translateX(-100%)] tw:[&.off-leading]:opacity-0 tw:[&.off-leading]:pointer-events-none tw:[&.off-trailing]:[transform:translateX(100%)] tw:[&.off-trailing]:opacity-0 tw:[&.off-trailing]:pointer-events-none ${shown ? 'off-leading' : ''}`} inert={shown}>{base}</div>
      {mounted ? <div className={`market-layer tw:absolute tw:inset-0 tw:flex tw:flex-col tw:[transition:transform_var(--layout),_opacity_var(--layout)] tw:[&:first-child]:relative tw:[&:first-child]:[flex:1_1_auto] tw:[&:first-child]:min-h-0 tw:[&.off-leading]:[transform:translateX(-100%)] tw:[&.off-leading]:opacity-0 tw:[&.off-leading]:pointer-events-none tw:[&.off-trailing]:[transform:translateX(100%)] tw:[&.off-trailing]:opacity-0 tw:[&.off-trailing]:pointer-events-none ${shown ? '' : 'off-trailing'}`}>{top ?? last.current}</div> : null}
    </div>
  )
}

/** Plain text entry for card rows: one line, a secret, or a growing multi-line box. */
export function Field({ value, onChange, placeholder, secret = false, lines, mono = false, label, readOnly = false }: {
  value: string
  onChange: (v: string) => void
  placeholder?: string
  secret?: boolean
  /** Multi-line, growing between these line counts (`axis: .vertical` + `.lineLimit`). */
  lines?: [number, number]
  mono?: boolean
  label?: string
  /** Shown but not typed in, while what it holds is being saved. */
  readOnly?: boolean
}) {
  const tr = useTr()
  const hint = placeholder ? tr(placeholder) : undefined
  const named = label ? tr(label) : hint
  const className = `market-field tw:w-full tw:block tw:[&.mono]:[font-size:var(--text-callout)] tw:[&.mono]:font-normal tw:[&.mono]:[font-family:var(--mono)] ${mono ? ' mono' : ''}`
  if (lines) {
    return (
      <TextArea
        className={className}
        aria-label={named}
        value={value}
        placeholder={hint}
        spellCheck={false}
        readOnly={readOnly}
        onChange={(e) => onChange(e.target.value)}
        style={{ minHeight: `${lines[0] * 1.3}em`, maxHeight: `${lines[1] * 1.3}em` }}
      />
    )
  }
  return (
    <TextInput
      className={className}
      aria-label={named}
      type={secret ? 'password' : 'text'}
      value={value}
      placeholder={hint}
      spellCheck={false}
      autoComplete="off"
      onChange={(e) => onChange(e.target.value)}
    />
  )
}

/** A danger-colored error line in its own card. */
export function ErrorText({ text }: { text: string }) {
  const tr = useTr()
  return <Text tone="danger" className="selectable">{tr(text)}</Text>
}

/** A row that starts something: an icon, a title, an optional line under it, and what trails (a spinner, a chevron). */
export function OptionRow({ icon, title, detail, disabled = false, trailing, onClick }: {
  icon: string
  title: string
  detail?: string
  disabled?: boolean
  trailing?: ReactNode
  onClick: () => void
}) {
  return (
    <Action className="option-row tw:flex tw:items-center tw:gap-3 tw:w-full tw:disabled:opacity-50" disabled={disabled} onClick={onClick}>
      <IconSlot width={26} tone="secondary" aria-hidden>
        <Icon name={icon} size={13} />
      </IconSlot>
      <VStack as="span" gap={2} grow>
        <Text size="body" weight="medium" tone="text">{title}</Text>
        {detail ? <Text size="subheadline" tone="secondary" lines={3}>{detail}</Text> : null}
      </VStack>
      {trailing}
    </Action>
  )
}

/** Runs one change at a time: which one is running (`busy`, its key), and why the last one failed. `run` gives the change's result, or nothing when it failed. */
export function useBusyAction() {
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const run = async <T,>(key: string, change: () => Promise<T>): Promise<T | undefined> => {
    setBusy(key)
    try {
      const result = await change()
      setError(null)
      return result
    } catch (e) {
      setError(errorText(e))
      return undefined
    } finally {
      setBusy(null)
    }
  }
  return { busy, error, run }
}

/** Values with something typed in. */
export const filled = (values: Record<string, string>) => Object.fromEntries(Object.entries(values).filter(([, v]) => v !== ''))

/** The window's height, following resizes. */
export function useWindowHeight() {
  const [height, setHeight] = useState(window.innerHeight)
  useEffect(() => {
    const onResize = () => setHeight(window.innerHeight)
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [])
  return height
}

/** Agents, Connectors, Skills: a row of filled chips over the list, the chosen one in the text color. */
export function ExtensionTabs({ selection, onChange }: { selection: ExtensionSection; onChange: (id: ExtensionSection) => void }) {
  const tr = useTr()
  return (
    <TabStrip value={selection} onChange={onChange} className="market-tabs tw:flex tw:flex-wrap tw:gap-2" label={tr('Extensions sections')}>
      {EXTENSION_SECTIONS.map((section) => {
        const on = section.id === selection
        return (
          <Tab key={section.id} value={section.id} className={`market-tab tw:[height:calc(32px_*_var(--scale))] tw:[padding:0_calc(16px_*_var(--scale))] tw:rounded-full tw:[background:var(--bubble-agent)] tw:text-text tw:[font-size:var(--text-body)] tw:whitespace-nowrap tw:[transition:background-color_var(--hover),_color_var(--hover),_transform_var(--press)] tw:active:[transform:scale(0.96)] tw:[&.on]:bg-text tw:[&.on]:text-background ${on ? ' on' : ''}`}>
            {tr(section.label)}
          </Tab>
        )
      })}
    </TabStrip>
  )
}

/**
 * A Marketplace form in its own modal card (`.codyncSheet`), as tall as its content up to
 * `height`; `fixed` keeps it at `height` for content that fills the card (a terminal).
 */
export function FormSheet({ open, onClose, width = 520, height = 600, fixed = false, children }: { open: boolean; onClose: () => void; width?: number; height?: number; fixed?: boolean; children: ReactNode }) {
  const windowHeight = useWindowHeight()
  const cap = Math.min(height, windowHeight - 76)
  return (
    <Sheet open={open} onClose={onClose} width={width} height={fixed ? cap : undefined} maxHeight={cap}>
      {children}
    </Sheet>
  )
}
