import { useState } from 'react'
import { fill } from '@shared/fill'
import { byComputer, memberLine, type RemoteBot } from '@shared/groups-across'
import type { Limit } from '@shared/limits'
import { isGroup, type Bot } from '@shared/models'
import { oneLine } from '@shared/one-line'
import { CardSection, IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, SheetPage, useDismiss } from '../../components/Overlay'
import { Action, TextArea, TextInput } from '../../components/Primitives'
import { IconSlot } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { asBot } from '../../store/bot-mirror'
import { useStore } from '../../store/context'
import { DeleteBotDialog } from './DeleteBotDialog'
import { errorText } from './drafts'
import { CandidatesHeading, GroupNameField, GroupPage, MemberRow, MembersSection } from './GroupPage'
import { GroupLimitsSection } from './Limits'
import { useGroupBots } from './use-group-bots'
import './bots.css'

/**
 * Change a group chat's name, what it's for and who's in it: the members, and under Add Member a search
 * and the bots not in it yet. New groups start in `NewGroupView`.
 */
export function GroupEditorView({ group }: { group: Bot }) {
  const tr = useTr()
  const store = useStore()
  const dismiss = useDismiss()
  const [name, setName] = useState(() => oneLine(group.name))
  const [about, setAbout] = useState(group.description)
  const [members, setMembers] = useState<string[]>(group.members)
  const [remote, setRemote] = useState<RemoteBot[]>(group.remoteMembers)
  const offered = useGroupBots(store)
  const [query, setQuery] = useState('')
  const [adding, setAdding] = useState(false)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [confirmDelete, setConfirmDelete] = useState<Bot | null>(null)
  // Only the limits changed here: the host keeps the others as they are.
  const [limits, setLimits] = useState<Record<string, Limit> | undefined>(undefined)

  const picked = members.map((id) => store.bots.get(id)).filter((b): b is Bot => !!b)
  // Bots that can still join, filtered by the search.
  const q = query.trim().toLowerCase()
  const matches = (b: { name: string }) => !q || b.name.toLowerCase().includes(q)
  const candidates = store.roster.filter((b) => !isGroup(b) && !members.includes(b.id) && matches(b))
  const elsewhere = offered.filter((b) => !remote.some((m) => m.id === b.id) && matches(b))
  const canSave = members.length + remote.length > 0 && !saving
  // "Alice, Bob" when no name is typed.
  const defaultName = [...picked, ...remote].map((b) => b.name).join(', ') || tr('Name')
  const current = store.bots.get(group.id)

  const toggle = (id: string) => {
    setMembers((list) => (list.includes(id) ? list.filter((m) => m !== id) : [...list, id]))
    setQuery('')
  }
  const toggleRemote = (bot: RemoteBot) => {
    setRemote((list) => (list.some((m) => m.id === bot.id) ? list.filter((m) => m.id !== bot.id) : [...list, bot]))
    setQuery('')
  }
  /** What the row of another computer's bot says under its name: how it stands, once it was added. */
  const standing = (bot: RemoteBot) => {
    const member = current?.remoteMembers.find((m) => m.id === bot.id)
    return member ? memberLine(member, tr) : fill(tr('On {computer}'), { computer: bot.computer })
  }

  const save = () => {
    setSaving(true)
    setError(null)
    store
      .updateGroup({ id: group.id, kind: 'group', name: name.trim() || defaultName, description: about.trim(), members, remoteMembers: store.hello?.groupsAcross ? remote.map(({ id }) => ({ id })) : undefined, pinned: current?.pinned, limits })
      .then(dismiss)
      .catch((e: unknown) => setError(errorText(e)))
      .finally(() => setSaving(false))
  }

  const member = (bot: Bot, leave: () => void, line?: string) => (
    <MemberRow key={bot.id} bot={bot} line={line}>
      <IconButton title={fill(tr('Remove {name}'), { name: bot.name })} icon="xmark" className="group-remove" onClick={leave} />
    </MemberRow>
  )
  /** A bot not in it yet, which a click adds; one of another `computer` is read out with that. */
  const candidate = (bot: Bot, join: () => void, computer?: string, line?: string) => (
    <Action key={bot.id} className="whole-row group-choice press" aria-label={fill(tr('Add {name}'), { name: bot.name })} aria-description={computer && fill(tr('On {computer}'), { computer })} onClick={join}>
      <MemberRow bot={bot} line={line} dimmed>
        <Icon name="plus.circle" size={18} color="var(--secondary)" />
      </MemberRow>
    </Action>
  )

  return (
    <SheetPage>
      <ModalHeader icon="person.2" title={tr(`Group chat`)} trailing={saving ? <Spinner /> : <IconButton title="Save" icon="checkmark" disabled={!canSave} onClick={save} />} />
      <GroupPage members={[...picked, ...remote.map(asBot)]}>
        <CardSection>
          <GroupNameField name={name} prompt={defaultName} onChange={setName} />
          <label className="whole-row">
            <TextArea className="group-field group-about" rows={1} value={about} placeholder={tr('What this group works on')} onChange={(e) => setAbout(e.target.value)} />
          </label>
        </CardSection>
        <MembersSection>
          {picked.map((bot) => member(bot, () => toggle(bot.id)))}
          {remote.map((bot) => member(asBot(bot), () => toggleRemote(bot), standing(bot)))}
          {adding ? [
            <label key="search" className="whole-row fade-in">
              <IconSlot width={32} tone="secondary"><Icon name="magnifyingglass" size={16} /></IconSlot>
              <TextInput
                className="group-field"
                autoFocus
                value={query}
                placeholder={tr('Search bots')}
                onChange={(e) => setQuery(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
                    if (candidates[0]) toggle(candidates[0].id)
                    else if (elsewhere[0]) toggleRemote(elsewhere[0])
                  }
                  if (e.key === 'Escape') setAdding(false)
                }}
              />
            </label>,
            candidates.map((bot) => candidate(bot, () => toggle(bot.id))),
            byComputer(elsewhere).flatMap(({ computer, bots }) => [
              <CandidatesHeading key={computer} computer={computer} cloud={bots.some((bot) => bot.cloud)} />,
              ...bots.map((bot) => candidate(asBot(bot), () => toggleRemote(bot), computer, bot.online ? undefined : fill(tr('Asked once {computer} is back'), { computer }))),
            ]),
          ] : candidates.length + elsewhere.length ? (
            <Action className="whole-row group-choice press" onClick={() => setAdding(true)}>
              <IconSlot width={32} tone="secondary"><Icon name="plus" size={16} /></IconSlot>
              <Text tone="text" grow>{tr(`Add Member`)}</Text>
            </Action>
          ) : null}
        </MembersSection>
        {current ? <GroupLimitsSection limits={limits} saved={current} set={(key, limit) => setLimits((l) => ({ ...l, [key]: limit }))} /> : null}
        {error ? <Text size="footnote" tone="danger" className="fade-in">{tr(error)}</Text> : null}
        {current ? (
          <CardSection>
            <Action className="whole-row group-choice press" onClick={() => setConfirmDelete(current)}>
              <Text tone="danger">{tr('Delete group chat')}</Text>
            </Action>
          </CardSection>
        ) : null}
      </GroupPage>
      <DeleteBotDialog
        bot={confirmDelete}
        onDelete={(group) => {
          store.delete(group)
          dismiss()
        }}
        onClose={() => setConfirmDelete(null)}
      />
    </SheetPage>
  )
}
