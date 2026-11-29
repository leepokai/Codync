// What the install sheet says (views/marketplace/InstallSheet.tsx): one phase from what the host and the terminal
// told this app, and its words. The iPhone and Android apps say the same (InstallSheet.swift, InstallSheet.kt); the
// terminal app shows only a row status and a toast (host/src/tui/app/setups.rs).

import type { AgentSetupState } from './agent-setups'

export type InstallPhase = 'preparing' | 'installing' | 'needsInput' | 'done' | 'failed'

/**
 * `error`: it couldn't start or the terminal is gone; `exitCode`: how it ended; `state`: the host's word on it;
 * `printed`: the installer printed something past its command line.
 */
export function installPhase({ error, exitCode, state, printed }: { error: string | null; exitCode: number | null; state: AgentSetupState | null; printed: boolean }): InstallPhase {
  if (error) return 'failed'
  if (exitCode !== null) return exitCode === 0 ? 'done' : 'failed'
  if (state === 'needsInput') return 'needsInput'
  if (state === 'done') return 'done'
  if (state === 'failed') return 'failed'
  return printed ? 'installing' : 'preparing'
}

/**
 * The status line's title and the sentence under it, as phrases of the shared catalogs (`{name}` the agent,
 * `{computer}` the computer, `{code}` the exit code): translate each, then fill it. `error` is the host's own words.
 */
/** Still going: keys reach the installer, and it can be stopped. */
export const isLivePhase = (phase: InstallPhase) => phase === 'preparing' || phase === 'installing' || phase === 'needsInput'

export function installTexts(phase: InstallPhase, { code, error }: { code: number | null; error?: string | null }): { title: string; detail: string; raw?: string } {
  switch (phase) {
    case 'preparing':
      return { title: 'Preparing…', detail: 'Getting the installer ready on {computer}.' }
    case 'installing':
      return { title: 'Installing…', detail: 'It keeps going on {computer} if you close this.' }
    case 'needsInput':
      return { title: 'Needs your input', detail: 'The installer is asking something. Answer it in Details.' }
    case 'done':
      return { title: 'Installed', detail: '{name} is ready on {computer}.' }
    case 'failed':
      if (error) return { title: "Couldn't install", detail: '', raw: error }
      return { title: "Couldn't install", detail: code !== null && code !== 0 ? 'It stopped with error {code}. The log is in Details.' : 'It stopped. The log is in Details.' }
  }
}
