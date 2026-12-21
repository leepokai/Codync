import { Action } from '../../components/Primitives'
import type { ReactNode } from 'react'
import type { Backend } from '@shared/models'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { AgentTile, NodeNotice } from './AgentSheet'
import { SetupNotices } from './SetupNotices'
import { isLive, setupFor, setupStatus } from '@shared/agent-setups'
import { useStore } from '../../store/context'
import { Icon } from '../../components/Icon'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import type { ConnectorCatalog } from './connector-catalog'
import { EXTENSION_SECTIONS, type ExtensionSection, type MarketConnector, type MarketSkill } from './market-models'
import { ItemGrid, LoadMoreRow, MarketRow, ServiceLogo, SkeletonGrid, SkillGlyph, TileIcon } from './pieces'

/** One tab of Extensions: the line saying where its items come from, the tab, and an error under it. */
export function MarketPanel({ section, hostName, error, children }: { section: ExtensionSection; hostName: string; error: string | null; children: ReactNode }) {
  const tr = useTr()
  const source = EXTENSION_SECTIONS.find((s) => s.id === section)?.source ?? ''
  return (
    <div className="market-panel tw:flex-1 tw:min-w-0 tw:min-h-0 tw:flex tw:flex-col tw:gap-3">
      <Text size="footnote" tone="tertiary">{tr(source).replaceAll('{name}', hostName)}</Text>
      {children}
      {error ? <Text size="footnote" tone="danger">{tr(error)}</Text> : null}
    </div>
  )
}

export function AgentsPanel({ agents, query, needsNode, onAddNode, onAgent }: {
  agents: Backend[]
  query: string
  needsNode: boolean
  onAddNode: () => void
  /** `install`: open on its install's progress. */
  onAgent: (backend: Backend, install?: boolean) => void
}) {
  const tr = useTr()
  return (
    <>
      <SetupNotices agents={agents} onOpen={(b) => (b ? onAgent(b, true) : onAddNode())} />
      {needsNode ? <NodeNotice onAdd={onAddNode} /> : null}
      <div className="market-panel-scroll tw:flex-1 tw:min-h-0 tw:overflow-y-auto scroll-edges fade-in">
        {agents.length === 0 ? (
          <Text tone="secondary">{query ? tr('No agents match “{query}”.').replaceAll('{query}', query) : tr('No agents yet.')}</Text>
        ) : (
          <div className="agent-grid tw:grid tw:[grid-template-columns:repeat(auto-fit,_minmax(260px,_1fr))] tw:gap-3">
            {agents.map((b) => <AgentCard key={b.id} backend={b} onClick={() => onAgent(b)} />)}
          </div>
        )}
      </div>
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
      <div className="market-panel-scroll tw:flex-1 tw:min-h-0 tw:overflow-y-auto scroll-edges fade-in">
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
      </div>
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
      <div className="market-panel-scroll tw:flex-1 tw:min-h-0 tw:overflow-y-auto scroll-edges fade-in">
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
      </div>
    </>
  )
}

function AgentCard({ backend, onClick }: { backend: Backend; onClick: () => void }) {
  const tr = useTr()
  const store = useStore()
  const install = setupFor(store.agentSetups, backend.id, 'install')
  // A failed run says so until the agent is there after all.
  const status = (isLive(install) || backend.installed !== true ? setupStatus(install) : null)
    ?? (backend.installed !== true && backend.curated === true ? 'Not installed'
    : backend.node === 'missing' ? 'Needs Node.js'
    : backend.installed !== true ? 'Sets up on first use'
    : backend.signedIn === false ? 'Not signed in'
    : 'Installed')
  return (
    <Action className="agent-card tw:flex tw:flex-row tw:items-center tw:text-left tw:gap-3 tw:py-2.5 tw:px-3 tw:[border-radius:var(--radius-m)] tw:min-w-0 tw:bg-transparent tw:[transition:background-color_var(--hover),_transform_var(--press)] tw:hover:[background:color-mix(in_srgb,_var(--bubble-agent)_80%,_transparent)] tw:active:[transform:scale(0.98)]" title={backend.name} onClick={onClick}>
      <AgentTile registry={backend.registry ?? backend.id} icon={24} tile={40} radius={11} />
      <VStack as="span" align="flex-start" gap={3} shrink>
        <Text size="subheadline" weight="semibold" tone="text" truncate className="agent-card-line tw:max-w-full">{backend.name}</Text>
        <HStack as="span" gap={5} className="agent-card-line tw:max-w-full">
          {install?.state === 'running' ? <ThinkingOrb size={11} color="var(--secondary)" />
            : install?.state === 'needsInput' ? <Icon name="exclamationmark.bubble.fill" size={10} color="var(--attention)" />
            : null}
          <Text size="caption" tone="secondary" truncate>{tr(status)}</Text>
        </HStack>
      </VStack>
    </Action>
  )
}
