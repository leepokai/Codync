import { Action, TextArea, TextInput } from '../../components/Primitives'
import { useState } from 'react'
import { fill } from '@shared/fill'
import { byComputer, memberLine, type RemoteBot } from '@shared/groups-across'
import type { Limit } from '@shared/limits'
import { isGroup, type Bot } from '@shared/models'
import { oneLine } from '@shared/one-line'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
import { IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, SheetPage, useDismiss } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ScrollPage } from '../../components/PageFrame'
import { asBot } from '../../store/bot-mirror'
import { useStore } from '../../store/context'
import { DeleteBotDialog } from './DeleteBotDialog'
import { errorText } from './drafts'
import { GroupLimitsSection } from './Limits'
import { CloudNote } from './parts'
import { useGroupBots } from './use-group-bots'
import './bots.css'
import { useTr } from '../../lib/use-language'

/**
 * Change a group chat's name, what it's for and who's in it. Bots are added from a
 * search of the ones not in it yet. New groups start in `NewGroupView`.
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

  return (
    <SheetPage>
      <ModalHeader icon="person.2" title={tr(`Group chat`)} trailing={saving ? <Spinner /> : <IconButton title="Save" icon="checkmark" disabled={!canSave} onClick={save} />} />
      <ScrollPage className="group-scroll">
        <div className="group-form">
          <div className="group-identity">
            <GroupAvatar members={[...picked, ...remote.map(asBot)]} size={84} />
            <NameField name={name} prompt={defaultName} onChange={setName} />
            <TextArea className="group-about" rows={1} value={about} placeholder={tr('What this group works on')} onChange={(e) => setAbout(e.target.value)} />
          </div>
          <VStack>
            <div className="group-section-title">{tr('Members')}</div>
            {picked.map((bot) => (
              <div key={bot.id} className="member-row fade-in">
                <BotAvatar bot={bot} size={32} animated={false} />
                <Text tone="text" truncate grow>{bot.name}</Text>
                <IconButton title={tr('Remove {name}').replaceAll('{name}', () => bot.name)} icon="xmark" onClick={() => toggle(bot.id)} />
              </div>
            ))}
            {remote.map((bot) => (
              <div key={bot.id} className="member-row fade-in">
                <BotAvatar bot={asBot(bot)} size={32} animated={false} />
                <VStack gap={2} grow>
                  <Text tone="text" truncate>{bot.name}</Text>
                  <Text size="compactSecondary" tone="secondary" truncate>{standing(bot)}</Text>
                </VStack>
                <IconButton title={tr('Remove {name}').replaceAll('{name}', () => bot.name)} icon="xmark" onClick={() => toggleRemote(bot)} />
              </div>
            ))}
            {adding ? (
              <>
                <TextInput
                  className="field-box fade-in group-search"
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
                {candidates.map((bot) => (
                  <Action key={bot.id} className="member-row press fade-in" aria-label={tr('Add {name}').replaceAll('{name}', () => bot.name)} onClick={() => toggle(bot.id)}>
                    <BotAvatar bot={bot} size={32} animated={false} />
                    <Text tone="secondary" truncate grow>{bot.name}</Text>
                    <Icon name="plus.circle" size={18} color="var(--secondary)" />
                  </Action>
                ))}
                {byComputer(elsewhere).map(({ computer, bots }) => (
                  <VStack key={computer} role="group" aria-label={computer}>
                    <Text size="footnote" weight="medium" tone="secondary" className="group-computer">{computer}</Text>
                    <CloudNote bots={bots} />
                    {bots.map((bot) => (
                      <Action key={bot.id} className="member-row press fade-in" aria-label={tr('Add {name}').replaceAll('{name}', () => bot.name)} onClick={() => toggleRemote(bot)}>
                        <BotAvatar bot={asBot(bot)} size={32} animated={false} />
                        <VStack as="span" gap={2} grow>
                          <Text tone="secondary" truncate>{bot.name}</Text>
                          {bot.online ? null : <Text size="compactSecondary" tone="tertiary" truncate>{fill(tr('Asked once {computer} is back'), { computer })}</Text>}
                        </VStack>
                        <Icon name="plus.circle" size={18} color="var(--secondary)" />
                      </Action>
                    ))}
                  </VStack>
                ))}
              </>
            ) : candidates.length + elsewhere.length ? (
              <Action className="member-row press" onClick={() => setAdding(true)}>
                <span className="member-add-icon">
                  <Icon name="plus" size={16} color="var(--secondary)" />
                </span>
                <Text tone="secondary" grow>{tr(`Add Member`)}</Text>
              </Action>
            ) : null}
            <Text as="div" size="caption" tone="tertiary" className="group-note">{tr(`The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up.`)}</Text>
          </VStack>
          {current ? <GroupLimitsSection limits={limits} saved={current} set={(key, limit) => setLimits((l) => ({ ...l, [key]: limit }))} /> : null}
          {error ? <Text size="footnote" tone="danger" className="fade-in">{tr(error)}</Text> : null}
          {current ? (
            <Action className="press group-delete" onClick={() => setConfirmDelete(current)}>
              {tr('Delete group chat')}
            </Action>
          ) : null}
        </div>
      </ScrollPage>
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

/** A group's name, whole however long: the field wraps, but what it holds is one line, and Return ends the typing. */
function NameField({ name, prompt, onChange }: { name: string; prompt: string; onChange: (name: string) => void }) {
  const tr = useTr()
  return (
    <TextArea
      className="group-name"
      rows={1}
      value={name}
      placeholder={prompt}
      aria-label={tr('Name')}
      onChange={(e) => onChange(oneLine(e.target.value))}
      onPaste={(e) => {
        const text = e.clipboardData.getData('text/plain')
        const line = oneLine(text)
        if (line === text) return
        // Put in the way typing would, so the caret stays after it and Undo takes it back.
        e.preventDefault()
        document.execCommand('insertText', false, line)
      }}
      onKeyDown={(e) => {
        if (e.key !== 'Enter' || e.nativeEvent.isComposing) return
        e.preventDefault()
        e.currentTarget.blur()
      }}
    />
  )
}
