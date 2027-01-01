import { TextInput, ToggleAction } from '../../components/Primitives'
import { useState, type ReactNode } from 'react'
import { fill } from '@shared/fill'
import { byComputer } from '@shared/groups-across'
import { isGroup, type Bot } from '@shared/models'
import { BotAvatar, CharacterAvatar, GroupAvatar } from '../../components/Avatar'
import { Button, ChoicePicker, Spinner } from '../../components/Controls'
import { ModalHeader, useDismiss } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ScrollPage } from '../../components/PageFrame'
import { asBot } from '../../store/bot-mirror'
import { useStore } from '../../store/context'
import { useTr } from '../../lib/use-language'
import type { ComputerChoice } from '../computer-choice'
import { errorText, fillDefaults, newDraft } from './drafts'
import { AvatarPicker, CloudNote } from './parts'
import { useGroupBots } from './use-group-bots'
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

/** A new group chat, laid out like a new bot: its face, an optional name, then the bots to put in it. */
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
  const create = async () => {
    const remoteMembers = elsewhere.map(({ id }) => ({ id }))
    await store.createGroup(name.trim() || defaultName, '', { members: members.filter((id) => store.bots.has(id)), ...(remoteMembers.length ? { remoteMembers } : {}) })
  }

  return (
    <CreateLayout
      title="New group chat"
      preview={<GroupAvatar members={picked} size={96} />}
      name={name}
      placeholder={defaultName || 'Name your group'}
      onName={setName}
      canCreate={members.length > 0}
      computer={computer}
      create={create}
    >
      {bots.length ? <MemberChoices bots={bots} members={members} toggle={toggle} /> : offered.length ? null : (
        <Text tone="secondary">{tr(`No bots yet. Create a bot first.`)}</Text>
      )}
      {byComputer(offered).map(({ computer, bots }) => (
        <VStack key={computer} role="group" aria-label={computer} align="center" gap={8}>
          <Text size="footnote" weight="medium" tone="secondary">{computer}</Text>
          {bots.some((b) => b.online) ? null : <Text size="caption" tone="tertiary">{fill(tr('Asked once {computer} is back'), { computer })}</Text>}
          <CloudNote bots={bots} />
          <MemberChoices bots={bots.map(asBot)} members={members} toggle={toggle} />
        </VStack>
      ))}
      {elsewhere.length ? <Text as="div" size="caption" tone="tertiary">{tr('A bot on another computer takes part once you allow it there.')}</Text> : null}
      <Text as="div" size="caption" tone="tertiary">{tr(`The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up.`)}</Text>
    </CreateLayout>
  )
}

/** Bots to put in the group, each picked with a click. */
function MemberChoices({ bots, members, toggle }: { bots: Bot[]; members: string[]; toggle: (id: string) => void }) {
  return (
    <HStack wrap justify="center" align="flex-start" gap={4} className="create-members">
      {bots.map((bot) => {
        const on = members.includes(bot.id)
        return (
          <ToggleAction key={bot.id} className="press create-member" pressed={on} onClick={() => toggle(bot.id)}>
            <span className={`swatch ${on ? 'on' : ''}`}>
              <BotAvatar bot={bot} size={44} animated={false} />
            </span>
            <Text size="caption" tone={on ? 'text' : 'secondary'} truncate className="create-member-name">{bot.name}</Text>
          </ToggleAction>
        )
      })}
    </HStack>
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
      <ScrollPage align="center" gap={20} className="create-body">
        {preview}
        <TextInput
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
        {error ? <Text size="footnote" tone="danger" className="fade-in">{tr(error)}</Text> : null}
      </ScrollPage>
      <HStack gap={8} wrap justify="flex-end" className="create-footer">
        {computer ? (
          <HStack gap={8} grow="words">
            <Text tone="secondary">{tr(`On`)}</Text>
            <ChoicePicker selection={computer.selection} options={computer.options} onChange={computer.onChange} />
          </HStack>
        ) : null}
        <HStack gap={8}>
          <Button kind="secondary" onClick={dismiss}>Cancel</Button>
          <Button onClick={submit} disabled={!ready}>{saving ? <Spinner color="currentColor" /> : 'Create'}</Button>
        </HStack>
      </HStack>
    </VStack>
  )
}
