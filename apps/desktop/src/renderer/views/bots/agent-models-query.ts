/**
 * Pure request helpers for `useAgentModels`, kept separate from React/store imports
 * so Node unit tests can exercise them directly. `profile` is already normalized: `null` is the default login.
 */
export function normalizeLoginProfile(loginProfile?: string | null): string | null {
  return loginProfile || null
}

/** `refresh` asks the computer to read the list from the agent again instead of answering with the one it kept.
 *  `botId` asks for permission choices that depend on that bot (Antigravity's Turbo). */
export function agentModelsRequest(backend: string, profile: string | null, refresh = false, botId?: string | null): { backend: string; loginProfile?: string; refresh?: true; botId?: string } {
  return { backend, ...(profile ? { loginProfile: profile } : {}), ...(refresh ? { refresh: true as const } : {}), ...(botId ? { botId } : {}) }
}
