import type { Bot, EntryData, ProjectSettingsFile } from '../../../shared/models.ts'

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
