import { Action } from '../../components/Primitives'
import type { ReactNode } from 'react'
import { agentEnabled, type Backend } from '@shared/models'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { AgentTile, NodeNotice } from './AgentSheet'
import { SetupNotices } from './SetupNotices'
import { isLive, setupFor, setupStatus } from '@shared/agent-setups'
import { useStore } from '../../store/context'
import { Icon } from '../../components/Icon'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { ScrollPage } from '../../components/PageFrame'
import type { ConnectorCatalog } from './connector-catalog'
import { EXTENSION_SECTIONS, type ExtensionSection, type MarketConnector, type MarketSkill } from './market-models'
import { ItemGrid, LoadMoreRow, MarketRow, MarketSection, ServiceLogo, SkeletonGrid, SkillGlyph, TileIcon } from './pieces'
import { IconButton } from '../../components/Controls'
import { SwitchRow } from '../bots/parts'

/** One tab of Extensions: the line saying where its items come from, the tab, and an error under it. */
export function MarketPanel({ section, hostName, error, children }: { section: ExtensionSection; hostName: string; error: string | null; children: ReactNode }) {
  const tr = useTr()
  const source = EXTENSION_SECTIONS.find((s) => s.id === section)?.source ?? ''
  return (
    <div className="market-panel">
      <Text size="footnote" tone="tertiary">{tr(source).replaceAll('{name}', hostName)}</Text>
      {children}
      {error ? <Text size="footnote" tone="danger">{tr(error)}</Text> : null}
    </div>
  )
}

export function AgentsPanel({ agents, query, needsNode, onAddNode, onAgent, pinned, onPin, showDisabled, onShowDisabled, disabledCount }: {
  agents: Backend[]
  query: string
  needsNode: boolean
  onAddNode: () => void
  /** `install`: open on its install's progress. */
  onAgent: (backend: Backend, install?: boolean) => void
  /** This device's pinned agent ids, in the order they were pinned. */
  pinned: string[]
  onPin: (backend: Backend, pinned: boolean) => void
  showDisabled: boolean
  onShowDisabled: (show: boolean) => void
  disabledCount: number
}) {
  const tr = useTr()
  const byId = new Map(agents.map((b) => [b.id, b]))
  const pinnedAgents = pinned.flatMap((id) => byId.get(id) ?? [])
  const pinnedIds = new Set(pinnedAgents.map((b) => b.id))
  const card = (b: Backend) => (
    <AgentCard key={b.id} backend={b} pinned={pinnedIds.has(b.id)} onPin={onPin} onClick={() => onAgent(b)} />
  )
  return (
    <>
      <SetupNotices agents={agents} onOpen={(b) => (b ? onAgent(b, true) : onAddNode())} />
      {needsNode ? <NodeNotice onAdd={onAddNode} /> : null}
      {disabledCount > 0 ? (
        <SwitchRow title={tr('Show disabled and not installed agents')} on={showDisabled} onChange={onShowDisabled} />
      ) : null}
      <ScrollPage className="market-panel-scroll fade-in">
        {agents.length === 0 ? (
          <Text tone="secondary">{query ? tr('No agents match “{query}”.').replaceAll('{query}', query) : tr('No agents yet.')}</Text>
        ) : (
          <>
            {pinnedAgents.length > 0 ? (
              <MarketSection title={tr('Pinned')}>
                <div className="agent-grid">{pinnedAgents.map(card)}</div>
              </MarketSection>
            ) : null}
            <div className="agent-grid">{agents.filter((b) => !pinnedIds.has(b.id)).map(card)}</div>
          </>
        )}
      </ScrollPage>
    </>
  )
}

export function ConnectorsPanel({ catalog, query, isAdded, onAddConnector, onOpen }: {
  catalog: ConnectorCatalog<MarketConnector>
  query: string
  isAdded: (connector: MarketConnector) => boolean
  onAddConnector: () => void
  /** Its page, where Connect is: neither the row nor its Add connects anything. */
  onOpen: (connector: MarketConnector) => void
}) {
  const tr = useTr()
  const rows = catalog.items.items
  return (
    <>
      <MarketRow
        title={tr('Custom connector')}
        subtitle={tr('Any MCP server: a command or a URL')}
        added={false}
        addLabel="New"
        icon={<TileIcon name="point.3.connected.trianglepath.dotted" />}
        onAdd={onAddConnector}
      />
      <ScrollPage className="market-panel-scroll fade-in">
        {catalog.loading ? (
          <SkeletonGrid />
        ) : rows.length === 0 && !catalog.hasMore ? (
          <Text tone="secondary">{query ? tr('No connectors match “{query}”.').replaceAll('{query}', query) : tr(`Couldn't load connectors.`)}</Text>
        ) : (
          <>
            <ItemGrid>
              {rows.map((c) => {
                const added = isAdded(c)
                return (
                  <MarketRow
                    key={c.name}
                    title={c.title}
                    subtitle={c.description ?? c.name}
                    added={added}
                    icon={<ServiceLogo website={c.website} name={c.title} registryName={c.name} />}
                    onAdd={() => onOpen(c)}
                    onOpen={() => onOpen(c)}
                  />
                )
              })}
            </ItemGrid>
            {catalog.cursor !== null ? <LoadMoreRow cursor={catalog.cursor} failed={catalog.error !== null} onLoad={() => void catalog.loadMore()} /> : null}
          </>
        )}
      </ScrollPage>
    </>
  )
}

export function SkillsPanel({ skills, loading, query, isAdded, busySkill, onWriteSkill, onInstallSkill, onViewSkill }: {
  skills: MarketSkill[]
  loading: boolean
  query: string
  isAdded: (skill: MarketSkill) => boolean
  busySkill: string | null
  onWriteSkill: () => void
  onInstallSkill: (skill: MarketSkill) => void
  onViewSkill: (skill: MarketSkill) => void
}) {
  const tr = useTr()
  return (
    <>
      <MarketRow
        title={tr('Your own skill')}
        subtitle={tr('Write instructions a bot can follow')}
        added={false}
        addLabel="New"
        icon={<TileIcon name="square.and.pencil" />}
        onAdd={onWriteSkill}
      />
      <ScrollPage className="market-panel-scroll fade-in">
        {loading ? (
          <SkeletonGrid />
        ) : skills.length === 0 ? (
          query ? <Text tone="secondary">{tr('No skills match “{query}”.').replaceAll('{query}', query)}</Text> : null
        ) : (
          <ItemGrid>
            {skills.map((s) => (
              <MarketRow
                key={s.source}
                title={s.name}
                subtitle={s.description}
                added={isAdded(s)}
                busy={busySkill === s.source}
                icon={<SkillGlyph />}
                onAdd={() => onInstallSkill(s)}
                onOpen={() => onViewSkill(s)}
              />
            ))}
          </ItemGrid>
        )}
      </ScrollPage>
    </>
  )
}

function AgentCard({ backend, pinned, onPin, onClick }: { backend: Backend; pinned: boolean; onPin: (backend: Backend, pinned: boolean) => void; onClick: () => void }) {
  const tr = useTr()
  const store = useStore()
  const install = setupFor(store.agentSetups, backend.id, 'install')
  // A failed run says so until the agent is there after all.
  const status = (isLive(install) || backend.installed !== true ? setupStatus(install) : null)
    ?? (!agentEnabled(backend) ? 'Disabled'
    : backend.installed !== true && backend.curated === true ? 'Not installed'
    : backend.node === 'missing' ? 'Needs Node.js'
    : backend.installed !== true ? 'Sets up on first use'
    : backend.signedIn === false ? 'Not signed in'
    : 'Installed')
  return (
    <div className="agent-card-wrap">
      <Action className="agent-card" title={backend.name} onClick={onClick}>
        <AgentTile registry={backend.registry ?? backend.id} icon={24} tile={40} />
        <VStack as="span" align="flex-start" gap={2} shrink>
          <Text size="subheadline" weight="semibold" tone="text" truncate className="agent-card-line">{backend.name}</Text>
          <HStack as="span" gap={6} className="agent-card-line">
            {install?.state === 'running' ? <ThinkingOrb size={11} color="var(--secondary)" />
              : install?.state === 'needsInput' ? <Icon name="exclamationmark.bubble.fill" size={10} color="var(--attention)" />
              : null}
            <Text size="caption" tone="secondary" truncate>{tr(status)}</Text>
          </HStack>
        </VStack>
      </Action>
      <span className="agent-card-pin">
        <IconButton title={pinned ? 'Unpin agent' : 'Pin agent'} icon="pin" selected={pinned} size={26} onClick={() => onPin(backend, !pinned)} />
      </span>
    </div>
  )
}
