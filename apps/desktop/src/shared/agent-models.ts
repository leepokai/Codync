import type { AgentMode } from './agent-mode'

/** A model's own setting (effort, fast…) and the values the agent accepts. */
export interface ModelOption {
  id: string
  name: string
  values: { id: string; name: string }[]
  default?: string | null
  kind?: string
}

/** Model identifiers and display names advertised by the selected computer's ACP agent. */
export interface AgentModels {
  models: { id: string; name: string; description?: string | null; options?: ModelOption[]; optionsError?: string }[]
  currentModelId?: string | null
  /** The agent offers Fast mode (absent on older hosts). */
  fastMode?: boolean
  defaultModelOptions?: boolean
  /** The agent's modes, its Auto mode first and listed as `auto` (absent on older hosts). */
  modes?: AgentMode[]
  /** The model id that is the unset choice. Absent: a model whose name starts with "Default". Empty: none. */
  defaultModelId?: string | null
}

/** The effort level a track shows: the chosen one, else the agent's own, else the middle one (as on the phones). */
export function effortLevel(option: ModelOption, selection: string | undefined): number {
  const at = (id: string | null | undefined) => option.values.findIndex((v) => v.id === id)
  const level = [at(selection), at(option.default)].find((i) => i >= 0)
  return level ?? Math.floor(Math.max(0, option.values.length - 1) / 2)
}

/** What picking the listed effort level `id` saves: no override (undefined) on the agent's own level, so the bot keeps
 *  following the agent, else that level. */
export function effortSelection(option: ModelOption, id: string): string | undefined {
  return id === option.default ? undefined : id
}
