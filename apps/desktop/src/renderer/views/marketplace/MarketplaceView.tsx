import { Action, TextInput } from '../../components/Primitives'
import { useEffect, useState } from 'react'
import type { Backend } from '@shared/models'
import { Button, ChoicePicker, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, SheetPage } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useApp, useStore } from '../../store/context'
import { useScreenViewed } from '../../store/analytics'
import type { ComputerChoice } from '../computer-choice'
import { ComputerBadge } from '../ComputerBadge'
import { AgentSheet } from './AgentSheet'
import { CredentialsView } from './CredentialsView'
import { CustomConnectorSheet, NewSkillSheet } from './ConnectorSheets'
import { ConnectorDetailSheet } from './ConnectorDetail'
import { InstallSheet } from './InstallSheet'
import { InstalledConnectorSheet } from './InstalledConnectorSheet'
import { hasConnectorPage, rowAction } from './installed-connector'
import { SkillSheet, type SkillRef } from './SkillSheet'
import { useModel } from '../../lib/observable'
import { ConnectorCatalog } from './connector-catalog'
import { errorText, market, needsSignIn, type ExtensionFocus, type InstalledConnector, type ExtensionSection, type MarketConnector, type MarketSkill } from './market-models'
import { LoginProfilesPanel } from './LoginProfilesPanel'
import { AgentsPanel, ConnectorsPanel, MarketPanel, SkillsPanel } from './MarketplacePanel'
import { AppLogo, ExtensionTabs, FormSheet, ItemGrid, ItemRow, MarketSection, ScreenHeader, ServiceLogo, SkillGlyph, SlideStack } from './pieces'
import { usePlugins } from './plugins'
import { useTr } from '../../lib/use-language'
import { pageIcon } from '../NavRail'
import { fill } from '@shared/fill'

/**
 * Extensions for the bots on one computer (the store in context): Agents, Connectors
 * and Skills, one at a time. Each list scrolls; the connectors load more from the registry as
 * their end comes into view (`ConnectorCatalog`). Installing happens on that computer; each bot
 * turns connectors and skills on in its settings. Each computer has its own: the heading names it, and with
 * several online (`computer`) picks another's.
 */
export function MarketplaceView({ computer, focus = null }: { computer: ComputerChoice | null; focus?: ExtensionFocus | null }) {
  const store = useStore()
  const app = useApp()
  const tr = useTr()
  const plugins = usePlugins(store)
  useScreenViewed('marketplace')
  const [search, setSearch] = useState('')
  const [catalog] = useState(() => new ConnectorCatalog<MarketConnector>(
    (c) => c.name,
    async (q, cursor) => market.marketConnectors(await store.ready(), q, cursor),
  ))
  const connectors = useModel(catalog)
  const [skills, setSkills] = useState<MarketSkill[]>([])
  const [loadingSkills, setLoadingSkills] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [viewingConnector, setViewingConnector] = useState<MarketConnector | null>(null)
  const [busySkill, setBusySkill] = useState<string | null>(null)
  const [addingConnector, setAddingConnector] = useState(false)
  const [writingSkill, setWritingSkill] = useState(false)
  const [viewingSkill, setViewingSkill] = useState<SkillRef | null>(null)
  /** The agent sheet open; `install`: on its install's progress (from a notice). */
  const [agent, setAgent] = useState<{ backend: Backend; install: boolean } | null>(null)
  const [addingNode, setAddingNode] = useState(false)
  const [section, setSection] = useState<ExtensionSection>(focus?.section ?? 'agents')
  // Sent here from elsewhere (a bot's Add login profile…): that tab, over whatever sheet was open.
  useEffect(() => {
    if (!focus) return
    setSection(focus.section)
    setAgent(null)
  }, [focus])
  const [showInstalled, setShowInstalled] = useState(false)
  const [showCredentials, setShowCredentials] = useState(false)

  const query = search.trim()
  const matches = (text: string | null | undefined) => (text ?? '').toLowerCase().includes(query.toLowerCase())
  const allAgents = (store.hello?.backends ?? []).filter((b) => b.available || b.installed === true || b.curated === true)
  const agents = query ? allAgents.filter((b) => matches(b.name)) : allAgents
  const shownSkills = query ? skills.filter((s) => matches(s.name) || matches(s.description)) : skills
  const installedCount = plugins.installedConnectors.length + plugins.installedSkills.length
  const installedConnectorPreview = plugins.installedConnectors.slice(0, 3)
  const installedSkillPreview = plugins.installedSkills.slice(0, Math.max(0, 3 - installedConnectorPreview.length))

  useEffect(() => {
    // Waits for the computer, so a catalog row's Added doesn't read an empty list.
    void store.ready().then(() => plugins.refresh(), () => undefined)
    // Picks up CLIs installed or signed in outside Codync.
    void store.refreshBackends()
    void connectors.load('')
    void (async () => {
      try {
        setSkills(await market.marketSkills(await store.ready()))
      } catch (e) {
        setError(errorText(e))
      }
      setLoadingSkills(false)
    })()
    return () => connectors.cancel()
    // Mount only, like the view's `.task`s.
  }, [])

  const submit = (q: string) => {
    void connectors.load(q)
  }

  const installSkill = async (s: MarketSkill) => {
    setBusySkill(s.source)
    try {
      await plugins.installSkill(s.source)
    } catch (e) {
      setError(errorText(e))
    }
    setBusySkill(null)
  }

  const header = (
    <div className="market-heading tw:flex tw:items-center tw:gap-3 tw:pr-2.5 tw:flex-wrap">
      {/* Everything here lives on one computer: which, in a capsule beside the title, its menu the others. */}
      <HStack gap={10} shrink className="market-heading-titles tw:items-center tw:whitespace-nowrap">
        <Icon name={pageIcon('extensions')} size={26} weight="medium" />
        <Text size="title" weight="semibold" tone="text">{tr(`Extensions`)}</Text>
        {computer ? (
          <ChoicePicker
            selection={computer.selection}
            options={computer.options.map((o) => ({ ...o, leading: <ComputerBadge computer={app.store(o.id)?.computer ?? null} size={16} /> }))}
            onChange={computer.onChange}
            fill="var(--field)"
          />
        ) : (
          <span className="choice-picker tw:inline-flex tw:items-center tw:gap-1.5 tw:[font-size:var(--text-callout)] tw:text-text tw:[padding:5px_9px] tw:[border-radius:var(--radius-s)] tw:max-w-full tw:[&.outlined]:[box-shadow:inset_0_0_0_1px_var(--border)] tw:[&.fits]:w-full market-computer tw:bg-field"><ComputerBadge computer={store.computer} size={16} /><span className="choice-label tw:whitespace-nowrap tw:overflow-hidden tw:text-ellipsis tw:flex-1 tw:min-w-0">{store.hostName}</span></span>
        )}
      </HStack>
      <Spacer />
      <Button kind="secondary" onClick={() => setShowCredentials(true)}><Icon name="lock.shield" size={12} />{tr('Credentials')}</Button>
      {installedCount > 0 ? (
        <Action className="press market-installed tw:flex tw:items-center tw:gap-2.5 tw:flex-none tw:max-w-full" onClick={() => setShowInstalled(true)}>
          <HStack as="span" align="center" className="market-installed-logos tw:flex tw:items-center tw:flex-none">
            {installedConnectorPreview.map((c) => (
              <ServiceLogo key={c.id} name={c.name} registryName={c.registryName} size={26} />
            ))}
            {installedSkillPreview.map((s) => (
              <div key={s.id} className="market-logo tw:relative tw:flex-none tw:grid tw:[place-items:center] tw:[background:var(--bubble-agent)] market-installed-skill tw:w-6.5 tw:h-6.5 tw:[border-radius:6.76px] tw:[&_.market-tile]:w-full tw:[&_.market-tile]:h-full">
                <SkillGlyph />
              </div>
            ))}
          </HStack>
          <VStack as="span" align="flex-start" className="market-installed-text tw:whitespace-nowrap tw:min-w-0 tw:text-start">
            <Text tone="secondary">{tr('{count} installed').replaceAll('{count}', String(installedCount))}</Text>
            <Text size="caption" tone="secondary">{tr(`Connectors & skills`)}</Text>
          </VStack>
          <Icon name="chevron.right" size={10} weight="semibold" color="var(--tertiary)" />
        </Action>
      ) : null}
    </div>
  )

  const searchField = (
    <div className="market-search tw:flex tw:items-center tw:gap-2.5 tw:py-0 tw:px-3.5 tw:h-9.5 tw:[background:var(--bubble-agent)] tw:[border-radius:var(--radius-m)] tw:[&_input]:flex-1 tw:[&_input]:min-w-0">
      <Icon name="magnifyingglass" size={13} color="var(--secondary)" />
      <TextInput
        value={search}
        placeholder={tr('Search agents, connectors and skills')}
        aria-label={tr('Search agents, connectors and skills')}
        spellCheck={false}
        onChange={(e) => setSearch(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' && !e.nativeEvent.isComposing) submit(search.trim())
        }}
      />
      {search ? (
        <Action
          aria-label={tr('Clear search')}
          title={tr('Clear search')}
          className="market-search-clear tw:flex tw:text-tertiary"
          onClick={() => {
            setSearch('')
            submit('')
          }}
        >
          <Icon name="xmark.circle.fill" size={13} />
        </Action>
      ) : null}
    </div>
  )

  const page = (
    <div className="market-page tw:relative tw:h-full tw:bg-background">
      <div className="market-frame tw:h-full tw:min-h-0 tw:flex tw:flex-col tw:gap-5 tw:[padding:30px_36px_20px]">
        {header}
        {searchField}
        <ExtensionTabs selection={section} onChange={setSection} />
        <MarketPanel section={section} hostName={store.hostName} error={error ?? connectors.error}>
          {section === 'agents' ? (
            <AgentsPanel
              agents={agents}
              query={query}
              needsNode={allAgents.some((b) => b.node === 'missing')}
              onAddNode={() => setAddingNode(true)}
              onAgent={(backend, install = false) => setAgent({ backend, install })}
            />
          ) : section === 'logins' ? (
            <LoginProfilesPanel agents={agents} query={query} focus={focus?.agent} focusLogin={focus?.loginProfile ?? undefined} onAgent={(backend) => setAgent({ backend, install: false })} />
          ) : section === 'connectors' ? (
            <ConnectorsPanel
              catalog={connectors}
              query={query}
              isAdded={(c) => plugins.hasConnector(c.name)}
              onAddConnector={() => setAddingConnector(true)}
              onOpen={setViewingConnector}
            />
          ) : (
            <SkillsPanel
              skills={shownSkills}
              loading={loadingSkills}
              query={query}
              isAdded={(s) => plugins.hasSkill(s)}
              busySkill={busySkill}
              onWriteSkill={() => setWritingSkill(true)}
              onInstallSkill={(s) => void installSkill(s)}
              onViewSkill={setViewingSkill}
            />
          )}
        </MarketPanel>
      </div>
    </div>
  )

  return (
    <>
      <SlideStack base={page} top={showCredentials ? <CredentialsView onBack={() => setShowCredentials(false)} /> : showInstalled ? <InstalledView back={() => setShowInstalled(false)} /> : null} />
      <FormSheet open={viewingConnector !== null} onClose={() => setViewingConnector(null)}>
        {viewingConnector ? <ConnectorDetailSheet key={viewingConnector.name} item={viewingConnector} from="extensions" done={() => void connectors.reload()} /> : null}
      </FormSheet>
      <FormSheet open={addingConnector} onClose={() => setAddingConnector(false)}>
        <CustomConnectorSheet />
      </FormSheet>
      <FormSheet open={writingSkill} onClose={() => setWritingSkill(false)}>
        <NewSkillSheet />
      </FormSheet>
      <FormSheet open={viewingSkill !== null} onClose={() => setViewingSkill(null)}>
        {viewingSkill ? <SkillSheet key={viewingSkill.name} skill={viewingSkill} /> : null}
      </FormSheet>
      <FormSheet open={addingNode} onClose={() => setAddingNode(false)} width={560} height={560} fixed>
        {addingNode ? <InstallSheet backend={null} step="node" back={() => setAddingNode(false)} /> : null}
      </FormSheet>
      <FormSheet open={agent !== null} onClose={() => setAgent(null)} width={560} height={560} fixed>
        {agent ? <AgentSheet key={agent.backend.id} initial={agent.backend} showInstall={agent.install} /> : null}
      </FormSheet>
    </>
  )
}

// MARK: - Installed

function InstalledView({ back }: { back: () => void }) {
  const store = useStore()
  const tr = useTr()
  const plugins = usePlugins(store)
  const [removing, setRemoving] = useState<{ id: string; name: string; isSkill: boolean } | null>(null)
  const [signingIn, setSigningIn] = useState<string | null>(null)
  const [viewingSkill, setViewingSkill] = useState<SkillRef | null>(null)
  // An installed connector's page; `reconnect`: opened from the row's Reconnect, which it starts at once.
  const [viewing, setViewing] = useState<{ connector: InstalledConnector; reconnect: boolean } | null>(null)
  // An older host has no page to open: its rows keep their buttons only.
  const opens = hasConnectorPage(store.hostVersion?.version)
  const empty = plugins.installedConnectors.length === 0 && plugins.installedSkills.length === 0

  const signIn = async (id: string) => {
    setSigningIn(id)
    try {
      await plugins.signIn(id)
    } catch (e) {
      store.setError(errorText(e))
    }
    setSigningIn(null)
  }

  const remove = async (r: { id: string; isSkill: boolean }) => {
    try {
      if (r.isSkill) await plugins.removeSkill(r.id)
      else await plugins.removeConnector(r.id)
    } catch (e) {
      store.setError(errorText(e))
    }
  }

  return (
    <SheetPage>
      <ScreenHeader title="Connectors & skills" onBack={back} />
      <div className="market-installed-body tw:flex-1 tw:min-h-0">
        <div className="market-scroll tw:h-full tw:overflow-y-auto scroll-edges">
          <div className="market-page-content tw:flex tw:flex-col tw:gap-6 tw:py-7.5 tw:px-9">
            {empty ? <EmptyState icon="shippingbox" title="Nothing installed" detail="Connectors and skills you add show up here." /> : null}
            {plugins.installedConnectors.length ? (
              <MarketSection title="Connectors">
                <ItemGrid>
                  {plugins.installedConnectors.map((c) => (
                    <ItemRow
                      key={c.id}
                      title={c.name}
                      subtitle={c.needsReconnect ? tr('Reconnect so bots can use it') : needsSignIn(c) ? tr('Sign in so bots can use it') : c.canSignIn ? tr('Sign in instead of using a saved token') : (c.command ?? c.url ?? c.description)}
                      icon={c.kind === 'composio' ? <AppLogo url={c.logo} name={c.name} /> : <ServiceLogo name={c.name} registryName={c.registryName} />}
                      onOpen={opens ? () => setViewing({ connector: c, reconnect: false }) : undefined}
                      trailing={(
                        // Its buttons' clicks stay here: the row's own open would replace the Reconnect page's start.
                        <HStack as="span" gap={14} onClick={(e) => e.stopPropagation()}>
                          {signingIn === c.id ? <Spinner /> : rowAction(c) === 'reconnect' ? (
                            <Button onClick={() => setViewing({ connector: c, reconnect: true })}>Reconnect</Button>
                          ) : rowAction(c) === 'signIn' ? <Button onClick={() => void signIn(c.id)}>Sign in</Button> : null}
                          <RemoveButton title={c.name} onClick={() => setRemoving({ id: c.id, name: c.name, isSkill: false })} />
                        </HStack>
                      )}
                    />
                  ))}
                </ItemGrid>
              </MarketSection>
            ) : null}
            {plugins.installedSkills.length ? (
              <MarketSection title="Skills">
                <ItemGrid>
                  {plugins.installedSkills.map((s) => (
                    <ItemRow
                      key={s.id}
                      title={s.name}
                      subtitle={s.description}
                      icon={<SkillGlyph />}
                      onOpen={() => setViewingSkill({ id: s.id, name: s.name, description: s.description })}
                      trailing={<RemoveButton title={s.name} onClick={() => setRemoving({ id: s.id, name: s.name, isSkill: true })} />}
                    />
                  ))}
                </ItemGrid>
              </MarketSection>
            ) : null}
          </div>
        </div>
      </div>
      <Dialog
        open={removing !== null}
        title={tr('Remove {name}?').replaceAll('{name}', removing?.name ?? '')}
        message={removing ? tr(removing.isSkill ? 'Bots stop using this skill.' : 'Bots lose this connector, and the keys saved for it are deleted.') : null}
        actions={removing ? [{ title: 'Remove', destructive: true, action: () => void remove(removing) }] : []}
        onClose={() => setRemoving(null)}
      />
      <FormSheet open={viewing !== null} onClose={() => setViewing(null)}>
        {viewing ? (
          <InstalledConnectorSheet
            key={viewing.connector.id}
            connector={viewing.connector}
            startReconnect={viewing.reconnect}
            onRemove={() => {
              setViewing(null)
              void remove({ id: viewing.connector.id, isSkill: false })
            }}
          />
        ) : null}
      </FormSheet>
      <FormSheet open={viewingSkill !== null} onClose={() => setViewingSkill(null)}>
        {viewingSkill ? <SkillSheet key={viewingSkill.name} skill={viewingSkill} /> : null}
      </FormSheet>
    </SheetPage>
  )
}

/** A quiet "nothing here" message (replaces `ContentUnavailableView`). */
function EmptyState({ icon, title, detail }: { icon: string; title: string; detail: string }) {
  const tr = useTr()
  return (
    <VStack align="center" gap={8} className="market-empty tw:py-10 tw:px-0 tw:text-center">
      <Icon name={icon} size={28} color="var(--tertiary)" />
      <Text size="compactBody" weight="semibold" tone="text">{tr(title)}</Text>
      <Text size="compactSecondary" tone="secondary">{tr(detail)}</Text>
    </VStack>
  )
}

function RemoveButton({ title, onClick }: { title: string; onClick: () => void }) {
  const tr = useTr()
  return (
    <Action
      title={tr('Remove')}
      aria-label={fill(tr('Remove {name}'), { name: title })}
      className="market-remove tw:grid tw:[place-items:center] tw:flex-none tw:min-w-11 tw:min-h-11 tw:text-secondary"
      onClick={(e) => {
        e.stopPropagation()
        onClick()
      }}
    >
      <Icon name="trash" size={13} />
    </Action>
  )
}
