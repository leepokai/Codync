import { clockTime } from '../../shared/clock-time.ts'
import { fill } from '../../shared/fill.ts'

/**
 * The bot's other computers, as the home host's `botComputers` lists them (host/src/remote_work/bot_computers.rs): what
 * each lets the bot do, what it asked for and waits on, what it runs there. The grants live on those computers; this
 * app only shows the rows and sends the toggle that moved (`setBotComputer`), and the host works out the rest.
 */

/** Whether a computer can serve remote work, as far as the home computer knows. */
export type Reach = 'ready' | 'tooOld' | 'away'

/** Whether the bot's commands there run in that computer's sandbox: on unless the user turned it off there. */
export type Sandbox = 'on' | 'off'

/** Whether that computer can run the sandbox at all (an older one doesn't say, and can't take the switch). */
export type SandboxSupport = 'full' | 'partial' | 'unsupported'

/** What a computer lets the bot do there, or what the bot asked it for. */
export interface Allowed {
  files: boolean
  shell: boolean
  screen: boolean
  sandbox: Sandbox
  folders: string[]
}

/** One of the bot's background commands there. */
export interface RemoteJob {
  job: string
  command: string
  cwd: string
  running: boolean
  started: number
  exitCode: number | null
}

export interface ComputerRow {
  /** The name a tool's `computer` takes (`vps`, or `vps.home` where two networks have one). */
  computer: string
  computerId: string
  online: boolean
  reach: Reach
  allowed: Allowed | null
  pending: Allowed | null
  /** That computer's screen can be used now (its own Computer access is set up). */
  computerUse: boolean
  sandboxSupport: SandboxSupport | null
  /** What its sandbox doesn't hold there, or why it can't run one (the host's words). */
  sandboxGaps: string
  os: string
  version: string
  /** When it last answered (ms), 0 never. */
  answeredAt: number
  jobs: RemoteJob[]
}

export interface BotComputers {
  /** This computer is in a network: without one there are no other computers to list. */
  inNetwork: boolean
  /** This computer is a cloud computer, as it says; the account's own list says it too. */
  cloud: boolean
  computers: ComputerRow[]
}

/** The three toggles of a row. */
export type Grant = 'files' | 'shell' | 'screen'

/** What `setBotComputer` is sent besides the bot: the computer and only what changes; the host keeps the rest. */
export interface ComputerChange {
  computer: string
  on: boolean
  files?: boolean
  shell?: boolean
  screen?: boolean
  sandbox?: Sandbox
  folders?: string[]
}

const record = (raw: unknown): Record<string, unknown> => (raw && typeof raw === 'object' && !Array.isArray(raw) ? raw as Record<string, unknown> : {})
const text = (raw: unknown) => (typeof raw === 'string' ? raw : '')
const number = (raw: unknown) => (typeof raw === 'number' && Number.isFinite(raw) ? raw : 0)
/** The strings of a list from the host; anything else in it is left out. */
export const strings = (raw: unknown): string[] => (Array.isArray(raw) ? raw.filter((f): f is string => typeof f === 'string') : [])

function parseAllowed(raw: unknown): Allowed | null {
  if (!raw || typeof raw !== 'object') return null
  const a = record(raw)
  return {
    files: a.files === true,
    shell: a.shell === true,
    screen: a.screen === true,
    // Left out by an older computer, which always sandboxes where it can.
    sandbox: a.sandbox === 'off' ? 'off' : 'on',
    folders: strings(a.folders),
  }
}

/** A row's jobs, read defensively: a remote that answered nothing (or something else) lists none. */
function parseJobs(raw: unknown): RemoteJob[] {
  if (!Array.isArray(raw)) return []
  return raw.flatMap((j) => {
    const job = record(j)
    if (typeof job.job !== 'string') return []
    return [{
      job: job.job,
      command: text(job.command),
      cwd: text(job.cwd),
      running: job.running === true,
      started: number(job.started),
      exitCode: typeof job.exitCode === 'number' ? job.exitCode : null,
    }]
  })
}

const REACHES: Reach[] = ['ready', 'tooOld', 'away']
const SUPPORTS: SandboxSupport[] = ['full', 'partial', 'unsupported']

/** `botComputers`' answer (also `setBotComputer`'s); a row without a name is left out. */
export function parseBotComputers(raw: unknown): BotComputers {
  const answer = record(raw)
  const rows = Array.isArray(answer.computers) ? answer.computers : []
  return {
    inNetwork: answer.inNetwork === true,
    cloud: answer.cloud === true,
    computers: rows.flatMap((r) => {
      const row = record(r)
      if (typeof row.computer !== 'string' || !row.computer) return []
      return [{
        computer: row.computer,
        computerId: text(row.computerId),
        online: row.online === true,
        reach: REACHES.includes(row.reach as Reach) ? row.reach as Reach : 'away',
        allowed: parseAllowed(row.allowed),
        pending: parseAllowed(row.pending),
        computerUse: row.computerUse === true,
        sandboxSupport: SUPPORTS.includes(row.sandboxSupport as SandboxSupport) ? row.sandboxSupport as SandboxSupport : null,
        sandboxGaps: text(row.sandboxGaps),
        os: text(row.os),
        version: text(row.version),
        answeredAt: number(row.answeredAt),
        jobs: parseJobs(row.jobs),
      }]
    }),
  }
}

/** The grant the row's toggles show: what it waits for while it waits, else what it has. */
export const shownGrant = (row: ComputerRow): Allowed | null => row.pending ?? row.allowed

/** The row's switch: on while the computer allows the bot something, or the bot asked it to. */
export const isOn = (row: ComputerRow) => shownGrant(row) !== null

/** How a row stands, in the order that decides what it shows. */
export type RowState = 'tooOld' | 'away' | 'waiting' | 'ready'

export function rowState(row: ComputerRow): RowState {
  if (row.reach === 'tooOld') return 'tooOld'
  if (row.reach === 'away' || !row.online) return 'away'
  return row.pending ? 'waiting' : 'ready'
}

/** Whether the row's toggles, folders and jobs take a change now: it answers and serves remote work. */
export const canChange = (row: ComputerRow) => {
  const state = rowState(row)
  return state === 'ready' || state === 'waiting'
}

type Translate = (text: string) => string

/** What to know before a bot on cloud computer `home` gets access to another computer, in the words of that computer's
 * own Allow card; `provider`: who runs it, when the account's list says. */
export const cloudWarning = (home: string, provider: string | undefined, tr: Translate) =>
  provider
    ? fill(tr('{computer} is a cloud computer at {provider}. {provider} could use this access too, not only your bot: allow it only if you trust them.'), { computer: home, provider })
    : fill(tr('{computer} is a cloud computer. Its provider could use this access too, not only your bot: allow it only if you trust them.'), { computer: home })

/** Whether a change asks that computer for more: a toggle turned on, or its sandbox off. (Adding a folder asks in its own
 * dialog, which carries the warning.) */
export const asksMore = (change: ComputerChange) => !!(change.files || change.shell || change.screen) || change.sandbox === 'off'

/** The row's status beside its name: Online, Away since 09:12 (Away when it never answered), or why it can't serve. */
export function rowStatus(row: ComputerRow, tr: Translate, now: number): string {
  switch (rowState(row)) {
    case 'tooOld':
      return fill(tr('Codync on {computer} is too old for this'), { computer: row.computer })
    case 'away':
      return row.answeredAt > 0 ? fill(tr('Away since {time}'), { time: clockTime(row.answeredAt, now) }) : tr('Away')
    case 'waiting':
    case 'ready':
      return tr('Online')
  }
}

/** The switch turned on (with the folders picked: Files on) or off (every grant there given up). */
export const switchChange = (row: ComputerRow, on: boolean, folders: string[] = []): ComputerChange =>
  on ? { computer: row.computer, on: true, files: true, folders } : { computer: row.computer, on: false }

/** One toggle moved: only that one is sent. Shell turning Files on, and Files off taking Shell along, are the host's. */
export const toggleChange = (row: ComputerRow, grant: Grant, on: boolean): ComputerChange => ({ computer: row.computer, on: true, [grant]: on })

/** Whether the row shows the Sandbox switch: Shell is on and that computer can run the sandbox and says so. */
export const hasSandboxSwitch = (row: ComputerRow) =>
  (shownGrant(row)?.shell ?? false) && (row.sandboxSupport === 'full' || row.sandboxSupport === 'partial')

/** The Sandbox switch moved: off waits for Allow on that computer, back on applies at once (the host decides). */
export const sandboxChange = (row: ComputerRow, on: boolean): ComputerChange => ({ computer: row.computer, on: true, sandbox: on ? 'on' : 'off' })

/** The folders with `folder` added (once) or taken out, as the whole list the host keeps. */
export function foldersChange(row: ComputerRow, folder: string, add: boolean): ComputerChange {
  const now = shownGrant(row)?.folders ?? []
  const folders = add ? (now.includes(folder) ? now : [...now, folder]) : now.filter((f) => f !== folder)
  return { computer: row.computer, on: true, folders }
}

/** A path typed for a folder on that computer: trimmed, and only a full one (`/srv/app`, `C:\work`, `C:/work`); that
 * computer takes no `~/app`, which its shell alone would expand. */
export function typedFolder(input: string): string | null {
  const path = input.trim()
  return /^(\/|[A-Za-z]:[\\/])/.test(path) ? path : null
}

/** The computers a new thread's folder may be on besides the bot's own: those that let it read files there. */
export const folderComputers = (view: BotComputers | null): ComputerRow[] =>
  (view?.computers ?? []).filter((row) => row.allowed?.files && row.allowed.folders.length > 0)

/** A folder on another computer as the agent reads it: `vps:/srv/app`. */
export const remotePlace = (computer: string, path: string) => `${computer}:${path}`

/** Inside a granted folder (`roots`), one folder up from `path`: null back at the granted folders' list, which is where
 * a granted folder itself goes up to (nothing above it may be listed). */
export function remoteParent(path: string, roots: string[]): string | null {
  if (roots.includes(path)) return null
  const cut = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\'))
  const parent = cut > 0 ? path.slice(0, cut) : null
  return parent && roots.some((root) => parent === root || parent.startsWith(`${root}/`) || parent.startsWith(`${root}\\`)) ? parent : null
}
