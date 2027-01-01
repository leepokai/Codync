import { useState } from 'react'
import { fill } from '@shared/fill'
import { byComputer } from '@shared/groups-across'
import { isGroup, type Bot } from '@shared/models'
import { CardSection } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ToggleAction } from '../../components/Primitives'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { asBot } from '../../store/bot-mirror'
import { useStore } from '../../store/context'
import type { ComputerChoice } from '../computer-choice'
import { CreateSheet, useCreation } from './CreateSheet'
import { CandidatesHeading, GroupNameField, GroupPage, MemberRow, MembersSection } from './GroupPage'
import { useGroupBots } from './use-group-bots'
import './bots.css'

/** A new group chat, in the look of the page it is changed on later: its name, and every bot it can take in as a row,
 * which a click picks or leaves out. What it works on is set there. */
export function NewGroupView({ computer }: { computer: ComputerChoice | null }) {
  const tr = useTr()
  const store = useStore()
  const [name, setName] = useState('')
  const [members, setMembers] = useState<string[]>([])
  const bots = store.roster.filter((b) => !isGroup(b))
  const offered = useGroupBots(store)
  const elsewhere = offered.filter((b) => members.includes(b.id))
  const picked = [...store.botsHere(members), ...elsewhere.map(asBot)]
  // "Alice, Bob" when no name is typed.
  const defaultName = picked.map((b) => b.name).join(', ')

  const toggle = (id: string) => setMembers((list) => (list.includes(id) ? list.filter((m) => m !== id) : [...list, id]))
  const creation = useCreation(async () => {
    const remoteMembers = elsewhere.map(({ id }) => ({ id }))
    await store.createGroup(name.trim() || defaultName, '', { members: members.filter((id) => store.bots.has(id)), ...(remoteMembers.length ? { remoteMembers } : {}) })
  }, members.length > 0)

  /** A bot to pick, ticked once it is; one of another `computer` is read out with that. */
  const choice = (bot: Bot, computer?: string) => {
    const on = members.includes(bot.id)
    return (
      <ToggleAction key={bot.id} className="whole-row group-choice press" aria-description={computer && fill(tr('On {computer}'), { computer })} pressed={on} onClick={() => toggle(bot.id)}>
        <MemberRow bot={bot}>
          <Icon name={on ? 'checkmark.circle.fill' : 'circle'} size={18} color={`var(--${on ? 'accent' : 'tertiary'})`} />
        </MemberRow>
      </ToggleAction>
    )
  }

  return (
    <CreateSheet title="New group chat" creation={creation} computer={computer} className="of-group">
      {/* Over the rows, in sight however many there are. */}
      {creation.error ? <Text as="div" size="footnote" tone="danger" className="create-error fade-in">{tr(creation.error)}</Text> : null}
      <GroupPage members={picked}>
        <CardSection>
          <GroupNameField name={name} prompt={defaultName || tr('Name your group')} autoFocus onChange={setName} onReturn={creation.submit} />
        </CardSection>
        <MembersSection note={elsewhere.length ? tr('A bot on another computer takes part once you allow it there.') : undefined}>
          {bots.length + offered.length ? null : <Text tone="secondary">{tr(`No bots yet. Create a bot first.`)}</Text>}
          {bots.map((b) => choice(b))}
          {byComputer(offered).flatMap(({ computer, bots }) => [
            <CandidatesHeading key={computer} computer={computer} bots={bots}>
              {bots.some((b) => b.online) ? null : <Text size="caption" tone="tertiary">{fill(tr('Asked once {computer} is back'), { computer })}</Text>}
            </CandidatesHeading>,
            ...bots.map((b) => choice(asBot(b), computer)),
          ])}
        </MembersSection>
      </GroupPage>
    </CreateSheet>
  )
}
