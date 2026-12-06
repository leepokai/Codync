import { Icon } from './Icon'
import { agentBrand } from './agent-brands'
import './agent-icon.css'

// Agents' logos by ACP registry id, or by Codync's id for agents outside the registry
// (one-color marks, drawn as a mask over the agent's brand color).
const icons = import.meta.glob<string>('../assets/agents/*.svg', { eager: true, query: '?url', import: 'default' })
const byId = new Map(Object.entries(icons).map(([path, url]) => [path.split('/').pop()!.replace('.svg', ''), url]))

export function agentIconURL(registry: string | null | undefined) {
  return registry ? (byId.get(registry) ?? null) : null
}

/** The agent's brand paint for CSS (a color or a gradient); ink (black, white in dark mode) for a black-and-white mark. */
export function agentTint(registry: string | null | undefined) {
  const brand = agentBrand(registry)
  return brand?.gradient ?? brand?.color ?? 'var(--text)'
}

/** One solid brand color, for a canvas (a gradient's middle); ink for a black-and-white mark. */
export function agentSolid(registry: string | null | undefined, dark: boolean) {
  return agentBrand(registry)?.color ?? (dark ? '#FFFFFF' : '#000000')
}

/**
 * An agent's logo in its official colors (the same in both themes; a black mark turns white in dark mode), or a
 * generic terminal when it has none.
 */
export function AgentIcon({ registry, size }: { registry?: string | null; size: number }) {
  const url = agentIconURL(registry)
  if (!url) return <Icon name="terminal" size={size * 0.8} scaled={false} color="var(--text)" />
  return <span aria-hidden className="agent-icon" style={{ width: size, height: size, background: agentTint(registry), WebkitMaskImage: `url("${url}")` }} />
}
