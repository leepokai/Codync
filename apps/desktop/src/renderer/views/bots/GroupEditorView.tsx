import { useState } from 'react'
import type { Limit } from '@shared/limits'
import { isGroup, isSharedSpace, remoteMemberAsBot, type Bot, type RemoteMember } from '@shared/models'
import { remoteBotsForGroup } from '@shared/network'
import { BotAvatar, CharacterAvatar, GroupAvatar } from '../../components/Avatar'
import { IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, ModalHeader, SheetPage, useDismiss } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { errorText } from './drafts'
import { GroupLimitsSection } from './Limits'
import { AutoTextArea } from './parts'
import './bots.css'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'


/**
 * Change a group chat's name, what it's for and who's in it. Bots are added from a
 * search of the ones not in it yet. New groups start in `NewGroupView`.
 */
export function GroupEditorView({ group }: { group: Bot }) {
  const tr = useTr()
  const store = useStore()
  const dismiss = useDismiss()
  const [name, setName] = useState(group.name)
  const [about, setAbout] = useState(group.description)
  const [members, setMembers] = useState<string[]>(group.members)
  const [remoteMembers, setRemoteMembers] = useState<RemoteMember[]>(group.remoteMembers ?? [])
  const [query, setQuery] = useState('')
  const [adding, setAdding] = useState(false)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [confirmDelete, setConfirmDelete] = useState<Bot | null>(null)
  // Only the limits changed here: the host keeps the others as they are.
  const [limits, setLimits] = useState<Record<string, Limit> | undefined>(undefined)

  const pickedLocal = members.map((id) => store.bots.get(id)).filter((b): b is Bot => !!b)
  const picked = [...pickedLocal, ...remoteMembers.map(remoteMemberAsBot)]
  // Bots that can still join, filtered by the search.
  const q = query.trim().toLowerCase()
  const candidates = store.roster.filter((b) => !isGroup(b) && !members.includes(b.id) && (!q || b.name.toLowerCase().includes(q)))
  const remoteCandidates = remoteBotsForGroup(store.hello?.sharedSpaces, store.network, remoteMembers)
    .flatMap((g) => g.bots)
    .filter(
      (r) =>
        !remoteMembers.some((m) => m.address.toLowerCase() === r.address.toLowerCase()) &&
        (!q || r.name.toLowerCase().includes(q) || r.computer.toLowerCase().includes(q)),
    )
  const canSave = picked.length > 0 && !saving
  const shared = isSharedSpace(group) || remoteMembers.length > 0
  // "Alice, Bob" when no name is typed.
  const defaultName = picked.length ? picked.map((b) => b.name).join(', ') : 'Name'
  const current = store.bots.get(group.id)

  const toggle = (id: string) => {
    setMembers((list) => (list.includes(id) ? list.filter((m) => m !== id) : [...list, id]))
    setQuery('')
  }

  const toggleRemote = (remote: RemoteMember) => {
    setRemoteMembers((list) =>
      list.some((m) => m.address.toLowerCase() === remote.address.toLowerCase())
        ? list.filter((m) => m.address.toLowerCase() !== remote.address.toLowerCase())
        : [...list, remote],
    )
    setQuery('')
  }

  const save = () => {
    setSaving(true)
    setError(null)
    store
      .updateGroup({
        id: group.id,
        kind: 'group',
        name: name.trim() || defaultName,
        description: about.trim(),
        members,
        remoteMembers,
        pinned: current?.pinned,
        limits,
      })
      .then(dismiss)
      .catch((e: unknown) => setError(errorText(e)))
      .finally(() => setSaving(false))
  }

  return (
    <SheetPage>
      <ModalHeader icon="person.2" title={tr(shared ? 'Shared space' : 'Group chat')} trailing={saving ? <Spinner /> : <IconButton title="Save" icon="checkmark" disabled={!canSave} onClick={save} />} />
      <div className="group-scroll scroll-edges">
        <div className="group-form">
          <div className="group-identity">
            <GroupAvatar members={picked} size={84} />
            <input className="group-name" value={name} placeholder={defaultName} aria-label={tr('Name')} onChange={(e) => setName(e.target.value)} />
            <AutoTextArea className="group-about" value={about} placeholder="What this group works on" minRows={1} maxRows={4} onChange={setAbout} />
          </div>
          <VStack>
            <div className="group-section-title">{tr('Members')}</div>
            {pickedLocal.map((bot) => (
              <div key={bot.id} className="member-row fade-in">
                <BotAvatar bot={bot} size={32} animated={false} />
                <span className="member-name">{bot.name}</span>
                <IconButton title={tr('Remove {name}').replaceAll('{name}', () => bot.name)} icon="xmark" onClick={() => toggle(bot.id)} />
              </div>
            ))}
            {remoteMembers.map((remote) => (
              <div key={remote.address} className="member-row fade-in">
                <CharacterAvatar shape={remote.avatarShape} color={remote.avatarColor} size={32} mood="idle" />
                <VStack as="span" gap={1} grow>
                  <span className="member-name">{remote.name}</span>
                  {remote.computer ? <Text size="compactSecondary" tone="secondary" className="member-name">{remote.computer}</Text> : null}
                </VStack>
                <IconButton title={tr('Remove {name}').replaceAll('{name}', () => remote.name)} icon="xmark" onClick={() => toggleRemote(remote)} />
              </div>
            ))}
            {adding ? (
              <>
                <input
                  className="field-box fade-in group-search"
                  autoFocus
                  value={query}
                  placeholder={tr('Search bots')}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
                      if (candidates[0]) toggle(candidates[0].id)
                      else if (remoteCandidates[0]) toggleRemote(remoteCandidates[0])
                    }
                    if (e.key === 'Escape') setAdding(false)
                  }}
                />
                {candidates.map((bot) => (
                  <button key={bot.id} className="member-row press fade-in" aria-label={tr('Add {name}').replaceAll('{name}', () => bot.name)} onClick={() => toggle(bot.id)}>
                    <BotAvatar bot={bot} size={32} animated={false} />
                    <Text tone="secondary" className="member-name">{bot.name}</Text>
                    <Icon name="plus.circle" size={18} color="var(--secondary)" />
                  </button>
                ))}
                {remoteCandidates.map((remote) => (
                  <button key={remote.address} className="member-row press fade-in" aria-label={tr('Add {name}').replaceAll('{name}', () => remote.name)} onClick={() => toggleRemote(remote)}>
                    <CharacterAvatar shape={remote.avatarShape} color={remote.avatarColor} size={32} mood="idle" />
                    <VStack as="span" gap={1} grow>
                      <Text tone="secondary" className="member-name">{remote.name}</Text>
                      {remote.computer ? <Text size="compactSecondary" tone="tertiary" className="member-name">{remote.computer}</Text> : null}
                    </VStack>
                    <Icon name="plus.circle" size={18} color="var(--secondary)" />
                  </button>
                ))}
              </>
            ) : candidates.length || remoteCandidates.length ? (
              <button className="member-row press" onClick={() => setAdding(true)}>
                <span className="member-add-icon">
                  <Icon name="plus" size={16} color="var(--secondary)" />
                </span>
                <Text tone="secondary" className="member-name">{tr(`Add Member`)}</Text>
              </button>
            ) : null}
            <Text as="div" size="caption" tone="tertiary" className="group-note">
              {tr(shared ? 'Shared space syncs across participating computers over codync-network.' : 'Everyone answers in turn unless you @mention someone.')}
            </Text>
          </VStack>
          {current ? <GroupLimitsSection limits={limits} saved={current} set={(key, limit) => setLimits((l) => ({ ...l, [key]: limit }))} /> : null}
          {error ? <Text size="footnote" tone="danger" className="fade-in">{error}</Text> : null}
          {current ? (
            <button className="press group-delete" onClick={() => setConfirmDelete(current)}>
              {tr('Delete group chat')}
            </button>
          ) : null}
        </div>
      </div>
      <DeleteBotDialog bot={confirmDelete} onClose={() => setConfirmDelete(null)} onDeleted={dismiss} />
    </SheetPage>
  )
}

/** The one "Delete <bot>?" confirmation (kit `deleteBotConfirmation`). */
function DeleteBotDialog({ bot, onClose, onDeleted }: { bot: Bot | null; onClose: () => void; onDeleted: () => void }) {
  const store = useStore()
  const tr = useTr()
  return (
    <Dialog
      open={bot !== null}
      title={fill(tr('Delete {name}?'), { name: bot?.name ?? 'bot' })}
      message={tr(bot && isGroup(bot) ? 'Its bots and their own chats stay.' : 'Files it changed on your computer stay as they are.')}
      actions={[
        {
          title: 'Delete bot and its conversation',
          destructive: true,
          action: () => {
            if (bot) store.delete(bot)
            onDeleted()
          },
        },
      ]}
      onClose={onClose}
    />
  )
}
