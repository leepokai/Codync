import type { Bot, EntryData, ProjectSettings, ProjectSettingsFile } from '../../../shared/models.ts'

/** What an offer notice shows under its text: the two buttons while the bot is still asked about that project, the
 * answer once given, or nothing (a notice that isn't an offer, or one for a project the bot no longer defaults to). */
export type ProjectSettingsOffer = 'ask' | 'on' | 'off' | null

export function offerOf(data: EntryData, bot: Bot | undefined): ProjectSettingsOffer {
  if (!data.projectSettings) return null
  if (data.projectSettingsAnswer) return data.projectSettingsAnswer
  const settings = bot?.projectSettings
  return settings?.project === data.projectSettings && settings.state === 'ask' ? 'ask' : null
}

/** The line an answered offer shows in place of its buttons. */
export const answerLine = (answer: 'on' | 'off') =>
  answer === 'on' ? "Using the project's agent settings" : "Not using the project's agent settings"

/** A file's status as settings show it (an English key for `tr`; none for a status this version doesn't know), and the
 * line under it that says how to fix it. */
export function statusLabel(file: ProjectSettingsFile): { label: string | null; fix: string | null } {
  switch (file.status) {
    case 'linked':
      return { label: 'Linked', fix: null }
    case 'layered':
      return { label: "Under the bot's own", fix: null }
    case 'kept':
      return { label: 'Not used: the bot has its own', fix: null }
    case 'untrusted':
      return { label: "Codex doesn't trust this project yet", fix: "Open the project once with Codex and trust it; Codync then trusts the bot's folder too." }
    case 'failed':
      return { label: "Couldn't link it", fix: null }
    default:
      return { label: null, fix: null }
  }
}

/** `.mcp.json`'s servers as listed: the name, and the one the session runs it as where that differs. */
export const serverLines = (file: ProjectSettingsFile): { name: string; as: string | null }[] =>
  (file.servers ?? []).map((s) => ({ name: s.name, as: s.as !== s.name ? s.as : null }))

/** The categories in the order settings show them, each with its title (an English key for `tr`); any other is Files. */
const CATEGORIES: [string, string][] = [
  ['instructions', 'Instructions'],
  ['settings', 'Settings'],
  ['mcp', 'MCP servers'],
  ['skills', 'Skills'],
  ['agents', 'Subagents'],
  ['commands', 'Commands'],
  ['rules', 'Rules'],
]
const OTHER = 'Files'

/** The statuses a group's summary counts, most problematic last, each with its phrase (`{count}` filled in). */
const SUMMARY: [string, string][] = [
  ['linked', '{count} linked'],
  ['layered', "{count} under the bot's own"],
  ['kept', '{count} not used'],
  ['untrusted', '{count} not trusted'],
  ['failed', "{count} couldn't link"],
]

/** A file the user has something to do about (or that the chat doesn't get as it is). */
const isProblem = (file: ProjectSettingsFile) => file.status === 'kept' || file.status === 'untrusted' || file.status === 'failed' || !!file.error

/** How many of `files` have each status, in [`SUMMARY`]'s order: the phrase and the count (a group's, or a folded
 * agent's). */
export const statusSummary = (files: ProjectSettingsFile[]) =>
  SUMMARY.map(([status, phrase]) => ({ phrase, count: files.filter((f) => f.status === status).length })).filter((s) => s.count > 0)

/** One agent's files of one category, as settings fold them. */
export interface ProjectFileGroup {
  /** `agent:category`, stable across updates, for its fold. */
  id: string
  agent: string
  /** Its title, an English key for `tr`. */
  title: string
  files: ProjectSettingsFile[]
  /** One of its files has a problem: it starts open and its summary stands out. */
  problem: boolean
  /** How many of its files have each status, in [`SUMMARY`]'s order: the phrase and the count. */
  summary: { phrase: string; count: number }[]
}

/** A file's name within its group (`animate`, not `.claude/skills/animate`). */
export const fileName = (file: ProjectSettingsFile) => file.name || file.path

/** Settings offer a filter past 6 files. */
export const offersFilter = (settings: ProjectSettings) => settings.files.length > 6

/** The filter that applies: the typed text, trimmed, while the field shows (none once a few files are left). */
export const activeFilter = (settings: ProjectSettings, typed: string) => (offersFilter(settings) ? typed.trim() : '')

/** The project's files by agent (in the host's order), then category (in [`CATEGORIES`]' order), keeping only the
 * files whose name or path has `filter` (any case) and the groups left with one. */
export function projectFileGroups(settings: ProjectSettings, filter = ''): ProjectFileGroup[] {
  const query = filter.trim().toLowerCase()
  const agents = [...new Set(settings.files.map((f) => f.agent))]
  const rank = (file: ProjectSettingsFile) => {
    const at = CATEGORIES.findIndex(([id]) => id === file.category)
    return at < 0 ? CATEGORIES.length : at
  }
  const groups: ProjectFileGroup[] = []
  for (const agent of agents) {
    for (let at = 0; at <= CATEGORIES.length; at++) {
      const files = settings.files.filter((f) => f.agent === agent && rank(f) === at
        && (!query || fileName(f).toLowerCase().includes(query) || f.path.toLowerCase().includes(query)))
      if (!files.length) continue
      const [category, title] = CATEGORIES[at] ?? ['other', OTHER]
      groups.push({
        id: `${agent}:${category}`,
        agent,
        title,
        files,
        problem: files.some(isProblem),
        summary: statusSummary(files),
      })
    }
  }
  return groups
}
