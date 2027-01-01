import type { ReactNode } from 'react'
import type { GroupCandidate } from '@shared/groups-across'
import type { Bot } from '@shared/models'
import { oneLine } from '@shared/one-line'
import { BotAvatar, GroupAvatar } from '../../components/Avatar'
import { CardForm, CardSection } from '../../components/Controls'
import { TextArea } from '../../components/Primitives'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { CloudNote } from './parts'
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

/** The bots a group has or can take in, one a row, over a `note` on the ones picked and how they answer. */
export function MembersSection({ note, children }: { note?: string; children: ReactNode }) {
  const tr = useTr()
  return (
    <CardSection
      title="Members"
      footer={
        <VStack gap={8}>
          {note ? <Text size="caption" tone="secondary">{note}</Text> : null}
          <Text size="caption" tone="secondary">{tr(`The bot that answered last replies. @mention the ones you want, or @all: of several, the last one you mention sums up.`)}</Text>
        </VStack>
      }
    >
      {children}
    </CardSection>
  )
}

/** The row over the bots of another computer that a group can take in: its name, who else reads the group then, and a
 * `note`. */
export function CandidatesHeading({ computer, bots, note }: { computer: string; bots: GroupCandidate[]; note?: string }) {
  return (
    <VStack gap={2}>
      <Text size="footnote" weight="medium" tone="secondary" truncate>{computer}</Text>
      <CloudNote bots={bots} />
      {note ? <Text size="caption" tone="tertiary">{note}</Text> : null}
    </VStack>
  )
}

/** A member, or a bot that could be one: its face, its name over what there is to say of it, and a control at the end. */
export function MemberRow({ bot, line, dimmed = false, children }: { bot: Bot; line?: string; dimmed?: boolean; children: ReactNode }) {
  return (
    <HStack as="span" gap={14} grow className="group-member fade-in">
      <BotAvatar bot={bot} size={32} animated={false} />
      <VStack as="span" gap={2} grow>
        <Text tone={dimmed ? 'secondary' : 'text'} truncate>{bot.name}</Text>
        {line ? <Text size="compactSecondary" tone="secondary" truncate>{line}</Text> : null}
      </VStack>
      {children}
    </HStack>
  )
}
