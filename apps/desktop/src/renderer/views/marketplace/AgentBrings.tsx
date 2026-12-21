import { Action } from '../../components/Primitives'
import { useEffect, useState } from 'react'
import { CardForm, CardSection, SearchField } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { type AgentGearItem } from '../../store/bot-store'
import type { Backend } from '@shared/models'
import { McpCard } from './McpCard'
import { effectiveProfile, isLoginSignedIn } from './mcp-helpers'
import { useAgentMcp } from './use-agent-mcp'
import { FormSheet } from './pieces'
import './marketplace.css'

const ICONS = { Skills: 'book.pages', Connectors: 'point.3.connected.trianglepath.dotted', Rules: 'list.bullet.rectangle', Plugins: 'square.grid.2x2' } as const

type Gear = { skills: AgentGearItem[]; connectors: AgentGearItem[]; rules: AgentGearItem[]; plugins: AgentGearItem[] }

/** Loads and renders the per-login MCP card for an agent the host supports `agentMcp` for. */
function AgentMcpSection({ backend, startLogin }: { backend: Backend; startLogin?: string }) {
  const [picked, setPicked] = useState(startLogin ?? '')
  useEffect(() => {
    if (startLogin !== undefined) setPicked(startLogin)
  }, [startLogin])
  const profile = effectiveProfile(backend, picked)
  const status = useAgentMcp(backend.id, profile, true)
  const signedIn = isLoginSignedIn(backend, profile)
  return <McpCard backend={backend} profile={profile} onProfile={setPicked} signedIn={signedIn} {...status} />
}

/**
 * Skills, connectors, rules and plugins the agent already has in the user's home, which every login of it brings (an account profile's
 * folder shares that setup): on Login profiles under the agent's logins, or on its sheet for an agent without login profiles.
 */
export function AgentBrings({ backendId, title = 'What the agent brings', mcp, startLogin }: {
  backendId: string
  title?: string
  /** Given on Login profiles: the agent whose MCP servers the card below shows per login, when the host supports it. */
  mcp?: Backend
  /** Initial login profile to select in the MCP card (a bot's own login when opened from that bot). */
  startLogin?: string
}) {
  const store = useStore()
  const tr = useTr()
  const [gear, setGear] = useState<Gear | null>(null)
  const [failed, setFailed] = useState(false)
  const [open, setOpen] = useState<string | null>(null)
  const [query, setQuery] = useState('')
  const hasMcp = Boolean(mcp?.agentMcp)
  const mcpCard = hasMcp && mcp ? <AgentMcpSection backend={mcp} startLogin={startLogin} /> : null
  // Loaded again when the computer comes back online, so a failed load doesn't stay.
  const online = store.connection.kind === 'online'

  useEffect(() => {
    if (!online) return
    let cancel = false
    setGear(null)
    setFailed(false)
    store.agentGear(backendId).then((loaded) => {
      if (!cancel) setGear(loaded)
    }).catch(() => {
      if (!cancel) setFailed(true)
    })
    return () => { cancel = true }
  }, [store, backendId, online])

  if (failed) {
    return (
      <>
        <CardSection><Text size="footnote" tone="danger">{tr("Couldn't load what this agent brings.")}</Text></CardSection>
        {mcpCard}
      </>
    )
  }
  if (!gear) return mcpCard
  const rows = [
    ['Skills', gear.skills],
    ...(hasMcp ? [] : [['Connectors', gear.connectors] as const]),
    ['Rules', gear.rules],
    ['Plugins', gear.plugins],
  ] as const
  if (rows.every(([, items]) => items.length === 0)) return mcpCard
  const shown = rows.find(([kind]) => kind === open)
  const needle = query.trim().toLowerCase()
  const matches = (shown?.[1] ?? []).filter((item) => !needle || [item.name, item.description, item.detail].some((t) => t?.toLowerCase().includes(needle)))
  const show = (kind: string) => {
    setQuery('')
    setOpen(kind)
  }
  return (
    <>
      <CardSection title={title}>
        {rows.filter(([, items]) => items.length > 0).map(([kind, items]) => (
          <Action key={kind} className="agent-brings-row tw:flex tw:items-center tw:gap-2.5 tw:w-full tw:min-h-8 tw:text-start" onClick={() => show(kind)}>
            <span className="agent-brings-icon tw:grid tw:[place-items:center] tw:flex-none tw:w-6.5 tw:h-6.5 tw:rounded-full tw:[background:var(--bubble-agent)] tw:text-text"><Icon name={ICONS[kind]} size={13} /></span>
            <Text>{tr(kind)}</Text>
            <span className="agent-brings-count tw:flex-none tw:ml-auto tw:min-w-5.5 tw:[padding:1px_7px] tw:[border-radius:999px] tw:[background:var(--bubble-agent)] tw:text-secondary tw:[font-size:var(--text-caption)] tw:font-semibold tw:tabular-nums tw:text-center tw:[line-height:18px]">{items.length}</span>
            <Icon name="chevron.right" size={10} weight="semibold" color="var(--tertiary)" />
          </Action>
        ))}
      </CardSection>
      {mcpCard}
      {/* One kind's items in a modal of their own: a list of 100 skills doesn't push the page apart. */}
      <FormSheet open={shown !== undefined} onClose={() => setOpen(null)} width={520} height={600}>
        {shown ? (
          <SheetPage>
            <ModalHeader icon={ICONS[shown[0]]} title={tr(shown[0])} subtitle={String(shown[1].length)} onClose={() => setOpen(null)} />
            <div className="agent-brings-search tw:[padding:0_20px_12px]"><SearchField value={query} onChange={setQuery} /></div>
            <CardForm>
              {matches.length === 0 ? <Text tone="secondary">{tr('No matches')}</Text> : null}
              <CardSection>
                {matches.map((item) => {
                  const note = item.description || item.detail
                  return (
                    <VStack key={item.name} gap={2} className="agent-brings-item">
                      <Text size="subheadline" weight="semibold" truncate>{item.name}</Text>
                      {note ? <Text size="caption" tone="secondary" lines={2}>{note}</Text> : null}
                    </VStack>
                  )
                })}
              </CardSection>
            </CardForm>
          </SheetPage>
        ) : null}
      </FormSheet>
    </>
  )
}
