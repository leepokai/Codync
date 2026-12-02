import { useStore } from '../../store/context'
import { usePlugins } from '../marketplace/plugins'
import { isGroup } from '@shared/models'
import { Icon } from '../../components/Icon'
import { chipShows, sentPieces } from './skill-chips'
import { chipSkills, slashCommands } from './slash-commands'

/**
 * A sent message's text with each `/<skill id>` the host read as a skill drawn as the composer's chip (symbol and name,
 * `.skill-chip`). `written`: the host or an outside app wrote it, so only a leading one counts. The chip copies and
 * finds as its `/<id>` text. The chat's composer reads the computer's skills (`Plugins.load`).
 */
export function SkillText({ botId, text, written }: { botId: string; text: string; written: boolean }) {
  const store = useStore()
  const plugins = usePlugins(store)
  const bot = store.bots.get(botId) ?? null
  const members = bot && isGroup(bot) ? store.members(bot) : []
  const hostVersion = store.hostVersion?.version
  const skills = chipSkills(slashCommands(bot, '', plugins.installedSkills, members, hostVersion), hostVersion)
  return (
    <span data-find-text>
      {sentPieces(text, new Set(skills.keys()), written).map((piece, i) => {
        if (piece.kind === 'text') return piece.text
        const shown = chipShows(piece.id, skills.get(piece.id))
        return (
          <span key={i} className="skill-chip" data-skill={piece.id} title={shown.tooltip}>
            <span className="skill-chip-icon"><Icon name="book.pages" size={12} /></span>
            <span>{shown.name}</span>
          </span>
        )
      })}
    </span>
  )
}
