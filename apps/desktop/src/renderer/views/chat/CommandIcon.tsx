import { useStore } from '../../store/context'
import { AgentIcon, agentTint } from '../../components/AgentIcon'
import { Icon, type Weight } from '../../components/Icon'
import { markedAgent } from './slash-commands'

/** A command's icon in the `/` list and its capsules: its source's SF Symbol, or the agent's logo for the agent's own. */
export function CommandIcon({ icon, size, color, weight }: { icon: string; size: number; color?: string; weight?: Weight }) {
  const store = useStore()
  const agent = markedAgent(icon)
  if (agent === null) return <Icon name={icon} size={size} color={color} weight={weight} />
  const registry = store.agentRegistry(agent)
  return <AgentIcon registry={registry} size={size} color={agentTint(registry)} />
}
