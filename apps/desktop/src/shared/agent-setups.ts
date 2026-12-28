// The host's installs (host/src/agent/term/setups.rs): an agent's install, or Codync's Node.js, runs on the computer
// on its own, so the apps show where it stands beside the agent and attach to its terminal whenever it is opened.

export type AgentSetupState = 'running' | 'needsInput' | 'done' | 'failed'

export interface AgentSetup {
  /** Empty for Codync's Node.js, which belongs to the computer. */
  backend: string
  step: 'install' | 'node'
  /** The terminal to attach to. */
  term: string
  /** What it runs, for the user to read. */
  command: string
  state: AgentSetupState
  code: number | null
  /** Seconds since it started, when the host said so. */
  elapsed: number
}

const STATES: readonly AgentSetupState[] = ['running', 'needsInput', 'done', 'failed']

/** The `agentSetups` of a hello or event; what this app can't read is left out. */
export function parseAgentSetups(raw: unknown): AgentSetup[] {
  if (!Array.isArray(raw)) return []
  return raw.flatMap((s: Partial<AgentSetup> | null) => {
    if (!s || typeof s.term !== 'string' || typeof s.backend !== 'string' || !STATES.includes(s.state as AgentSetupState)) return []
    if (s.step !== 'install' && s.step !== 'node') return []
    return [{ backend: s.backend, step: s.step, term: s.term, command: typeof s.command === 'string' ? s.command : '', state: s.state as AgentSetupState, code: typeof s.code === 'number' ? s.code : null, elapsed: typeof s.elapsed === 'number' ? s.elapsed : 0 }]
  })
}

/** The latest run of `step` for `backend` (none for Node.js), if the host has one. */
export function setupFor(setups: readonly AgentSetup[], backend: string, step: 'install' | 'node'): AgentSetup | null {
  const id = step === 'node' ? '' : backend
  return setups.findLast((s) => s.step === step && s.backend === id) ?? null
}

/** Still going: running, or stopped at a question. */
export const isLive = (setup: AgentSetup | null | undefined) => setup?.state === 'running' || setup?.state === 'needsInput'

/** An install's state as the agent's card and step rows say it; null once it is neither going nor failed. */
export function setupStatus(setup: AgentSetup | null | undefined): string | null {
  switch (setup?.state) {
    case 'running':
      return 'Installing…'
    case 'needsInput':
      return 'Needs your input'
    case 'failed':
      return "Couldn't install"
    default:
      return null
  }
}

/** The run an install sheet opens on: one still going, or one that failed (its log and Try again). A finished run
 *  makes way for a new one, since the agent was opened to install it again. */
export const runToOpen = (setup: AgentSetup | null | undefined) => (isLive(setup) || setup?.state === 'failed' ? setup ?? null : null)

/** Runs that just ended or wait for the user: each `prev` run that changed into one of them. */
export function changedToNotice(prev: readonly AgentSetup[], next: readonly AgentSetup[]): AgentSetup[] {
  return next.filter((s) => s.state !== 'running' && prev.find((p) => p.term === s.term)?.state !== s.state)
}
