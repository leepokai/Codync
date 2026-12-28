import { modeChoices, modeIcon, type ModeChoice, type ModeWaits } from '@shared/agent-mode'
import { fill } from '@shared/fill'
import type { MenuItem } from '../../components/Menu'
import { useTr } from '../../lib/use-language'
import type { AgentModelsState } from './agent-models'

/** The permission control of a model panel's footer (`ModelPicker`'s `approval`): the modes the agent's list gives,
 *  each with its icon and description, the one `mode` shows as selected. Only Codync's own names are translated. A
 *  pick sets the mode; an unlisted one changes nothing. While the running turn works in `mode` and another pick `waits`
 *  for the next one, `waits` says so, with `apply` to stop the turn and go on in it now. */
export function useModeMenu(mode: string | null, models: AgentModelsState, set: (mode: string) => void, waiting?: { waits: ModeWaits | null | undefined; apply: () => void }) {
  const tr = useTr()
  const waits = waiting?.waits
  const { choices, selected } = modeChoices(mode, models.modeCatalog, waits?.name)
  const word = (choice: ModeChoice) => (choice.codync ? tr(choice.label) : choice.label)
  const items = (): MenuItem[] => choices.map((c) => ({
    title: c.label, verbatim: !c.codync, icon: modeIcon(c), detail: c.note ?? undefined,
    selected: c.id === selected.id, action: () => { if (c.listed) set(c.id) },
  }))
  return {
    items, label: word(selected), icon: modeIcon(selected),
    waits: waiting && waits ? { line: fill(tr('{mode} applies from the next turn'), { mode: word(modeChoices(waits.next, models.modeCatalog).selected) }), apply: waiting.apply } : null,
  }
}
