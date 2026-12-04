import type { BotDraft } from '@shared/models'

/**
 * Swift's `JSONEncoder` with `.prettyPrinted, .sortedKeys, .withoutEscapingSlashes`; nil fields are left out (but
 * `maxThreads: null`, Unlimited, which the iPhone's `ThreadLimit` writes too), and so
 * are fallbacks and Thread settings' threads' agent (they depend on the agents a computer has) and who reaches the bot and the login profile it runs on (those belong to its computer).
 */
export function encodeTemplate(draft: BotDraft): string {
  const {
    id: _id, pinned: _pinned, hidden: _hidden, fallbacks: _fallbacks, selfFallbacks: _selfFallbacks, threadAgent: _threadAgent, threadFallbacks: _threadFallbacks,
    offeredToNetwork: _offered, reachableByAssistants: _reachable, loginProfile: _loginProfile, ...rest
  } = draft
  const sorted = Object.fromEntries(
    Object.entries(rest)
      .filter(([k, v]) => v !== undefined && (v !== null || k === 'maxThreads' || k === 'maxTaskHops'))
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)),
  )
  return JSON.stringify(sorted, null, 2).replace(/^(\s*"(?:[^"\\]|\\.)*"): /gm, '$1 : ')
}
