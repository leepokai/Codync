import { chatRun, type Login } from './fallbacks.ts'
import type { Bot } from './models.ts'

/**
 * A bot's agent, login and model as one string: `Codex->gpt-5.3-codex`, or
 * `OpenCode->Work->opendesign/deepseek-v4.1-flash-eco` for a bot on a login profile. Null when there is nothing to
 * name: a custom command has no model of its own, and a bot with no model set has no path either.
 */
export function modelPath(backend: string, model: string | null, agentName?: string | null, loginName?: string | null): string | null {
  if (backend === 'custom' || !model?.trim()) return null
  const agent = agentName?.trim() || backend
  const login = loginName?.trim()
  return [agent, ...(login ? [login] : []), model.trim()].join('->')
}

/** The agents a computer lists, as far as naming a login profile needs them. */
type ProfileNames = ReadonlyArray<{ id: string; loginProfiles?: { id: string; name: string | null }[] | null }>

/**
 * The name of the login profile a bot runs on, when it picks one and the computer has named it. The computer's own
 * login adds nothing, and an unnamed profile is left out (its id is a uuid, which would read as noise).
 */
export function loginNameOf(backends: ProfileNames, login: Login): string | null {
  if (!login.loginProfile) return null
  const profile = backends.find((b) => b.id === login.backend)?.loginProfiles?.find((p) => p.id === login.loginProfile)
  return profile?.name?.trim() || null
}

/**
 * Lines of a hover tip, blank ones left out, so a bot without a model keeps a one-line tip. A line feed is a line
 * break in a `title` attribute, the app's own tooltip.
 */
export function hoverTip(lines: (string | null | undefined)[]): string {
  return lines.filter((line): line is string => !!line && !!line.trim()).join('\n')
}

/**
 * A roster row's hover tip: `heading` (the name the row truncates), then the agent, login and model the bot answers
 * on now (`chatRun`: a fallback's step while one answers, as the row's logo follows `runningAgent`).
 */
export function rosterTip(bot: Bot, heading: string, backends: ProfileNames, agentName: (backend: string) => string): string {
  const { login, model } = chatRun(bot)
  return hoverTip([heading, modelPath(login.backend, model.id, agentName(login.backend), loginNameOf(backends, login))])
}
