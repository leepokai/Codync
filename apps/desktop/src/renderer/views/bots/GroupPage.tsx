import type { ReactNode, Ref } from 'react'
import type { Bot } from '@shared/models'
import { oneLine } from '@shared/one-line'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
import { CardForm, CardSection } from '../../components/Controls'
import { TextArea } from '../../components/Primitives'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import './bots.css'

/** A group's page, where it is made (`NewGroupView`) or changed (`GroupEditorView`): its members' faces over cards of
 * rows, as on the phones. */
export function GroupPage({ members, children }: { members: Bot[]; children: ReactNode }) {
  return (
    <CardForm>
      <HStack justify="center">
        <GroupAvatar members={members} size={84} />
      </HStack>
      {children}
    </CardForm>
  )
}

/** A group's name, whole however long: the field wraps, but what it holds is one line. `onReturn`, or the end of the
 * typing, is what Return does. */
export function GroupNameField({ name, prompt, autoFocus, onChange, onReturn }: {
  name: string
  prompt: string
  autoFocus?: boolean
  onChange: (name: string) => void
  onReturn?: () => void
}) {
  const tr = useTr()
  return (
    <label className="whole-row">
      <TextArea
        className="group-field group-name"
        rows={1}
        autoFocus={autoFocus}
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
          if (e.key !== 'Enter' || e.nativeEvent.isComposing || e.keyCode === 229) return
          e.preventDefault()
          if (onReturn) onReturn()
          else e.currentTarget.blur()
        }}
      />
    </label>
  )
}

/** The bots a group has or can take in, one a row, over the `notes` on the ones picked and how they answer. `ref` is
 * those notes, which a row can lead to. */
export function MembersSection({ notes = [], ref, children }: { notes?: string[]; ref?: Ref<HTMLDivElement>; children: ReactNode }) {
  const tr = useTr()
  return (
    <CardSection
      title="Members"
      footer={
        <VStack>
          <div ref={ref} className="members-notes" role="status">
            {notes.map((note) => <Text key={note} as="div" size="caption" tone="secondary">{note}</Text>)}
          </div>
          <Text size="caption" tone="secondary">{tr(`The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up.`)}</Text>
        </VStack>
      }
    >
      {children}
    </CardSection>
  )
}

/** The row over the bots of one computer that a group can take in: its name, who else reads the group where it is a
 * `cloud` one, and the `note` on it while it is `away`. The note's room is kept all along, over the name, so that no row
 * moves when the computer goes or comes back. */
export function CandidatesHeading({ computer, cloud, note, away = false }: { computer: string; cloud: boolean; note?: string; away?: boolean }) {
  const tr = useTr()
  return (
    <VStack gap={2}>
      {note && !away ? <Text size="caption" aria-hidden className="unseen">{note}</Text> : null}
      <Text size="footnote" weight="medium" tone="secondary">{computer}</Text>
      {cloud ? <Text size="caption" tone="tertiary">{tr('A cloud computer: its provider can read what is said in the group.')}</Text> : null}
      {note && away ? <Text size="caption" tone="tertiary">{note}</Text> : null}
    </VStack>
  )
}

/** A member, or a bot that could be one: its face, its whole name (two can begin alike) over what there is to say of it,
 * and a control at the end. */
export function MemberRow({ bot, line, dimmed = false, children }: { bot: Bot; line?: string; dimmed?: boolean; children: ReactNode }) {
  return (
    <HStack as="span" gap={14} grow className="group-member fade-in">
      <BotAvatar bot={bot} size={32} animated={false} />
      <VStack as="span" gap={2} grow>
        <Text tone={dimmed ? 'secondary' : 'text'}>{bot.name}</Text>
        {line ? <Text size="compactSecondary" tone="secondary" truncate>{line}</Text> : null}
      </VStack>
      {children}
    </HStack>
  )
}
