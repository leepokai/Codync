import { useEffect, useState, type ReactNode } from 'react'
import { chatFallback, chatRun, fallbackPhrase, fallbackShort, sameLogin, seatRest, withBackend, type FallbackState, type Login } from '@shared/fallbacks'
import { fill } from '@shared/fill'
import { draftOf, type Backend, type Bot, type CompactionThreshold, type ModelPick, type Resting } from '@shared/models'
import { threadFallback, type ThreadOptions, type WorkTask } from '@shared/work'
import { isPlan } from '@shared/plans'
import { AgentIcon } from '../../components/AgentIcon'
import { DropdownMenu } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import type { MenuItem } from '../../components/Menu'
import { Text } from '../../components/Text'
import { cacheSwitches } from '../../lib/compaction-options'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { useAgentModels, type AgentModelsState } from '../bots/agent-models'
import { useModeMenu } from '../bots/mode-menu'
import { normalized } from '../bots/drafts'
import { ModelPicker, type PickerStatus } from '../bots/ModelPicker'
import { initials, readySeats } from '../bots/seats'
import { useLoginName } from '../bots/use-login-name'

/** One thing a conversation runs on, as a quiet chip that opens its choices. */
export function Option({ title, items, leading, label, disabled = false, strong = false, search }: { title: string; items: () => MenuItem[]; leading: ReactNode; label: string; disabled?: boolean; strong?: boolean; search?: string }) {
  const tr = useTr()
  return (
    <DropdownMenu items={items} title={tr(title)} className="thread-option tw:[flex:0_1_auto] tw:min-w-0 tw:flex tw:items-center tw:gap-1.5 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] tw:[&_>_:not(.truncate)]:flex-none" disabled={disabled} search={search}>
      {leading}
      <Text size="caption" tone={strong ? 'text' : 'secondary'} truncate>{label}</Text>
      {disabled ? null : <Icon name="chevron.down" size={8} color="var(--tertiary)" />}
    </DropdownMenu>
  )
}

/** What a bot's chat runs on, in its message box: what it runs on now (`chatRun`: on a fallback, that step, with the ↪
 * mark and the panel's status row and Switch back), with the installed agents' signed-in logins in the panel's rail
 * (`readySeats`; adding one stays in Settings, a resting one says when it resets), Fast mode where the agent has it,
 * and how it is approved (all the bot's own: on a fallback they show as they are, left to Settings). A pick becomes the bot's own
 * (`setChatModel`: the host moves the agent it ran on to the front of its fallbacks); a host before it saves the bot's
 * own setup as its settings would, and its message box shows only that. */
export function BotRunOptions({ bot }: { bot: Bot }) {
  const tr = useTr()
  const store = useStore()
  const name = useLoginName()
  const picks = store.picksChatModels
  const run = chatRun(picks ? bot : { ...bot, agentStep: null })
  const own = useAgentModels(bot.backend, bot.loginProfile, bot.id)
  const running = useAgentModels(run.login.backend, run.login.loginProfile ?? null)
  const save = (change: Partial<ReturnType<typeof draftOf>>) => void store.save(normalized({ ...draftOf(bot), ...change }, bot)).catch((e: unknown) => store.setError(String(e)))
  const ways = useModeMenu(bot.mode, own, (mode) => save({ mode }))
  const choose = (login: Login, model: ModelPick) => {
    if (picks) void store.setChatModel(bot.id, login, model)
    else if (sameLogin(login, bot)) save({ model: model.id, modelOptions: model.options })
    else save(withBackend(draftOf(bot), login))
  }
  const now = Date.now()
  const seats = readySeats({
    backends: store.hello?.backends ?? [], on: run.login, tr, note: (login) => restNote(bot.resting, login, now, tr),
    // Another login of the agent keeps the model; another agent starts on its default one.
    pick: (b, loginProfile) => choose({ backend: b.id, loginProfile }, b.id === run.login.backend ? run.model : DEFAULT_MODEL),
  })
  const state = picks ? chatFallback(bot, now) : null
  const switches = cacheSwitches(bot, save, store.backendName(bot.backend))
  return (
    <ModelPicker
      backend={run.login.backend}
      model={run.model}
      models={running}
      set={(m) => choose(run.login, m)}
      fast={(own.catalog?.fastMode || bot.fastMode) ? { on: bot.fastMode, set: (on) => save({ fastMode: on }) } : null}
      modes={ways}
      compaction={bot.compaction !== null || switches.warm ? {
        selection: bot.compaction, sizes: bot.compactionTokens, own: bot.agentCompactSize,
        pick: (compaction) => save({ compaction }), ...switches,
      } : null}
      locked={run.fallback ? tr("The bot's own settings, which its fallbacks follow. Change them in Settings.") : null}
      status={state && fallbackStatus(state, store.hello?.backends ?? [], name, now, tr, () => store.switchBack(bot.id))}
      seats={seats}
    />
  )
}

/** What a thread runs on, in its message box: its model and that model's settings, switched for this thread only
 * (`setThreadModel`; the bot's setup stays). A host before `threadModel` shows only the agent. */
export function ThreadRunOptions({ botId, task, agent }: { botId: string; task: WorkTask; agent: string }) {
  const tr = useTr()
  const store = useStore()
  if (store.switchesThreadModels && task.model) return <ThreadModelPicker key={task.id} botId={botId} task={task} model={task.model} agent={agent} />
  return (
    <span className="thread-option tw:[flex:0_1_auto] tw:min-w-0 tw:flex tw:items-center tw:gap-1.5 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] tw:[&_>_:not(.truncate)]:flex-none static" title={tr('Agent')}>
      <AgentIcon registry={store.agentRegistry(agent)} size={14} />
      <Text size="caption" truncate>{store.backendName(agent)}</Text>
    </span>
  )
}

/** The model panel for one thread: the rail's seats are the installed agents' signed-in logins, as in a bot's chat
 *  (a host before `threadAgent` keeps the one it runs on). Another login of its agent keeps the model; another agent
 *  starts on its default one. A pick heads the thread's chain, on a fallback too; on a fallback the status row offers
 *  Switch back, on a pick of its own Follow the bot, and on settings of its own Use the bot's settings. Its footer
 *  (`ThreadFooter`) changes its permissions, Fast mode and compaction. */
function ThreadModelPicker({ botId, task, model, agent }: { botId: string; task: WorkTask; model: ModelPick; agent: string }) {
  const tr = useTr()
  const store = useStore()
  const name = useLoginName()
  const saved: ThreadPick = { login: { backend: agent, loginProfile: task.loginProfile ?? null }, model }
  // The pick sent last, until the thread's row shows it: the panel stays on it, so a model picked meanwhile goes with
  // the agent and login just picked, not the row's.
  const [sent, setSent] = useState<ThreadPick | null>(null)
  useEffect(() => { if (sent && samePick(sent, saved)) setSent(null) })
  const pick = sent ?? saved
  const save = (next: ThreadPick) => {
    setSent(next)
    // Every save names the agent and login it is for (a host before `threadAgent` takes none), so a later save never
    // leaves the thread on an earlier pick's agent.
    void store.setThreadModel(botId, task.id, next.model, store.switchesThreadAgents ? next.login : undefined).then((ok) => { if (!ok) setSent(null) })
  }
  const scopedBotId = store.changesThreadOptions && !isPlan(task) && task.permissions ? (task.thread ?? botId) : null
  const models = useAgentModels(pick.login.backend, pick.login.loginProfile ?? null, scopedBotId)
  // Another login of its agent keeps the model; another agent starts on its default one.
  const choose = (backend: string, loginProfile: string | null) =>
    save({ login: { backend, loginProfile }, model: backend === pick.login.backend ? pick.model : DEFAULT_MODEL })
  const now = Date.now()
  const bot = store.bots.get(botId)
  const ready = readySeats({ backends: store.hello?.backends ?? [], on: pick.login, tr, note: (login) => restNote(bot?.resting ?? [], login, now, tr), pick: (b, profile) => choose(b.id, profile) })
  // A custom command isn't one of the host's agents: its seat is named as in the bot's settings.
  const own = pick.login.backend === 'custom' ? [{ key: 'custom', backend: 'custom', name: tr('Custom command'), on: true, pick: () => {} }] : []
  const seats = store.switchesThreadAgents ? [...own, ...ready] : own.length ? own : ready.filter((s) => s.on)
  const footer = useThreadFooter(botId, task, models, bot)
  const follow = task.pinned && store.threadsFollowBots ? [{ title: tr('Follow the bot'), action: () => void store.followBot(botId, task.id) }] : []
  const ownOptions = footer && task.permissions?.own ? [{ title: tr("Use the bot's settings"), action: () => void store.setThreadOptions(botId, task.id, { follow: true }) }] : []
  const actions = [...follow, ...ownOptions]
  const state = threadFallback(task)
  const status: PickerStatus | null = state
    ? fallbackStatus(state, store.hello?.backends ?? [], name, now, tr, () => store.switchBack(botId, task.id), actions)
    : actions.length ? ownStatus(tr(follow.length ? 'Picked for this thread' : 'Settings picked for this thread'), actions) : null
  return (
    <ModelPicker backend={pick.login.backend} model={pick.model} models={models} set={(m) => save({ ...pick, model: m })} seats={seats} status={status}
      readOnly={isPlan(task)} {...(footer ?? {})} />
  )
}

/** A thread's footer as a bot chat's: its permissions, Fast mode (where its agent has it, or it is on) and compaction
 *  (where its bot's chat is summarized by Codync), as it works in them now, each change sent alone
 *  (`setThreadOptions`). None for a plan thread (Read only) or from a host before `threadOptions`. */
function useThreadFooter(botId: string, task: WorkTask, models: AgentModelsState, bot: Bot | undefined) {
  const store = useStore()
  const change = (options: ThreadOptions) => void store.setThreadOptions(botId, task.id, options)
  const modes = useModeMenu(task.permissions?.mode ?? null, models, (mode) => change({ mode }))
  if (!store.changesThreadOptions || isPlan(task) || !task.permissions) return null
  const fastOn = task.fastMode ?? false
  return {
    modes,
    fast: models.catalog?.fastMode || fastOn ? { on: fastOn, set: (on: boolean) => change({ fastMode: on }) } : null,
    compaction: bot && bot.compaction !== null && task.compaction !== undefined ? {
      selection: task.compaction, sizes: bot.compactionTokens, own: bot.agentCompactSize,
      pick: (compaction: CompactionThreshold) => change({ compaction }),
    } : null,
  }
}

/** An agent's default model, with no settings: where another agent starts. */
const DEFAULT_MODEL: ModelPick = { id: null, options: {} }

/** What a resting seat says on hover, in the app's language: "Resets 3:00 PM", with a model's name when only it rests. */
function restNote(resting: Resting[], login: Login, now: number, tr: (text: string) => string): string | null {
  const rest = seatRest(resting, login, now)
  if (!rest) return null
  const text = fill(tr(rest.key), rest.values)
  return rest.model ? `${rest.model} · ${text}` : text
}

/** The panel's status row on a fallback: the head as the rail draws a seat (its agent's icon, its login profile's
 *  initials from `backends`, signed out too), why it can't answer in short (`fallbackShort`), the whole sentence
 *  (`fallbackPhrase`) on hover, with Switch back to it, then `more`. */
function fallbackStatus(state: FallbackState, backends: Backend[], name: (login: Login, own: boolean) => string, now: number, tr: (text: string) => string, switchBack: () => void, more: PickerStatus['actions'] = []): PickerStatus {
  const phrase = fallbackPhrase(state, name, now, tr('Default'))
  const short = fallbackShort(state, now, tr('Default'))
  const profile = state.head.loginProfile ? backends.find((b) => b.id === state.head.backend)?.loginProfiles?.find((p) => p.id === state.head.loginProfile) : null
  const badge = profile?.name ? initials(profile.name) : ''
  return {
    fallback: true,
    back: state.headBack,
    line: fill(tr(phrase.key), phrase.values),
    text: [short.model, tr(short.reason)].filter(Boolean).join(' · '),
    detail: short.detail && fill(tr(short.detail.key), short.detail.values),
    head: { backend: state.head.backend, ...(badge ? { badge } : {}) },
    actions: [{ title: tr('Switch back'), action: switchBack }, ...more],
  }
}

/** The status row of a thread's own pick: what it is, and the ways back to the bot's. */
const ownStatus = (line: string, actions: PickerStatus['actions']): PickerStatus => ({ fallback: false, back: false, line, text: line, actions })

/** What a thread runs on as its model panel picks it: the agent and login, and the model. */
interface ThreadPick { login: Login; model: ModelPick }

const samePick = (a: ThreadPick, b: ThreadPick) =>
  sameLogin(a.login, b.login) && a.model.id === b.model.id && JSON.stringify(a.model.options) === JSON.stringify(b.model.options)
