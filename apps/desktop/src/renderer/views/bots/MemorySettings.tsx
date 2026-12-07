import { ChoicePicker, Switch } from '../../components/Controls'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import type { Bot } from '@shared/models'
import { modelChoices, useAgentModels } from './agent-models'

/** Dreaming's quiet minutes and messages a run on offer, the host's defaults (20, 15) among them. */
const DREAM_IDLE = [5, 10, 20, 30, 60]
const DREAM_BATCH = [5, 10, 15, 25, 40]
const DREAM_DEFAULTS = { idle: 20, batch: 15 }

/** This bot's memory switches: Codync's own memory beside the harness's (only where that is on), and remembering the person. */
export function MemoryBotSwitches({ bot, harness }: { bot: Bot; harness: string }) {
  const host = useStore()
  const tr = useTr()
  return <>
    {bot.harnessMemory === true && <Switch on={bot.codyncMemory} onChange={(on) => host.setMemorySetting(bot, { codyncMemory: on })}>
      Codync's memory
    </Switch>}
    {!bot.codyncMemory && bot.harnessMemory === true && <p className="memory-muted">
      {tr("Off: {name}'s own memory is this bot's memory. What Codync kept stays here.").replaceAll('{name}', () => harness)}
    </p>}
    <Switch on={bot.rememberPerson} onChange={(on) => host.setMemorySetting(bot, { rememberPerson: on })}>
      Remember things about you
    </Switch>
    {!bot.rememberPerson && <p className="memory-muted">{tr('Off: this bot remembers only the work, nothing about you as a person.')}</p>}
  </>
}

/** How dreaming runs: its model (Auto, then the agent's own), the quiet time before a run and the messages it reads. */
export function DreamSettings({ bot }: { bot: Bot }) {
  const host = useStore()
  const tr = useTr()
  const { catalog } = useAgentModels(bot.backend, bot.loginProfile)
  const { value, options } = modelChoices(catalog, bot.dreamModel, tr)
  const models = [{ id: '', label: 'Auto' }, ...options.slice(1)]
  const minutes = DREAM_IDLE.map((n) => ({ id: n, label: tr('{count} min').replaceAll('{count}', () => String(n)) }))
  const batches = DREAM_BATCH.map((n) => ({ id: n, label: String(n) }))
  if (!bot.codyncMemory) return <p className="memory-muted">{tr("Dreaming is off while Codync's memory is off.")}</p>
  return <>
    <HStack gap={8}>
      <Text grow>{tr('Model')}</Text>
      <ChoicePicker selection={value} options={models} onChange={(id) => host.setMemorySetting(bot, { dreamModel: id || null })} />
    </HStack>
    <HStack gap={8}>
      <Text grow>{tr('Runs after quiet time')}</Text>
      <ChoicePicker selection={bot.dreamIdleMinutes ?? DREAM_DEFAULTS.idle} options={minutes} onChange={(n) => host.setMemorySetting(bot, { dreamIdleMinutes: n })} />
    </HStack>
    <HStack gap={8}>
      <Text grow>{tr('Messages a run')}</Text>
      <ChoicePicker selection={bot.dreamBatch ?? DREAM_DEFAULTS.batch} options={batches} onChange={(n) => host.setMemorySetting(bot, { dreamBatch: n })} />
    </HStack>
  </>
}
