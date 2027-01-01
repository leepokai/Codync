import { useState } from 'react'
import { CharacterAvatar } from '../../components/Avatar'
import { ChoicePicker } from '../../components/Controls'
import { ScrollPage } from '../../components/PageFrame'
import { TextInput } from '../../components/Primitives'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import type { ComputerChoice } from '../computer-choice'
import { CreateSheet, OnComputer, useCreation } from './CreateSheet'
import { fillDefaults, newDraft } from './drafts'
import { AvatarPicker } from './parts'
import './bots.css'

/**
 * A new bot from its looks and an optional name (Grok Bot's "Create New Bot"); the rest starts on
 * the defaults and changes in its Settings. Unnamed, the host names it after its first conversations.
 */
export function NewBotView({ computer }: { computer: ComputerChoice | null }) {
  const tr = useTr()
  const store = useStore()
  const [draft, setDraft] = useState(newDraft)
  const creation = useCreation(async () => {
    const bot = await store.save(fillDefaults(store, { ...draft, name: draft.name.trim() }))
    store.setSelection(bot.id)
  }, store.connection.kind === 'online')

  return (
    <CreateSheet title="New bot" creation={creation} on={computer ? <OnComputer><ChoicePicker selection={computer.selection} options={computer.options} onChange={computer.onChange} verbatim /></OnComputer> : null}>
      <ScrollPage align="center" gap={20} className="create-body">
        <CharacterAvatar shape={draft.avatarShape} color={draft.avatarColor} size={96} />
        <TextInput
          className="field-box create-name"
          autoFocus
          value={draft.name}
          placeholder={tr('Name your bot')}
          aria-label={tr('Name')}
          onChange={(e) => setDraft((d) => ({ ...d, name: e.target.value }))}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.nativeEvent.isComposing && e.keyCode !== 229) creation.submit()
          }}
        />
        <AvatarPicker
          shape={draft.avatarShape}
          color={draft.avatarColor}
          onShape={(avatarShape) => setDraft((d) => ({ ...d, avatarShape }))}
          onColor={(avatarColor) => setDraft((d) => ({ ...d, avatarColor }))}
        />
        {creation.error ? <Text size="footnote" tone="danger" className="fade-in">{tr(creation.error)}</Text> : null}
      </ScrollPage>
    </CreateSheet>
  )
}
