import { useEffect, useState, type ReactNode } from 'react'
import { approvals, withApproval } from '@shared/approvals'
import { chatRun, sameLogin, withBackend, withStepModel, type Login } from '@shared/fallbacks'
import { draftOf, type Bot } from '@shared/models'
import type { WorkTask } from '@shared/work'
import { AgentIcon } from '../../components/AgentIcon'
import { DropdownMenu } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import type { MenuItem } from '../../components/Menu'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { useAgentModels, type AgentModelsState } from '../bots/agent-models'
import { normalized } from '../bots/drafts'
import { ModelPicker, type ModelPick } from '../bots/ModelPicker'
import { readySeats } from '../bots/seats'

export interface Approval { permission: string; mode?: string | null }

/** A way of approving, as an icon: asking, approving everything, or the agent's own mode read from its name. */
const approvalIcon = ({ id, label }: { id: string; label: string }) =>
  id === 'ask' ? 'hand.raised'
    : id === 'approve' ? 'checkmark.shield'
      : /plan/i.test(label) ? 'list.bullet.clipboard'
        : /read/i.test(label) ? 'eye'
          : /edit/i.test(label) ? 'pencil'
            : /bypass|full|danger|yolo/i.test(label) ? 'exclamationmark.shield'
              : 'shield'

/** How it is approved, as a menu: every way the agent offers, each with its icon, and the one in use. */
export function useApprovalMenu(approval: Approval, models: AgentModelsState, set: (approval: Approval) => void) {
  const tr = useTr()
  const { choices, selected } = approvals(approval, models.catalog)
  const items = (): MenuItem[] => choices.map((c) => ({
    title: c.label, icon: approvalIcon(c), detail: c.note ?? undefined, selected: c.id === selected.id, action: () => set(withApproval(approval, c.id)),
  }))
  return { items, label: tr(selected.label), icon: approvalIcon(selected) }
}

/** One thing a conversation runs on, as a quiet chip that opens its choices. */
export function Option({ title, items, leading, label, disabled = false, strong = false, search }: { title: string; items: () => MenuItem[]; leading: ReactNode; label: string; disabled?: boolean; strong?: boolean; search?: string }) {
  const tr = useTr()
  return (
    <DropdownMenu items={items} title={tr(title)} className="thread-option" disabled={disabled} search={search}>
      {leading}
      <Text size="caption" tone={strong ? 'text' : 'secondary'} truncate>{label}</Text>
      {disabled ? null : <Icon name="chevron.down" size={8} color="var(--tertiary)" />}
    </DropdownMenu>
  )
}

/** What a bot's chat runs on, in its message box: its model, with the installed agents' signed-in logins in the panel's
 * rail (`readySeats`; adding one stays in Settings), Fast mode where the agent has it, and how it is approved; each saved to the bot as its settings would.
 * On a fallback it shows that step (`chatRun`): another model of its login is the step's, and another agent or login
 * becomes the bot's own, which it goes back to (as Switch back). */
export function BotRunOptions({ bot }: { bot: Bot }) {
  const tr = useTr()
  const store = useStore()
  const run = chatRun(bot)
  const own = useAgentModels(bot.backend, bot.loginProfile)
  const running = useAgentModels(run.login.backend, run.login.loginProfile ?? null)
  const save = (change: Partial<ReturnType<typeof draftOf>>) => store.save(normalized({ ...draftOf(bot), ...change })).catch((e: unknown) => { store.setError(String(e)); return null })
  // How it is approved is the bot's own setting, on its own agent: a fallback's panel leaves it (and Fast mode) to Settings.
  const ways = useApprovalMenu({ permission: bot.permission, mode: bot.mode }, own, (a) => void save({ permission: a.permission, mode: a.mode ?? null }))
  const setModel = (m: ModelPick) => void (run.kind === 'step' ? save({ fallbacks: withStepModel(bot.fallbacks, run.at, m) }) : save({ model: m.id, modelOptions: m.options }))
  // Another login is the bot's changed, as in its settings; on a fallback the bot goes back to it.
  const pick = (backend: string, loginProfile: string | null) => {
    if (run.kind !== 'own' && sameLogin(run.login, { backend, loginProfile })) return
    void save(withBackend(draftOf(bot), { backend, loginProfile })).then((saved) => { if (saved !== null && run.kind !== 'own') store.switchBack(bot.id) })
  }
  const seats = readySeats({ backends: store.hello?.backends ?? [], on: run.login, tr, pick: (b, loginProfile) => pick(b.id, loginProfile) })
  return (
    <ModelPicker
      backend={run.login.backend}
      model={run.model}
      models={running}
      set={setModel}
      fast={run.kind === 'own' && (own.catalog?.fastMode || bot.fastMode) ? { on: bot.fastMode, set: (on) => void save({ fastMode: on }) } : null}
      approval={run.kind === 'own' ? ways : undefined}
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
    <span className="thread-option static" title={tr('Agent')}>
      <AgentIcon registry={store.agentRegistry(agent)} size={14} />
      <Text size="caption" truncate>{store.backendName(agent)}</Text>
    </span>
  )
}

/** The model panel for one thread: the rail's seats are the installed agents' signed-in logins, as in a bot's chat
 *  (a host before `threadAgent` keeps the one it runs on). Another login of its agent keeps the model; another agent
 *  starts on its default one. */
function ThreadModelPicker({ botId, task, model, agent }: { botId: string; task: WorkTask; model: ModelPick; agent: string }) {
  const tr = useTr()
  const store = useStore()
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
  const models = useAgentModels(pick.login.backend, pick.login.loginProfile ?? null)
  // Another login of its agent keeps the model; another agent starts on its default one.
  const choose = (backend: string, loginProfile: string | null) =>
    save({ login: { backend, loginProfile }, model: backend === pick.login.backend ? pick.model : { id: null, options: {} } })
  const ready = readySeats({ backends: store.hello?.backends ?? [], on: pick.login, tr, pick: (b, profile) => choose(b.id, profile) })
  // A custom command isn't one of the host's agents: its seat is named as in the bot's settings.
  const own = pick.login.backend === 'custom' ? [{ key: 'custom', backend: 'custom', name: tr('Custom command'), on: true, pick: () => {} }] : []
  const seats = store.switchesThreadAgents ? [...own, ...ready] : own.length ? own : ready.filter((s) => s.on)
  return <ModelPicker backend={pick.login.backend} model={pick.model} models={models} set={(m) => save({ ...pick, model: m })} seats={seats} />
}

/** What a thread runs on as its model panel picks it: the agent and login, and the model. */
interface ThreadPick { login: Login; model: ModelPick }

const samePick = (a: ThreadPick, b: ThreadPick) =>
  sameLogin(a.login, b.login) && a.model.id === b.model.id && JSON.stringify(a.model.options) === JSON.stringify(b.model.options)
