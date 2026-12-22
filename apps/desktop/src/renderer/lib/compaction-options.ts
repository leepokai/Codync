import type { Bot, CompactionSizes, CompactionThreshold } from '@shared/models'
import { fill } from '../../shared/fill.ts'
import type { MenuItem } from '../components/Menu'
import { sizeLabel } from './compaction-sizes.ts'
import { idleRows, idleSizeText, idleTimeText, type IdleChoice, type IdleChoicePatch, type IdleValue } from './idle-compaction.ts'

const PRESETS: { id: Exclude<CompactionThreshold, number>; title: string }[] = [
  { id: 'off', title: 'Auto (default)' },
  { id: 'early', title: 'Early' },
  { id: 'nearLimit', title: 'Near the limit' },
]

/** The pill's text: a preset's English phrase (translated where it shows), or a size as it is; Auto with `own`, the
 *  size the agent compacts at by the user's settings, after Default instead (`Default · 400K`); Auto where Codync sets
 *  no threshold. */
export function compactionLabel(threshold: CompactionThreshold | null, own: number | null = null): { title: string; verbatim: boolean; own?: string } {
  if (threshold === null) return { title: 'Auto', verbatim: false }
  if (typeof threshold === 'number') return { title: sizeLabel(threshold), verbatim: true }
  if (threshold === 'off' && own) return { title: 'Default', verbatim: false, own: sizeLabel(own) }
  return { title: PRESETS.find((p) => p.id === threshold)?.title ?? PRESETS[0].title, verbatim: false }
}

/** The model panel footer's short value: a size as it is, Auto as the size the agent compacts at by the user's
 *  settings (`own`) or plain `Auto` (also where Codync sets no threshold), another preset's phrase (translated where
 *  it shows). */
export function compactionValue(threshold: CompactionThreshold | null, own: number | null = null): { title: string; verbatim: boolean } {
  if (threshold === null) return { title: 'Auto', verbatim: false }
  if (typeof threshold === 'number') return { title: sizeLabel(threshold), verbatim: true }
  if (threshold === 'off') return own ? { title: sizeLabel(own), verbatim: true } : { title: 'Auto', verbatim: false }
  return compactionLabel(threshold)
}

/** A switch below the threshold choices: on, off or unknown (`on` null), and read-only where the user's own agent
 *  config decides it (`fromAgent`). */
export interface CacheSwitch {
  on: boolean | null
  fromAgent: boolean
  set: (on: boolean) => void
  /** *Compact while idle*'s: what Codync runs. */
  via?: IdleVia
  /** *Compact while idle*'s time and size, from a host that has them. */
  choice?: IdleChoice
}

/** What *Compact while idle* runs: the agent's own compact `command` (`/compact`), named with the `agent` it belongs
 *  to, or, where the agent has none (null), a new session seeded with a summary. */
export interface IdleVia {
  agent: string
  command: string | null
}

/** The menu's switches: *Compact while idle* and *Keep the cache warm*, each null where it isn't shown. */
export interface CacheSwitches {
  idle: CacheSwitch | null
  warm: CacheSwitch | null
}

/** What flipping one, or choosing the first's time or size, sends with the bot's update: that field alone. */
export type CacheSwitchPatch = { idleCompaction: boolean } | { cacheWarming: boolean } | IdleChoicePatch

type SwitchFields = Pick<Bot, 'idleCompaction' | 'idleCompactionFrom' | 'idleCompactionVia' | 'idleCompactionAfter' | 'idleCompactionSize'
  | 'idleCompactionAdvice' | 'cacheWarming' | 'cacheWarmingFrom'>

/** The bot's switches as its fields show them: *Compact while idle* where it has a value (beside the threshold), with
 *  what it runs in `agent` (the bot's agent's name); *Keep the cache warm* where its agent sends pings (a value, or the
 *  agent's own config with the state unknown). A flip goes to `send` as its patch. */
export function cacheSwitches(bot: SwitchFields, send: (patch: CacheSwitchPatch) => void, agent: string): CacheSwitches {
  return {
    idle: bot.idleCompaction === null ? null : {
      on: bot.idleCompaction, fromAgent: bot.idleCompactionFrom === 'agent', set: (on) => send({ idleCompaction: on }),
      via: { agent, command: bot.idleCompactionVia },
      ...(bot.idleCompactionAdvice && { choice: { after: bot.idleCompactionAfter, size: bot.idleCompactionSize, advice: bot.idleCompactionAdvice, set: send } }),
    },
    warm: bot.cacheWarming === null && bot.cacheWarmingFrom === null ? null
      : { on: bot.cacheWarming, fromAgent: bot.cacheWarmingFrom === 'agent', set: (on) => send({ cacheWarming: on }) },
  }
}

const FROM_AGENT = "From your agent's settings"

const SWITCHES = [
  { key: 'idle', title: 'Compact while idle' },
  { key: 'warm', title: 'Keep the cache warm' },
] as const

/** A switch's line under its name, in the app's language: where the agent's own config decides it, says so; *Compact
 *  while idle* says what runs ("On · Codync runs Claude Code's own /compact", "On · a new session with a summary") or
 *  Off; *Keep the cache warm* what it does. */
export function switchDetail(s: CacheSwitch, tr: (text: string) => string): string {
  if (s.fromAgent) return tr(FROM_AGENT)
  if (!s.via) return tr('Recommended off. The agent sends its own requests to keep the cache from expiring, which uses your plan.')
  if (s.on !== true) return tr('Off')
  if (s.via.command === null) return tr('On · a new session with a summary')
  return fill(tr("On · Codync runs {agent}'s own {command}"), { agent: s.via.agent, command: s.via.command })
}

/** The switches' rows, checked when on; one the agent's own config decides is dimmed and says so. *Compact while
 *  idle*'s time and size follow it while it is on. */
function switchRows(switches: CacheSwitches, sizes: CompactionSizes | null, custom: (what: CustomValue) => void, tr: (text: string) => string): MenuItem[] {
  return SWITCHES.flatMap(({ key, title }) => {
    const s = switches[key]
    if (!s) return []
    const row: MenuItem = {
      title, detail: switchDetail(s, tr), selected: s.on === true, disabled: s.fromAgent,
      action: () => { if (!s.fromAgent) s.set(s.on !== true) },
    }
    return [row, ...(s.choice && s.on ? idleRows(s.choice, sizes, custom, tr) : [])]
  })
}

/** The setting's states on hover, after its name: the threshold, then each switch shown (what *Compact while idle*
 *  runs, On or Off, or the agent's; its time and size while it is on). */
export function compactionTooltip(choice: string, hasThreshold: boolean, switches: CacheSwitches, tr: (text: string) => string): string {
  const lines = [`${tr('Summarize long chats')}: ${choice}`]
  if (hasThreshold) lines.push(tr('Auto leaves it to the agent, which summarizes once the chat fills up. The others have Codync do it sooner.'))
  for (const { key, title } of SWITCHES) {
    const s = switches[key]
    if (!s) continue
    const state = s.on === null ? tr(FROM_AGENT) : s.via ? switchDetail(s, tr) : tr(s.on ? 'On' : 'Off')
    lines.push(`${tr(title)}: ${state}`)
    if (s.choice && s.on) lines.push(`${tr('Idle time')}: ${idleTimeText(s.choice, tr)}`, `${tr('Chat size')}: ${idleSizeText(s.choice, tr)}`)
  }
  return lines.join('\n')
}

/** What the menu has the user type: the size a chat is summarized at, or *Compact while idle*'s time or size. */
export type CustomValue = 'size' | IdleValue

/**
 * The presets, then "Set a size" opening the window's few listed sizes and "Custom size…" (`custom`); before the
 * window is known, a line saying when they come. Where Codync sets no threshold (`selection` null) only the switches
 * show, under the setting's name; otherwise they follow a divider. `tr` puts the switches' lines in the app's language.
 */
export function compactionMenu(selection: CompactionThreshold | null, sizes: CompactionSizes | null,
  pick: (threshold: CompactionThreshold) => void, custom: (what: CustomValue) => void,
  switches: CacheSwitches = { idle: null, warm: null }, tr: (text: string) => string = (text) => text): MenuItem[] {
  const rows = switchRows(switches, sizes, custom, tr)
  if (selection === null) return rows.map((r, i) => (i === 0 ? { ...r, heading: 'Summarize long chats' } : r))
  const after = rows.map((r, i) => (i === 0 ? { ...r, divider: true } : r))
  const presets: MenuItem[] = PRESETS.map((p) => ({ title: p.title, selected: selection === p.id, action: () => pick(p.id) }))
  if (!sizes) return [...presets, { title: "Sizes show after the bot's next reply", disabled: true, divider: true, action: () => {} }, ...after]
  const listed: MenuItem[] = sizes.presets.map((n) => ({ title: sizeLabel(n), verbatim: true, selected: selection === n, action: () => pick(n) }))
  const own = typeof selection === 'number' && !sizes.presets.includes(selection)
  return [...presets, { title: 'Set a size', divider: true, submenu: [...listed, { title: 'Custom size…', selected: own, action: () => custom('size') }] }, ...after]
}
