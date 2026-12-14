import type { Limit } from './limits'

/** This computer's networks of the user's computers (codync-network), as the host describes them. */

export type NetworkRole = 'owner' | 'admin' | 'member'

/** A computer in one of this computer's networks, as last heard. */
export interface NetworkComputer {
  name: string
  role: NetworkRole
  /** This computer. */
  me: boolean
  online: boolean
  /** The bots it offers, by address name and display name. */
  agents: { id: string; name: string; kind?: string; address?: string; avatarColor?: string; avatarShape?: string }[]
  /** What this computer may do to it; the host decides. */
  canRemove: boolean
  canPromote: boolean
}

/** Who on a network's other computers may message this computer's bots; `*` matches any. The first match decides. */
export interface NetworkRule {
  fromComputer: string
  fromAgent: string
  toAgent: string
  /** What the sender may have a bot here do, the most trusted first; `auto` and `ask` are ceilings on how the bot works for it. */
  access: 'allow' | 'auto' | 'ask' | 'deny'
}

/** One network this computer is in. */
export interface Network {
  /** What the host calls it in `network` arguments. */
  id: string
  /** The network's own id, the same on every computer in it; absent on hosts before 2.29.0. */
  key?: string
  /** What the user calls it (`home`). */
  name: string
  /** This computer's name and role there. */
  computer: string
  role: NetworkRole
  /** What this computer may do there; the host decides. */
  canInvite: boolean
  canRecover: boolean
  /** `public`, `private` or a relay URL. */
  connector: string
  computers: NetworkComputer[]
  rules: NetworkRule[]
  /** What a computer no rule matches gets; absent on hosts before 2.49.0, which let it in at allow. */
  defaultAccess?: NetworkRule['access']
}

/** A coding agent's session on this computer with a Network address (`codync-host mcp network`). */
export interface NetworkSession {
  /** What bots and other agents message it at. */
  address: string
  /** The agent's own title for it; display only. */
  title?: string | null
  /** The agent (`claude-code`, `codex`…); a newer host may send one this app doesn't know. */
  kind: string
  /** The ACP registry id of its logo, when it has one. */
  registry?: string | null
  /** How it gets its mail: `pull` (it checks), later `turn` and `push`; unknown ones show nothing. */
  tier: string
  /** Whether its agent runs now; absent where nothing can tell. A newer host may send a state this app doesn't know. */
  state?: 'working' | 'idle' | 'online' | 'offline' | (string & {}) | null
  /** Running now, as far as the host can tell. */
  runs?: boolean
  /** The levels a rule to it can take, as the host decides (Allow and Deny). */
  levels?: NetworkRule['access'][]
  /** Folded under the older ones: neither running nor called in the last day. The host lists running ones first, then the most recent. */
  older?: boolean
  /** Its last call (Unix ms). */
  seen?: number
}

/** `networkView`, the `network` event and the stream's hello: this computer's networks, the default first, and cloud assistants. */
/** A peer computer's offered Codync bots available to pull into a Shared Space. */
export interface RemoteBotGroup {
  computer: string
  online: boolean
  bots: import('./models').RemoteMember[]
}

/** Peer bots a group picker may offer. An older host has no shared spaces, so the picker stays local. */
export function remoteBotsForGroup(
  sharedSpaces: boolean | undefined,
  network: NetworkView | null,
  existing: import('./models').RemoteMember[] = [],
): RemoteBotGroup[] {
  if (sharedSpaces !== true) return []
  return remoteBotGroups(network, existing)
}

/** Extracts peer computers' offered Codync bots from `NetworkView`, grouped by computer. */
export function remoteBotGroups(network: NetworkView | null, existing: import('./models').RemoteMember[] = []): RemoteBotGroup[] {
  const byComputer = new Map<string, RemoteBotGroup>()
  const seen = new Set<string>()
  const networks = network?.networks ?? []
  const several = networks.length > 1
  for (const net of networks) {
    for (const comp of net.computers) {
      if (comp.me) continue
      for (const agent of comp.agents) {
        if (agent.kind && agent.kind !== 'codync') continue
        const address = agent.address ?? (several && net.name ? `${agent.id}@${comp.name}.${net.name}` : `${agent.id}@${comp.name}`)
        const key = address.toLowerCase()
        if (seen.has(key)) continue
        seen.add(key)
        let group = byComputer.get(comp.name)
        if (!group) {
          group = { computer: comp.name, online: comp.online, bots: [] }
          byComputer.set(comp.name, group)
        } else if (comp.online) {
          group.online = true
        }
        group.bots.push({
          address,
          name: agent.name || agent.id,
          computer: comp.name,
          avatarColor: agent.avatarColor ?? 'blue',
          avatarShape: agent.avatarShape ?? 'blob',
        })
      }
    }
  }
  for (const member of existing) {
    const key = member.address.toLowerCase()
    if (seen.has(key)) continue
    seen.add(key)
    const comp = member.computer || 'Remote'
    let group = byComputer.get(comp)
    if (!group) {
      group = { computer: comp, online: false, bots: [] }
      byComputer.set(comp, group)
    }
    group.bots.push(member)
  }
  return [...byComputer.values()]
}

export interface NetworkView {
  joined: boolean
  networks: Network[]
  /** This computer's coding agents' sessions; absent on hosts before them. */
  sessions?: NetworkSession[]
  /** The computer's limit on a session's wakes by push (`setSessionWakes`); absent on hosts before it. */
  sessionWakes?: Limit
  assistants: boolean
  /** Cloud assistants can reach this computer at all: it's in a Codync account. */
  assistantsAvailable: boolean
  /** The account's cloud assistant apps; absent on hosts before them. */
  cloudAssistants?: CloudAssistant[]
  /** The computer's access rules, grouped (cloud assistants, sessions, apps, each network's computers); absent on hosts before them. */
  accessRules?: AccessGroup[]
}

/** One scale for every sender, least first: `read` lists and reads only; `ask` and `auto` are ceilings on how a bot works for it. */
export type AccessLevel = 'deny' | 'read' | 'ask' | 'auto' | 'allow'

/** One row of the access rules: the first that matches decides. */
export interface AccessRow {
  /** `cloud:*`, `cloud:<clientId>`, `session:*`, `session:<address>`, `app:<id>`, or `<agent>@<computer>` / `*` with its network. */
  from: string
  /** A bot's id or address, a session's address, or `*`. */
  to: string
  access: AccessLevel
  /** Another computer's row: its network's id. */
  network?: string
  /** The levels it can take, as the host decides (a row to a session's mailbox: deny or delivered). */
  levels?: AccessLevel[]
  /** Whom `from` names, as the apps show it (`chatgpt@cloud`, an app's name). */
  label?: string | null
  /** The bot `to` names. */
  toLabel?: string | null
  /** A group's catch-all at its kind's default: no rule of the user's. */
  default?: boolean
}

/** One group of the access rules; a newer host may send a kind this app doesn't know, which it skips. */
export interface AccessGroup {
  kind: 'cloud' | 'session' | 'app' | 'computer' | (string & {})
  /** The levels a new row of it can take. */
  levels: AccessLevel[]
  rows: AccessRow[]
  /** A network's computers: which network. */
  network?: string
  name?: string
  defaultAccess?: AccessLevel
}

/** One of the account's cloud assistant apps (ChatGPT, Claude, …), the same on every computer. */
export interface CloudAssistant {
  /** Its OAuth client, as the cloud names it. */
  clientId: string
  /** Its address name: `chatgpt` is `chatgpt@cloud`. */
  address: string
  /** Its name, always shown beside its domain (the label is its own claim, the domain isn't). */
  label: string
  domain: string | null
  /** Its last call (Unix ms). */
  lastSeenAt: number
  /** Letters waiting for it on this computer (a count, never their text); absent on hosts before mailboxes. */
  unread?: number
}

/** The recovery code of a network just made, kept until the user says they saved it. */
export interface RecoveryCode {
  code: string
  /** The network's name, and this computer's name in it. */
  network: string
  computer: string
}
