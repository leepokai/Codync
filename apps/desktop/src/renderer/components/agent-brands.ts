/**
 * Agents' official brand colors by ACP registry id (docs/design/visual-language.md#agent-logos). The registry's
 * logos are one-color marks, painted with these; `color` is the brand's main color, `gradient` its multi-color mark
 * (`color` is then the gradient's middle, for places that take one color). An agent missing here has a black mark,
 * drawn in ink: black, white in dark mode. Kept in step with iOS `AgentBrand` and Android `AGENT_BRANDS` (`tools/repo-lint.mjs`
 * checks the three tables agree).
 */
export type AgentBrand = { color: string; gradient?: string }

const brands: Record<string, AgentBrand> = {
  'claude-acp': { color: '#D97757' },
  gemini: { color: '#9178C7', gradient: 'linear-gradient(to top right, #4796E3, #9178C7, #C96673)' },
  'antigravity-acp': { color: '#4285F5' },
  'mistral-vibe': { color: '#FA520F', gradient: 'linear-gradient(to bottom, #FFD800, #FFAF00, #FF8205, #FA500F, #E10500)' },
  'qwen-code': { color: '#615CED' },
  'amp-acp': { color: '#F34E3F' },
  kiro: { color: '#9046FF' },
  dsh: { color: '#4D6BFE' },
  'cortex-code': { color: '#29B5E8' },
  omp: { color: '#9B4DFF', gradient: 'linear-gradient(to bottom right, #ED4ABF, #9B4DFF, #5AD8E6)' },
  'minimax-code': { color: '#F23F5D', gradient: 'linear-gradient(to right, #E2167E, #FE603C)' },
  junie: { color: '#47E054' },
  'codebuddy-code': { color: '#6C4DFF', gradient: 'linear-gradient(to top left, #2EA99D, #6C4DFF)' },
  poolside: { color: '#4137FF' },
}

/** Logos that are pictures in their own colors, drawn as they are, not masked (iOS: an asset rendered as original;
 * Android: `agentIconIsColor`). A test checks this is exactly the logos with a fill other than black or white. */
export const pictures: ReadonlySet<string> = new Set(['codebuddy-code', 'doubao', 'workbuddy'])

export const isAgentPicture = (registry: string | null | undefined) => !!registry && pictures.has(registry)

export const agentBrand = (registry: string | null | undefined): AgentBrand | null => (registry ? (brands[registry] ?? null) : null)

/** The agent's paint for CSS (its color or gradient); ink (`--text`) for a black mark. */
export function agentPaint(registry: string | null | undefined) {
  const brand = agentBrand(registry)
  return brand?.gradient ?? brand?.color ?? 'var(--text)'
}

/** One solid color, for a canvas (a gradient's middle); ink for a black mark: black, white in dark mode. */
export const agentSolid = (registry: string | null | undefined, dark: boolean) => agentBrand(registry)?.color ?? (dark ? '#FFFFFF' : '#000000')
