/** Codync's id for the agent's Auto mode, whatever the agent calls it: new bots start there. */
export const AUTO_MODE = 'auto'
/** Codync's own modes, which the host lists for an agent without modes of its own: ask about every request, or
 *  approve them all. */
export const ASK_MODE = 'ask'
export const APPROVE_ALL_MODE = 'approveAll'

/** One of the modes an agent works in (Claude's Manual / Plan / Auto, Codex's Read-only / Auto review…). */
export interface AgentMode {
  id: string
  name: string
  description?: string | null
}

/** What an agent's model list says about its modes (`agentModels`); null while it loads. */
export interface ModeCatalog {
  modes?: AgentMode[] | null
}

/** A mode the permission control offers. `label` and `note` are the agent's words, untranslated, unless `codync`
 *  (Codync's own Ask me / Approve automatically / Auto, to translate). An unlisted one only shows what the bot runs in:
 *  picking it changes nothing. */
export interface ModeChoice {
  id: string
  label: string
  note: string | null
  codync: boolean
  listed: boolean
}

const CODYNC_MODES = new Set([ASK_MODE, APPROVE_ALL_MODE])
const unlisted = (id: string, label: string, codync: boolean): ModeChoice => ({ id, label, note: null, codync, listed: false })
const askMe = unlisted(ASK_MODE, 'Ask me', true)
/** A mode the list lacks: Codync's own by its name, any other by its id. */
const unlistedOf = (id: string): ModeChoice =>
  id === ASK_MODE ? askMe : id === APPROVE_ALL_MODE ? unlisted(id, 'Approve automatically', true) : unlisted(id, id, false)

/**
 * The permission choices for a bot's `mode` and the one it shows as: the agent's modes as its model list gives them (for
 * an agent without modes, Codync's Ask me and Approve automatically). A bot without a mode, or in Auto on an agent
 * that lacks it, works in the agent's default and asks: Ask me (an unlisted one where the list has none); one in
 * Codync's own the list lacks shows as that one, and an unsupported id as Not available with no selected row.
 * While the list loads, only the current one.
 */
export function modeChoices(mode: string | null, catalog: ModeCatalog | null): { choices: ModeChoice[]; selected: ModeChoice } {
  const modes = catalog?.modes
  if (!modes) {
    const current = mode === null ? askMe : mode === AUTO_MODE ? unlisted(AUTO_MODE, 'Auto', true) : unlistedOf(mode)
    return { choices: [current], selected: current }
  }
  const choices = modes.map((m): ModeChoice => ({ id: m.id, label: m.name, note: m.description ?? null, codync: CODYNC_MODES.has(m.id), listed: true }))
  const find = (id: string) => choices.find((c) => c.id === id)
  const asks = mode === null || (mode === AUTO_MODE && !find(AUTO_MODE))
  let selected = mode === null ? undefined : find(mode)
  if (!selected && asks) selected = find(ASK_MODE)
  if (!selected) {
    selected = asks || mode === null ? askMe : unlistedOf(mode)
    if (!selected.codync && choices.some((c) => !c.codync)) return { choices, selected: unlisted(selected.id, 'Not available', true) }
    choices.push(selected)
  }
  return { choices, selected }
}

/** A level a conversation is held to, in the pickers' word and icon; null for none, or a word this app doesn't know. */
export const levelOf = (level: string | null | undefined) =>
  level === 'allow' ? { label: 'Allow', icon: 'lock.open' }
    : level === 'auto' ? { label: 'Auto', icon: 'checkmark.shield' }
      : level === 'ask' ? { label: 'Ask', icon: 'hand.raised' }
        : null

/** A mode as an icon: asking, approving everything, or the agent's own mode read from its name. */
export const modeIcon = ({ id, label }: Pick<ModeChoice, 'id' | 'label'>) =>
  id === ASK_MODE ? 'hand.raised'
    : id === APPROVE_ALL_MODE ? 'checkmark.shield'
      : /plan/i.test(label) ? 'list.bullet.clipboard'
        : /read/i.test(label) ? 'eye'
          : /edit/i.test(label) ? 'pencil'
            : /bypass|full|danger|yolo|turbo/i.test(label) ? 'exclamationmark.shield'
              : 'shield'
