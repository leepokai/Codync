import { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from 'react'
import { isGroup } from '@shared/models'
import { loginNameOf, modelPath } from '../../../shared/model-path.ts'
import { AgentIcon } from '../../components/AgentIcon'
import { AvatarWithStatus } from '../../components/Avatar'
import { Button, DropdownMenu, Switch } from '../../components/Controls'
import type { MenuItem } from '../../components/Menu'
import { Icon } from '../../components/Icon'
import { ModalHeader, Sheet } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { refKey, type RosterItem } from '../../store/app-model'
import { analytics, useScreenViewed } from '../../store/analytics'
import { StoreContext, useStore } from '../../store/context'
import { matchItems } from '../palette-items'
import { botItems } from '../search-items'
import { ModelPicker } from './ModelPicker'
import { useAgentModels } from './agent-models'
import { errorText } from './drafts'
import { loginSeats } from './seats'
import { agentNameOf, allKeys, applyTargets, clampSheetSize, computerBackends, defaultSheetSize, modelPathWords, pauseTally, providerOptions, resizeFrom, runTally, SHEET_MIN, stepSize, tallyBody, toggleKey, type ApplyPlan, type ApplyTally } from './model-manager-logic'
import { applyBatch, createBatchRuns, pauseBatch } from './model-manager-run'
import '../search-palette.css'
import './model-manager.css'

type Selection = { backend: string; model: string | null; modelOptions: Record<string, string> }
type Outcome = { ok: boolean; text: string }

/** What the bot is for, plus its computer when the roster spans more than one. */
const subtitle = ({ bot, computer }: RosterItem, oneComputer: boolean) =>
  [bot.description, oneComputer ? '' : computer.name].filter(Boolean).join(' · ')

/** Measures rendered text with the app's font, so the sheet can size itself to its content. */
const makeMeasurer = () => {
  const context = document.createElement('canvas').getContext('2d')
  if (!context) return (text: string) => text.length * 7
  return (text: string) => {
    // The rows render at the body size (13px) times the user's text scale, weight 400.
    const root = getComputedStyle(document.documentElement)
    const scale = parseFloat(root.getPropertyValue('--scale')) || 1
    context.font = `400 ${13 * scale}px ${root.getPropertyValue('--font') || 'system-ui'}`
    return context.measureText(text).width
  }
}

/** Apply one agent, model and its model options to many bots at once. */
export function ModelManagerView({ items, onClose }: { items: RosterItem[]; onClose: () => void }) {
  const tr = useTr()
  useScreenViewed('bot_manager')
  // Groups carry members, not a model of their own; the batch swap targets bots.
  const bots = items.filter((item) => !isGroup(item.bot))
  // The picker names agents and their logins from one computer's `hello`. A restart can bring the cached bots of a
  // computer that has not connected yet beside one that has: the first connected computer is the picker's source, so
  // its agent rail is not empty while a reachable bot could still be given a model. Without one, the first bot's.
  const store = (bots.find((item) => item.store.hello) ?? bots[0])?.store
  // The sheet opens big (about three quarters of the main window's height) and sized to the
  // longest bot name, and stays draggable afterwards; the main window shrinking clamps it back.
  const measure = useMemo(makeMeasurer, [])
  const [size, setSize] = useState(() =>
    defaultSheetSize(bots.map((item) => item.bot.name), measure, window.innerWidth, window.innerHeight))
  useEffect(() => {
    const onResize = () => setSize((s) => clampSheetSize(s.width, s.height, window.innerWidth, window.innerHeight))
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [])
  return (
    <Sheet open onClose={onClose} width={size.width} height={size.height}>
      <VStack gap={0} className="model-manager">
        {/* The shared title row, so the sheet's `aria-labelledby` finds its title and it sits where
            every other sheet's does (Overlay.tsx: `ModalHeader` takes the id `Sheet` sets). */}
        <ModalHeader title={tr('Bot Manager')} />
        <VStack gap={12} className="model-manager-main">
          {store ? (
            <StoreContext.Provider value={store}>
              <ManagerBody items={bots} />
            </StoreContext.Provider>
          ) : (
            <Text size="caption" tone="secondary">{tr('No bots selected')}</Text>
          )}
        </VStack>
        {/* The drag handles render last: absolute positioning frees them from DOM order, so Tab
            reaches Close and every control before any resize handle. */}
        <SheetHandle kind="left" label={tr('Resize width')} size={size} onSize={setSize} />
        <SheetHandle kind="right" label={tr('Resize width')} size={size} onSize={setSize} />
        <SheetHandle kind="bottom" label={tr('Resize height')} size={size} onSize={setSize} />
        <SheetHandle kind="corner-br" label="" size={size} onSize={setSize} />
        <SheetHandle kind="corner-bl" label="" size={size} onSize={setSize} />
      </VStack>
    </Sheet>
  )
}

/**
 * One draggable edge or corner of the sheet: a pointer drag (captured, so it keeps working over
 * the content) with the arrows stepping it like the app's panel ResizeHandle — but anchored to
 * the drag's start size, never the live one, so cumulative pointer deltas can't compound. The
 * corners are pointer-only duplicates of the edges and carry no roles.
 */
function SheetHandle({ kind, label, size, onSize }: {
  kind: 'left' | 'right' | 'bottom' | 'corner-br' | 'corner-bl'
  label: string
  size: { width: number; height: number }
  onSize: (size: { width: number; height: number }) => void
}) {
  const start = useRef<{ x: number; y: number; width: number; height: number } | null>(null)
  const resizingClass = kind === 'left' || kind === 'right' ? 'mm-resizing-ew'
    : kind === 'bottom' ? 'mm-resizing-ns'
    : kind === 'corner-br' ? 'mm-resizing-nwse' : 'mm-resizing-nesw'
  const corner = kind === 'corner-br' || kind === 'corner-bl'
  const end = () => {
    if (!start.current) return
    start.current = null
    document.documentElement.classList.remove(resizingClass)
  }
  useEffect(() => () => { document.documentElement.classList.remove(resizingClass) }, [])
  const onPointerDown = (e: ReactPointerEvent) => {
    if (e.button !== 0) return
    e.currentTarget.setPointerCapture(e.pointerId)
    start.current = { x: e.clientX, y: e.clientY, width: size.width, height: size.height }
    document.documentElement.classList.add(resizingClass)
  }
  const onPointerMove = (e: ReactPointerEvent) => {
    // The deltas are cumulative since pointerdown, so the anchor is the drag's START size — the
    // live one is already updated by earlier moves and would compound every event.
    if (!start.current) return
    onSize(resizeFrom(kind, start.current, e.clientX - start.current.x, e.clientY - start.current.y, window.innerWidth, window.innerHeight))
  }
  const onKeyDown = (e: ReactKeyboardEvent) => {
    // Tab/Shift+Tab must keep moving focus (the ResizeHandle precedent gates on arrows only);
    // swallowing them here would trap a keyboard user on a handle with Escape as the only exit.
    if (!e.key.startsWith('Arrow')) return
    e.preventDefault()
    onSize(stepSize(kind, size, e.key, window.innerWidth, window.innerHeight))
  }
  const common = {
    onPointerDown,
    onPointerMove,
    onPointerUp: end,
    onPointerCancel: end,
    onLostPointerCapture: end,
  }
  return corner ? (
    <div className={`model-manager-resize mm-${kind}`} aria-hidden="true" {...common} />
  ) : (
    <div
      className={`model-manager-resize mm-${kind}`}
      role="separator"
      aria-label={label}
      aria-orientation={kind === 'bottom' ? 'horizontal' : 'vertical'}
      aria-valuenow={kind === 'bottom' ? Math.round(size.height) : Math.round(size.width)}
      aria-valuemin={kind === 'bottom' ? SHEET_MIN.height : SHEET_MIN.width}
      tabIndex={0}
      onKeyDown={onKeyDown}
      {...common}
    />
  )
}

function ManagerBody({ items }: { items: RosterItem[] }) {
  const tr = useTr()
  const store = useStore()
  const first = items[0]
  const backends = store.hello?.backends ?? []
  const initialFromBot = typeof first?.bot.backend === 'string' && first.bot.backend !== 'custom'
  const initialBackend = initialFromBot ? first.bot.backend : (backends.find((b) => b.id !== 'custom')?.id ?? 'claude')
  const [pick, setPick] = useState<Selection>({ backend: initialBackend, model: null, modelOptions: {} })
  const [query, setQuery] = useState('')
  // Whether the search also reads each bot's model path. On by default: a search for "deepseek"
  // is looking for the bots that run it. This switch narrows a search; it does not change what
  // the app does behind the user's back.
  const [modelSearch, setModelSearch] = useState(true)
  // The agent filter, composed with the search: `''` is every provider.
  const [provider, setProvider] = useState('')
  const [checked, setChecked] = useState<Set<string>>(() => new Set())
  const [outcomes, setOutcomes] = useState<Record<string, Outcome>>({})
  const [applying, setApplying] = useState(false)
  // One batch at a time, and no write from a run a changed pick or a closed sheet has left behind.
  const [runs] = useState(createBatchRuns)
  useEffect(() => () => runs.close(), [runs])
  const models = useAgentModels(pick.backend)
  // A custom command needs the editor's command field, which a batch apply can't supply, so it is not
  // offered. The rail is the one every picker shows (loginSeats), but one seat per agent — its default
  // login — because the model shown here is the account's own choice. Each bot is then checked and
  // saved on the login it already uses, which can differ between computers.
  const seats = loginSeats({
    backends,
    on: { backend: pick.backend, loginProfile: null },
    logins: () => [null],
    tr,
    pick: (b) => {
      // The editor's own rule (@shared/fallbacks' withBackend, which shapes a whole BotDraft): a seat on
      // the same agent keeps the model, another agent starts fresh — keep the two in step.
      if (b.id === pick.backend) return
      runs.cancel()
      setOutcomes({})
      setPick({ backend: b.id, model: null, modelOptions: {} })
    },
  })
  // The agents the bots actually run — derived live from the roster, never a hardcoded list — and
  // the one the filter is narrowed to. A provider whose bots all left is forgotten, so it cannot
  // silently re-narrow the list when one of them returns; the effect keys on the joined ids so a
  // new array each render doesn't re-run it.
  const providers = providerOptions(items, backends)
  const chosenProvider = providers.find((p) => p.id === provider) ?? null
  const providerIds = providers.map((p) => p.id).join('\0')
  useEffect(() => {
    if (provider && !providerIds.split('\0').includes(provider)) setProvider('')
  }, [provider, providerIds])
  // The window search's own match — search-items builds each bot's words, palette-items matches
  // them — so the manager's filter always agrees with the search on what a query finds.
  const shown = useMemo(() => {
    const rows = botItems(items, () => {}).map((row) => {
      if (!modelSearch) return row
      const item = items.find((candidate) => refKey(candidate.ref) === row.key)
      if (!item) return row
      const backend = item.bot.backend
      const rowBackends = computerBackends(item)
      const extra = modelPathWords(item.bot, agentNameOf(rowBackends, backend), loginNameOf(rowBackends, { backend, loginProfile: item.bot.loginProfile }))
      return { ...row, words: [...row.words, ...extra] }
    })
    const matched = new Set(matchItems(rows, query).map((row) => row.key))
    return items
      .filter((item) => matched.has(refKey(item.ref)))
      .filter((item) => !chosenProvider || item.bot.backend === chosenProvider.id)
  }, [items, query, chosenProvider, modelSearch])
  const shownKeys = allKeys(shown)
  // The filter can change while a batch awaits a catalog or an earlier save. The loops read this
  // at each write, so a bot hidden since the batch started is left untouched.
  const shownNow = useRef(new Set<string>())
  shownNow.current = new Set(shownKeys)
  const everyChecked = shownKeys.length > 0 && shownKeys.every((key) => checked.has(key))
  const oneComputer = !items.some((item) => item.computer.id !== first?.computer.id)
  // Apply only ever touches what the user can see: checked bots the filter hides stay checked
  // and untouched, and the counts below say so.
  const targets = applyTargets(items, shown, checked)
  const canApply = targets.chosen.length > 0 && !applying

  const toggle = (key: string, on: boolean) => setChecked((set) => toggleKey(set, key, on))
  // "Select all" checks the filtered list; "Unselect all" clears the whole selection, hidden
  // bots included — the label promises all, and the counts below keep it honest.
  const markAll = (on: boolean) => {
    if (on) setChecked((set) => shownKeys.reduce((next, key) => toggleKey(next, key, on), set))
    else setChecked(new Set())
  }

  // Pause or resume every checked bot the filter still shows. The patch is `{ id, paused }` only.
  // Trust the echo: a host that ignores the field still returns success, and that is not Paused.
  // The batch runs through the row's own computer; `unconfirmed` and `error` tell the two
  // failures apart in the event.
  const setPausedAll = async (paused: boolean) => {
    const chosen = targets.chosen
    // Refuse before a batch is begun, not after: the buttons gate on canApply, but a stale closure
    // could still arrive with nothing chosen, and a begun batch would leave busy held forever.
    if (!chosen.length) return
    const batch = runs.begin()
    if (!batch) return
    setApplying(true)
    setOutcomes({})
    let tally = pauseTally(chosen.length)
    try {
      tally = await pauseBatch(
        chosen,
        paused,
        batch,
        () => shownNow.current,
        {
          pauseText: (on) => tr(on ? 'Paused' : 'Resumed'),
          notApplied: tr('Not applied on this computer'),
          error: errorText,
        },
        (key, outcome) => setOutcomes((o) => ({ ...o, [key]: outcome })),
      )
    } finally {
      batch.done()
      setApplying(false)
      // After the run is released, as `apply` does: even a throwing tracker cannot leave the sheet busy.
      analytics.track({ event: 'bot_manager_paused', ...tally, paused })
    }
  }

  const apply = async () => {
    // Only the checked bots the filter still shows (pinned by applyTargets' tests): hidden
    // checked bots are left exactly as they are, so nothing the user cannot see is written.
    const chosen = targets.chosen
    if (!chosen.length) return
    const batch = runs.begin()
    if (!batch) return
    const plan: ApplyPlan = { items: chosen, backend: pick.backend, model: pick.model?.trim() || null, options: { ...pick.modelOptions } }
    setApplying(true)
    setOutcomes({})
    // Counted as the run goes, so the event can say what went wrong by kind, with no text and no ids: the five
    // kinds always sum to `failed`.
    let outcome: { tally: ApplyTally; appliedKeys: string[] } = { tally: runTally(chosen.length), appliedKeys: [] }
    try {
      outcome = await applyBatch(
        plan,
        batch,
        () => shownNow.current,
        {
          applied: tr('Applied'),
          guard: (computer) => tr('Update Codync on {computer} to apply models safely').replace('{computer}', () => computer),
          error: errorText,
        },
        (key, rowOutcome) => setOutcomes((o) => ({ ...o, [key]: rowOutcome })),
      )
    } finally {
      batch.done()
      setApplying(false)
      // An applied bot leaves the selection; failed or never-reached bots stay checked, so a
      // retry keeps exactly what still needs work and nothing lands twice by accident. Before the
      // analytics event: even a throwing tracker cannot leave the old selection live.
      if (batch.open() && outcome.appliedKeys.length > 0)
        setChecked((set) => {
          const next = new Set(set)
          for (const key of outcome.appliedKeys) next.delete(key)
          return next
        })
      // One event per apply, whatever ended it: closed mid-run, pick changed mid-run, or completed.
      // Rows the run never reached are the remainder (requested - applied - failed).
      analytics.track({ event: 'model_manager_applied', ...tallyBody(outcome.tally) })
    }
  }

  return (
    <VStack gap={12} className="model-manager-body">
      <ModelPicker
        trigger="row"
        backend={pick.backend}
        models={models}
        seats={seats}
        model={{ id: pick.model, options: pick.modelOptions }}
        set={(m) => { runs.cancel(); setOutcomes({}); setPick((p) => ({ ...p, model: m.id, modelOptions: m.options })) }}
      />
      <div className="palette-field">
        <Icon name="magnifyingglass" size={15} color="var(--secondary)" />
        <input value={query} placeholder={tr(modelSearch ? 'Search bots or models' : 'Search bots')} aria-label={tr(modelSearch ? 'Search bots or models' : 'Search bots')} spellCheck={false} onChange={(e) => setQuery(e.target.value)} />
      </div>
      <HStack gap={8} className="model-manager-filters">
        <Switch on={modelSearch} onChange={setModelSearch} className="model-manager-model-search">{tr('Search models too')}</Switch>
        <Spacer />
        {providers.length > 1 ? (
          <DropdownMenu
            items={(): MenuItem[] => [
              { title: tr('All providers'), icon: 'square.grid.3x3', selected: !chosenProvider, action: () => setProvider('') },
              ...providers.map((p) => ({
                title: p.name,
                verbatim: true,
                leading: <AgentIcon registry={store.agentRegistry(p.id)} size={14} />,
                selected: p.id === chosenProvider?.id,
                action: () => setProvider(p.id),
              })),
            ]}
            title={chosenProvider?.name ?? tr('All providers')}
            className={`model-manager-provider${chosenProvider ? ' on' : ''}`}
          >
            <Icon name="line.3.horizontal.decrease" size={13} color={chosenProvider ? 'var(--accent)' : 'var(--secondary)'} />
            <Text size="caption" tone={chosenProvider ? 'text' : 'secondary'}>{chosenProvider?.name ?? tr('All providers')}</Text>
          </DropdownMenu>
        ) : null}
      </HStack>
      <HStack gap={8} className="model-manager-tools" wrap>
        <Button onClick={() => markAll(true)} disabled={applying || everyChecked || shownKeys.length === 0}>{tr('Select all')}</Button>
        <Button onClick={() => markAll(false)} disabled={applying || checked.size === 0}>{tr('Unselect all')}</Button>
        <Button onClick={() => void setPausedAll(true)} disabled={!canApply}>{tr('Pause checked')}</Button>
        <Button onClick={() => void setPausedAll(false)} disabled={!canApply}>{tr('Resume checked')}</Button>
        <HStack gap={8} className="model-manager-tools-end" justify="flex-end">
          {targets.totalChecked === 0 ? <Text size="caption" tone="secondary">{tr('No bots selected')}</Text> : <Text size="caption" tone="secondary">{tr('Selected: {n}').replace('{n}', () => String(targets.totalChecked))}</Text>}
          <Button onClick={apply} disabled={!canApply}>{tr('Apply')}</Button>
        </HStack>
      </HStack>
      {targets.hiddenCount > 0 ? (
        <Text size="caption" tone="attention">{tr('Hidden by the filter: {n} (no action touches them)').replace('{n}', () => String(targets.hiddenCount))}</Text>
      ) : null}
      <div className="palette-list model-manager-list">
        {shown.map((item) => {
          const key = refKey(item.ref)
          const on = checked.has(key)
          const outcome = outcomes[key]
          const line = subtitle(item, oneComputer)
          // The bot's current agent, login and model path, under the name in the app's muted small text.
          const rowBackends = computerBackends(item)
          const agentName = agentNameOf(rowBackends, item.bot.backend)
          const loginName = loginNameOf(rowBackends, { backend: item.bot.backend, loginProfile: item.bot.loginProfile })
          const path = modelPath(item.bot.backend, item.bot.model ?? null, agentName, loginName)
          return (
            <button key={key} type="button" role="checkbox" aria-checked={on} className="palette-row model-manager-row" disabled={applying} onClick={() => toggle(key, !on)}>
              <span className={`model-manager-check ${on ? 'on' : ''}`} aria-hidden="true">{on ? <Icon name="checkmark" size={11} /> : null}</span>
              <AvatarWithStatus bot={item.bot} members={isGroup(item.bot) ? item.store.members(item.bot) : []} size={32} />
              <VStack as="span" gap={2} grow>
                <Text size="body" tone="text" truncate>{item.bot.name}</Text>
                {item.bot.paused ? <Text size="caption" tone="attention" truncate>{tr('Paused')}</Text> : null}
                {path ? <Text size="caption" tone="secondary" truncate className="model-manager-model-path">{path}</Text> : null}
                {line ? <Text size="subheadline" tone="secondary" truncate>{line}</Text> : null}
              </VStack>
              {outcome ? (
                <span className={`model-manager-status ${outcome.ok ? '' : 'bad'}`}>
                  <Icon name={outcome.ok ? 'checkmark' : 'exclamationmark.triangle'} size={12} />
                  <Text size="caption" tone={outcome.ok ? 'secondary' : 'attention'} truncate>{outcome.text}</Text>
                </span>
              ) : null}
            </button>
          )
        })}
        {shown.length === 0 ? <div className="palette-empty">{tr('No matching bots')}</div> : null}
      </div>
    </VStack>
  )
}
