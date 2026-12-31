import { FilterInput, FilterList, Result, Results } from '../../components/FilterList'
import { Option, Options } from '../../components/Choices'
import { Action, ToolRow, ToggleAction } from '../../components/Primitives'
import { Fragment, useContext, useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { Button, DropdownMenu, IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { AnchoredPanel } from '../../components/Menu'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { OpenMarketplace } from '../NavRail'
import { EffortTrack } from './EffortTrack'
import { effortLevel, effortSelection, findChoices, modelChoices, type ModelOption } from '@shared/agent-models'
import type { ModelPick } from '@shared/models'
import { CompactionMenu, CustomValueDialog, compactionShown, type Compaction, type Typing } from './CompactionMenu'
import { analytics } from '../../store/analytics'
import { useAgentModels, type AgentModelsState } from './agent-models'
import type { useModeMenu } from './mode-menu'
import type { Seat } from './seats'
import './model-picker.css'

/** The model setting that is its effort (how hard it thinks), listed in the panel's own column. */
const isEffort = (o: ModelOption) => /effort|reasoning|thinking/i.test(`${o.id} ${o.name}`)
const shortcut = window.codync.platform === 'darwin' ? '⌘' : 'Ctrl+'

/** The panel's first row, on a fallback or a pick of a thread's own: one line of why it runs where it does, and the
 *  ways back (Switch back, Follow the bot). Everything in it already in the app's language. */
export interface PickerStatus {
  /** It runs on a fallback whose head is back: the next message goes back to it. */
  back: boolean
  /** On a fallback: the chip carries the ↪ mark, which says `line` on hover. */
  fallback: boolean
  /** The whole sentence, said on hover (the row's, the chip's marks'). */
  line: string
  /** The row's short text ("Usage limit"), and its quieter end ("Resets Thu 1:00 PM"), which gives way first. */
  text: string
  detail?: string | null
  /** The login it stands in for, drawn as the rail draws its seat (dimmed while it can't answer), its name on hover. */
  head?: { backend: string; badge?: string } | null
  actions: { title: string; action: () => void }[]
}

/**
 * The model chip and its panel, the one way every place picks what runs: a rail of the agents' logins (`loginSeats`);
 * the agent's models under a search field (⌘1–9 picks one), with the effort as a slider and the model's other settings
 * under them, then `children`; and a footer of speed (left), when the chat is summarized (middle) and how it is
 * approved (right). Another model starts without settings.
 * `trigger`: a quiet chip in a message box's row, or a full-width row in a settings card, which also shows `modes`'
 * current mode, as the phones' Agent row does.
 * `browses` (a conversation's): another login in the rail only shows its models, and what runs changes once one of them
 * is picked, since a change ends the agent's session (#1605); a settings form takes the login at once.
 */
export function ModelPicker({ backend, model, models, set, fast, seats, modes, readOnly = false, compaction, locked = null, status, trigger = 'chip', startOpen = false, taken = [], browses = false, children }: {
  backend: string
  model: ModelPick
  models: AgentModelsState
  set: (model: ModelPick) => void
  /** Fast mode, where the agent has it and this chip may change it. */
  fast?: { on: boolean; set: (on: boolean) => void } | null
  /** What it may run on, the rail's. */
  seats: Seat[]
  /** How it is approved, as the footer's menu. */
  modes?: ReturnType<typeof useModeMenu>
  /** Its permissions are Read only, not a choice (a plan thread): the footer says so in the place of `modes`. */
  readOnly?: boolean
  /** When the chat is summarized (the bot's `compaction`), as the footer's middle menu, where the agent has it. */
  compaction?: Compaction | null
  /** The footer shows `fast`, `compaction` and `modes` as they are, without changing them (the bot's own settings while
   *  a fallback runs): this says where they change, under them. */
  locked?: string | null
  /** Why it runs where it does, on a fallback or a thread's own pick: the panel's first row, and the chip's marks. */
  status?: PickerStatus | null
  trigger?: 'chip' | 'row'
  /** Opens on mount (a fallback just added). */
  startOpen?: boolean
  /** Models that can't be picked here ('' the agent's default): the chain's other steps run them on this login. */
  taken?: string[]
  browses?: boolean
  /** Under the model's settings: notes and fields of the place it's in (a custom command, why it rests). */
  children?: ReactNode
}) {
  const tr = useTr()
  const store = useStore()
  const openMarketplace = useContext(OpenMarketplace)
  const [open, setOpen] = useState(startOpen)
  const [query, setQuery] = useState('')
  /** A value of the footer's compaction menu, while its dialog is open. */
  const [typing, setTyping] = useState<Typing | null>(null)
  const anchor = useRef<HTMLButtonElement>(null)
  /** `picked`: one of its models was, and the seat turns on once what runs has changed. */
  const [browsing, setBrowsing] = useState<{ seat: string; picked: boolean } | null>(null)
  /** The login whose models show instead of the running one's, until one is picked or the panel closes. */
  const browsed = seats.find((s) => s.key === browsing?.seat && !s.on) ?? null
  const browsedModels = useAgentModels(browsed?.backend ?? null, browsed?.loginProfile)
  // Picked, it runs: moving off it later (Switch back) doesn't bring its models up again.
  const onSeat = seats.find((s) => s.on)
  const arrived = onSeat !== undefined && onSeat.key === browsing?.seat
  useEffect(() => { if (arrived) setBrowsing(null) }, [arrived])
  const running = modelChoices(models.catalog, model.id, tr)
  /** What the list shows: the browsed login's models, none of them in use. */
  const list = browsed
    ? { backend: browsed.backend, models: browsedModels, value: null, options: modelChoices(browsedModels.catalog, null, tr).options }
    : { backend, models, value: running.value, options: running.options }
  const { value, options } = list
  const chosen = (o: ModelOption) => model.options[o.id] ?? o.default ?? o.values[0]?.id
  const effort = running.modelOptions.find(isEffort) ?? null
  const rest = browsed ? [] : running.modelOptions.filter((o) => o !== effort)
  /** Why the model shows no settings, when the computer couldn't read them. */
  const optionsError = browsed ? undefined : running.selected?.optionsError
  const modelName = running.options.find((o) => o.id === running.value)?.label ?? running.value
  const effortShown = effort ? effort.values[effortLevel(effort, model.options[effort.id])] : undefined
  const effortName = effortShown ? tr(effortShown.name) : null
  const pick = (o: ModelOption, id: string) => set({ id: model.id, options: { ...model.options, [o.id]: id } })
  const pickEffort = (o: ModelOption, id: string) => {
    const level = effortSelection(o, id)
    // Against what is saved, not what shows: the middle level shown by default can be saved, and the agent's own
    // level clears a saved one the model no longer lists.
    if (level === model.options[o.id]) return
    const others = Object.fromEntries(Object.entries(model.options).filter(([key]) => key !== o.id))
    set({ id: model.id, options: level === undefined ? others : { ...others, [o.id]: level } })
  }
  const isTaken = (id: string) => taken.includes(id === 'default' ? '' : id)
  const choose = (id: string) => {
    if (id === value || isTaken(id)) return
    if (!browsed) return set({ id: id || null, options: {} })
    // The model it runs, on another login of its agent, keeps its settings.
    browsed.pick({ id: id || null, options: browsed.backend === backend && id === running.value ? model.options : {} })
    setBrowsing({ seat: browsed.key, picked: true })
    analytics.track({ event: 'agent_browsed', outcome: 'picked' })
  }
  const browse = (seat: Seat) => {
    setQuery('')
    setBrowsing(seat.on ? null : { seat: seat.key, picked: false })
  }
  const close = () => {
    if (browsed && !browsing?.picked) analytics.track({ event: 'agent_browsed', outcome: 'left' })
    setOpen(false)
    setQuery('')
    setBrowsing(null)
  }
  const typed = query.trim()
  const found = findChoices(options, typed)
  // An agent that lists no models of its own runs one named by its ID: what is typed is offered as one.
  const listed = (list.models.catalog?.models.length ?? 0) > 0
  const custom = typed && !isTaken(typed) && !options.some((o) => o.id === typed || o.label === typed) ? typed : null
  const jump = (e: KeyboardEvent) => {
    const at = (e.metaKey || e.ctrlKey) && /^[1-9]$/.test(e.key) ? found[Number(e.key) - 1] : undefined
    if (!at) return
    e.preventDefault()
    choose(at.id)
  }
  const check = <Icon name="checkmark" size={10} weight="semibold" color="var(--text)" />
  const seatName = onSeat?.name ?? store.backendName(backend)
  // The rail's `+` adds a login profile of an agent that has them, else another agent.
  const adds = store.hello?.backends.find((b) => b.id === list.backend)?.loginProfiles ? 'login' : 'agent'
  const runningName = [modelName, effortName].filter(Boolean).join(' · ')
  // The chip names a login beside the agent's default one too: what runs is that login's.
  const chipText = [onSeat?.login, runningName].filter(Boolean).join(' · ')
  const toggle = () => (open ? close() : setOpen(true))
  return (
    <>
      {trigger === 'chip' ? (
        <Action ref={anchor} className="thread-option" title={tr('Model')} aria-haspopup="dialog" aria-expanded={open} onClick={toggle}>
          <AgentIcon registry={store.agentRegistry(backend)} size={12} />
          {status?.fallback ? <span className="model-picker-mark fade-in"><Icon name="arrow.turn.down.right" size={9} color="var(--secondary)" title={status.line} /></span> : null}
          <Text size="caption" tone="secondary" truncate="first">{chipText}</Text>
          {modes?.waits ? <span className="model-picker-mark fade-in"><Icon name="clock" size={9} color="var(--secondary)" title={modes.waits.line} /></span> : null}
          {status?.back ? <span className="model-picker-back fade-in" role="img" aria-label={tr('Recovered')} title={status.line} /> : null}
          <Icon name="chevron.down" size={8} color="var(--tertiary)" className="thread-option-more" />
        </Action>
      ) : (
        <Action ref={anchor} className="model-picker-field" title={`${seatName} · ${runningName}${modes ? `\n${tr('Permissions')}: ${modes.label}` : ''}`} aria-label={tr('Model')} aria-haspopup="dialog" aria-expanded={open} onClick={toggle}>
          <AgentIcon registry={store.agentRegistry(backend)} size={14} />
          {/* An agent without a seat here is one word, or the app's own two (Custom agent). */}
          <Text tone="text" truncate={onSeat !== undefined}>{seatName}</Text>
          <Text tone="secondary" truncate className="model-picker-field-running">{runningName}</Text>
          {fast?.on ? <Icon name="bolt" size={11} title={tr('Fast mode')} /> : null}
          {/* The mode the panel's footer sets, kept in view however long the model's name: Settings shows where
              permissions are (#1102). */}
          {modes ? (
            <span className="model-picker-field-mode">
              <Icon name={modes.icon} size={11} />
              <Text size="caption" tone="secondary" truncate>{modes.label}</Text>
            </span>
          ) : null}
          <Icon name="chevron.down" size={10} color="var(--tertiary)" />
        </Action>
      )}
      <AnchoredPanel open={open} onClose={close} anchor={anchor} width={380} className="model-picker">
        {status ? (
          <div className="model-picker-status" title={status.line}>
            {status.head ? (
              <span className={`model-picker-status-head${status.back ? '' : ' resting'}`} role="img" aria-label={status.line}>
                <AgentIcon registry={store.agentRegistry(status.head.backend)} size={16} />
                {status.head.badge ? <span className="model-picker-badge">{status.head.badge}</span> : null}
              </span>
            ) : null}
            <Text size="caption" tone="secondary" truncate className="model-picker-status-text">
              {status.text}
              {status.detail ? <Text tone="tertiary"> · {status.detail}</Text> : null}
            </Text>
            {status.actions.map((a) => <Button key={a.title} kind="secondary" className="model-picker-status-action" onClick={() => { close(); a.action() }}>{a.title}</Button>)}
          </div>
        ) : null}
        {modes?.waits ? (
          <div className="model-picker-status model-picker-mode-waits">
            <Icon name="clock" size={12} color="var(--secondary)" />
            <Text size="caption" tone="secondary" className="model-picker-status-text">{modes.waits.line}</Text>
            <Button kind="secondary" className="model-picker-status-action" onClick={() => { close(); modes.waits?.apply() }}>{tr('Stop and apply now')}</Button>
          </div>
        ) : null}
        <div className="model-picker-columns" onKeyDown={jump}>
          <ToolRow vertical className="model-picker-rail" aria-label={tr('Agent')}>
            {seats.map((s) => (
              <ToggleAction key={s.key} className={`model-picker-agent ${s.note ? ' resting' : ''}`} title={s.note ? `${s.name} · ${s.note}` : s.name} aria-label={s.name} pressed={browsed ? s === browsed : s.on} disabled={s.disabled} onClick={() => (browses ? browse(s) : s.on ? undefined : s.pick())}>
                <AgentIcon registry={store.agentRegistry(s.backend)} size={18} />
                {s.badge ? <span className="model-picker-badge">{s.badge}</span> : null}
              </ToggleAction>
            ))}
            {/* Another agent or login is added (installed, signed in) in Marketplace, then shows here. */}
            {openMarketplace ? (
              <Action className="model-picker-agent model-picker-add" title={tr(adds === 'login' ? 'Add login profile' : 'Add agent')} aria-label={tr(adds === 'login' ? 'Add login profile' : 'Add agent')}
                onClick={() => {
                  const activeLogin = (browsed ?? onSeat)?.loginProfile ?? null
                  close()
                  openMarketplace(store.computer.id, adds === 'login' ? { section: 'logins', agent: list.backend, loginProfile: activeLogin } : { section: 'agents' })
                }}>
                <Icon name="plus" size={13} color="var(--secondary)" />
              </Action>
            ) : null}
          </ToolRow>
          <div className="model-picker-models">
            <FilterList query={query} onQuery={setQuery} selected={value} onPick={(id) => {
              choose(id)
              if (id === custom) setQuery('')
            }}>
              <label className="model-picker-search">
                <Icon name="magnifyingglass" size={12} color="var(--tertiary)" />
                <FilterInput autoFocus placeholder={tr('Search models')} aria-label={tr('Search models')} />
                {/* The agent's models are still coming from the computer; or asked for again. */}
                {list.models.loading ? <Spinner size={12} /> : <IconButton title={list.models.failure ? 'Retry model list' : 'Refresh model list'} icon="arrow.clockwise" size={20} onClick={list.models.reload} />}
              </label>
              <Results className="model-picker-list" aria-label={tr('Model')}>
                {found.map((o, i) => (
                  <Fragment key={o.id}>
                    {o.provider && o.provider !== found[i - 1]?.provider ? <Text as="div" size="caption" tone="tertiary" truncate className="model-picker-provider">{o.provider}</Text> : null}
                    <Result value={o.id} aria-label={o.provider ? `${o.name}, ${o.provider}` : undefined} className="model-picker-row" disabled={o.id !== value && isTaken(o.id)} title={o.id !== value && isTaken(o.id) ? tr('Already in this list') : undefined}>
                      <AgentIcon registry={store.agentRegistry(list.backend)} size={14} />
                      <Text size="callout" tone="text" truncate>{o.name}</Text>
                      {o.id === value ? check : null}
                      <span className="model-picker-space" />
                      {i < 9 ? <kbd className="model-picker-kbd">{shortcut}{i + 1}</kbd> : null}
                    </Result>
                  </Fragment>
                ))}
                {custom ? (
                  <Result value={custom} className="model-picker-row">
                    <Icon name="plus" size={11} color="var(--secondary)" />
                    <Text size="callout" tone="text" truncate>{custom}</Text>
                    <span className="model-picker-space" />
                    <Text size="caption" tone="tertiary">{tr('Model ID')}</Text>
                  </Result>
                ) : null}
                {list.models.loading || (found.length && listed) || custom ? null : (
                  <Text as="div" size="caption" tone="tertiary" className="model-picker-empty">
                    {tr(list.models.failure ?? (listed ? 'No results' : "This agent doesn't advertise a model list. Leave Default or enter a model ID."))}
                  </Text>
                )}
              </Results>
            </FilterList>
            {/* Under the models, the effort: its name and level over a track of steps whose knob slides, the steps up
                to it filled with a fine dot grid; then the model's other settings, each its name and a menu of values. */}
            {effort && !browsed && effort.values.length > 1 ? (
              <div className="model-picker-effort">
                <div className="model-picker-effort-head">
                  <Text size="caption" tone="secondary">{tr(effort.name)}</Text>
                  <Text size="caption" tone="text" weight="medium">{effortName}</Text>
                </div>
                <EffortTrack option={effort} chosen={effortShown?.id} onPick={(id) => pickEffort(effort, id)} />
              </div>
            ) : null}
            {rest.map((o) => (
              <DropdownMenu
                key={o.id}
                title={tr(o.name)}
                className="model-picker-setting"
                items={() => o.values.map((v) => ({ title: v.name, selected: v.id === chosen(o), action: () => pick(o, v.id) }))}
              >
                <Text size="caption" tone="secondary" grow truncate>{tr(o.name)}</Text>
                <Text size="caption" tone="text" truncate>{tr(o.values.find((v) => v.id === chosen(o))?.name ?? '')}</Text>
                <Icon name="chevron.up.chevron.down" size={9} color="var(--tertiary)" />
              </DropdownMenu>
            ))}
            {optionsError ? <div className="model-picker-extra"><Text size="caption" tone="attention">{tr(optionsError)}</Text></div> : null}
            {browsed ? <div className="model-picker-extra"><Text size="caption" tone="secondary">{tr('Pick a model to switch to {name}.').replaceAll('{name}', () => browsed.name)}</Text></div> : null}
            {children ? <div className="model-picker-extra">{children}</div> : null}
          </div>
        </div>
        {locked && (fast || modes || compaction) ? (
          <div className="model-picker-footer locked">
            <div className="model-picker-footer-row">
              {fast ? <StaticChip icon={fast.on ? 'bolt' : undefined} label={tr(fast.on ? 'Fast' : 'Standard')} title={`${tr('Fast mode')}: ${tr(fast.on ? 'Fast' : 'Standard')}\n${locked}`} /> : null}
              {compaction ? <StaticChip icon="arrow.down.right.and.arrow.up.left" label={compactionShown(compaction, tr)} title={`${tr('Summarize long chats')}: ${compactionShown(compaction, tr)}\n${locked}`} className="model-picker-compaction" /> : null}
              {modes ? <StaticChip icon={modes.icon} label={modes.label} title={`${tr('Permissions')}: ${modes.label}\n${locked}`} className="model-picker-permissions" /> : null}
            </div>
            <Text size="caption" tone="tertiary">{locked}</Text>
          </div>
        ) : fast || modes || readOnly || compaction ? (
          <div className="model-picker-footer">
            {fast ? (
              <Options className="model-picker-speed" value={fast.on ? 'fast' : 'standard'} onValueChange={(v) => fast.set(v === 'fast')} label={tr('Fast mode')}>
                <Option value="standard">{tr('Standard')}</Option>
                <Option value="fast">
                  <Icon name="bolt" size={10} />
                  {tr('Fast')}
                </Option>
              </Options>
            ) : null}
            {compaction ? (
              <CompactionMenu {...compaction} className="model-picker-footer-menu model-picker-compaction"
                onCustom={(value) => { close(); setTyping(value) }}>
                {(value) => <FooterChip icon="arrow.down.right.and.arrow.up.left" label={value} />}
              </CompactionMenu>
            ) : null}
            {/* The label alone can give way on a narrow footer: the tooltip names the whole mode. */}
            {readOnly ? (
              <StaticChip icon="lock" label={tr('Read only')} title={`${tr('Permissions')}: ${tr('Read only')}`} className="model-picker-permissions" />
            ) : modes ? (
              <DropdownMenu items={modes.items} title={`${tr('Permissions')}: ${modes.label}`} className="model-picker-footer-menu model-picker-permissions">
                <FooterChip icon={modes.icon} label={modes.label} />
              </DropdownMenu>
            ) : null}
          </div>
        ) : null}
      </AnchoredPanel>
      {/* Outside the panel, which closes first: a dialog would sit under it. */}
      {compaction ? <CustomValueDialog typing={typing} compaction={compaction} onText={setTyping} onClose={() => setTyping(null)} /> : null}
    </>
  )
}

/** A footer value shown, not chosen here: its icon and value, the whole of it on hover. */
function StaticChip({ icon, label, title, className = '' }: { icon?: string; label: string; title: string; className?: string }) {
  return (
    <span className={`model-picker-footer-menu static ${className}`} title={title}>
      {icon ? <Icon name={icon} size={11} /> : null}
      <Text size="caption" tone="secondary" truncate>{label}</Text>
    </span>
  )
}

/** A footer menu's button: its icon, its value, and a chevron for the menu opening upward. */
function FooterChip({ icon, label }: { icon: string; label: string }) {
  return (
    <>
      <Icon name={icon} size={11} />
      <Text size="caption" tone="secondary" truncate>{label}</Text>
      <Icon name="chevron.up" size={8} color="var(--tertiary)" />
    </>
  )
}
