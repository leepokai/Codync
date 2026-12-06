import { createContext, useContext } from 'react'
import { useStore } from '../../store/context'
import { usePlugins } from '../marketplace/plugins'
import { isGroup } from '@shared/models'
import { CommandIcon } from './CommandIcon'
import { capsuleShows, sentPieces } from './command-capsules'
import { capsules as capsulesOf, chatCommands, slashCommands } from './slash-commands'

/** Whether the messages below are a thread's, where only skills and the agent's commands act (`chatCommands`). */
export const InThread = createContext(false)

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
  const bot = store.bots.get(botId) ?? null
  const members = bot && isGroup(bot) ? store.members(bot) : []
  const hostVersion = store.hostVersion?.version
  const capsules = capsulesOf(chatCommands(slashCommands(bot, '', plugins.installedSkills, members, hostVersion, store.hasPlanThreads), inThread), hostVersion)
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
