import { useState } from 'react'
import { addChoices, freeLogins, MAX_FALLBACKS, moveFallback, restLine, restOf, runningAgent, sameLogin, stepAgents, stepBannerPhrase, stepLogin, stepLogins, stepOn, type AddChoice, type Login } from '@shared/fallbacks'
import type { Backend, Bot, BotDraft, Fallback } from '@shared/models'
import { AgentIcon } from '../../components/AgentIcon'
import { Button, DropdownMenu, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import type { MenuItem } from '../../components/Menu'
import { Dialog } from '../../components/Overlay'
import { HStack, IconSlot, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'
import { useStore } from '../../store/context'
import { useAgentModels } from './agent-models'
import { ModelPicker } from './ModelPicker'
import { loginSeats } from './seats'
import { useLoginName } from './use-login-name'
import './bots.css'

const ABOUT =
  "When this bot's agent runs out of usage, is rate limited, signed out or won't start, the next agent here carries on in the same chat, with the same memory and workspace. The bot goes back to its own agent when it recovers. A fallback that uses an API key costs money. To fall back between one agent's models, set that in the agent itself (Claude Code's fallbackModel)."

const SAME_SESSION = 'Another login of the same agent picks up the same session, so nothing of the conversation is lost.'

/** The Agent card's first row while the bot runs on a fallback, with the way back to its own agent. */
export function AgentStepBanner({ bot }: { bot: Bot }) {
  const store = useStore()
  const tr = useTr()
  // "Claude Code (Work)": a login on a login profile, and the computer's own when it's asked for by name.
  const name = useLoginName()
  // The phrase is translated before its names go in, so a login profile named "Work while traveling" stays one name.
  const banner = stepBannerPhrase(bot, name, Date.now())
  return (
    <HStack gap={8} className="fade-in">
      <AgentIcon registry={store.agentRegistry(runningAgent(bot))} size={14} />
      <Text tone="text" grow>{banner === null ? null : fill(tr(banner.key), banner.values)}</Text>
      <Button kind="secondary" className="fallback-switch-back" onClick={() => store.switchBack(bot.id)}>Switch back</Button>
    </HStack>
  )
}

/** The Agent card's Fallbacks: the agents that carry on in order, each picked in place like the bot's own, added with +,
 * moved and removed from its menu, saved with the form. `threads`: Thread settings', after the threads' own agent. */
export function FallbacksRow({ draft, bot, onChange, threads = false }: { draft: BotDraft; bot: Bot; onChange: (update: (d: BotDraft) => BotDraft) => void; threads?: boolean }) {
  const store = useStore()
  const tr = useTr()
  const [about, setAbout] = useState(false)
  const [aboutLogins, setAboutLogins] = useState(false)
  const name = useLoginName()
  // The step + just added: it opens on its pickers.
  const [added, setAdded] = useState<number | null>(null)
  // Bumped when a move or removal renumbers the rows, so each starts afresh on the step now in its place.
  const [order, setOrder] = useState(0)
  const key = threads ? 'threadFallbacks' : 'fallbacks'
  const list = draft[key] ?? []
  const head: Login = (threads ? draft.threadAgent : null) ?? draft
  const backends = store.hello?.backends ?? []
  // Each login is in the chain once, its first agent's included: an agent comes again only on another of its login profiles.
  const takenBut = (index: number): Login[] => [head, ...list.filter((_, j) => j !== index)]
  // The head's agent on its other logins first (it picks up the same session), then the other agents.
  const choices = addChoices(backends, (threads ? draft.threadAgent : null) ?? draft, takenBut(list.length))
  const update = (change: (list: Fallback[]) => Fallback[]) => onChange((d) => ({ ...d, [key]: change(d[key] ?? []) }))
  // The chat's step; Thread settings' threads each run their own.
  const step = threads ? null : stepLogin(bot)
  // Another agent opens on its pickers, for its model; another login of the head's keeps the head's model.
  const add = ({ step, suggested }: AddChoice) => {
    setAdded(suggested ? null : list.length)
    update((l) => [...l, step])
  }
  const addItems = (): MenuItem[] => choices.map((c, i) => ({
    title: c.suggested ? name(c.step, true) : store.backendName(c.step.backend),
    verbatim: true,
    leading: <AgentIcon registry={store.agentRegistry(c.step.backend)} size={14} />,
    ...(c.suggested ? { detail: tr('Suggested'), detailBeside: true } : {}),
    divider: i > 0 && !c.suggested && choices[i - 1]?.suggested,
    action: () => add(c),
  }))
  const suggests = choices.some((c) => c.suggested)
  const renumber = (change: (list: Fallback[]) => Fallback[]) => {
    setAdded(null)
    setOrder((o) => o + 1)
    update(change)
  }
  const now = Date.now()
  return (
    <VStack gap={8} className={threads ? 'fade-in' : undefined}>
      <HStack gap={2}>
        <Text tone="text">{tr(threads ? "Threads' fallbacks" : 'Fallbacks')}</Text>
        <IconButton title="About fallbacks" icon="info.circle" size={22} onClick={() => setAbout(true)} />
        <Spacer />
        {list.length < MAX_FALLBACKS && suggests ? <IconButton title="Why another login?" icon="info.circle" size={22} className="fade-in" onClick={() => setAboutLogins(true)} /> : null}
        {list.length < MAX_FALLBACKS && choices.length ? (
          <DropdownMenu items={addItems} title={tr('Add fallback')} className="icon-button fade-in">
            <Icon name="plus" size={14} weight="medium" />
          </DropdownMenu>
        ) : null}
      </HStack>
      {list.length ? (
        // By place, not login: picking another agent keeps the row (and its open picker) where it is.
        list.map((f, i) => (
          <FallbackRow
            key={`${order}:${i}`}
            fallback={f}
            index={i}
            count={list.length}
            bot={bot}
            inUse={!!step && sameLogin(step, f)}
            now={now}
            backends={backends}
            taken={takenBut(i)}
            expanded={added === i}
            onChange={(next) => update((l) => l.toSpliced(i, 1, next))}
            move={(by) => renumber((l) => moveFallback(l, i, by))}
            remove={() => renumber((l) => l.filter((_, j) => j !== i))}
          />
        ))
      ) : (
        <Text tone="secondary">{tr(`No fallbacks yet.`)}</Text>
      )}
      <Text size="caption" tone="secondary">
        {tr(threads
          ? "If {agent} runs out of usage or can't answer, threads carry on with the next one."
          : 'If {agent} runs out of usage or can\'t answer, the bot carries on with the next one. Chat, memory and workspace carry over.').replace('{agent}', store.backendName(head.backend))}
      </Text>
      <Dialog open={about} title={tr('Fallbacks')} message={tr(ABOUT)} actions={[]} cancel="OK" onClose={() => setAbout(false)} />
      <Dialog open={aboutLogins} title={tr('Why another login?')} message={tr(SAME_SESSION)} actions={[]} cancel="OK" onClose={() => setAboutLogins(false)} />
    </VStack>
  )
}

/** One fallback: its place, its agent's login and model picked in the model panel, whether it's resting or in use, and its menu. */
function FallbackRow({ fallback, index, count, bot, inUse, now, backends, taken, expanded, onChange, move, remove }: {
  fallback: Fallback
  index: number
  count: number
  bot: Bot
  /** The bot runs on it right now. */
  inUse: boolean
  now: number
  backends: Backend[]
  /** The rest of the chain's logins. */
  taken: Login[]
  expanded: boolean
  onChange: (fallback: Fallback) => void
  move: (by: number) => void
  remove: () => void
}) {
  const tr = useTr()
  const models = useAgentModels(fallback.backend, fallback.loginProfile)
  // The step as it was on its own agent while another is picked: picking that agent again brings back its model and login.
  const [own, setOwn] = useState<Fallback | null>(null)
  const choices = stepAgents(backends, taken, [fallback, own])
  // The logins the rest of the chain doesn't have, with its own (and the one it had on an agent before, while no other step took it).
  const seats = loginSeats({
    backends: choices, on: fallback, tr,
    logins: (b) => b.id === fallback.backend ? stepLogins(b, fallback, taken)
      : own?.backend === b.id && !taken.some((t) => sameLogin(t, own)) ? stepLogins(b, own, taken) : freeLogins(b, taken),
    pick: (b, loginProfile) => {
      if (b.id === fallback.backend) return onChange({ ...fallback, loginProfile })
      const step = stepOn(b, taken, own)
      setOwn(step === own ? null : own ?? fallback)
      onChange({ ...step, loginProfile })
    },
  })
  const rest = restOf(bot, fallback, now)
  return (
    <VStack gap={2} className="fade-in">
      <HStack gap={8} align="flex-start">
        <IconSlot width={12} tone="secondary" className="fallback-number">
          <Text tabular>{index + 1}</Text>
        </IconSlot>
        <VStack grow>
          <ModelPicker
            trigger="row"
            backend={fallback.backend}
            models={models}
            model={{ id: fallback.model ?? null, options: fallback.modelOptions }}
            set={(m) => onChange({ ...fallback, model: m.id, modelOptions: m.options })}
            seats={seats}
            startOpen={expanded}
          />
        </VStack>
        {inUse ? <Text size="caption" weight="medium" tone="text" className="fallback-chip fade-in">{tr(`In use`)}</Text> : null}
        {/* Alone, it can only go: its Remove shows as it is, without a menu holding just that. */}
        {count === 1 ? <IconButton title="Remove" icon="trash" className="fallback-menu" onClick={remove} /> : (
          <DropdownMenu
            className="icon-button fallback-menu"
            title={tr('More')}
            items={() => [
              ...(index > 0 ? [{ title: 'Move up', icon: 'arrow.up', action: () => move(-1) }] : []),
              ...(index < count - 1 ? [{ title: 'Move down', icon: 'arrow.down', action: () => move(1) }] : []),
              { title: 'Remove', icon: 'trash', destructive: true, divider: true, action: remove },
            ]}
          >
            <Icon name="ellipsis" size={14} weight="medium" />
          </DropdownMenu>
        )}
      </HStack>
      {rest ? <Text size="caption" tone="secondary" className="fallback-rest">{tr(restLine(rest, now))}</Text> : null}
    </VStack>
  )
}
