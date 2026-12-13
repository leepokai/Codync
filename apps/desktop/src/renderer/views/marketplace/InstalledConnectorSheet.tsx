import { useEffect, useState } from 'react'
import { Button, CardForm, CardSection, Spinner, ValueRow } from '../../components/Controls'
import { Dialog, ModalHeader, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { useTr } from '../../lib/use-language'
import { useModel } from '../../lib/observable'
import { fill } from '@shared/fill'
import { ConnectorCredentialEditor } from './CredentialsView'
import { signInLabel, sourceLabel, type InstalledStatus } from './installed-connector'
import type { ConnectorDetails, InstalledConnector } from './market-models'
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
  const [model] = useState(() => plugins.connectorPage(connector))
  const page = useModel(model)
  const [removing, setRemoving] = useState(false)

  useEffect(() => {
    // The row's Reconnect: a sign-in starts at once; a key editor opened as this page mounts closes at once, so it
    // waits for the first check, and is skipped when the page's own Reconnect has run by then.
    if (startReconnect && page.action !== 'replaceKey') void page.reconnect()
    // A check-again Reconnect loads the page itself: a second load would start the connector twice.
    const first = startReconnect && page.action === 'checkAgain' ? Promise.resolve() : page.load()
    if (startReconnect && page.action === 'replaceKey') void first.then(() => (page.reconnected ? undefined : page.reconnect()))
    // Once, as it opens.
  }, [])

  const { current, details, busy, status } = page
  const [head, detail] = statusLines(status, tr)
  const errorLine = page.lastError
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
            {busy ? <Spinner /> : status.kind === 'reconnect' ? <Button onClick={() => void page.reconnect()}>{tr(page.action === 'checkAgain' ? 'Check again' : 'Reconnect')}</Button> : null}
          </HStack>
          {page.actionError ? <ErrorText text={page.actionError} /> : null}
        </CardSection>
        {details ? <SetupSection details={details} /> : null}
        <ToolsSection details={details} loading={page.loading} />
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
      <FormSheet open={page.replacingKey} onClose={() => page.closeKeyEditor()}>
        {page.replacingKey ? <ConnectorCredentialEditor connector={current} onSaved={() => void page.keySaved()} /> : null}
      </FormSheet>
    </SheetPage>
  )
}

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
