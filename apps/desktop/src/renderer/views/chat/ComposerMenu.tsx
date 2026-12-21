import { Action } from '../../components/Primitives'
import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import type { Bot } from '@shared/models'
import { BotAvatar } from '../../components/Avatar'
import { CommandIcon } from './CommandIcon'
import { usePresence } from '../../components/Overlay'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import type { Caret } from './command-capsules'
import type { SlashCommand } from './slash-commands'

interface ComposerMenuState<T> {
  shown: T[]
  index: number
  hover: (index: number) => void
  pick: (item: T) => void
}

/**
 * The highlight and keys of a list above the box (`/` commands, `@` members): ↑/↓ move, Tab or Return picks,
 * Escape hides the list until the draft changes. `returnPicks` lets Return fall through to sending for a row.
 * A list is for the query ending at `at` in the draft, so with the caret elsewhere or text selected every key but
 * Escape edits the draft and Return sends.
 */
export function useComposerMenu<T>(draft: string, at: number, items: T[], pick: (item: T) => void, returnPicks: (item: T) => boolean = () => true) {
  const [highlight, setHighlight] = useState({ draft: '', index: 0 })
  const [dismissed, setDismissed] = useState<string | null>(null)
  if (dismissed !== null && dismissed !== draft) setDismissed(null)
  const shown = dismissed === draft ? [] : items
  const index = highlight.draft === draft ? Math.min(highlight.index, shown.length - 1) : 0

  /** Handles a key in the field while the list is up; returns whether it did. */
  const onKey = (e: KeyboardEvent<HTMLElement>, composing: boolean, caret: Caret | null): boolean => {
    const picked = shown[index]
    if (!picked || composing || e.altKey || e.metaKey || e.ctrlKey) return false
    if ((caret?.start !== at || caret.end !== at) && e.key !== 'Escape') return false
    const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0
    const picks = (e.key === 'Tab' && !e.shiftKey) || (e.key === 'Enter' && !e.shiftKey && returnPicks(picked))
    if (!step && !picks && e.key !== 'Escape') return false
    e.preventDefault()
    e.stopPropagation()
    if (step) setHighlight({ draft, index: (index + step + shown.length) % shown.length })
    else if (picks) pick(picked)
    else setDismissed(draft)
    return true
  }

  return { shown, index, hover: (i: number) => setHighlight({ draft, index: i }), pick, onKey }
}

/**
 * A list over the transcript, above the box: each row's icon, name and what it is. `section` names the group a row
 * comes from, null for the list's own (`ownSection`); while any row comes from elsewhere, a heading starts each group.
 */
function ComposerMenu<T>({ menu, label, row, section, ownSection = '' }: {
  menu: ComposerMenuState<T>
  label: string
  row: (item: T) => { key: string; icon: ReactNode; title: string; detail: string; unavailable?: boolean }
  section?: (item: T) => string | null
  ownSection?: string
}) {
  const open = menu.shown.length > 0
  const { mounted, shown } = usePresence(open)
  const last = useRef(menu.shown)
  if (open) last.current = menu.shown
  const list = open ? menu.shown : last.current
  const rows = useRef<(HTMLButtonElement | null)[]>([])
  const groupOf = (item: T) => section?.(item) ?? ownSection
  const grouped = section !== undefined && list.some((item) => section(item) !== null)
  // Braces: newer Chromium returns a promise from `scrollIntoView`, which an effect mustn't return.
  useEffect(() => {
    void rows.current[menu.index]?.scrollIntoView({ block: 'nearest' })
  }, [menu.index, list])
  if (!mounted) return null
  return (
    <div className={`composer-menu tw:absolute tw:left-0 tw:right-0 tw:[bottom:calc(100%_+_8px)] tw:z-20 tw:[background:var(--bubble-agent)] tw:[border-radius:var(--radius-l)] tw:[box-shadow:var(--shadow-m)] tw:overflow-hidden tw:opacity-0 tw:[transform:translateY(4px)] tw:[transition:opacity_var(--fade),_transform_var(--layout)] tw:[&.shown]:opacity-100 tw:[&.shown]:[transform:none] tw:[&_.menu-panel]:max-h-75 tw:[&_.menu-section]:[padding:8px_10px_2px] ${shown ? 'shown' : ''}`} inert={!open}>
      <div className="menu-panel tw:[max-height:min(420px,_var(--available-height))] tw:p-1 tw:flex tw:flex-col tw:[gap:1px] tw:overflow-y-auto" role="listbox" aria-label={label}>
        {list.map((item, i) => {
          const { key, icon, title, detail, unavailable } = row(item)
          const group = groupOf(item)
          return (
            <Fragment key={key}>
              {grouped && (i === 0 || groupOf(list[i - 1]) !== group) ? (
                <div className="menu-section" role="presentation"><Text size="footnote" tone="secondary" truncate>{group}</Text></div>
              ) : null}
              <Action
                ref={(el) => { rows.current[i] = el }}
                role="option"
                aria-selected={i === menu.index}
                className={`menu-row tw:flex-none tw:flex tw:items-center tw:gap-1.5 tw:w-full tw:[padding:5px_8px] tw:min-h-7.5 tw:[line-height:1.35] tw:[border-radius:var(--radius-l)] tw:[font-size:var(--text-callout)] tw:text-text tw:[transition:background-color_var(--hover)] tw:[&.destructive]:text-danger tw:[&[data-highlighted]]:bg-field tw:[&.highlight]:bg-field tw:[&[data-highlighted]]:outline-none tw:[&.highlight]:outline-none tw:[&.unavailable_>_*]:opacity-40 tw:[&[data-disabled]]:text-secondary tw:[&[data-disabled]]:cursor-default tw:[&[data-disabled]]:opacity-40 tw:[&[data-disabled]]:[background:none] ${i === menu.index ? 'highlight' : ''} ${unavailable ? 'unavailable' : ''}`}
                title={detail || title}
                onMouseEnter={() => menu.hover(i)}
                // Keep the caret in the field.
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => menu.pick(item)}
              >
                <span className="menu-icon tw:min-w-4.5 tw:flex tw:justify-center tw:flex-none">{icon}</span>
                <Text truncate>{title}</Text>
                <Text truncate grow tone="secondary">{detail}</Text>
              </Action>
            </Fragment>
          )
        })}
      </div>
    </div>
  )
}

/**
 * The `/` list: each command's symbol (where it comes from, as its capsule shows it), name and what it does. While any
 * of the agent's own commands is listed, headings set Codync's (its commands, skills) apart from the agent's (its name).
 */
export function CommandMenu({ menu, agentName }: { menu: ComposerMenuState<SlashCommand>; agentName: (id: string) => string }) {
  const tr = useTr()
  const section = (c: SlashCommand) => c.action.kind === 'agent' ? agentName(c.action.agent) : null
  return <ComposerMenu menu={menu} label={tr('Commands')} section={section} ownSection="Codync" row={(c) => ({
    key: `${c.action.kind}:${c.name}`,
    icon: <CommandIcon icon={c.icon} size={12} color="var(--secondary)" />,
    title: c.action.kind === 'agent' ? c.title : tr(c.title),
    detail: c.action.kind === 'agent' ? c.detail : tr(c.detail),
    unavailable: !!c.unavailable,
  })} />
}

/** The `@` list in a group: each member's face, name and description. */
export function MentionMenu({ menu }: { menu: ComposerMenuState<Bot> }) {
  const tr = useTr()
  return <ComposerMenu menu={menu} label={tr('Members')} row={(m) => ({
    key: m.id,
    icon: <BotAvatar bot={m} size={18} animated={false} />,
    title: m.name,
    detail: m.description,
  })} />
}
