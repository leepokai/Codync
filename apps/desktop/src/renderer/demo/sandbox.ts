import type { Bot, BotSandbox, SandboxChange } from '@shared/models'

/** A demo bot's Sandbox setting, off as every bot starts. Codex's own sandbox is on in the modes the demo's bots use. */
export function demoSandbox(bot: Pick<Bot, 'backend' | 'cwd' | 'projects'>): BotSandbox {
  const ownOn = bot.backend === 'codex'
  return {
    hold: 'off', isolateApps: true, inEffect: ownOn ? 'agent' : 'off',
    own: ownOn ? { state: 'on', by: 'mode' } : { state: 'off' },
    unavailable: null, appsUnavailable: null, network: 'open', domains: [], localPorts: [], networkUnavailable: null,
    folders: [{ path: bot.cwd, kind: 'own' }, ...bot.projects.map((path) => ({ path, kind: 'project' as const }))],
  }
}

/** `sandbox` after the user's change, as the host's `setBotSandbox` answers it. */
export function changedSandbox(sandbox: BotSandbox, { writable, ...change }: SandboxChange): BotSandbox {
  const folders = writable
    ? [...sandbox.folders.filter((f) => f.kind !== 'added'), ...writable.map((path) => ({ path, kind: 'added' as const }))]
    : sandbox.folders
  const next = { ...sandbox, ...change, folders }
  return { ...next, inEffect: sandbox.own?.state === 'on' ? 'agent' : next.hold }
}
