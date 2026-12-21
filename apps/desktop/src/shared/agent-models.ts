import type { AgentMode } from './agent-mode'

/** A model's own setting (effort, fast…) and the values the agent accepts. */
export interface ModelOption {
  id: string
  name: string
  values: { id: string; name: string }[]
  default?: string | null
  kind?: string
}

/** The provider an agent with several lists a model under (the host's `group_by_provider`; absent with one provider, and
 *  on older hosts): its `name` heads the model's rows, `model` is what the row says there, and `label` names the model
 *  where no heading does (the closed picker). */
export interface ModelGroup {
  name: string
  model: string
  label: string
}

/** Model identifiers and display names advertised by the selected computer's ACP agent. */
export interface AgentModels {
  models: { id: string; name: string; description?: string | null; options?: ModelOption[]; optionsError?: string; group?: ModelGroup }[]
  currentModelId?: string | null
  /** The agent offers Fast mode (absent on older hosts). */
  fastMode?: boolean
  defaultModelOptions?: boolean
  /** The agent's modes, its Auto mode first and listed as `auto` (absent on older hosts). */
  modes?: AgentMode[]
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

/** The list's entry for the agent's default, the one a step without a model runs. */
export const agentDefault = (models: AgentModels | null) => models?.models.find((m) => m.name.toLowerCase().startsWith('default'))

/** What a listed model is called away from its list. */
export const modelLabel = (model: AgentModels['models'][number]) => model.group?.label ?? model.name

/** The ids of the models a list names besides the agent's default. */
export const listedModels = (models: AgentModels | null) => (models?.models ?? []).map((m) => m.id).filter((id) => id !== agentDefault(models)?.id)

/** A row of a model picker: `name` as its row says it, under the heading of its `provider` (none: it has no heading),
 *  and `label` as the closed picker says it. */
export interface ModelChoice {
  id: string
  name: string
  label: string
  provider?: string
}

/** The choices `typed` finds: by name, or all of a provider's by its name. */
export const findChoices = (options: ModelChoice[], typed: string) => {
  const query = typed.toLowerCase()
  return options.filter((o) => [o.name, o.label, o.provider ?? ''].some((text) => text.toLowerCase().includes(query)))
}

/**
 * A catalog's models as a picker lists them (`options`): the agent's default first, under the id `''`, then the rest,
 * and `selection` itself where the list lacks it (before the first provider's heading, when there are some). `value` is
 * the one `selection` shows as, `selected` that model, and `modelOptions` its own settings.
 */
export function modelChoices(catalog: AgentModels | null, selection: string | null | undefined, tr: (text: string) => string) {
  const byDefault = agentDefault(catalog)
  const available = (catalog?.models ?? []).filter((m) => m.id !== byDefault?.id)
  const current = catalog?.models.find((m) => m.id === catalog.currentModelId)
  const value = selection === byDefault?.id ? '' : (selection ?? '')
  const selected = catalog?.models.find((m) => m.id === (value || byDefault?.id || catalog.currentModelId))
  const modelOptions = value || catalog?.defaultModelOptions ? selected?.options ?? [] : []
  const plain = (id: string, name: string): ModelChoice => ({ id, name, label: name })
  const defaultName = byDefault?.name ?? (current ? tr('Default · {name}').replaceAll('{name}', () => modelLabel(current)) : tr('Default'))
  const options = [
    plain('', defaultName),
    ...available.map((m): ModelChoice => ({ id: m.id, name: m.group?.model ?? m.name, label: modelLabel(m), provider: m.group?.name })),
  ]
  if (value && !available.some((m) => m.id === value)) options.splice(options.some((o) => o.provider) ? 1 : options.length, 0, plain(value, value))
  return { value, selected, modelOptions, options }
}
