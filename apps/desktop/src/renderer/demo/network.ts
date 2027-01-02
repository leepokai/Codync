import type { GroupCandidate } from '@shared/groups-across'
import type { AccessGroup, AccessLevel, AccessRow, Network, NetworkComputer, NetworkRule, NetworkView } from '@shared/network'
import { macBook, macMini, type DemoComputer } from './story'
import { demoOnly } from './notice'

// The demo's codync-network: one `home` network of three computers, the MacBook Pro (owner, the app's own), the
// Mac mini it manages over SSH (admin) and a Linux build box that's away. Each computer holds its own copy (same
// `key`), so the Network page shows the network once, with a rules list per computer the app manages. Rules, access
// rules, promotions and the session limit change in memory; what needs another real computer shows the demo notice.

const KEY = 'demo-network-home'
const BOOK = 'macbook-pro'
const MINI = 'mac-mini'

/** The Linux box: in the network, not managed by the app, so only its row and bots show. */
const linuxBox: NetworkComputer = {
  name: 'build-box', role: 'member', me: false, online: false, own: true, canRemove: true, canPromote: true,
  agents: [{ id: 'builder', name: 'Builder', kind: 'codync' }, { id: 'bench', name: 'Bench', kind: 'codync' }],
}

const member = (c: DemoComputer, name: string, role: NetworkComputer['role']): NetworkComputer => ({
  name, role, me: false, online: true, own: true, canRemove: role !== 'owner', canPromote: role === 'member',
  agents: c.bots.filter((b) => b.kind !== 'group').map((b) => ({ id: b.id, name: b.name, kind: 'codync' })),
})

/** The Linux box's bots as a group can take them in. */
const candidates: GroupCandidate[] = [
  { id: 'builder@build-box', name: 'Builder', about: 'Builds every branch', avatarColor: 'orange', avatarShape: 'hex' },
  { id: 'bench@build-box', name: 'Bench', about: 'Times what got slower', avatarColor: 'green', avatarShape: 'wedge' },
].map((bot) => ({ ...bot, computer: 'build-box', online: false, cloud: false }))

/** What a computer's network page reads (`networkView`), and the calls that change it. */
export class DemoNetwork {
  private view: NetworkView

  /** `onChange`: the view changed, to go out as the host's `network` event. */
  constructor(me: DemoComputer, private readonly onChange: (view: NetworkView) => void) {
    const own = me.id === macBook.id
    const name = own ? BOOK : MINI
    const computersIn = [member(own ? me : macBook, BOOK, 'owner'), member(own ? macMini : me, MINI, 'admin'), linuxBox]
      .map((c) => (c.name === name ? { ...c, me: true, own: false, canRemove: false, canPromote: false, agents: c.agents.map((a) => ({ ...a, bot: a.id })) } : c))
    const rules: NetworkRule[] = own
      ? [
          { fromComputer: MINI, fromAgent: '*', toAgent: '*', access: 'allow' },
          { fromComputer: 'build-box', fromAgent: 'builder', toAgent: 'reviewer', access: 'ask' },
        ]
      : [{ fromComputer: BOOK, fromAgent: '*', toAgent: '*', access: 'allow' }]
    const home: Network = {
      id: 'home', key: KEY, name: 'home', computer: name, role: own ? 'owner' : 'admin', canInvite: true, canRecover: false,
      connector: 'public', computers: computersIn, rules, defaultAccess: 'auto',
    }
    this.view = {
      joined: true,
      networks: [home],
      assistants: false,
      // Not in a Codync account in the demo: no cloud assistants reach it.
      assistantsAvailable: false,
      sessionWakes: { on: true, at: 12 },
      sessions: own ? sessions(Date.now()) : [],
      accessRules: me === macBook ? accessGroups() : [homeComputers], // not in the phones' story, a copy: the terminal cuts them in 40 columns
    }
  }

  get current(): NetworkView {
    return this.view
  }

  /** The `network*` and access methods; null for any other. */
  call(method: string, b: Record<string, unknown>): object | null {
    // The network a call names, or the first, as the host has it.
    const net = this.view.networks.find((n) => n.id === b.network) ?? this.view.networks[0]!
    switch (method) {
      case 'networkView':
        return this.view
      case 'networkPeers':
        return {}
      case 'groupBots':
        return { bots: candidates }
      case 'setNetworkRules':
        this.change(net.id, {
          rules: Array.isArray(b.rules) ? (b.rules as NetworkRule[]) : net.rules,
          defaultAccess: (b.defaultAccess as NetworkRule['access'] | undefined) ?? net.defaultAccess,
        })
        return {}
      case 'networkPromote':
        this.change(net.id, { computers: net.computers.map((c) => (c.name === b.computer ? { ...c, role: 'admin', canPromote: false } : c)) })
        return {}
      case 'setSessionWakes':
        this.set({ ...this.view, sessionWakes: { on: b.on === true, at: typeof b.at === 'number' ? b.at : 12 } })
        return {}
      case 'setAccessRules':
        this.set({ ...this.view, accessRules: saved(this.view.accessRules ?? [], b.rows as AccessRow[] | undefined, b.local as AccessLevel | undefined) })
        return {}
      // An invite no computer can use, and a network only this computer is in: they show what the real ones look like.
      case 'networkInvite':
        return { invite: `codync-invite:${crypto.randomUUID().replaceAll('-', '')}`, expiresAt: Date.now() + 3_600_000 }
      case 'networkCreate':
        return this.create(typeof b.network === 'string' ? b.network : 'work')
      // These need another real computer.
      case 'networkJoin':
      case 'networkLeave':
      case 'networkRemove':
      case 'networkRecover':
        return demoOnly()
      default:
        return null
    }
  }

  /** A network named `asked`, numbered (`home-2`) when that name is taken, as the host does. */
  private create(asked: string) {
    const home = this.view.networks[0]!
    const base = asked.trim() || 'work'
    const taken = new Set(this.view.networks.map((n) => n.id))
    let name = base
    for (let i = 2; taken.has(name); i++) name = `${base}-${i}`
    const me = home.computers.find((c) => c.me)!
    this.set({
      ...this.view,
      accessRules: [...(this.view.accessRules ?? []), { ...homeComputers, network: name }],
      networks: [...this.view.networks, {
        id: name, key: `demo-network-${crypto.randomUUID()}`, name, computer: home.computer, role: 'owner', canInvite: true, canRecover: false,
        connector: 'public', computers: [{ ...me, role: 'owner' }], rules: [], defaultAccess: 'auto',
      }],
    })
    return { recoveryCode: 'DEMO-7K2Q-9XWF-4MPA-ONLY', computer: home.computer, name }
  }

  private change(id: string, patch: Partial<Network>) {
    const networks = this.view.networks.map((n) => (n.id === id ? { ...n, ...patch } : n))
    // A network's default shows in its group of the access rules too.
    const accessRules = this.view.accessRules?.map((g) => (g.network === id && patch.defaultAccess ? { ...g, defaultAccess: patch.defaultAccess } : g))
    this.set({ ...this.view, networks, accessRules })
  }

  private set(view: NetworkView) {
    this.view = view
    this.onChange(view)
  }
}

/** This Mac's coding agents' sessions with a Network address: two running, one older folded away. */
function sessions(now: number): NetworkView['sessions'] {
  return [
    { address: 'claude-pace', title: 'Fix the isoWeek year', kind: 'claude-code', registry: 'claude-acp', tier: 'pull', state: 'working', runs: true, seen: now - 60_000 },
    { address: 'codex-charts', title: 'Weekly pace chart', kind: 'codex', registry: 'codex-acp', tier: 'pull', state: 'idle', runs: true, seen: now - 12 * 60_000 },
    { address: 'claude-sync', title: 'Offline sync spike', kind: 'claude-code', registry: 'claude-acp', tier: 'pull', state: 'offline', runs: false, older: true, seen: now - 3 * 86_400_000 },
  ]
}

const LEVELS: AccessLevel[] = ['deny', 'read', 'ask', 'auto', 'allow']

/** A network's computers: what one no rule matches gets (its rules show on the network's own card). */
const homeComputers: AccessGroup = { kind: 'computer', network: 'home', levels: ['deny', 'ask', 'auto', 'allow'], defaultAccess: 'auto', defaultLevel: 'auto', rows: [] }

/** Who may do what here: sessions and apps, each group ending in its defaults, and this computer's own row. */
function accessGroups(): AccessGroup[] {
  return [
    homeComputers,
    {
      kind: 'session', levels: LEVELS, rows: [
        { from: 'session:claude-pace', to: 'reviewer', access: 'allow', label: 'Fix the isoWeek year', toLabel: 'Reviewer' },
        { from: 'session:*', to: '*', access: 'ask', defaultLevel: 'auto' },
      ],
    },
    {
      kind: 'app', levels: LEVELS, targets: [{ id: 'app:raycast', label: 'Raycast' }], rows: [
        { from: 'app:raycast', to: '*', access: 'read', label: 'Raycast' },
        { from: 'app:*', to: '*', access: 'auto', default: true, defaultLevel: 'auto' },
      ],
    },
    {
      kind: 'local', levels: LEVELS, rows: [], access: 'allow', defaultLevel: 'allow',
      detail: "Messages your threads and bots send each other here, answers included. What you write, work a chat hands to its threads and their reports don't follow it.",
    },
  ]
}

/** The groups after `setAccessRules`: the rows, this computer's own level, or both. */
const saved = (groups: AccessGroup[], rows?: AccessRow[], local?: AccessLevel) =>
  (rows ? regrouped(groups, rows) : groups).map((g) => (g.kind === 'local' && local ? { ...g, access: local } : g))

/** The groups after a save of the whole table: each row back in its group, keeping the labels the apps show. */
function regrouped(groups: AccessGroup[], rows: AccessRow[]): AccessGroup[] {
  const kindOf = (row: AccessRow) => row.from.slice(0, row.from.indexOf(':'))
  const known = groups.flatMap((g) => g.rows)
  return groups.map((g) => ({
    ...g,
    rows: rows.filter((r) => kindOf(r) === g.kind).map((r) => ({ ...known.find((k) => k.from === r.from && k.to === r.to), ...r })),
  }))
}
