import { fill } from '@shared/fill'
import type { GroupBar, GroupHome } from '@shared/group-home'
import { ChoicePicker } from '../../components/Controls'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { OnComputer } from './CreateSheet'
import type { NewGroupOffer } from './new-group-offer'
import { barWords } from './new-group-plan'
import './bots.css'

/** The computer a new group is made on: one of those its bots are on, and a menu only where several of them can have it. */
export function GroupHomeChoice({ home, picked, onChange }: { home: GroupHome; picked: boolean; onChange: (computer: string) => void }) {
  const tr = useTr()
  // With bots that can't share one, the line over it says why.
  if (!home.computer) return picked ? null : <Text tone="tertiary">{tr('Pick a bot first')}</Text>
  if (home.options.length < 2) return <OnComputer><Text lines={2}>{home.computer.name}</Text></OnComputer>
  const options = home.options.map(({ id, name, live }) => ({ id, label: live ? name : fill(tr('{name} (offline)'), { name }), disabled: !live }))
  return <OnComputer><ChoicePicker selection={home.computer.id} options={options} onChange={onChange} verbatim /></OnComputer>
}

/** What being made there means for the group, or why it can't be made. Its height never changes, so that no row moves. */
export function GroupHomeNote({ offer, home }: { offer: NewGroupOffer; home: GroupHome }) {
  const tr = useTr()
  const works = (computer: string) => fill(tr('The group works only while {computer} is on and awake.'), { computer })
  const connect = (computer: string, others: boolean) =>
    fill(tr(others ? 'Connect {computer} to create the group, or choose another computer.' : 'Connect {computer} to create the group.'), { computer })
  const { computer, options, bar } = home
  const shown = computer ? (computer.live ? works(computer.name) : connect(computer.name, options.some((one) => one.live))) : bar && barWords(bar, tr)

  // Everything it can say. Which of it is the tallest hangs on where its lines break.
  const all = offer.places.flatMap((place) => {
    const name = place.computer.name
    const bot = place.bots.map((choice) => choice.face.name).reduce((one, other) => (other.length > one.length ? other : one), '')
    const others = offer.places.filter((one) => one !== place).map((one) => one.computer.name)
    const bars: GroupBar[] = [
      { kind: 'update', computer: name }, { kind: 'kept', computer: name, bot },
      ...others.flatMap((other): GroupBar[] => [{ kind: 'apart', computer: name, other }, { kind: 'account', computer: name, other }]),
    ]
    return [works(name), connect(name, true), ...bars.map((each) => barWords(each, tr))]
  })
  return (
    <div className="steady-text">
      {[...new Set(all)].map((text) => <Text key={text} as="div" size="caption" aria-hidden className="unseen">{text}</Text>)}
      <Text as="div" size="caption" tone={shown && !computer?.live ? 'attention' : 'secondary'} role="status">{shown}</Text>
    </div>
  )
}
