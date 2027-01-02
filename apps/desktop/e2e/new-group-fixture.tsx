// Loaded into the running window by e2e/new-group-computers.spec.ts (through the dev server): the app's own New group chat
// for three made-up computers, moved by hand as their hosts' events would. A sandbox has one computer, and no test can put
// others to sleep or out of the account.
import type { GroupCandidate } from '../src/shared/groups-across'
import { normalizeBot, type GroupDraft } from '../src/shared/models'
import type { Network, NetworkComputer } from '../src/shared/network'
import { Sheet } from '../src/renderer/components/Overlay'
import { Observable } from '../src/renderer/lib/observable'
import type { BotStore } from '../src/renderer/store/bot-store'
import { NewGroupView } from '../src/renderer/views/bots/NewGroupView'
import { mountOverlay } from './overlay'

export type Made = { on: string; name: string } & Pick<GroupDraft, 'members' | 'remoteMembers'>
type Bots = Record<string, string>

/** What the form reads of a computer's store, and the groups it asked for. */
class MadeUp extends Observable {
  connection = { kind: 'online' }
  readonly hello = { groupsAcross: true }
  readonly cloudHosting = null
  /** What it said of the bots of computers the app doesn't reach. */
  groupBots: Partial<GroupCandidate>[] = []
  readonly computer: { id: string }
  readonly roster
  knownNetworks: Partial<Network>[]
  constructor(readonly hostName: string, network: string, bots: Bots, others: NetworkComputer[] = []) {
    super()
    this.computer = { id: hostName.toLowerCase() }
    this.roster = Object.entries(bots).map(([id, name]) => normalizeBot({ id, name }))
    const agents = Object.entries(bots).map(([bot, name]) => ({ id: name.toLowerCase(), name, bot }))
    this.knownNetworks = [{ key: `key-${network}`, name: network, computer: this.computer.id, computers: [row(this.computer.id, { me: true, own: false, agents }), ...others] }]
  }
  askGroupBots() {}
  createGroup(name: string, _: string, members: Pick<GroupDraft, 'members' | 'remoteMembers'>) {
    made.push({ on: this.computer.id, name, ...members })
    return Promise.resolve()
  }
  /** The computer falls `asleep`, or its host `says` something else of another one, or `names` who is on studio. */
  move(asleep: boolean, says: Partial<NetworkComputer>, names?: string[]) {
    this.connection = { kind: asleep ? 'computerOffline' : 'online' }
    if (names) this.groupBots = names.map((name) => ({ id: `${name.toLowerCase()}@studio`, name, computer: 'studio', online: true }))
    this.knownNetworks = this.knownNetworks.map((n) => ({ ...n, computers: n.computers?.map((c) => (c.me ? c : { ...c, ...says })) }))
    this.changed()
  }
}

const row = (name: string, fields: Partial<NetworkComputer> = {}): NetworkComputer =>
  ({ name, role: 'member', me: false, own: true, online: true, canRemove: false, canPromote: false, agents: [], ...fields })

let made: Made[] = []
let computers: MadeUp[] = []

/** The form over the window: Mini and Book in one network, each the user's own to the other, and Work in another one, or with
 * them where all are `together`. Mini and Book have a Scout each, and Mini can have another name. Both know a `studio` the
 * app doesn't reach, if there is one, but only Mini said who is on it. */
export function mount({ together = false, studio = false, mini = 'Mini' } = {}) {
  made = []
  const known = row(mini.toLowerCase())
  const editor = { id: 'editor', name: 'Editor', kind: 'codync' }
  const beside = [...(together ? [row('work')] : []), ...(studio ? [row('studio', { agents: [editor] })] : [])]
  computers = [
    new MadeUp(mini, 'home', { 'mini-scout': 'Scout', 'mini-writer': 'Writer' }, [row('book'), ...beside]),
    new MadeUp('Book', 'home', { 'book-scout': 'Scout', 'book-tests': 'Tests' }, [known, ...beside]),
    new MadeUp('Work', together ? 'home' : 'work', { 'work-deploy': 'Deploy' }, together ? [known, row('book')] : []),
  ]
  if (studio) computers[0]!.move(false, {}, ['Editor'])
  return mountOverlay(
    'e2e-new-group',
    <Sheet open onClose={() => {}} growsTo={window.innerHeight - 76}><NewGroupView stores={computers as unknown as BotStore[]} /></Sheet>,
    // The sheet opens in a layer of its own, over the window and this one.
    'z-index:0;',
  )
}

/** Moves one of the computers: [`MadeUp.move`]. */
export function move(computer: string, { asleep = false, says = {}, names }: { asleep?: boolean; says?: Partial<NetworkComputer>; names?: string[] }) {
  computers.find((one) => one.hostName === computer)!.move(asleep, says, names)
}

export const asked = () => made
