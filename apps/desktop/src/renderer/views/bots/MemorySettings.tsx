import { ChoicePicker, Switch } from '../../components/Controls'
import type { ReactNode } from 'react'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import type { AgentModels } from '@shared/agent-models'
import { firstLogin } from '@shared/fallbacks'
import type { Backend, Bot, Fallback } from '@shared/models'
import { AgentIcon } from '../../components/AgentIcon'
import { AgentStepRow } from './AgentStepRow'
import { modelChoices, useAgentModels } from './agent-models'

/** Dreaming's quiet minutes and messages a run on offer, the host's defaults (20, 15) among them. */
const DREAM_IDLE = [5, 10, 20, 30, 60]
const DREAM_BATCH = [5, 10, 15, 25, 40]
const DREAM_DEFAULTS = { idle: 20, batch: 15 }
type Tr = (text: string) => string

/** Remembering the person, first in About you: the switch and its note, one card row each. It is this bot's own switch, for whichever memory it keeps (the facts under it are shared by every bot), which the note says, with what the host makes of it (`rememberingPerson`: a bot that doesn't use what the bots share keeps only the work). */
export function personRows(bot: Bot, host: BotStore, tr: Tr): ReactNode[] {
  return [
    <Switch key="person" on={bot.rememberPerson} onChange={(on) => host.setMemorySetting(bot, { rememberPerson: on })}>
      Remember things about you
    </Switch>,
    <p key="person-note" className="memory-muted">
      {tr(bot.rememberingPerson ? 'This bot keeps what you tell it about yourself.' : 'Off: this bot remembers only the work, nothing about you as a person.')}
    </p>,
  ]
}

/** Codync's own memory beside the harness's, only where that is on; `turnOn` asks first, as both memories would then be on. */
export function codyncRows(bot: Bot, harness: string, host: BotStore, tr: Tr, turnOn: () => void): ReactNode[] {
  if (bot.harnessMemory !== true) return []
  const note = bot.codyncMemory
    ? tr("Both memories are on: things may be remembered twice, and edits here don't reach {name}'s own memory.")
    : tr("Off: {name}'s own memory is this bot's memory. What Codync kept stays here.")
  return [
    <Switch key="codync" on={bot.codyncMemory} onChange={(on) => on ? turnOn() : host.setMemorySetting(bot, { codyncMemory: false })}>
      Codync's memory
    </Switch>,
    <p key="codync-note" className="memory-muted">{note.replaceAll('{name}', () => harness)}</p>,
  ]
}

/** The label of the Cheapest choice for agent `backend`: the model it runs on, by its name where the agent's list has it. */
function cheapestLabel(backend: Backend | undefined, catalog: AgentModels | null, tr: Tr): string {
  const id = backend?.cheapest
  if (!id) return tr("Cheapest · uses the bot's model")
  const name = catalog?.models.find((m) => m.id === id)?.name ?? id
  return tr('Cheapest · {name}').replaceAll('{name}', () => name)
}

/** How dreaming runs: on the bot's agent (its model by a rule) or on one the user picked, the quiet time before a run
 *  and the messages it reads. */
export function DreamSettings({ bot }: { bot: Bot }) {
  const host = useStore()
  const tr = useTr()
  const { catalog } = useAgentModels(bot.backend, bot.loginProfile)
  const backends = host.hello?.backends ?? []
  const own = backends.find((b) => b.id === bot.backend)
  const minutes = DREAM_IDLE.map((n) => ({ id: n, label: tr('{count} min').replaceAll('{count}', () => String(n)) }))
  const batches = DREAM_BATCH.map((n) => ({ id: n, label: String(n) }))
  if (!bot.codyncMemory) return <p className="memory-muted">{tr("Dreaming is off while Codync's memory is off.")}</p>
  const fixed = bot.dreamAgent
  // Picked: the bot's agent and login to start from, on its cheapest model.
  const pick = (backend: string, loginProfile: string | null): Fallback => ({
    backend, loginProfile, model: backends.find((b) => b.id === backend)?.cheapest ?? null, modelOptions: {},
  })
  // The bot's own agent and login, else (a custom command, which the apps can't pick) the first agent with a login here.
  const start = () => {
    const on = own ? { backend: own.id, loginProfile: bot.loginProfile } : firstLogin(backends) ?? { backend: bot.backend }
    return pick(on.backend, on.loginProfile ?? null)
  }
  const agentChoices = [{ id: 'follow', label: 'Same as this bot' }, { id: 'pick', label: 'Pick one' }]
  const rules = [
    { id: 'same' as const, label: 'Same as the bot' },
    { id: 'cheapest' as const, label: cheapestLabel(own, catalog, tr) },
    { id: 'perAgent' as const, label: 'Per agent' },
  ]
  return <VStack gap={8}>
    <HStack gap={8}>
      <Text grow>{tr('Agent')}</Text>
      <ChoicePicker selection={fixed ? 'pick' : 'follow'} options={agentChoices} onChange={(id) => host.setMemorySetting(bot, { dreamAgent: id === 'pick' ? start() : null })} />
    </HStack>
    {fixed
      ? <AgentStepRow
          title="Dreaming's agent"
          agent={fixed}
          bot={bot}
          set={(change) => host.setMemorySetting(bot, { dreamAgent: { ...fixed, ...change } })}
          pick={(backend, loginProfile) => host.setMemorySetting(bot, { dreamAgent: backend === fixed.backend ? { ...fixed, loginProfile } : pick(backend, loginProfile) })}
        />
      : <HStack gap={8}>
          <Text grow>{tr('Model')}</Text>
          <ChoicePicker selection={bot.dreamModelRule} options={rules} onChange={(rule) => host.setMemorySetting(bot, { dreamModelRule: rule })} />
        </HStack>}
    {!fixed && bot.dreamModelRule === 'perAgent'
      ? backends.filter((b) => b.available).sort((a, b) => Number(b.id === bot.backend) - Number(a.id === bot.backend)).map((b) => <PerAgentModel key={b.id} bot={bot} backend={b} />)
      : null}
    <HStack gap={8}>
      <Text grow>{tr('Runs after quiet time')}</Text>
      <ChoicePicker selection={bot.dreamIdleMinutes ?? DREAM_DEFAULTS.idle} options={minutes} onChange={(n) => host.setMemorySetting(bot, { dreamIdleMinutes: n })} />
    </HStack>
    <HStack gap={8}>
      <Text grow>{tr('Messages a run')}</Text>
      <ChoicePicker selection={bot.dreamBatch ?? DREAM_DEFAULTS.batch} options={batches} onChange={(n) => host.setMemorySetting(bot, { dreamBatch: n })} />
    </HStack>
  </VStack>
}

/** Per agent: the model dreaming runs on while the bot is on `backend`, Cheapest (none named) first. */
function PerAgentModel({ bot, backend }: { bot: Bot; backend: Backend }) {
  const host = useStore()
  const tr = useTr()
  const { catalog } = useAgentModels(backend.id, null)
  const { options } = modelChoices(catalog, bot.dreamModels[backend.id] ?? null, tr)
  const models = [{ id: '', label: cheapestLabel(backend, catalog, tr) }, ...options.slice(1)]
  const set = (id: string) => {
    const { [backend.id]: _, ...rest } = bot.dreamModels
    host.setMemorySetting(bot, { dreamModels: id ? { ...rest, [backend.id]: id } : rest })
  }
  return <HStack gap={8}>
    <AgentIcon registry={host.agentRegistry(backend.id)} size={14} />
    <Text grow>{backend.name}</Text>
    <ChoicePicker selection={bot.dreamModels[backend.id] ?? ''} options={models} onChange={set} />
  </HStack>
}
