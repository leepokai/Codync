import { useEffect, useState, type ReactNode } from 'react'
import { approvals, withApproval } from '@shared/approvals'
import { withBackend } from '@shared/fallbacks'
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
 * rail (`readySeats`; adding one stays in Settings), Fast mode where the agent has it, and how it is approved; each saved to the bot as its settings would. */
export function BotRunOptions({ bot }: { bot: Bot }) {
  const tr = useTr()
  const store = useStore()
  const models = useAgentModels(bot.backend, bot.loginProfile)
  const save = (change: Partial<ReturnType<typeof draftOf>>) => void store.save(normalized({ ...draftOf(bot), ...change })).catch((e: unknown) => store.setError(String(e)))
  const ways = useApprovalMenu({ permission: bot.permission, mode: bot.mode }, models, (a) => save({ permission: a.permission, mode: a.mode ?? null }))
  // Another login is the bot's changed, as in its settings.
  const seats = readySeats({ backends: store.hello?.backends ?? [], on: bot, tr, pick: (b, loginProfile) => save(withBackend(draftOf(bot), { backend: b.id, loginProfile })) })
  return (
    <ModelPicker
      backend={bot.backend}
      model={{ id: bot.model ?? null, options: bot.modelOptions }}
      models={models}
      set={(m) => save({ model: m.id, modelOptions: m.options })}
      fast={models.catalog?.fastMode || bot.fastMode ? { on: bot.fastMode, set: (on) => save({ fastMode: on }) } : null}
      approval={ways}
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

/** A pick as text, the same for the same model and settings in any order. */
const pickKey = (m: ModelPick) => JSON.stringify([m.id, Object.entries(m.options).sort()])

/** The model panel for one thread: its agent and login stay the ones it runs on, the rail's one seat. The panel shows
 * the last pick until the thread's row names it, so quick picks build on each other. */
function ThreadModelPicker({ botId, task, model, agent }: { botId: string; task: WorkTask; model: ModelPick; agent: string }) {
  const tr = useTr()
  const store = useStore()
  const [draft, setDraft] = useState<ModelPick | null>(null)
  // The row naming the pick, or changing once every save is done (another device), is what shows.
  const shown = pickKey(model)
  useEffect(() => { setDraft((d) => (d && (pickKey(d) === shown || !store.savingThreadModel(task.id)) ? null : d)) }, [shown])
  const pick = (m: ModelPick) => {
    setDraft(m)
    // A refused save shows the row again (the store reports why).
    void store.setThreadModel(botId, task.id, m).then((saved) => { if (!saved) setDraft(null) })
  }
  const login = { backend: agent, loginProfile: task.loginProfile ?? null }
  const models = useAgentModels(agent, login.loginProfile)
  // A custom command isn't one of the host's agents: its seat is named as in the bot's settings.
  const seats = agent === 'custom'
    ? [{ key: 'custom', backend: 'custom', name: tr('Custom command'), on: true, pick: () => {} }]
    : readySeats({ backends: store.hello?.backends ?? [], on: login, tr, pick: () => {} }).filter((s) => s.on)
  return <ModelPicker backend={agent} model={draft ?? model} models={models} set={pick} seats={seats} />
}
