import type { GroupBarrier } from '@shared/analytics'
import type { GroupBar, GroupHome } from '@shared/group-home'
import type { GroupDraft } from '@shared/models'
import type { Choice, NewGroupOffer } from './new-group-offer'

const BARRIERS: Record<GroupBar['kind'], GroupBarrier> = { update: 'update', apart: 'apart', account: 'account', away: 'offline', kept: 'kept' }

/** A new group while it is put together: who is picked, which computer it is made on, and who can't join them. */
export class NewGroupPlan {
  readonly offer: NewGroupOffer
  /** The picked bots that are still there, in the order they were picked. */
  readonly choices: Choice[]
  readonly home: GroupHome
  /** The user chose the computer. */
  readonly chosen: boolean
  /** Why each bot that can't join the picked ones can't, by its `id`. */
  readonly bars: Map<string, GroupBar>

  constructor(offer: NewGroupOffer, picked: string[], chosen: string | null) {
    this.offer = offer
    this.choices = offer.choices(picked)
    const picks = this.choices.map((choice) => choice.pick)
    this.home = offer.homes.home(picks, chosen)
    this.chosen = chosen !== null && this.home.computer?.id === chosen
    this.bars = new Map(
      offer.places.flatMap((place) => place.bots).flatMap((choice): [string, GroupBar][] => {
        const bar = picked.includes(choice.id) ? null : offer.homes.barred(choice.pick, picks, chosen)
        return bar ? [[choice.id, bar]] : []
      }),
    )
  }

  /** "Alice, Bob": what the group is called while no name is typed. */
  get defaultName(): string {
    return this.choices.map((choice) => choice.face.name).join(', ')
  }

  /** The bots of the computer it is made on, and the others by the address that one knows them by. */
  get members(): Required<Pick<GroupDraft, 'members' | 'remoteMembers'>> {
    const { computer } = this.home
    const picks = computer ? this.choices.map((choice) => choice.pick) : []
    return {
      members: picks.filter((pick) => pick.computer === computer?.id).map((pick) => pick.bot),
      remoteMembers: picks.flatMap((pick) => (pick.computer === computer!.id ? [] : (this.offer.homes.address(pick, computer!) ?? []))).map((id) => ({ id })),
    }
  }

  /** What keeps the picked bots from being a group now, or others from joining them. */
  get barriers(): GroupBarrier[] {
    const { bar, computer } = this.home
    const bars = [...this.bars.values(), ...(bar ? [bar] : [])].map((one) => BARRIERS[one.kind])
    return [...new Set([...bars, ...(computer && !computer.live ? (['offline'] as const) : [])])]
  }
}
