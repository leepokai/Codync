import { fill } from './fill.ts'
import type { Entry } from './models.ts'

// Groups with bots of several of the user's computers (docs/plans/remote-computers-and-groups/groups.md). One computer
// has the group; the ones whose bots take part show it as a row of their own, read from that one.

/** Whether the computer that has the group can be read from the one this row is on. */
export type GroupReach = 'connecting' | 'here' | 'away' | 'refused'

/** The computer that has a group, on the row of one whose bots take part. */
export interface GroupOwner {
  computer: string
  reach: GroupReach
  /** The group's id there. */
  group: string
}

/** A bot of another computer, by the address a group knows it by. */
export interface RemoteBot {
  id: string
  name: string
  about: string
  avatarColor: string
  avatarShape: string
  computer: string
}

/** One in a group. `asking`: its computer hasn't heard of it yet; `pending`: the user has yet to allow it there. */
export interface RemoteMember extends RemoteBot {
  state: 'asking' | 'pending' | 'allowed'
}

/** One a group could take in (`groupBots`). */
export interface GroupCandidate extends RemoteBot {
  online: boolean
  /** Its computer is a cloud one, whose provider can read what the group says. */
  cloud: boolean
}

const REACHES: readonly GroupReach[] = ['connecting', 'here', 'away', 'refused']
const STATES: readonly RemoteMember['state'][] = ['asking', 'pending', 'allowed']

const remoteBot = (raw: Partial<RemoteBot> & { id: string }): RemoteBot => ({
  id: raw.id,
  name: raw.name || raw.id,
  about: raw.about ?? '',
  avatarColor: raw.avatarColor || 'gray',
  avatarShape: raw.avatarShape || 'blob',
  computer: raw.computer ?? raw.id.slice(raw.id.lastIndexOf('@') + 1),
})

const named = <T extends { id: string }>(raw: unknown): T[] =>
  Array.isArray(raw) ? raw.filter((one): one is T => typeof one?.id === 'string') : []

export function normalizeOwner(raw: unknown): GroupOwner | null {
  const owner = raw as Partial<GroupOwner> | null | undefined
  if (!owner || typeof owner.computer !== 'string') return null
  return { computer: owner.computer, reach: REACHES.includes(owner.reach!) ? owner.reach! : 'connecting', group: owner.group ?? '' }
}

export const normalizeRemoteMembers = (raw: unknown): RemoteMember[] =>
  named<RemoteMember>(raw).map((one) => ({ ...remoteBot(one), state: STATES.includes(one.state) ? one.state : 'asking' }))

export const normalizeCandidates = (raw: unknown): GroupCandidate[] =>
  named<GroupCandidate>(raw).map((one) => ({ ...remoteBot(one), online: one.online === true, cloud: one.cloud === true }))

/** `bots` by the computer they are on, in the order they come. */
export function byComputer<T extends RemoteBot>(bots: T[]): { computer: string; bots: T[] }[] {
  const all = new Map<string, T[]>()
  for (const bot of bots) all.set(bot.computer, [...(all.get(bot.computer) ?? []), bot])
  return [...all].map(([computer, list]) => ({ computer, bots: list }))
}

/** Whether `id` is the address of a bot on another computer (`name@computer`); a bot here has a plain id. */
export const isAddress = (id: string) => id.includes('@')

/** Who is in a group: this computer's bots, then those of others by their address. */
export const everyone = (group: { members: string[]; remoteMembers: { id: string }[] }): string[] =>
  [...group.members, ...group.remoteMembers.map((m) => m.id)]

/** A message that has yet to reach the computer that has its group, or that one refused (`error`). */
export const isUndelivered = (e: Entry) => !!e.data.waitsFor && !e.data.removed && (e.data.status === 'queued' || e.data.status === 'failed')

/** What an undelivered message waits for, or why it didn't go; null for any other. */
export function delivery(e: Entry, tr: (text: string) => string): string | null {
  if (!isUndelivered(e)) return null
  return e.data.error ? tr(e.data.error) : fill(tr('Waits for {computer}'), { computer: e.data.waitsFor! })
}

/** What the member's row says of it. */
export function memberLine({ state, computer }: RemoteMember, tr: (text: string) => string): string {
  const words = { asking: 'Asked once {computer} is back', pending: 'Allow it on {computer}', allowed: 'On {computer}' }
  return fill(tr(words[state]), { computer })
}

/** Why a group another computer has can't be read now; null while it can. */
export function unreadable({ computer, reach }: GroupOwner, tr: (text: string) => string): string | null {
  switch (reach) {
    case 'here': return null
    case 'connecting': return fill(tr('Connecting to {name}…'), { name: computer })
    case 'away': return fill(tr("{computer} has this group and is away. Its messages show again once it's back, and what you write goes then."), { computer })
    case 'refused': return fill(tr("{computer} has this group and doesn't share it now. Update Codync there, and sign in to the same account on both."), { computer })
  }
}
