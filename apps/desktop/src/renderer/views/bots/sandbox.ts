import type { BotSandbox, SandboxFolder, SandboxNetwork } from '../../../shared/models.ts'

/** A phrase of the catalog and what fills it: translated first, then filled (`fill`). */
export interface Phrase {
  text: string
  values?: Record<string, string>
}

export interface HoldChoice {
  id: BotSandbox['inEffect']
  label: Phrase
  caption: Phrase
  disabled: boolean
}

/** What may hold the bot, on the agent named `agent`: each choice with what it does, or why it can't be picked. The
 * agent's own is never picked here: it is on or off in the agent. */
export function holdChoices(sandbox: BotSandbox, agent: string): HoldChoice[] {
  const { own, unavailable } = sandbox
  const ownOn = own?.state === 'on'
  const values = { agent }
  const turnOff: Phrase = own?.by === 'mode'
    ? { text: "Change this bot's mode first: in this one, {agent}'s own sandbox is on.", values }
    : { text: "Turn off {agent}'s own sandbox in its settings first.", values }
  const codync = (): Phrase => {
    if (ownOn) return sandbox.hold === 'codync' ? { text: "Used again once {agent}'s own sandbox is off.", values } : turnOff
    if (unavailable) return { text: 'Not available here: {reason}', values: { reason: unavailable.text } }
    return { text: 'Holds the whole agent, its edit tools and MCP servers included. It can change only the folders below.' }
  }
  const choices: HoldChoice[] = [
    { id: 'off', label: { text: 'Off' }, caption: ownOn ? turnOff : { text: 'Can change every file your account can.' }, disabled: ownOn },
    { id: 'codync', label: { text: 'Codync sandbox' }, caption: codync(), disabled: ownOn || (unavailable !== null && sandbox.hold !== 'codync') },
  ]
  if (own) choices.push({ id: 'agent', label: { text: "{agent}'s own sandbox", values }, caption: ownCaption(own, values), disabled: !ownOn })
  return choices
}

function ownCaption(own: NonNullable<BotSandbox['own']>, values: Record<string, string>): Phrase {
  if (own.state === 'unknown') return { text: "Codync couldn't read {agent}'s settings, so it can't tell whether this is on.", values }
  if (own.state === 'off') return { text: 'Off. Turn it on in {agent} to use it.', values }
  return own.by === 'mode'
    ? { text: "In use, from this bot's mode. It holds the commands {agent} runs, not its MCP servers.", values }
    : { text: "In use, from {agent}'s settings. It usually holds only the commands it runs, not its edit tools.", values }
}

/** The switch for threads outside apps start on the bot: always on while Codync's sandbox holds the bot itself. */
export function appIsolation(sandbox: BotSandbox): { on: boolean; locked: boolean; caption: Phrase } {
  const locked = sandbox.inEffect === 'codync'
  const on = locked || sandbox.isolateApps
  const caption = (): Phrase => {
    if (locked) return { text: 'This bot is in the Codync sandbox, so they always are too.' }
    if (!on) return { text: "They can read every file your account can, Codync's sign-in files included." }
    if (sandbox.appsUnavailable) return { text: 'Threads at Auto ask before every action instead: {reason}', values: { reason: sandbox.appsUnavailable } }
    return { text: 'At levels below Allow, they can change only their own folder.' }
  }
  return { on, locked, caption: caption() }
}

const added = (folders: SandboxFolder[]) => folders.filter((f) => f.kind === 'added').map((f) => f.path)

/** The folders the user added once `path` joins them; null when the list has it already. */
export const withFolder = ({ folders }: BotSandbox, path: string) => (folders.some((f) => f.path === path) ? null : [...added(folders), path])

export const withoutFolder = ({ folders }: BotSandbox, path: string) => added(folders).filter((p) => p !== path)

/** Where the bot may connect to, as the Network picker offers it. */
export const networkChoices: readonly { id: SandboxNetwork; label: string }[] = [
  { id: 'open', label: 'Anywhere' },
  { id: 'allowlist', label: 'Allowlist' },
  { id: 'modelOnly', label: 'Model only' },
]

/** What the picked one means, or why this computer can't limit the network. */
export function networkCaption({ network, networkUnavailable }: BotSandbox): Phrase {
  if (networkUnavailable) return { text: 'Not available here: {reason}', values: { reason: networkUnavailable } }
  switch (network) {
    case 'allowlist': return { text: 'Only its model and the domains below. It asks you about any other.' }
    case 'modelOnly': return { text: "Only its model. The commands it runs can't connect anywhere else." }
    default: return { text: 'It can connect anywhere.' }
  }
}

/** The picker can change: the computer can limit the network, or the bot is already limited and can be let go. */
export const networkPicks = ({ network, networkUnavailable }: BotSandbox) => !networkUnavailable || (network ?? 'open') !== 'open'

/** `list` with `item` at its end; null when it has it already. */
export const withItem = <T,>(list: readonly T[] | undefined, item: T) => (list?.includes(item) ? null : [...(list ?? []), item])

/** A typed port the host takes (1024 to 65535); null for anything else. */
export function typedPort(text: string): number | null {
  const port = /^\d{4,5}$/.test(text.trim()) ? Number(text) : 0
  return port >= 1024 && port <= 65_535 ? port : null
}
