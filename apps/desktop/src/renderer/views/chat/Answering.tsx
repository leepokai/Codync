import { useMemo } from 'react'
import type { Answering, Bot, Entry } from '@shared/models'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { avatarColor } from '../../lib/theme'
import { useTr } from '../../lib/use-language'
import { useStoreRef as useStore } from '../../store/context'
import { PartyMark } from './PartyMark'
import { stepsOf } from './steps'
import { prefs, usePref } from '../../lib/prefs'
import { WorkingIndicator } from './WorkingIndicator'

/** Who is answering in the group or on the page `chat`, a row each, and whoever goes last and sums up, from the start. */
export function AnsweringRows({ chat, entries }: { chat: Bot; entries: Entry[] }) {
  return (
    <VStack gap={8} className="agent-inset">
      {chat.answering.map((one) => <AnsweringRow key={`${one.id}-${one.startedAt ?? 0}`} one={one} entries={entries} />)}
    </VStack>
  )
}

function AnsweringRow({ one, entries }: { one: Answering; entries: Entry[] }) {
  const tr = useTr()
  const bot = useStore().bots.get(one.bot ?? '')
  const [details] = usePref(prefs.thinkingDetails)
  const steps = useMemo(() => (details ? stepsOf(one, entries) : []), [details, one, entries])
  return (
    <HStack gap={8} align="flex-start" className="answering-row">
      <HStack gap={8} className="answering-name">
        {bot ? <PartyMark bot={bot} size={26} /> : null}
        <Text size="subheadline" weight="medium" tone="secondary" truncate style={bot ? { color: avatarColor(bot.avatarColor) } : undefined}>{one.name}</Text>
      </HStack>
      {one.working
        ? <WorkingIndicator now={{ activity: one.activity, startedAt: one.startedAt, needsYou: one.needsYou }} steps={steps} />
        : <Text size="footnote" tone="tertiary" className="answering-next">{tr(one.sumsUp ? 'Sums up at the end' : 'Waiting')}</Text>}
    </HStack>
  )
}
