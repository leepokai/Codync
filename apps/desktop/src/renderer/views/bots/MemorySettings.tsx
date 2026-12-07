import { ChoicePicker, Switch } from '../../components/Controls'
import type { ReactNode } from 'react'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import type { BotStore } from '../../store/bot-store'
import type { Bot } from '@shared/models'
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
  return <VStack gap={8}>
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
  </VStack>
}
