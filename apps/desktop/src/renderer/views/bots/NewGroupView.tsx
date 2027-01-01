import { useEffect, useRef, useState } from 'react'
import type { GroupBarrier } from '@shared/analytics'
import { fill } from '@shared/fill'
import { barWords } from '@shared/group-home'
import { CardSection } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ToggleAction } from '../../components/Primitives'
import { Text } from '../../components/Text'
import { useModels } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import type { BotStore } from '../../store/bot-store'
import { CreateSheet, useCreation } from './CreateSheet'
import { GroupHomeChoice, GroupHomeNote } from './GroupHomeChoice'
import { CandidatesHeading, GroupNameField, GroupPage, MemberRow, MembersSection } from './GroupPage'
import { NewGroupOffer, type Choice, type Place } from './new-group-offer'
import { NewGroupPlan } from './new-group-plan'
import './bots.css'

/** A new group chat, in the look of the page it is changed on later: its name, and the bots of every computer as rows,
 * which a click picks or leaves out. It is made on a computer one of them is on. What it works on is set there. */
export function NewGroupView({ stores }: { stores: BotStore[] }) {
  const tr = useTr()
  useModels(stores)
  const [name, setName] = useState('')
  const [picked, setPicked] = useState<string[]>([])
  /** The computer the user chose for it, while one of its bots is picked. */
  const [chosen, setChosen] = useState<string | null>(null)
  /** What the form has said can't be, each counted once. */
  const counted = useRef(new Set<GroupBarrier>())
  const notes = useRef<HTMLDivElement>(null)
  const offer = new NewGroupOffer(stores)
  const plan = new NewGroupPlan(offer, picked, chosen)
  const { choices, home, defaultName, barriers } = plan

  const asked = offer.asks.map((store) => store.computer.id).join()
  useEffect(() => offer.asks.forEach((store) => store.askGroupBots()), [asked])
  useEffect(() => {
    for (const why of barriers) {
      if (!offer.several || counted.current.has(why)) continue
      counted.current.add(why)
      analytics.track({ event: 'group_placed', outcome: 'blocked', why, computers: offer.places.length })
    }
  }, [barriers.join()])

  const toggle = ({ id }: Choice) => {
    const now = picked.includes(id) ? picked.filter((one) => one !== id) : [...picked, id]
    setPicked(now)
    // It goes with the last bot of its own, and the first one's is the default again.
    if (!offer.choices(now).some((choice) => choice.pick.computer === chosen)) setChosen(null)
  }
  const creation = useCreation(async () => {
    const { members, remoteMembers } = plan.members
    const ended = (outcome: 'made' | 'failed') => offer.several && analytics.track({ event: 'group_placed', outcome, chosen: plan.chosen, computers: offer.places.length })
    try {
      const store = stores.find((one) => one.computer.id === home.computer!.id)!
      await store.createGroup(name.trim() || defaultName, '', { members, ...(remoteMembers.length ? { remoteMembers } : {}) })
      ended('made')
    } catch (error) {
      ended('failed')
      throw error
    }
  }, home.computer?.live === true)

  const reasons = [...new Set([...plan.bars.values()].map((bar) => barWords(bar, tr)))]

  /** A bot to pick, ticked once it is. One that can't be leads to why, which is read out with it. */
  const row = (choice: Choice, { computer }: Place) => {
    const on = picked.includes(choice.id)
    const bar = plan.bars.get(choice.id)
    return (
      <ToggleAction
        key={choice.id}
        className="whole-row group-choice press"
        pressed={on}
        aria-disabled={bar ? true : undefined}
        aria-description={offer.several ? [fill(tr('On {computer}'), { computer: computer.name }), ...(bar ? [barWords(bar, tr)] : [])].join('. ') : undefined}
        onClick={() => (bar ? notes.current?.scrollIntoView({ block: 'nearest' }) : toggle(choice))}
      >
        <MemberRow bot={choice.face}>
          <Icon name={on ? 'checkmark.circle.fill' : 'circle'} size={18} color={`var(--${on ? 'accent' : 'tertiary'})`} />
        </MemberRow>
      </ToggleAction>
    )
  }
  const shown = offer.places.filter((place) => place.bots.length)

  return (
    <CreateSheet
      title="New group chat"
      className="of-group"
      creation={creation}
      on={offer.several ? <GroupHomeChoice home={home} picked={choices.length > 0} onChange={setChosen} /> : null}
      footnote={offer.several ? <GroupHomeNote offer={offer} home={home} /> : null}
    >
      {/* Over the rows, in sight however many there are. */}
      {creation.error ? <Text as="div" size="footnote" tone="danger" className="create-error fade-in">{tr(creation.error)}</Text> : null}
      <GroupPage members={choices.map((choice) => choice.face)}>
        <CardSection>
          <GroupNameField name={name} prompt={defaultName || tr('Name your group')} autoFocus onChange={setName} onReturn={creation.submit} />
        </CardSection>
        <MembersSection ref={notes} notes={plan.members.remoteMembers.length ? [...reasons, tr('A bot on another computer takes part once you allow it there.')] : reasons}>
          {shown.length ? null : <Text tone="secondary">{tr(`No bots yet. Create a bot first.`)}</Text>}
          {shown.flatMap((place) => [
            offer.several ? (
              <CandidatesHeading
                key={place.computer.id}
                computer={place.computer.name}
                cloud={place.cloud}
                note={fill(tr('Asked once {computer} is back'), { computer: place.computer.name })}
                away={!place.online}
              />
            ) : null,
            ...place.bots.map((choice) => row(choice, place)),
          ])}
        </MembersSection>
      </GroupPage>
    </CreateSheet>
  )
}
