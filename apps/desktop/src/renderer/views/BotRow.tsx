import { memo } from 'react'
import { runningAgent } from '@shared/fallbacks'
import { fill } from '@shared/fill'
import { everyone } from '@shared/groups-across'
import { folderName, isGroup, type Bot } from '@shared/models'
import { lastLine, rosterLine } from '@shared/work'
import { AvatarWithStatus, type AvatarFace } from '../components/Avatar'
import { Icon } from '../components/Icon'
import { HStack, VStack } from '../components/Stack'
import { Text } from '../components/Text'
import { ThinkingOrb } from '../components/ThinkingOrb'
import { NotificationDot } from '../components/NotificationDot'
import { messagePreview } from '../lib/message-preview'
import { useModel } from '../lib/observable'
import { useTr } from '../lib/use-language'
import type { BotStore } from '../store/bot-store'

/** A roster row: avatar with status, name, the live activity or last message (Grok Bot's desktop sidebar), and its
 * chat's notification dot at the end.
 * `agent` is the one whose logo marks the avatar, if any; with `portrait` its picture is the face instead (a group's,
 * its members' agents). */
export const BotRow = memo(function BotRow({ bot, store, usingComputer, members, agent, portrait = false }: { bot: Bot; store: BotStore; usingComputer: boolean; members: Bot[]; agent: string | null; portrait?: boolean }) {
  const tr = useTr()
  // The cached roster paints before hello names the agents. Follow the store so that arrival replaces "Custom agent".
  useModel(store)
  return (
    <HStack gap={10} className="bot-row">
      <AvatarWithStatus bot={bot} members={members} size={30} face={rowFace(bot, members, store, agent, portrait)} />
      <VStack gap={2} className="bot-row-text">
        <HStack align="baseline" gap={4}>
          {bot.pinned ? <Icon name="pin.fill" size={10} color="var(--tertiary)" /> : null}
          <Text size="body" weight={bot.dot ? 'semibold' : 'medium'} tone="text" truncate>{bot.name}</Text>
          {bot.ownedBy ? <Text size="footnote" tone="secondary" truncate>{fill(tr('on {computer}'), { computer: bot.ownedBy.computer })}</Text> : null}
          {usingComputer ? <Icon name="cursorarrow.motionlines" size={10} color="var(--accent)" title={tr('Using the computer')} /> : null}
        </HStack>
        <HStack gap={6}>
          <HStack align="stretch" grow>
            <Preview bot={bot} store={store} />
          </HStack>
          {bot.dot ? <NotificationDot dot={bot.dot} /> : null}
        </HStack>
      </VStack>
    </HStack>
  )
})

/** The most pressing thing first: it needs you, what its chat does, how many tasks work and wait;
 * otherwise the last message (Grok Bot row behavior). */
function Preview({ bot, store }: { bot: Bot; store: BotStore }) {
  const tr = useTr()
  const place = folderName(bot, tr)
  const line = rosterLine(bot, tr)
  if (bot.ownedBy?.reach === 'away') return <Text size="callout" tone="secondary" truncate>{fill(tr('{computer} is away'), { computer: bot.ownedBy.computer })}</Text>
  if (line?.kind === 'needsYou') {
    return (
      <HStack as="span" gap={6}>
        <ThinkingOrb state="listening" size={16} color="var(--warning)" />
        <Text size="callout" tone="attention" lines={2}>{line.text}</Text>
      </HStack>
    )
  }
  if (line?.kind === 'working') {
    return (
      <HStack as="span" gap={6}>
        <ThinkingOrb size={13} color="var(--secondary)" />
        <Text size="callout" tone="secondary" truncate>{line.text}</Text>
      </HStack>
    )
  }
  if (line) return <Text size="callout" tone="secondary" truncate>{line.text}</Text>
  if (bot.status === 'failed') return <Text size="callout" tone="danger" truncate>{messagePreview(lastLine(bot, tr) ?? tr(`Something went wrong`))}</Text>
  return <Text size="callout" tone="secondary" truncate>{messagePreview(lastLine(bot, tr) ?? (isGroup(bot) ? fill(tr('{count} bots'), { count: String(everyone(bot).length) }) : `${store.backendName(bot.backend)} · ${place}`))}</Text>
}

/** The row's avatar face: the agent's picture with `portrait`, its logo as a badge otherwise, or the character. */
function rowFace(bot: Bot, members: Bot[], store: BotStore, agent: string | null, portrait: boolean): AvatarFace {
  if (portrait && isGroup(bot)) return { kind: 'groupPictures', registries: members.map((member) => store.agentRegistry(runningAgent(member))) }
  if (!agent) return { kind: 'character' }
  return { kind: portrait ? 'picture' : 'badge', registry: store.agentRegistry(agent) }
}
