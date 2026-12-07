import { Icon } from './Icon'
import { agentPaint } from './agent-brands'
import './agent-icon.css'

// Agents' logos by ACP registry id, or by Codync's id for agents outside the registry
// (one-color marks, drawn as a mask over the agent's brand color).
const icons = import.meta.glob<string>('../assets/agents/*.svg', { eager: true, query: '?url', import: 'default' })
const byId = new Map(Object.entries(icons).map(([path, url]) => [path.split('/').pop()!.replace('.svg', ''), url]))

/** Logos that are pictures in their own colors, drawn as they are (iOS: an asset rendered as original; Android:
 * `agentIconIsColor`). */
const pictures = new Set(['doubao'])

export function agentIconURL(registry: string | null | undefined) {
  return registry ? (byId.get(registry) ?? null) : null
}

/**
 * An agent's logo in its official colors (the same in both themes; a black mark turns white in dark mode; a picture
 * in its own), or a generic terminal when it has none.
 */
export function AgentIcon({ registry, size }: { registry?: string | null; size: number }) {
  const url = agentIconURL(registry)
  if (!url) return <Icon name="terminal" size={size * 0.8} scaled={false} color="var(--text)" />
  if (pictures.has(registry!)) return <img alt="" aria-hidden className="agent-icon agent-picture" src={url} width={size} height={size} />
  return <span aria-hidden className="agent-icon" style={{ width: size, height: size, background: agentPaint(registry), WebkitMaskImage: `url("${url}")` }} />
}
