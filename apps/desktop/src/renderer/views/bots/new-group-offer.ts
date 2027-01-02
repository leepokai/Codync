import { GroupHomes, otherComputers, type GroupComputer, type GroupPick } from '@shared/group-home'
import { isGroup, type Bot } from '@shared/models'
import { asBot } from '../../store/bot-mirror'
import type { BotStore } from '../../store/bot-store'

/** A bot a new group can have. Its `id` tells it from another computer's bot of the same name. */
export interface Choice {
  id: string
  pick: GroupPick
  face: Bot
}

/** The bots of one computer. `cloud`: its provider can read what is said in a group with them. */
export interface Place {
  computer: GroupComputer
  cloud: boolean
  online: boolean
  bots: Choice[]
}

/** The bots a new group can have, by the computer they are on: first the computers the app reaches, in its own order, then
 * those only their networks know. */
export class NewGroupOffer {
  readonly places: Place[]
  readonly homes: GroupHomes
  /** Who can be asked now for the bots of computers the app doesn't reach. */
  readonly asks: BotStore[]

  constructor(stores: BotStore[]) {
    const reached = stores.map((store): { store: BotStore; computer: GroupComputer; bots: Bot[] } => ({
      store,
      computer: {
        id: store.computer.id,
        name: store.hostName,
        live: store.connection.kind === 'online',
        takes: store.hello?.groupsAcross === true,
        networks: store.knownNetworks,
      },
      bots: store.roster.filter((bot) => !isGroup(bot)),
    }))
    // One that never connected shows no bots of its own yet, so nobody could be listed twice.
    const others = otherComputers(reached.filter(({ computer, bots }) => computer.networks || bots.length).map((one) => one.computer))
    this.homes = new GroupHomes([...reached, ...others].map((one) => one.computer))
    this.asks = reached.filter(({ computer }) => computer.live && others.some(({ knownTo }) => knownTo.has(computer.id))).map((one) => one.store)
    this.places = [
      ...reached.map(({ store, computer, bots }) => place(computer, store.cloudHosting !== null, computer.live, bots.map((bot) => [bot.id, bot]))),
      ...others.map(({ computer, knownTo }) => {
        // As the first that knows them said: one that is there now, or else one that is away, whose word can be old.
        const said = [...this.asks, ...stores].map((store) => store.groupBots.filter((bot) => bot.computer === knownTo.get(store.computer.id)))
        const bots = said.find((all) => all.length) ?? []
        return place(computer, bots.some((bot) => bot.cloud), bots.some((bot) => bot.online), bots.map((bot) => [bot.id.slice(0, bot.id.indexOf('@')), asBot(bot)]), true)
      }),
    ]
  }

  /** More than one computer there is to choose from. */
  get several(): boolean {
    return this.places.length > 1
  }

  /** The picked ones that are still there, in the order they were picked. */
  choices(picked: string[]): Choice[] {
    const all = new Map(this.places.flatMap((p) => p.bots).map((choice) => [choice.id, choice]))
    return picked.flatMap((id) => all.get(id) ?? [])
  }
}

const place = (computer: GroupComputer, cloud: boolean, online: boolean, bots: [string, Bot][], named = false): Place => ({
  computer,
  cloud,
  online,
  bots: bots.map(([bot, face]) => ({ id: JSON.stringify([computer.id, bot]), pick: { computer: computer.id, bot, name: face.name, ...(named && { named }) }, face })),
})
