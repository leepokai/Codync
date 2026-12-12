import { useEffect, useState } from 'react'
import { Button, CardForm, CardSection, Spinner, ValueRow } from '../../components/Controls'
import { Dialog, ModalHeader, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'
import { ConnectorCredentialEditor } from './CredentialsView'
import { installedStatus, lastError, reconnectAction, signInLabel, sourceLabel, type InstalledStatus } from './installed-connector'
import { errorText, market, needsReconnect, type ConnectorDetails, type InstalledConnector } from './market-models'
import { AppLogo, ErrorText, FormSheet, ServiceLogo } from './pieces'
import { usePlugins } from './plugins'

/**
 * An installed connector's page: how it was installed and signs in, whether it needs Reconnect, the tools a fresh
 * start of it lists, and its last error. Opening it starts the connector once (`connectorDetails`).
 */
export function InstalledConnectorSheet({ connector, onRemove, startReconnect = false }: {
  connector: InstalledConnector
  onRemove: () => void
  /** Opened from the row's Reconnect: start it at once. */
  startReconnect?: boolean
}) {
  const store = useStore()
  const tr = useTr()
  const plugins = usePlugins(store)
  const [details, setDetails] = useState<ConnectorDetails | null>(null)
  const [loading, setLoading] = useState(true)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [replacingKey, setReplacingKey] = useState(false)
  const [removing, setRemoving] = useState(false)
  // The listing as it is now, so a Reconnect done here shows at once.
  const current = plugins.installedConnectors.find((c) => c.id === connector.id) ?? connector

  const load = async () => {
    setLoading(true)
    try {
      const loaded = await market.connectorDetails(await store.ready(), connector.id)
      setDetails(loaded)
      // Its check may have just recorded a refused key: the library's row follows.
      if (loaded.needsReconnect !== needsReconnect(current)) void plugins.refresh()
    } catch (e) {
      setError(errorText(e))
    }
    setLoading(false)
  }

  const reconnect = async () => {
    const action = reconnectAction(current, details)
    if (action === 'replaceKey') return setReplacingKey(true)
    setBusy(true)
    setError(null)
    try {
      if (action === 'signIn' && !(await plugins.signIn(connector.id))) return
      await plugins.refresh()
      await load()
    } catch (e) {
      setError(errorText(e))
    } finally {
      setBusy(false)
    }
  }

  useEffect(() => {
    // The row's Reconnect starts once the page has its check: a key editor opened as this page mounts closes at once.
    void load().then(() => (startReconnect ? reconnect() : undefined))
    // Once, as it opens.
  }, [])

  const status = installedStatus(current, details, loading)
  const [head, detail] = statusLines(status, tr)
  const errorLine = lastError(details)
  return (
    <SheetPage className="connector-detail">
      <ModalHeader title="" />
      <CardForm>
        <VStack align="center" gap={8} className="connector-hero">
          {current.kind === 'composio' ? <AppLogo url={current.logo} name={current.name} size={72} /> : <ServiceLogo name={current.name} registryName={current.registryName} size={72} />}
          <Text as="h2" size="title2" weight="semibold" tone="text">{current.name}</Text>
          {current.description ? <Text tone="secondary" lines={4} className="connector-hero-text">{current.description}</Text> : null}
        </VStack>
        <CardSection title="Connection">
          <HStack gap={12}>
            <VStack gap={2} grow>
              <Text weight="medium" tone="text">{head}</Text>
              {detail ? <Text size="callout" tone="secondary">{detail}</Text> : null}
            </VStack>
            {busy ? <Spinner /> : status.kind === 'reconnect' ? <Button onClick={() => void reconnect()}>{tr(reconnectLabel(current, details))}</Button> : null}
          </HStack>
          {error ? <ErrorText text={error} /> : null}
        </CardSection>
        {details ? <SetupSection details={details} /> : null}
        <ToolsSection details={details} loading={loading} />
        {errorLine ? (
          <CardSection title="Last error">
            <Text size="callout" tone="secondary" className="connector-error">{errorLine}</Text>
          </CardSection>
        ) : null}
      </CardForm>
      <HStack justify="center" className="connector-action">
        <Button kind="secondary" disabled={busy} onClick={() => setRemoving(true)}>Remove</Button>
      </HStack>
      <Dialog
        open={removing}
        title={fill(tr('Remove {name}?'), { name: current.name })}
        message={tr('Bots lose this connector, and the keys saved for it are deleted.')}
        actions={[{ title: 'Remove', destructive: true, action: onRemove }]}
        onClose={() => setRemoving(false)}
      />
      <FormSheet open={replacingKey} onClose={() => setReplacingKey(false)}>
        {replacingKey ? (
          <ConnectorCredentialEditor
            connector={current}
            onSaved={() => void plugins.refresh().then(load)}
          />
        ) : null}
      </FormSheet>
    </SheetPage>
  )
}

/** The Reconnect button's words: a connector with nothing to re-enter is only checked again. */
const reconnectLabel = (c: InstalledConnector, details: ConnectorDetails | null) =>
  reconnectAction(c, details) === 'checkAgain' ? 'Check again' : 'Reconnect'

function statusLines(status: InstalledStatus, tr: (s: string) => string): [string, string | null] {
  switch (status.kind) {
    case 'checking': return [tr('Checking…'), null]
    case 'reconnect': return [tr('Needs reconnecting'), tr(status.detail)]
    case 'problem': return [tr('Connection problem'), status.detail]
    case 'connected': return [tr('Connected'), tr("A bot can use it once you turn it on in the bot's settings.")]
  }
}

function SetupSection({ details }: { details: ConnectorDetails }) {
  const tr = useTr()
  const signIn = details.signIn === 'oauth' ? tr(details.auth === 'signedIn' ? 'Signed in' : 'Signed out') : details.keys.join(', ')
  return (
    <CardSection title="Setup">
      <ValueRow label="Installed from" detail={details.registryName ?? null}>
        <Text tone="secondary">{tr(sourceLabel(details.source))}</Text>
      </ValueRow>
      {details.url ? <ValueRow label="Address"><Text tone="secondary" truncate title={details.url}>{details.url}</Text></ValueRow> : null}
      {details.command ? <ValueRow label="Command"><Text tone="secondary" truncate title={details.command}>{details.command}</Text></ValueRow> : null}
      <ValueRow label="Sign-in" detail={signIn || null}>
        <Text tone="secondary">{tr(signInLabel(details.signIn))}</Text>
      </ValueRow>
    </CardSection>
  )
}

function ToolsSection({ details, loading }: { details: ConnectorDetails | null; loading: boolean }) {
  const tr = useTr()
  const count = details?.toolCount
  const title = count == null ? tr('Tools') : fill(tr('Tools ({count})'), { count: String(count) })
  return (
    <CardSection title={title}>
      {loading ? (
        <HStack gap={8}><Spinner /><Text size="callout" tone="secondary">{tr('Checking tools…')}</Text></HStack>
      ) : details && details.tools.length > 0 ? (
        details.tools.map((t) => (
          <VStack key={t.name} gap={2}>
            <Text tone="text" mono>{t.name}</Text>
            {t.description ? <Text size="caption" tone="secondary" lines={2}>{t.description}</Text> : null}
          </VStack>
        ))
      ) : (
        <Text size="callout" tone="secondary">{tr('No tools listed.')}</Text>
      )}
    </CardSection>
  )
}
