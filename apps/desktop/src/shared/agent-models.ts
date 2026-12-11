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
}

/** One entry in a model picker's list, with a `<Provider> / <Model>` prefix separated so long providers don't hide the model. */
export interface ModelChoiceOption {
  id: string
  label: string
  name: string
  provider: string | null
}

/** Separates `<Provider> / <Model>` labels (used by OpenCode) into primary model name and secondary provider prefix. */
export function splitModelLabel(label: string): { name: string; provider: string | null } {
  const cut = label.lastIndexOf(' / ')
  if (cut <= 0) return { name: label, provider: null }
  const provider = label.slice(0, cut).trim()
  const name = label.slice(cut + 3).trim()
  if (!provider || !name) return { name: label, provider: null }
  return { name, provider }
}

/**
 * A catalog's models as a picker lists them (`options`): the agent's default first, under the id `''`, then the rest,
 * and `selection` itself where the list lacks it. `value` is the one `selection` shows as, `selected` that model, and
 * `modelOptions` its own settings.
 */
export function modelChoices(catalog: AgentModels | null, selection: string | null | undefined, tr: (text: string) => string) {
  const agentDefault = catalog?.models.find((m) => m.name.toLowerCase().startsWith('default'))
  const available = (catalog?.models ?? []).filter((m) => m.id !== agentDefault?.id)
  const current = catalog?.models.find((m) => m.id === catalog.currentModelId)
  const value = selection === agentDefault?.id ? '' : (selection ?? '')
  const selected = catalog?.models.find((m) => m.id === (value || agentDefault?.id || catalog.currentModelId))
  const modelOptions = value || catalog?.defaultModelOptions ? selected?.options ?? [] : []
  const defaultOption = (): ModelChoiceOption => {
    if (agentDefault) return { id: '', label: agentDefault.name, ...splitModelLabel(agentDefault.name) }
    if (current) {
      const parts = splitModelLabel(current.name)
      return {
        id: '',
        label: tr('Default · {name}').replaceAll('{name}', () => current.name),
        name: tr('Default · {name}').replaceAll('{name}', () => parts.name),
        provider: parts.provider,
      }
    }
    const def = tr('Default')
    return { id: '', label: def, name: def, provider: null }
  }
  const options: ModelChoiceOption[] = [
    defaultOption(),
    ...available.map((m) => ({ id: m.id, label: m.name, ...splitModelLabel(m.name) })),
  ]
  if (value && !available.some((m) => m.id === value)) options.push({ id: value, label: value, ...splitModelLabel(value) })
  return { value, selected, modelOptions, options }
}

/** Formats the running model summary with the model name first and any provider prefix after effort. */
export function formatRunningModel(choice: Pick<ModelChoiceOption, 'name' | 'provider'>, effort: string | null): string {
  return [choice.name, effort, choice.provider].filter(Boolean).join(' · ')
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
