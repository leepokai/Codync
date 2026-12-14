import { restLine, restOf } from '@shared/fallbacks'
import type { Bot, Fallback } from '@shared/models'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import type { Compaction } from './CompactionMenu'
import { ModelPicker } from './ModelPicker'
import { useModeMenu } from './mode-menu'
import { loginSeats } from './seats'
import { useAgentModels } from './agent-models'

/** The footer of a step that has one (its threads'), as the chat's agent card: how it is approved, its Fast mode (where
 *  its agent has it, or it is on) and when it is summarized (`compaction`, where the bot's chat is). */
export interface StepFooter {
  mode: string | null
  setMode: (mode: string) => void
  fastMode: boolean
  setFast: (on: boolean) => void
  compaction: Compaction | null
}

/** An agent the bot runs besides its own (its threads', dreaming's): its login and model picked in the model panel, as
 *  the bot's own. `set` changes the step's model, `pick` moves it to another agent or login; `footer`, where it has one. */
export function AgentStepRow({ title, agent, bot, set, pick, footer }: {
  title: string
  agent: Fallback
  bot: Bot
  set: (change: Partial<Fallback>) => void
  pick: (backend: string, loginProfile: string | null) => void
  footer?: StepFooter
}) {
  const tr = useTr()
  const store = useStore()
  const models = useAgentModels(agent.backend, agent.loginProfile, footer ? bot.id : null)
  const modes = useModeMenu(footer?.mode ?? null, models, (mode) => footer?.setMode(mode))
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
        fast={footer && (models.catalog?.fastMode || footer.fastMode) ? { on: footer.fastMode, set: footer.setFast } : null}
        modes={footer ? modes : undefined}
        compaction={footer?.compaction}
      >
        {rest ? <Text size="caption" tone="secondary">{tr(restLine(rest, Date.now()))}</Text> : null}
      </ModelPicker>
    </VStack>
  )
}
