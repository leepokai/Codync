/**
 * Pure request and catalog resolution helpers for `useAgentModels`, kept separate from React/store imports
 * so Node unit tests can exercise them directly. `profile` is already normalized: `null` is the default login.
 */
import type { AgentModels } from '../../../shared/agent-models.ts'

/** Antigravity's Turbo, its official launch flag, which the host offers per bot under the id of a mode that never
 *  asks. Antigravity's own list never has that id. */
const TURBO_ID = 'bypassPermissions'

export interface ScopedAgentModels {
  key: string
  catalog: AgentModels
}

export function normalizeLoginProfile(loginProfile?: string | null): string | null {
  return loginProfile || null
}

/** Collision-free identity key for the active bot-scoped `agentModels` request. */
export function agentModelsScopeKey(
  computerId: string,
  backend: string,
  profile: string | null,
  botId?: string | null,
): string {
  return JSON.stringify([computerId, backend, profile, botId ?? null])
}

/**
 * Resolve the display catalog (models, fast mode, etc.) and the permission-mode catalog for a hook call.
 * - `catalog` prefers the live shared cache so model updates from host events show through even when a scoped call exists.
 * - `modeCatalog` is the live shared list with the bot-scoped answer's Turbo (matching `scopeKey`) added, so the agent's
 *   own modes stay current and Turbo reaches the permission menu without entering the shared cache.
 */
export function resolveAgentModelsCatalogs(
  shared: AgentModels | null,
  scoped: ScopedAgentModels | null,
  scopeKey: string,
  botId?: string | null,
): { catalog: AgentModels | null; modeCatalog: AgentModels | null } {
  const matched = botId && scoped && scoped.key === scopeKey ? scoped.catalog : null
  return {
    catalog: shared ?? matched,
    modeCatalog: shared ? withTurbo(shared, matched) : matched,
  }
}

/** `shared` with `scoped`'s Turbo entry where `shared` lacks it. */
function withTurbo(shared: AgentModels, scoped: AgentModels | null): AgentModels {
  const turbo = scoped?.modes?.find((m) => m.id === TURBO_ID)
  if (!turbo || shared.modes?.some((m) => m.id === TURBO_ID)) return shared
  return { ...shared, modes: [...(shared.modes ?? []), turbo] }
}

/** Older hosts ignore `botId` and return the shared list (no Turbo): keep those in the shared cache too. Another agent's
 *  bot-scoped list is its shared one. */
export function shouldKeepSharedModels(backend: string, response: AgentModels): boolean {
  return backend !== 'antigravity' || !response.modes?.some((m) => m.id === TURBO_ID)
}

/** `refresh` asks the computer to read the list from the agent again instead of answering with the one it kept.
 *  `botId` asks for permission choices that depend on that bot (Antigravity's Turbo). */
export function agentModelsRequest(backend: string, profile: string | null, refresh = false, botId?: string | null): { backend: string; loginProfile?: string; refresh?: true; botId?: string } {
  return { backend, ...(profile ? { loginProfile: profile } : {}), ...(refresh ? { refresh: true as const } : {}), ...(botId ? { botId } : {}) }
}
