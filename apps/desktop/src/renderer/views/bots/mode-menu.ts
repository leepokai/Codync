import { modeChoices, modeIcon } from '@shared/agent-mode'
import type { MenuItem } from '../../components/Menu'
import { useTr } from '../../lib/use-language'
import type { AgentModelsState } from './agent-models'

/** The permission control of a model panel's footer (`ModelPicker`'s `approval`): the modes the agent's list gives,
 *  each with its icon and description, the one `mode` shows as selected. Only Codync's own names are translated. A
 *  pick sets the mode; an unlisted one changes nothing. */
export function useModeMenu(mode: string | null, models: AgentModelsState, set: (mode: string) => void) {
  const tr = useTr()
  const { choices, selected } = modeChoices(mode, models.modeCatalog)
  const items = (): MenuItem[] => choices.map((c) => ({
    title: c.label, verbatim: !c.codync, icon: modeIcon(c), detail: c.note ?? undefined,
    selected: c.id === selected.id, action: () => { if (c.listed) set(c.id) },
  }))
  return { items, label: selected.codync ? tr(selected.label) : selected.label, icon: modeIcon(selected) }
}
