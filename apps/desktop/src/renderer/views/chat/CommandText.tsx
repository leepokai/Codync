import { createContext, useContext, useEffect } from 'react'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import type { ThreadRef } from '../../store/bot-store'
import { useStore } from '../../store/context'
import { usePlugins } from '../marketplace/plugins'
import { isGroup, type Entry } from '@shared/models'
import { sentText } from './requests'
import { CommandIcon } from './CommandIcon'
import { capsuleShows, sentPieces } from './command-capsules'
import { capsules as capsulesOf, chatCommands, slashCommands } from './slash-commands'

/** The thread whose messages these are (its bot and task, and its own id), or null in a chat: in a thread only skills
 * and the agent's commands act (`chatCommands`), and own words on its cards go to it (`sendToThread`). */
export const InThread = createContext<{ thread: ThreadRef; threadId: string } | null>(null)

/** The messages `command_bubble_unresolved` went for this run: a bubble mounts again each time its chat opens. */
const unresolvedReported = new Set<string>()

/**
 * A user message's text as its bubble shows it, in the bot's chat and in a thread alike: its commands drawn as capsules
 * (`CommandText`), else the plain text. `botId`: the bot whose commands count (a thread's entry may carry another id).
 */
export function SentText({ entry, botId = entry.botId }: { entry: Entry; botId?: string }) {
  const store = useStore()
  const inThread = useContext(InThread)
  const tr = useTr()
  const text = sentText(entry.data, tr)
  // A command with no bot to read it from shows as text: what this bubble once did in a thread (its entry carries the
  // thread's id). Counted once per message, so a later version shows whether it still happens.
  const unresolved = text.startsWith('/') && !store.bots.has(botId)
  useEffect(() => {
    if (!unresolved || unresolvedReported.has(entry.id)) return
    unresolvedReported.add(entry.id)
    analytics.track({ event: 'command_bubble_unresolved', where: inThread ? 'thread' : 'chat' })
  }, [entry.id, unresolved, inThread])
  if (!text.includes('/')) return <span data-find-text>{text}</span>
  return <CommandText botId={botId} text={text} written={entry.data.from === 'host' || !!entry.data.mcp} />
}

/**
 * A sent message's text with each `/<name>` that acts there drawn as the composer's capsule (its source's symbol and
 * its title, `.command-capsule`): any command leading it, a skill the host read later in it. `written`: the host or an
 * outside app wrote it, so only a leading one counts. The capsule copies and finds as its `/<name>` text. The chat's
 * composer reads the computer's skills (`Plugins.load`).
 */
export function CommandText({ botId, text, written }: { botId: string; text: string; written: boolean }) {
  const store = useStore()
  const inThread = useContext(InThread)
  const plugins = usePlugins(store)
  const tr = useTr()
  const bot = store.bots.get(botId) ?? null
  const members = bot && isGroup(bot) ? store.members(bot) : []
  const capsules = capsulesOf(chatCommands(slashCommands(bot, '', plugins.installedSkills, members, store.hasPlanThreads), inThread !== null), tr)
  return (
    <span data-find-text>
      {sentPieces(text, capsules, written).map((piece, i) => {
        if (piece.kind === 'text') return piece.text
        const shown = capsuleShows(piece.name, capsules.get(piece.name))
        return (
          <span key={i} className="command-capsule" data-command={piece.name} data-icon={shown.icon} title={shown.tooltip}>
            <span className="command-capsule-icon"><CommandIcon icon={shown.icon} size={12} /></span>
            <span>{shown.name}</span>
          </span>
        )
      })}
    </span>
  )
}
