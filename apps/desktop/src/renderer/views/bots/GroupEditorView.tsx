import { Action, TextInput } from '../../components/Primitives'
import { useState } from 'react'
import type { Limit } from '@shared/limits'
import { isGroup, type Bot } from '@shared/models'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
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
  const candidates = store.roster.filter((b) => !isGroup(b) && !members.includes(b.id) && (!q || b.name.toLowerCase().includes(q)))
  const canSave = members.length > 0 && !saving
  // "Alice, Bob" when no name is typed.
  const defaultName = picked.length ? picked.map((b) => b.name).join(', ') : 'Name'
  const current = store.bots.get(group.id)

  const toggle = (id: string) => {
    setMembers((list) => (list.includes(id) ? list.filter((m) => m !== id) : [...list, id]))
    setQuery('')
  }

  const save = () => {
    setSaving(true)
    setError(null)
    store
      .updateGroup({ id: group.id, kind: 'group', name: name.trim() || defaultName, description: about.trim(), members, pinned: current?.pinned, limits })
      .then(dismiss)
      .catch((e: unknown) => setError(errorText(e)))
      .finally(() => setSaving(false))
  }

  return (
    <SheetPage>
      <ModalHeader icon="person.2" title={tr(`Group chat`)} trailing={saving ? <Spinner /> : <IconButton title="Save" icon="checkmark" disabled={!canSave} onClick={save} />} />
      <div className="group-scroll tw:flex-1 tw:min-h-0 tw:overflow-y-auto scroll-edges">
        <div className="group-form tw:flex tw:flex-col tw:gap-7 tw:[padding:8px_20px_24px]">
          <div className="group-identity tw:flex tw:flex-col tw:items-center tw:gap-2.5">
            <GroupAvatar members={picked} size={84} />
            <TextInput className="group-name tw:w-full tw:text-center tw:bg-transparent tw:text-text tw:[resize:none] tw:[font-size:var(--text-title)] tw:font-semibold tw:mt-1.5" value={name} placeholder={defaultName} aria-label={tr('Name')} onChange={(e) => setName(e.target.value)} />
            <AutoTextArea className="group-about tw:w-full tw:text-center tw:bg-transparent tw:text-text tw:[resize:none] tw:[font-size:var(--text-body)] tw:text-secondary tw:[line-height:1.35]" value={about} placeholder="What this group works on" minRows={1} maxRows={4} onChange={setAbout} />
          </div>
          <VStack>
            <div className="group-section-title tw:[font-size:var(--text-body)] tw:font-semibold tw:text-secondary tw:pb-1">{tr('Members')}</div>
            {picked.map((bot) => (
              <div key={bot.id} className="member-row tw:flex tw:items-center tw:gap-3.5 tw:[width:calc(100%_+_16px)] tw:min-h-12 tw:[margin:0_-8px] tw:py-1 tw:px-2 tw:[border-radius:var(--radius-m)] tw:text-left tw:[transition:background-color_var(--hover),_transform_var(--press)] tw:[&.removable:hover]:[background:var(--bubble-agent)] tw:[&.removable_>_:last-child:not(.member-open)]:opacity-0 tw:[&.removable_>_:last-child:not(.member-open)]:[transition:opacity_var(--hover)] tw:[&.removable:hover_>_:last-child]:opacity-100 tw:[&.removable:focus-within_>_:last-child]:opacity-100 fade-in">
                <BotAvatar bot={bot} size={32} animated={false} />
                <span className="member-name tw:flex-1 tw:min-w-0 tw:text-text tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis">{bot.name}</span>
                <IconButton title={tr('Remove {name}').replaceAll('{name}', () => bot.name)} icon="xmark" onClick={() => toggle(bot.id)} />
              </div>
            ))}
            {adding ? (
              <>
                <TextInput
                  className="field-box tw:block tw:w-full tw:py-2 tw:px-2.5 tw:bg-background tw:[border-radius:var(--radius-m)] tw:text-text tw:select-text tw:[cursor:text] tw:focus:[outline:2px_solid_var(--secondary)] fade-in group-search tw:my-1.5 tw:mx-0 tw:bg-surface"
                  autoFocus
                  value={query}
                  placeholder={tr('Search bots')}
                  onChange={(e) => setQuery(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && !e.nativeEvent.isComposing && candidates[0]) toggle(candidates[0].id)
                    if (e.key === 'Escape') setAdding(false)
                  }}
                />
                {candidates.map((bot) => (
                  <Action key={bot.id} className="member-row tw:flex tw:items-center tw:gap-3.5 tw:[width:calc(100%_+_16px)] tw:min-h-12 tw:[margin:0_-8px] tw:py-1 tw:px-2 tw:[border-radius:var(--radius-m)] tw:text-left tw:[transition:background-color_var(--hover),_transform_var(--press)] tw:[&.removable:hover]:[background:var(--bubble-agent)] tw:[&.removable_>_:last-child:not(.member-open)]:opacity-0 tw:[&.removable_>_:last-child:not(.member-open)]:[transition:opacity_var(--hover)] tw:[&.removable:hover_>_:last-child]:opacity-100 tw:[&.removable:focus-within_>_:last-child]:opacity-100 press fade-in" aria-label={tr('Add {name}').replaceAll('{name}', () => bot.name)} onClick={() => toggle(bot.id)}>
                    <BotAvatar bot={bot} size={32} animated={false} />
                    <Text tone="secondary" className="member-name tw:flex-1 tw:min-w-0 tw:text-text tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis">{bot.name}</Text>
                    <Icon name="plus.circle" size={18} color="var(--secondary)" />
                  </Action>
                ))}
              </>
            ) : candidates.length ? (
              <Action className="member-row tw:flex tw:items-center tw:gap-3.5 tw:[width:calc(100%_+_16px)] tw:min-h-12 tw:[margin:0_-8px] tw:py-1 tw:px-2 tw:[border-radius:var(--radius-m)] tw:text-left tw:[transition:background-color_var(--hover),_transform_var(--press)] tw:[&.removable:hover]:[background:var(--bubble-agent)] tw:[&.removable_>_:last-child:not(.member-open)]:opacity-0 tw:[&.removable_>_:last-child:not(.member-open)]:[transition:opacity_var(--hover)] tw:[&.removable:hover_>_:last-child]:opacity-100 tw:[&.removable:focus-within_>_:last-child]:opacity-100 press" onClick={() => setAdding(true)}>
                <span className="member-add-icon tw:grid tw:[place-items:center] tw:w-8">
                  <Icon name="plus" size={16} color="var(--secondary)" />
                </span>
                <Text tone="secondary" className="member-name tw:flex-1 tw:min-w-0 tw:text-text tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis">{tr(`Add Member`)}</Text>
              </Action>
            ) : null}
            <Text as="div" size="caption" tone="tertiary" className="group-note tw:[padding:10px_0_0]">{tr(`Everyone answers in turn unless you @mention someone.`)}</Text>
          </VStack>
          {current ? <GroupLimitsSection limits={limits} saved={current} set={(key, limit) => setLimits((l) => ({ ...l, [key]: limit }))} /> : null}
          {error ? <Text size="footnote" tone="danger" className="fade-in">{error}</Text> : null}
          {current ? (
            <Action className="press group-delete tw:self-start tw:[font-size:var(--text-body)] tw:font-normal tw:text-danger" onClick={() => setConfirmDelete(current)}>
              {tr('Delete group chat')}
            </Action>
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
