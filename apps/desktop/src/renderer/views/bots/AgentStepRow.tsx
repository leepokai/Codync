import { restLine, restOf } from '@shared/fallbacks'
import type { Bot, Fallback } from '@shared/models'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { ModelPicker } from './ModelPicker'
import { loginSeats } from './seats'
import { useAgentModels } from './agent-models'

/** An agent the bot runs besides its own (its threads', dreaming's): its login and model picked in the model panel, as
 *  the bot's own. `set` changes the step's model, `pick` moves it to another agent or login. */
export function AgentStepRow({ title, agent, bot, set, pick }: {
  title: string
  agent: Fallback
  bot: Bot
  set: (change: Partial<Fallback>) => void
  pick: (backend: string, loginProfile: string | null) => void
}) {
  const tr = useTr()
  const store = useStore()
  const models = useAgentModels(agent.backend, agent.loginProfile)
  const seats = loginSeats({ backends: store.hello?.backends ?? [], on: agent, tr, pick: (b, loginProfile) => pick(b.id, loginProfile) })
  const rest = restOf(bot, agent, Date.now())
  return (
    <VStack gap={8} className="fade-in">
      <Text tone="text">{tr(title)}</Text>
      <ModelPicker
        trigger="row"
        backend={agent.backend}
        models={models}
        model={{ id: agent.model ?? null, options: agent.modelOptions }}
        set={(m) => set({ model: m.id, modelOptions: m.options })}
        seats={seats}
      >
        {rest ? <Text size="caption" tone="secondary">{tr(restLine(rest, Date.now()))}</Text> : null}
      </ModelPicker>
    </VStack>
  )
}
