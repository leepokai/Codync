import { FilterInput, FilterList, Result, Results } from '../../components/FilterList'
import { Option, Options } from '../../components/Choices'
import { Action, ToolRow, ToggleAction } from '../../components/Primitives'
import { Fragment, useContext, useRef, useState, type KeyboardEvent, type ReactNode } from 'react'
import { AgentIcon } from '../../components/AgentIcon'
import { Button, DropdownMenu, IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { AnchoredPanel, type MenuItem } from '../../components/Menu'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { OpenExtensions } from '../NavRail'
import { EffortTrack } from './EffortTrack'
import { effortLevel, effortSelection, findChoices, modelChoices, type ModelOption } from '@shared/agent-models'
import type { ModelPick } from '@shared/models'
import { CompactionMenu, CustomSizeDialog, compactionShown, type Compaction } from './CompactionMenu'
import type { AgentModelsState } from './agent-models'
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
 */
export function ModelPicker({ backend, model, models, set, fast, seats, modes, readOnly = false, compaction, locked = null, status, trigger = 'chip', startOpen = false, taken = [], children }: {
  backend: string
  model: ModelPick
  models: AgentModelsState
  set: (model: ModelPick) => void
  /** Fast mode, where the agent has it and this chip may change it. */
  fast?: { on: boolean; set: (on: boolean) => void } | null
  /** What it may run on, the rail's. */
  seats: Seat[]
  /** How it is approved, as the footer's menu. */
  modes?: { items: () => MenuItem[]; label: string; icon: string }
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
  /** Under the model's settings: notes and fields of the place it's in (a custom command, why it rests). */
  children?: ReactNode
}) {
  const tr = useTr()
  const store = useStore()
  const openExtensions = useContext(OpenExtensions)
  const [open, setOpen] = useState(startOpen)
  const [query, setQuery] = useState('')
  /** The footer's Custom size, while its dialog is open. */
  const [typing, setTyping] = useState<string | null>(null)
  const anchor = useRef<HTMLButtonElement>(null)
  const { value, selected, options, modelOptions } = modelChoices(models.catalog, model.id, tr)
  const chosen = (o: ModelOption) => model.options[o.id] ?? o.default ?? o.values[0]?.id
  const effort = modelOptions.find(isEffort) ?? null
  const rest = modelOptions.filter((o) => o !== effort)
  /** Why the model shows no settings, when the computer couldn't read them. */
  const optionsError = selected?.optionsError
  const modelName = options.find((o) => o.id === value)?.label ?? value
  const effortShown = effort ? effort.values[effortLevel(effort, model.options[effort.id])] : undefined
  const effortName = effortShown?.name ?? null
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
  const choose = (id: string) => (id === value || isTaken(id) ? undefined : set({ id: id || null, options: {} }))
  const close = () => {
    setOpen(false)
    setQuery('')
  }
  const typed = query.trim()
  const found = findChoices(options, typed)
  // An agent that lists no models of its own runs one named by its ID: what is typed is offered as one.
  const listed = (models.catalog?.models.length ?? 0) > 0
  const custom = typed && !isTaken(typed) && !options.some((o) => o.id === typed || o.label === typed) ? typed : null
  const jump = (e: KeyboardEvent) => {
    const at = (e.metaKey || e.ctrlKey) && /^[1-9]$/.test(e.key) ? found[Number(e.key) - 1] : undefined
    if (!at) return
    e.preventDefault()
    choose(at.id)
  }
  const check = <Icon name="checkmark" size={10} weight="semibold" color="var(--text)" />
  const onSeat = seats.find((s) => s.on)
  const seatName = onSeat?.name ?? store.backendName(backend)
  // The rail's `+` adds a login profile of an agent that has them, else another agent.
  const adds = store.hello?.backends.find((b) => b.id === backend)?.loginProfiles ? 'login' : 'agent'
  const running = [modelName, effortName].filter(Boolean).join(' · ')
  // The chip names a login beside the agent's default one too: what runs is that login's.
  const chipText = [onSeat?.login, running].filter(Boolean).join(' · ')
  const toggle = () => (open ? close() : setOpen(true))
  return (
    <>
      {trigger === 'chip' ? (
        <Action ref={anchor} className="thread-option tw:[flex:0_1_auto] tw:min-w-0 tw:flex tw:items-center tw:gap-1.5 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] tw:[&_>_:not(.truncate)]:flex-none" title={tr('Model')} aria-haspopup="dialog" aria-expanded={open} onClick={toggle}>
          <AgentIcon registry={store.agentRegistry(backend)} size={12} />
          {status?.fallback ? <span className="model-picker-mark tw:inline-flex tw:flex-none fade-in"><Icon name="arrow.turn.down.right" size={9} color="var(--secondary)" title={status.line} /></span> : null}
          <Text size="caption" tone="secondary" truncate>{chipText}</Text>
          {status?.back ? <span className="model-picker-back tw:flex-none tw:w-1.5 tw:h-1.5 tw:rounded-full tw:bg-accent-fill fade-in" role="img" aria-label={tr('Recovered')} title={status.line} /> : null}
          <Icon name="chevron.down" size={8} color="var(--tertiary)" />
        </Action>
      ) : (
        <Action ref={anchor} className="model-picker-field tw:flex tw:items-center tw:gap-2 tw:w-full tw:min-w-0 tw:min-h-8 tw:text-text tw:text-left tw:[font-size:var(--text-callout)] tw:[border-radius:var(--radius-xs)]" title={`${seatName} · ${running}${modes ? `\n${tr('Permissions')}: ${modes.label}` : ''}`} aria-label={tr('Model')} aria-haspopup="dialog" aria-expanded={open} onClick={toggle}>
          <AgentIcon registry={store.agentRegistry(backend)} size={14} />
          <Text tone="text" truncate>{seatName}</Text>
          <Text tone="secondary" truncate className="model-picker-field-running tw:[flex:1_1_auto] tw:min-w-9">{running}</Text>
          {fast?.on ? <Icon name="bolt" size={11} title={tr('Fast mode')} /> : null}
          {/* The mode the panel's footer sets, kept in view however long the model's name: Settings shows where
              permissions are (#1102). */}
          {modes ? (
            <span className="model-picker-field-mode tw:flex-none tw:flex tw:items-center tw:gap-1 tw:[max-width:45%] tw:min-w-0 tw:text-secondary">
              <Icon name={modes.icon} size={11} />
              <Text size="caption" tone="secondary" truncate>{modes.label}</Text>
            </span>
          ) : null}
          <Icon name="chevron.down" size={10} color="var(--tertiary)" />
        </Action>
      )}
      <AnchoredPanel open={open} onClose={close} anchor={anchor} width={380} className="model-picker tw:w-95 tw:[max-height:var(--available-height)] tw:flex tw:flex-col tw:overflow-hidden">
        {status ? (
          <div className="model-picker-status tw:flex-none tw:flex tw:flex-wrap tw:items-center tw:[gap:4px_8px] tw:[min-height:calc(36px_*_var(--scale))] tw:[padding:4px_6px_4px_12px] tw:bg-group" title={status.line}>
            {status.head ? (
              <span className={`model-picker-status-head tw:relative tw:flex-none tw:grid tw:[place-items:center_start] tw:w-6.5 tw:h-5.5 tw:[&_.model-picker-badge]:right-0 tw:[&_.model-picker-badge]:[bottom:-1px] tw:[&.resting_>_:first-child]:opacity-45 ${status.back ? '' : ' resting'}`} role="img" aria-label={status.line}>
                <AgentIcon registry={store.agentRegistry(status.head.backend)} size={16} />
                {status.head.badge ? <span className="model-picker-badge tw:absolute tw:right-0.5 tw:bottom-0.5 tw:min-w-3.5 tw:py-0 tw:px-0.5 tw:[border-radius:4px] tw:bg-text tw:text-background tw:[font-size:8px] tw:font-bold tw:[line-height:12px] tw:text-center">{status.head.badge}</span> : null}
              </span>
            ) : null}
            <Text size="caption" tone="secondary" truncate className="model-picker-status-text tw:[flex:1_1_96px] tw:min-w-0">
              {status.text}
              {status.detail ? <Text tone="tertiary"> · {status.detail}</Text> : null}
            </Text>
            {status.actions.map((a) => <Button key={a.title} kind="secondary" className="model-picker-status-action tw:flex-none tw:[min-height:calc(24px_*_var(--scale))] tw:py-0 tw:px-2.5 tw:[font-size:var(--text-caption)] tw:whitespace-nowrap" onClick={() => { close(); a.action() }}>{a.title}</Button>)}
          </div>
        ) : null}
        <div className="model-picker-columns tw:flex tw:min-h-0 tw:max-h-100" onKeyDown={jump}>
          <ToolRow vertical className="model-picker-rail tw:flex-none tw:w-11 tw:flex tw:flex-col tw:gap-1 tw:p-1 tw:overflow-y-auto tw:bg-group" aria-label={tr('Agent')}>
            {seats.map((s) => (
              <ToggleAction key={s.key} className={`model-picker-agent tw:relative tw:[aspect-ratio:1] tw:grid tw:[place-items:center] tw:[border-radius:var(--radius-s)] tw:[transition:background-color_var(--hover)] tw:[&:not(:disabled):hover]:bg-field tw:[&.resting_>_:first-child]:opacity-45 ${s.note ? ' resting' : ''}`} title={s.note ? `${s.name} · ${s.note}` : s.name} aria-label={s.name} pressed={s.on} disabled={s.disabled} onClick={() => (s.on ? undefined : s.pick())}>
                <AgentIcon registry={store.agentRegistry(s.backend)} size={18} />
                {s.badge ? <span className="model-picker-badge tw:absolute tw:right-0.5 tw:bottom-0.5 tw:min-w-3.5 tw:py-0 tw:px-0.5 tw:[border-radius:4px] tw:bg-text tw:text-background tw:[font-size:8px] tw:font-bold tw:[line-height:12px] tw:text-center">{s.badge}</span> : null}
              </ToggleAction>
            ))}
            {/* Another agent or login is added (installed, signed in) in Extensions, then shows here. */}
            {openExtensions ? (
              <Action className="model-picker-agent tw:relative tw:[aspect-ratio:1] tw:grid tw:[place-items:center] tw:[border-radius:var(--radius-s)] tw:[transition:background-color_var(--hover)] tw:[&:not(:disabled):hover]:bg-field tw:[&.resting_>_:first-child]:opacity-45 model-picker-add tw:[border:1px_dashed_var(--outline)] tw:hover:[border-color:var(--secondary)]" title={tr(adds === 'login' ? 'Add login profile' : 'Add agent')} aria-label={tr(adds === 'login' ? 'Add login profile' : 'Add agent')}
                onClick={() => {
                  const activeLogin = seats.find((s) => s.on)?.loginProfile ?? null
                  close()
                  openExtensions(store.computer.id, adds === 'login' ? { section: 'logins', agent: backend, loginProfile: activeLogin } : { section: 'agents' })
                }}>
                <Icon name="plus" size={13} color="var(--secondary)" />
              </Action>
            ) : null}
          </ToolRow>
          <div className="model-picker-models tw:flex-1 tw:min-w-0 tw:min-h-0 tw:overflow-y-auto tw:flex tw:flex-col">
            <FilterList query={query} onQuery={setQuery} selected={value} onPick={(id) => {
              choose(id)
              if (id === custom) setQuery('')
            }}>
              <label className="model-picker-search tw:flex-none tw:flex tw:items-center tw:gap-2 tw:[height:33px] tw:[margin:10px_12px_0] tw:pb-1.5 tw:[box-shadow:inset_0_-1px_var(--chrome-stroke)] tw:[&_input]:flex-1 tw:[&_input]:min-w-0 tw:[&_input]:[font-size:var(--text-callout)] tw:[&_input]:text-text">
                <Icon name="magnifyingglass" size={12} color="var(--tertiary)" />
                <FilterInput autoFocus placeholder={tr('Search models')} aria-label={tr('Search models')} />
                {/* The agent's models are still coming from the computer; or asked for again. */}
                {models.loading ? <Spinner size={12} /> : <IconButton title={models.failure ? 'Retry model list' : 'Refresh model list'} icon="arrow.clockwise" size={20} onClick={models.reload} />}
              </label>
              <Results className="model-picker-list tw:[flex:0_1_auto] tw:min-h-24 tw:flex tw:flex-col tw:gap-0.5 tw:[padding:10px_8px_6px] tw:overflow-y-auto" aria-label={tr('Model')}>
                {found.map((o, i) => (
                  <Fragment key={o.id}>
                    {o.provider && o.provider !== found[i - 1]?.provider ? <Text as="div" size="caption" tone="tertiary" truncate className="model-picker-provider tw:flex-none tw:[padding:8px_8px_2px]">{o.provider}</Text> : null}
                    <Result value={o.id} aria-label={o.provider ? `${o.name}, ${o.provider}` : undefined} className="model-picker-row tw:data-highlighted:bg-field tw:flex tw:items-center tw:gap-2 tw:min-w-0 tw:min-h-8 tw:py-0 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-left tw:[transition:background-color_var(--hover)] tw:[&_>_*]:flex-none tw:[&_>_.truncate]:[flex:0_1_auto] tw:disabled:opacity-45" disabled={o.id !== value && isTaken(o.id)} title={o.id !== value && isTaken(o.id) ? tr('Already in this list') : undefined}>
                      <AgentIcon registry={store.agentRegistry(backend)} size={14} />
                      <Text size="callout" tone="text" truncate>{o.name}</Text>
                      {o.id === value ? check : null}
                      <span className="model-picker-space" />
                      {i < 9 ? <kbd className="model-picker-kbd tw:[padding:1px_5px] tw:[border-radius:4px] tw:bg-field tw:[font:inherit] tw:[font-size:var(--text-caption)] tw:text-tertiary">{shortcut}{i + 1}</kbd> : null}
                    </Result>
                  </Fragment>
                ))}
                {custom ? (
                  <Result value={custom} className="model-picker-row tw:data-highlighted:bg-field tw:flex tw:items-center tw:gap-2 tw:min-w-0 tw:min-h-8 tw:py-0 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-left tw:[transition:background-color_var(--hover)] tw:[&_>_*]:flex-none tw:[&_>_.truncate]:[flex:0_1_auto] tw:disabled:opacity-45">
                    <Icon name="plus" size={11} color="var(--secondary)" />
                    <Text size="callout" tone="text" truncate>{custom}</Text>
                    <span className="model-picker-space" />
                    <Text size="caption" tone="tertiary">{tr('Model ID')}</Text>
                  </Result>
                ) : null}
                {models.loading || (found.length && listed) || custom ? null : (
                  <Text as="div" size="caption" tone="tertiary" className="model-picker-empty tw:p-2">
                    {models.failure ?? (listed ? tr('No results') : tr("This agent doesn't advertise a model list. Leave Default or enter a model ID."))}
                  </Text>
                )}
              </Results>
            </FilterList>
            {/* Under the models, the effort: its name and level over a track of steps whose knob slides, the steps up
                to it filled with a fine dot grid; then the model's other settings, each its name and a menu of values. */}
            {effort && effort.values.length > 1 ? (
              <div className="model-picker-effort tw:flex-none tw:flex tw:flex-col tw:gap-2 tw:my-0 tw:mx-3 tw:[padding:10px_0_12px] tw:[box-shadow:inset_0_1px_var(--chrome-stroke)]">
                <div className="model-picker-effort-head tw:flex tw:justify-between tw:py-0 tw:px-1">
                  <Text size="caption" tone="secondary">{effort.name}</Text>
                  <Text size="caption" tone="text" weight="medium">{effortName}</Text>
                </div>
                <EffortTrack option={effort} chosen={effortShown?.id} onPick={(id) => pickEffort(effort, id)} />
              </div>
            ) : null}
            {rest.map((o) => (
              <DropdownMenu
                key={o.id}
                title={o.name}
                className="model-picker-setting tw:flex-none tw:flex tw:items-center tw:gap-2 tw:[margin:0_8px_6px] tw:min-h-7.5 tw:py-0 tw:px-2 tw:[border-radius:var(--radius-s)] tw:[transition:background-color_var(--hover)]"
                items={() => o.values.map((v) => ({ title: v.name, verbatim: true, selected: v.id === chosen(o), action: () => pick(o, v.id) }))}
              >
                <Text size="caption" tone="secondary" grow truncate>{o.name}</Text>
                <Text size="caption" tone="text" truncate>{o.values.find((v) => v.id === chosen(o))?.name ?? ''}</Text>
                <Icon name="chevron.up.chevron.down" size={9} color="var(--tertiary)" />
              </DropdownMenu>
            ))}
            {optionsError ? <div className="model-picker-extra tw:flex-none tw:flex tw:flex-col tw:gap-2 tw:[padding:4px_12px_12px]"><Text size="caption" tone="attention">{optionsError}</Text></div> : null}
            {children ? <div className="model-picker-extra tw:flex-none tw:flex tw:flex-col tw:gap-2 tw:[padding:4px_12px_12px]">{children}</div> : null}
          </div>
        </div>
        {locked && (fast || modes || compaction) ? (
          <div className="model-picker-footer tw:flex-none tw:flex tw:items-center tw:gap-1 tw:py-2 tw:px-2.5 tw:bg-group tw:[&.locked]:flex-col tw:[&.locked]:items-stretch tw:[&.locked]:gap-0.5 locked">
            <div className="model-picker-footer-row tw:flex tw:items-center tw:gap-1">
              {fast ? <StaticChip icon={fast.on ? 'bolt' : undefined} label={tr(fast.on ? 'Fast' : 'Standard')} title={`${tr('Fast mode')}: ${tr(fast.on ? 'Fast' : 'Standard')}\n${locked}`} /> : null}
              {compaction ? <StaticChip icon="arrow.down.right.and.arrow.up.left" label={compactionShown(compaction, tr)} title={`${tr('Summarize long chats')}: ${compactionShown(compaction, tr)}\n${locked}`} className="model-picker-compaction tw:flex-none tw:my-0 tw:mx-auto" /> : null}
              {modes ? <StaticChip icon={modes.icon} label={modes.label} title={`${tr('Permissions')}: ${modes.label}\n${locked}`} className="model-picker-permissions tw:ml-auto" /> : null}
            </div>
            <Text size="caption" tone="tertiary">{locked}</Text>
          </div>
        ) : fast || modes || readOnly || compaction ? (
          <div className="model-picker-footer tw:flex-none tw:flex tw:items-center tw:gap-1 tw:py-2 tw:px-2.5 tw:bg-group tw:[&.locked]:flex-col tw:[&.locked]:items-stretch tw:[&.locked]:gap-0.5">
            {fast ? (
              <Options className="model-picker-speed tw:flex-none tw:flex tw:p-0.5 tw:[border-radius:var(--radius-s)] tw:bg-field tw:[&_button]:flex tw:[&_button]:items-center tw:[&_button]:gap-1 tw:[&_button]:h-6 tw:[&_button]:[padding:0_7px] tw:[&_button]:[border-radius:6px] tw:[&_button]:[font-size:var(--text-caption)] tw:[&_button]:text-secondary" value={fast.on ? 'fast' : 'standard'} onValueChange={(v) => fast.set(v === 'fast')} label={tr('Fast mode')}>
                <Option value="standard">{tr('Standard')}</Option>
                <Option value="fast">
                  <Icon name="bolt" size={10} />
                  {tr('Fast')}
                </Option>
              </Options>
            ) : null}
            {compaction ? (
              <CompactionMenu {...compaction} className="model-picker-footer-menu tw:flex tw:items-center tw:gap-1 tw:h-7 tw:min-w-0 tw:py-0 tw:px-1.5 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] model-picker-compaction tw:flex-none tw:my-0 tw:mx-auto"
                onCustom={(text) => { close(); setTyping(text) }}>
                {(value) => <FooterChip icon="arrow.down.right.and.arrow.up.left" label={value} />}
              </CompactionMenu>
            ) : null}
            {/* The label alone can give way on a narrow footer: the tooltip names the whole mode. */}
            {readOnly ? (
              <StaticChip icon="lock" label={tr('Read only')} title={`${tr('Permissions')}: ${tr('Read only')}`} className="model-picker-permissions tw:ml-auto" />
            ) : modes ? (
              <DropdownMenu items={modes.items} title={`${tr('Permissions')}: ${modes.label}`} className="model-picker-footer-menu tw:flex tw:items-center tw:gap-1 tw:h-7 tw:min-w-0 tw:py-0 tw:px-1.5 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] model-picker-permissions tw:ml-auto">
                <FooterChip icon={modes.icon} label={modes.label} />
              </DropdownMenu>
            ) : null}
          </div>
        ) : null}
      </AnchoredPanel>
      {/* Outside the panel, which closes first: a dialog would sit under it. */}
      {compaction?.sizes ? (
        <CustomSizeDialog text={typing} sizes={compaction.sizes} onText={setTyping} onClose={() => setTyping(null)} onSave={compaction.pick} />
      ) : null}
    </>
  )
}

/** A footer value shown, not chosen here: its icon and value, the whole of it on hover. */
function StaticChip({ icon, label, title, className = '' }: { icon?: string; label: string; title: string; className?: string }) {
  return (
    <span className={`model-picker-footer-menu tw:flex tw:items-center tw:gap-1 tw:h-7 tw:min-w-0 tw:py-0 tw:px-1.5 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] static ${className}`} title={title}>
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
