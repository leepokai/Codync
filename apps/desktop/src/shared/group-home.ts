import type { Network } from './network.ts'

// Which computer a new group is made on, and who it can take in there (docs/features/groups-across-computers/making-one.md).
// The iPhone's GroupHome.swift and Android's GroupHome.kt say the same, on the cases of docs/reference/fixtures/group-home.json.

/** A computer whose bots a new group is offered. */
export interface GroupComputer {
  /** What the app knows it by. */
  id: string
  name: string
  /** The app reaches it: a group can be made there, and what it says of the others counts. */
  live: boolean
  /** Its Codync makes groups with bots of other computers (`hello.groupsAcross`). */
  takes: boolean
  /** Its networks as it last said, or as another computer names it in them; null while nobody has. */
  networks: Pick<Network, 'key' | 'name' | 'computer' | 'computers'>[] | null
}

/** A bot of one of them. */
export interface GroupPick {
  computer: string
  /** Its id there; of a computer only others know, its name in the network. */
  bot: string
  name: string
  /** `bot` is its name in the network already. */
  named?: boolean
}

/** Why two computers, or a bot and a computer, can't share a group. */
export type GroupBar =
  | { kind: 'update'; computer: string }
  | { kind: 'apart'; computer: string; other: string }
  | { kind: 'account'; computer: string; other: string }
  | { kind: 'away'; computer: string }
  | { kind: 'kept'; computer: string; bot: string }

export interface GroupHome {
  /** The ones that can have all the picked bots, in the order these were picked. */
  options: GroupComputer[]
  /** The one it is made on. */
  computer: GroupComputer | null
  /** Why it can't be made with these bots. */
  bar: GroupBar | null
}

/** `other` as `computer` lists it. A group's calls go both ways over one network, so it is the first where each that can be
 * asked knows the other as the user's own; with none, the first where `computer` doesn't. */
function listed(computer: GroupComputer, other: GroupComputer) {
  const row = (network: NonNullable<GroupComputer['networks']>[number], name: string) => network.computers.find((c) => !c.me && c.name === name)
  const all = (computer.networks ?? []).flatMap((network) => {
    const there = other.networks?.find((n) => n.key !== undefined && n.key === network.key)
    const known = there && row(network, there.computer)
    // One that can't be asked is taken to say the same.
    const back = there && other.live ? row(there, network.computer) : known
    return known && back ? [{ network, row: known, both: known.own && back.own }] : []
  })
  return all.find((one) => one.both) ?? all.find((one) => !one.row.own) ?? all[0] ?? null
}

/** What `computer` has against `other`; nothing while it can't be asked. */
function says(computer: GroupComputer, other: GroupComputer): GroupBar | null {
  if (!computer.live) return null
  if (!computer.takes) return { kind: 'update', computer: computer.name }
  // In no network at all, it shares none with one nobody has heard from either.
  if (!other.networks && computer.networks?.length) return null
  const known = listed(computer, other)
  if (!known) return { kind: 'apart', computer: computer.name, other: other.name }
  return known.row.own ? null : { kind: 'account', computer: computer.name, other: other.name }
}

const GRAVEST: GroupBar['kind'][] = ['update', 'apart', 'account']

/** Why `computer` and `other` can't share a group; null while they can, or while neither can be asked. */
function between(computer: GroupComputer, other: GroupComputer): GroupBar | null {
  const said = [says(computer, other), says(other, computer)].filter((bar) => bar !== null)
  return said.sort((a, b) => GRAVEST.indexOf(a.kind) - GRAVEST.indexOf(b.kind))[0] ?? null
}

export class GroupHomes {
  private readonly byId: Map<string, GroupComputer>
  constructor(computers: GroupComputer[]) { this.byId = new Map(computers.map((c) => [c.id, c])) }

  /** What `pick` is called in a group on `home`; null where that computer doesn't know it. */
  address(pick: GroupPick, home: GroupComputer): string | null {
    const computer = this.byId.get(pick.computer)
    const known = computer && listed(home, computer)
    const handle = this.handle(pick)
    // Always with the network: the computer keeps the short form where that is enough.
    return known && handle ? `${handle}@${known.row.name}.${known.network.name}` : null
  }

  /** What its own computer calls `pick` in its networks; none for a bot it keeps out of them. */
  private handle(pick: GroupPick): string | undefined {
    if (pick.named) return pick.bot
    const mine = this.byId.get(pick.computer)?.networks?.flatMap((n) => n.computers.filter((c) => c.me)) ?? []
    return mine.flatMap((c) => c.agents).find((a) => a.bot === pick.bot)?.id
  }

  /** Why a group on `home` can't have `pick`. */
  private bar(pick: GroupPick, home: GroupComputer): GroupBar | null {
    const computer = this.byId.get(pick.computer)
    if (!computer || computer.id === home.id) return null
    const bar = between(home, computer)
    if (bar) return bar
    if (!computer.networks) return { kind: 'away', computer: computer.name }
    return this.handle(pick) ? null : { kind: 'kept', computer: computer.name, bot: pick.name }
  }

  private computers(picks: GroupPick[]): GroupComputer[] {
    return [...new Set(picks.map((p) => p.computer))].flatMap((id) => this.byId.get(id) ?? [])
  }

  /** Where a group with `picks` is made, the user having `chosen` a computer or not. */
  home(picks: GroupPick[], chosen: string | null = null): GroupHome {
    const all = this.computers(picks)
    const options = all.filter((c) => picks.every((p) => !this.bar(p, c)))
    const computer = options.find((c) => c.id === chosen) ?? options.find((c) => c.live) ?? options[0] ?? null
    const bar = computer || !all[0] ? null : picks.map((p) => this.bar(p, all[0])).find((b) => b !== null) ?? null
    return { options, computer, bar }
  }

  /** Why `pick` can't join `picks`; null while it can. */
  barred(pick: GroupPick, picks: GroupPick[], chosen: string | null = null): GroupBar | null {
    if (!picks.length) return null
    const both = this.home([...picks, pick])
    if (both.computer) return null
    const now = this.home(picks, chosen)
    return (now.computer && this.bar(pick, now.computer)) ?? now.bar ?? both.bar
  }
}

/** A computer of the user's that only the networks of the ones the app reaches know. */
export interface OtherComputer {
  computer: GroupComputer
  /** Who names it, and what each calls it (`desk`, or `desk.home` in one of several networks): any of them can say who its
   * bots are. */
  knownTo: { id: string; address: string }[]
}

/** The ones the networks of the `reached` computers name beside them. None while one of `reached` never said its own name
 * there: it may be that one. One without bots counts too: its first may have come since they last heard of it. */
export function otherComputers(reached: GroupComputer[]): OtherComputer[] {
  if (reached.some((c) => !c.networks)) return []
  const place = (key: string | undefined, name: string) => key && JSON.stringify([key, name])
  const own = new Set(reached.flatMap((c) => c.networks!.map((n) => place(n.key, n.computer))))
  const named = reached.filter((c) => c.takes).flatMap((by) =>
    by.networks!.flatMap((network) => network.computers.flatMap((row): OtherComputer[] => {
      const at = place(network.key, row.name)
      if (row.me || !row.own || !at || own.has(at)) return []
      return [{
        computer: { id: at, name: row.name, live: false, takes: true, networks: [{ key: network.key, name: network.name, computer: row.name, computers: [] }] },
        knownTo: [{ id: by.id, address: by.networks!.length > 1 ? `${row.name}.${network.name}` : row.name }],
      }]
    })))
  const others = new Map<string, OtherComputer>()
  for (const { computer, knownTo } of named) others.set(computer.id, { computer, knownTo: [...(others.get(computer.id)?.knownTo ?? []), ...knownTo] })
  return [...others.values()]
}
