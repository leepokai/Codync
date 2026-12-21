import { useRef, useState, type KeyboardEvent } from 'react'
import { addChoices, agentLogins, freeStep, restLine, restOf, runningAgent, sameLogin, sameStep, stepBannerPhrase, stepLogins, type AddChoice, type Login, type Step } from '@shared/fallbacks'
import type { Backend, Bot, BotDraft, Fallback } from '@shared/models'
import { AgentIcon } from '../../components/AgentIcon'
import { Button, DropdownMenu, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import type { MenuItem } from '../../components/Menu'
import { Dialog } from '../../components/Overlay'
import { HStack, IconSlot, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useDragOrder, type DragOrderHandlers, type ReorderVia } from '../../lib/drag-order'
import { pointerDrag } from '../../lib/pointer-drag'
import { useSlide } from '../../lib/slide'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { fill } from '@shared/fill'
import { useStore } from '../../store/context'
import { modelLabel } from '@shared/agent-models'
import { useAgentModels } from './agent-models'
import { ModelPicker } from './ModelPicker'
import { loginSeats } from './seats'
import { useLoginName } from './use-login-name'
import './bots.css'

const ABOUT =
  "When this bot's agent runs out of usage, is rate limited, signed out or won't start, the next agent here carries on in the same chat, with the same memory and workspace. The bot goes back to its own agent when it recovers. A fallback that uses an API key costs money. An agent can come again on another model, for a plan that counts each model's usage apart (Claude Code on Opus, then on Sonnet)."

const SAME_SESSION = 'Another login of the same agent picks up the same session, so nothing of the conversation is lost.'

/** The Agent card's first row while the bot runs on a fallback, with the way back to its own agent. */
export function AgentStepBanner({ bot }: { bot: Bot }) {
  const store = useStore()
  const tr = useTr()
  // "Claude Code (Work)": a login on a login profile, and the computer's own when it's asked for by name.
  const name = useLoginName()
  // The phrase is translated before its names go in, so a login profile named "Work while traveling" stays one name.
  const banner = stepBannerPhrase(bot, name, Date.now(), tr('Default'))
  return (
    <HStack gap={8} className="fade-in">
      <AgentIcon registry={store.agentRegistry(runningAgent(bot))} size={14} />
      <Text tone="text" grow>{banner === null ? null : fill(tr(banner.key), banner.values)}</Text>
      <Button kind="secondary" className="fallback-switch-back tw:flex-none tw:whitespace-nowrap" onClick={() => store.switchBack(bot.id)}>Switch back</Button>
    </HStack>
  )
}

/** The Agent card's Fallbacks: the agents that carry on in order, each picked in place like the bot's own, added with +,
 * dragged (or moved with Alt+↑/↓) into another place and removed with its trash, saved with the form. `threads`: Thread
 * settings', after the threads' own agent. */
export function FallbacksRow({ draft, bot, onChange, threads = false }: { draft: BotDraft; bot: Bot; onChange: (update: (d: BotDraft) => BotDraft) => void; threads?: boolean }) {
  const store = useStore()
  const tr = useTr()
  const [about, setAbout] = useState(false)
  const [aboutLogins, setAboutLogins] = useState(false)
  const name = useLoginName()
  const key = threads ? 'threadFallbacks' : 'fallbacks'
  const list = draft[key] ?? []
  // Each row's id, which stays with its step as it moves (a step has none of its own); a list that changed length
  // elsewhere (the form reset) starts afresh.
  const [ids, setIds] = useState<string[]>(() => list.map(() => crypto.randomUUID()))
  if (ids.length !== list.length) setIds(list.map(() => crypto.randomUUID()))
  // The step + just added: it opens on its pickers.
  const [added, setAdded] = useState<string | null>(null)
  const head: Step = (threads ? draft.threadAgent : null) ?? draft
  const backends = store.hello?.backends ?? []
  // Each step is in the chain once, its first agent's included: a login comes again on another model.
  const takenBut = (index: number): Step[] => [head, ...list.filter((_, j) => j !== index)]
  // The rows and the head's picker load their logins' lists, the only ones that tell which models are left.
  const modelsOf = (login: Login) => store.modelsFor(login.backend, login.loginProfile ?? null)
  // The head's agent on its other logins first (it picks up the same session), then on another model, then the other agents.
  const choices = addChoices(backends, (threads ? draft.threadAgent : null) ?? draft, takenBut(list.length), modelsOf)
  const update = (change: (list: Fallback[]) => Fallback[]) => onChange((d) => ({ ...d, [key]: change(d[key] ?? []) }))
  // The step the chat runs on, by its login and model, so "In use" goes with it when it moves; Thread settings' threads
  // each run their own.
  const running = threads || !bot.agentStep ? null : { backend: bot.agentStep.agent, loginProfile: bot.agentStep.loginProfile ?? null, model: bot.agentStep.model }
  // Another agent opens on its pickers, for its model; another login of the head's keeps the head's model.
  const add = ({ step, suggested }: AddChoice) => {
    const id = crypto.randomUUID()
    setAdded(suggested ? null : id)
    setIds((all) => [...all, id])
    update((l) => [...l, step])
  }
  const stepModel = (step: AddChoice['step']) => {
    const model = modelsOf(step)?.models.find((m) => m.id === step.model)
    return model ? modelLabel(model) : tr('Default')
  }
  const addItems = (): MenuItem[] => choices.map((c, i) => ({
    // Which login, only for an agent signed in more than once.
    title: name(c.step, backends.some((b) => b.id === c.step.backend && agentLogins(b).length > 1)),
    verbatim: true,
    leading: <AgentIcon registry={store.agentRegistry(c.step.backend)} size={14} />,
    // A login the chain has says the model it would add.
    ...(c.suggested ? { detail: tr('Suggested'), detailBeside: true }
      : c.unknown ? { detail: tr('Model list not loaded'), detailBeside: true, disabled: true }
        : takenBut(list.length).some((t) => sameLogin(t, c.step)) ? { detail: stepModel(c.step), detailBeside: true } : {}),
    divider: i > 0 && !c.suggested && choices[i - 1]?.suggested,
    action: () => add(c),
  }))
  const suggests = choices.some((c) => c.suggested)
  const remove = (id: string) => {
    const at = ids.indexOf(id)
    setIds((all) => all.filter((x) => x !== id))
    update((l) => l.filter((_, j) => j !== at))
  }
  // An order of the rows as they are: one taken before the list changed elsewhere (another device's save while a row
  // was held) would drop or lose steps.
  const covers = (order: string[]) => order.length === ids.length && order.every((id) => ids.includes(id))
  // Rows in their new order, the steps with them; only a drop or a key press that changed it lands here.
  const reorder = (next: string[], via: ReorderVia) => {
    if (!covers(next)) return
    const from = next.map((id) => ids.indexOf(id))
    setIds(next)
    update((l) => from.map((j) => l[j]).filter((f) => f !== undefined))
    analytics.track({ event: 'fallback_reordered', via })
  }
  const drag = useDragOrder(reorder)
  const shown = drag.order && covers(drag.order) ? drag.order : ids
  const now = Date.now()
  return (
    <VStack gap={8} className={threads ? 'fade-in' : undefined}>
      <HStack gap={2}>
        <Text tone="text">{tr(threads ? "Threads' fallbacks" : 'Fallbacks')}</Text>
        <IconButton title="About fallbacks" icon="info.circle" size={22} onClick={() => setAbout(true)} />
        <Spacer />
        {suggests ? <IconButton title="Why another login?" icon="info.circle" size={22} className="fade-in" onClick={() => setAboutLogins(true)} /> : null}
        {choices.length ? (
          <DropdownMenu items={addItems} title={tr('Add fallback')} className="icon-button tw:grid tw:[place-items:center] tw:text-secondary tw:flex-none tw:[transition:background-color_var(--hover),_color_var(--hover),_transform_var(--press)] tw:[&:hover:not(:disabled)]:text-text tw:[&:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.08)] tw:[&:active:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)] tw:[&:active:not(:disabled)]:[transform:scale(0.98)] tw:[&.selected]:bg-accent-fill tw:[&.selected]:text-on-accent tw:disabled:opacity-35 fade-in">
            <Icon name="plus" size={14} weight="medium" />
          </DropdownMenu>
        ) : null}
      </HStack>
      {list.length ? (
        // By the row's id, not its login: picking another agent keeps the row (and its open picker) where it is.
        <VStack gap={8}>
          {shown.map((id, place) => {
            const i = ids.indexOf(id)
            const f = list[i]
            return f ? (
              <FallbackRow
                key={id}
                id={id}
                fallback={f}
                number={place + 1}
                bot={bot}
                inUse={running !== null && sameStep(f, running)}
                now={now}
                backends={backends}
                taken={takenBut(i)}
                expanded={added === id}
                drag={list.length > 1 ? drag.handlers(shown, id) : null}
                held={drag.held === id}
                onChange={(next) => update((l) => l.toSpliced(i, 1, next))}
                remove={() => remove(id)}
              />
            ) : null
          })}
        </VStack>
      ) : (
        <Text tone="secondary">{tr(`No fallbacks yet.`)}</Text>
      )}
      <Text size="caption" tone="secondary">
        {tr(threads
          ? "If {agent} runs out of usage or can't answer, threads carry on with the next one."
          : 'If {agent} runs out of usage or can\'t answer, the bot carries on with the next one. Chat, memory and workspace carry over.').replace('{agent}', store.backendName(head.backend))}
        {list.length > 1 ? ` ${tr('Drag to reorder.')}` : null}
      </Text>
      <Dialog open={about} title={tr('Fallbacks')} message={tr(ABOUT)} actions={[]} cancel="OK" onClose={() => setAbout(false)} />
      <Dialog open={aboutLogins} title={tr('Why another login?')} message={tr(SAME_SESSION)} actions={[]} cancel="OK" onClose={() => setAboutLogins(false)} />
    </VStack>
  )
}

/** One fallback: its place, its agent's login and model picked in the model panel, whether it's resting or in use, and
 * its trash. The whole row is dragged to another place (`drag`, with two or more), or moved with Alt+↑/↓ while focused. */
function FallbackRow({ id, fallback, number, bot, inUse, now, backends, taken, expanded, drag, held, onChange, remove }: {
  id: string
  fallback: Fallback
  number: number
  bot: Bot
  /** The bot runs on it right now. */
  inUse: boolean
  now: number
  backends: Backend[]
  /** The rest of the chain's steps. */
  taken: Step[]
  expanded: boolean
  /** Null while it's the only one. */
  drag: DragOrderHandlers | null
  held: boolean
  onChange: (fallback: Fallback) => void
  remove: () => void
}) {
  const tr = useTr()
  const store = useStore()
  const row = useRef<HTMLDivElement>(null)
  useSlide(row)
  const models = useAgentModels(fallback.backend, fallback.loginProfile)
  // The step as it was on its own agent while another is picked: picking that agent again brings back its model and login.
  const [own, setOwn] = useState<Fallback | null>(null)
  // What picking a login makes of this step: its own model there, or one no other step runs on it.
  const landing = (b: Backend, loginProfile: string | null) =>
    freeStep({ backend: b.id, loginProfile }, taken, store.modelsFor(b.id, loginProfile), b.id === fallback.backend ? fallback : own?.backend === b.id ? own : null)
  const isOn = (b: Backend, loginProfile: string | null) => sameLogin(fallback, { backend: b.id, loginProfile })
  // Every agent's signed-in logins but those whose models all run in other steps, with its own (and the one it had on an
  // agent before).
  const seats = loginSeats({
    backends, on: fallback, tr,
    logins: (b) => (b.id === fallback.backend ? stepLogins(b, fallback) : own?.backend === b.id ? stepLogins(b, own) : agentLogins(b))
      .filter((p) => isOn(b, p) || landing(b, p) !== 'used'),
    note: (login) => {
      const b = backends.find((x) => x.id === login.backend)
      return b && !sameLogin(login, fallback) && landing(b, login.loginProfile ?? null) === 'unknown' ? tr('Model list not loaded') : null
    },
    pick: (b, loginProfile) => {
      const step = landing(b, loginProfile)
      if (typeof step === 'string') return
      if (b.id !== fallback.backend) setOwn(own?.backend === b.id ? null : own ?? fallback)
      onChange(step)
    },
  }).map((s) => ({ ...s, disabled: s.note !== undefined }))
  const rest = restOf(bot, fallback, now)
  const grip = drag && pointerDrag({
    start: drag.lift,
    over: (at, under) => {
      const target = under?.closest<HTMLElement>('[data-fallback-row]')
      const other = target?.dataset.fallbackRow
      if (target && other && other !== id) drag.over(other, at.y, target.getBoundingClientRect())
    },
    drop: drag.drop,
    cancel: drag.cancel,
  })
  // Alt+↑/↓ on the row itself (not its picker or trash), as on a computer's heading; the row keeps its focus as it moves.
  const onKeyDown = (event: KeyboardEvent) => {
    if (!drag || event.target !== event.currentTarget || !event.altKey || (event.key !== 'ArrowUp' && event.key !== 'ArrowDown')) return
    event.preventDefault()
    drag.step(event.key === 'ArrowUp' ? -1 : 1)
    requestAnimationFrame(() => row.current?.focus())
  }
  return (
    <div
      ref={row}
      data-fallback-row={id}
      className={`fallback-row tw:[border-radius:var(--radius-m)] tw:[outline-offset:2px] tw:[&.movable]:cursor-grab tw:[&.movable]:touch-none tw:[&.held]:relative tw:[&.held]:z-1 tw:[&.held]:bg-sheet tw:[&.held]:[box-shadow:var(--shadow-m)] tw:[&.held]:[scale:1.02] fade-in${drag ? ' movable' : ''}${held ? ' held' : ''}`}
      tabIndex={drag ? 0 : undefined}
      title={drag ? tr('Drag to reorder.') : undefined}
      aria-keyshortcuts={drag ? 'Alt+ArrowUp Alt+ArrowDown' : undefined}
      onKeyDown={onKeyDown}
      {...grip}
    >
      <VStack gap={2}>
        <HStack gap={8} align="flex-start">
          <IconSlot width={12} tone="secondary" className="fallback-number tw:h-8 tw:[&_>_*]:self-center">
            <Text tabular>{number}</Text>
          </IconSlot>
          <VStack grow>
            <ModelPicker
              trigger="row"
              backend={fallback.backend}
              models={models}
              model={{ id: fallback.model ?? null, options: fallback.modelOptions }}
              set={(m) => onChange({ ...fallback, model: m.id, modelOptions: m.options })}
              seats={seats}
              startOpen={expanded}
              taken={taken.filter((t) => sameLogin(t, fallback)).map((t) => (t.model === 'default' ? '' : t.model ?? ''))}
            />
          </VStack>
          {inUse ? <Text size="caption" weight="medium" tone="text" className="fallback-chip tw:flex-none tw:py-0.5 tw:px-2 tw:rounded-full tw:[background:var(--chip-on)] tw:[box-shadow:var(--chip-shadow)] tw:whitespace-nowrap tw:mt-1.5 fade-in">{tr(`In use`)}</Text> : null}
          <IconButton title="Remove" icon="trash" className="fallback-menu tw:flex-none tw:w-7 tw:h-7 tw:mt-0.5 tw:[border-radius:var(--radius-s)]" onClick={remove} />
        </HStack>
        {rest ? <Text size="caption" tone="secondary" className="fallback-rest tw:pl-5">{tr(restLine(rest, now))}</Text> : null}
      </VStack>
    </div>
  )
}
