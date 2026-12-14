import { useState, type ReactNode } from 'react'
import { isGroup, remoteMemberAsBot, type Bot, type RemoteMember } from '@shared/models'
import { remoteBotsForGroup } from '@shared/network'
import { BotAvatar, CharacterAvatar, GroupAvatar } from '../../components/Avatar'
import { Button, ChoicePicker, Spinner } from '../../components/Controls'
import { ModalHeader, useDismiss } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { useTr } from '../../lib/use-language'
import type { ComputerChoice } from '../computer-choice'
import { errorText, fillDefaults, newDraft } from './drafts'
import { AvatarPicker } from './parts'
import './bots.css'

/**
 * A new bot from its looks and an optional name (Grok Bot's "Create New Bot"); the rest starts on
 * the defaults and changes in its Settings. Unnamed, the host names it after its first conversations.
 */
export function NewBotView({ computer }: { computer: ComputerChoice | null }) {
  const store = useStore()
  const [draft, setDraft] = useState(newDraft)

  const create = async () => {
    const bot = await store.save(fillDefaults(store, { ...draft, name: draft.name.trim() }))
    store.setSelection(bot.id)
  }

  return (
    <CreateLayout
      title="New bot"
      preview={<CharacterAvatar shape={draft.avatarShape} color={draft.avatarColor} size={96} />}
      name={draft.name}
      placeholder="Name your bot"
      onName={(name) => setDraft((d) => ({ ...d, name }))}
      canCreate
      computer={computer}
      create={create}
    >
      <AvatarPicker
        shape={draft.avatarShape}
        color={draft.avatarColor}
        onShape={(avatarShape) => setDraft((d) => ({ ...d, avatarShape }))}
        onColor={(avatarColor) => setDraft((d) => ({ ...d, avatarColor }))}
      />
    </CreateLayout>
  )
}

/** A new group chat or Shared Space, laid out like a new bot: its face, an optional name, then the bots to put in it. */
export function NewGroupView({ computer }: { computer: ComputerChoice | null }) {
  const tr = useTr()
  const store = useStore()
  const [name, setName] = useState('')
  const [members, setMembers] = useState<string[]>([])
  const [remoteMembers, setRemoteMembers] = useState<RemoteMember[]>([])
  const bots = store.roster.filter((b) => !isGroup(b))
  const remoteGroups = remoteBotsForGroup(store.hello?.sharedSpaces, store.network)
  const pickedLocal = members.map((id) => store.bots.get(id)).filter((b): b is Bot => !!b)
  const picked = [...pickedLocal, ...remoteMembers.map(remoteMemberAsBot)]
  // "Alice, Bob" when no name is typed.
  const defaultName = picked.map((b) => b.name).join(', ')
  const shared = remoteMembers.length > 0

  const toggle = (id: string) => setMembers((list) => (list.includes(id) ? list.filter((m) => m !== id) : [...list, id]))
  const toggleRemote = (member: RemoteMember) =>
    setRemoteMembers((list) =>
      list.some((m) => m.address.toLowerCase() === member.address.toLowerCase())
        ? list.filter((m) => m.address.toLowerCase() !== member.address.toLowerCase())
        : [...list, member],
    )
  const create = async () => {
    const remotes = store.sharedSpaces ? remoteMembers : []
    await store.createGroup(name.trim() || defaultName, '', members, remotes)
  }

  return (
    <CreateLayout
      title={shared ? 'New shared space' : 'New group chat'}
      preview={<GroupAvatar members={picked} size={96} />}
      name={name}
      placeholder={defaultName || (shared ? 'Name your shared space' : 'Name your group')}
      onName={setName}
      canCreate={picked.length > 0}
      computer={computer}
      create={create}
    >
      {bots.length || remoteGroups.length ? (
        <VStack gap={12}>
          {bots.length ? (
            <HStack wrap justify="center" align="flex-start" gap={4} className="create-members">
              {bots.map((bot) => {
                const on = members.includes(bot.id)
                return (
                  <button key={bot.id} className="press create-member" aria-pressed={on} onClick={() => toggle(bot.id)}>
                    <span className={`swatch ${on ? 'on' : ''}`}>
                      <BotAvatar bot={bot} size={44} animated={false} />
                    </span>
                    <Text size="caption" tone={on ? 'text' : 'secondary'} truncate className="create-member-name">{bot.name}</Text>
                  </button>
                )
              })}
            </HStack>
          ) : null}
          {remoteGroups.map((group) => (
            <VStack key={group.computer} gap={6}>
              <Text as="div" size="caption" tone="tertiary">
                {group.computer} · {group.online ? tr('Online') : tr('Offline')}
              </Text>
              <HStack wrap justify="center" align="flex-start" gap={4} className="create-members">
                {group.bots.map((remote) => {
                  const on = remoteMembers.some((m) => m.address.toLowerCase() === remote.address.toLowerCase())
                  return (
                    <button key={remote.address} className="press create-member" aria-pressed={on} onClick={() => toggleRemote(remote)}>
                      <span className={`swatch ${on ? 'on' : ''}`}>
                        <CharacterAvatar shape={remote.avatarShape} color={remote.avatarColor} size={44} mood="idle" />
                      </span>
                      <Text size="caption" tone={on ? 'text' : 'secondary'} truncate className="create-member-name">{remote.name}</Text>
                    </button>
                  )
                })}
              </HStack>
            </VStack>
          ))}
        </VStack>
      ) : (
        <Text tone="secondary">{tr(`No bots yet. Create a bot first.`)}</Text>
      )}
      <Text as="div" size="caption" tone="tertiary">
        {tr(shared ? 'Shared space syncs across participating computers over codync-network.' : 'Everyone answers in turn unless you @mention someone.')}
      </Text>
    </CreateLayout>
  )
}

/** The create sheet both share: the face, a centered name field, the choices, then Cancel / Create. */
function CreateLayout({ title, preview, name, placeholder, onName, canCreate, computer, create, children }: {
  title: string
  preview: ReactNode
  name: string
  placeholder: string
  onName: (name: string) => void
  canCreate: boolean
  computer: ComputerChoice | null
  create: () => Promise<void>
  children: ReactNode
}) {
  const store = useStore()
  const tr = useTr()
  const dismiss = useDismiss()
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const ready = canCreate && !saving && store.connection.kind === 'online'

  const submit = () => {
    if (!ready) return
    setSaving(true)
    setError(null)
    create()
      .then(dismiss)
      .catch((e: unknown) => setError(errorText(e)))
      .finally(() => setSaving(false))
  }

  return (
    <VStack className="create-sheet">
      <ModalHeader title={tr(title)} />
      <VStack align="center" gap={20} className="create-body scroll-edges">
        {preview}
        <input
          className="field-box create-name"
          autoFocus
          value={name}
          placeholder={tr(placeholder)}
          aria-label={tr('Name')}
          onChange={(e) => onName(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.nativeEvent.isComposing && e.keyCode !== 229) submit()
          }}
        />
        {children}
        {error ? <Text size="footnote" tone="danger" className="fade-in">{error}</Text> : null}
      </VStack>
      <HStack gap={8} className="create-footer">
        {computer ? (
          <HStack gap={8} shrink>
            <Text tone="secondary">{tr(`On`)}</Text>
            <ChoicePicker selection={computer.selection} options={computer.options} onChange={computer.onChange} />
          </HStack>
        ) : null}
        <Spacer />
        <Button kind="secondary" onClick={dismiss}>Cancel</Button>
        <Button onClick={submit} disabled={!ready}>{saving ? <Spinner color="currentColor" /> : 'Create'}</Button>
      </HStack>
    </VStack>
  )
}
