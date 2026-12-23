import type { Bot } from '@shared/models'
import { AgentIcon } from '../../components/AgentIcon'
import { BotAvatar } from '../../components/Avatar'
import { useStore } from '../../store/context'

/** The mark of a bot or one of its threads as a party: always the bot's avatar, so a thread shows whose it is; for a
 * thread without a bot the logo of `agent`, which runs it. */
export function PartyMark({ bot, agent = bot.backend, size, className }: { bot: Bot; agent?: string; size: number; className?: string }) {
  const store = useStore()
  return (
    <span className={className ? `party-mark ${className}` : 'party-mark'} aria-hidden>
      {bot.plain ? <AgentIcon registry={store.agentRegistry(agent)} size={size} /> : <BotAvatar bot={bot} size={size} animated={false} />}
    </span>
  )
}
