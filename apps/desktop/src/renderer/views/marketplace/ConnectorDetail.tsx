import { useEffect, useRef, useState } from 'react'
import { Button, CardForm, CardSection, ChoiceList, Reveal, Spinner } from '../../components/Controls'
import { Dialog, ModalHeader, SheetPage, useDismiss } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { analytics } from '../../store/analytics'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'
import type { ConnectFailure, ConnectorFrom } from '@shared/analytics'
import { connectAction, connectBlocked, connectorStatus, firstRunnable, installedFor, statusEvent, tapStep, type ConnectorStatus } from './connector-detail'
import { connectSignsIn, errorText, market, type InstallOption, type InstalledConnector, type MarketConnector } from './market-models'
import { ErrorText, Field, ServiceLogo, WebLink } from './pieces'
import { usePlugins } from './plugins'

/** What the sheet is waiting for. */
type Busy = 'connect' | 'signIn' | 'disconnect' | null

/** A failed step of Connect, so the outcome event can say which. */
class StepFailed extends Error {
  constructor(readonly step: ConnectFailure, cause: unknown) {
    super(errorText(cause))
  }
}

async function step<T>(name: ConnectFailure, run: () => Promise<T>) {
  try {
    return await run()
  } catch (e) {
    throw new StepFailed(name, e)
  }
}

/**
 * A catalog connector's page: its logo, name and what it does, the connection's state, and one button at the bottom.
 * Opening it does nothing: Connect installs it (after showing where it runs and its keys, when there is a choice
 * or something to fill in), then signs in where the service wants that; Disconnect removes it.
 */
export function ConnectorDetailSheet({ item, from, requestId, done }: { item: MarketConnector; from: ConnectorFrom; requestId?: string; done?: () => void }) {
  const store = useStore()
  const tr = useTr()
  const plugins = usePlugins(store)
  const dismiss = useDismiss()
  const [optionId, setOptionId] = useState(() => firstRunnable(item))
  const [values, setValues] = useState<Record<string, string>>({})
  const [settingUp, setSettingUp] = useState(false)
  const [busy, setBusy] = useState<Busy>(null)
  const attempts = useRef(0)
  const [disconnecting, setDisconnecting] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // A Connect here failed: a connector it saved keeps its Runs and Setup and isn't called Connected.
  const [failed, setFailed] = useState(false)
  // This page's Connect installed it: after a failure, the next Connect installs again rather than only settling.
  const [installedHere, setInstalledHere] = useState(false)
  const option = item.options.find((o) => o.id === optionId) ?? item.options[0]
  const installed = installedFor(item, plugins.installedConnectors)
  const status = connectorStatus(installed, option, failed)

  useEffect(() => {
    // Opened from a chat before Extensions loaded the installed list: load it, so the card and the event read what is there.
    void store.ready()
      .then(() => plugins.refresh(), () => undefined)
      .then(() => analytics.track({ event: 'connector_detail_opened', from, state: statusEvent(connectorStatus(installedFor(item, plugins.installedConnectors), option)) }))
    // Once, as it opens.
  }, [])

  const finish = (outcome: 'connected' | 'cancelled' | 'failed', failure?: ConnectFailure) =>
    analytics.track(outcome === 'failed' ? { event: 'connector_connect_finished', from, outcome, error: failure ?? 'other' } : { event: 'connector_connect_finished', from, outcome })

  /** Signs `c` in when it waits for that, then hands it to the chat's request or checks it starts. */
  const settle = async (c: InstalledConnector) => {
    if (connectSignsIn(c)) {
      setBusy('signIn')
      // Cancelled: the sheet stays as it is.
      if (!(await step('sign_in', () => plugins.signIn(c.id)))) return false
    }
    setBusy('connect')
    const client = await store.ready()
    if (requestId) await step('verify', () => market.finishConnectionRequest(client, requestId, { connectorId: c.id }))
    else await step('verify', () => market.verifyConnector(client, c.id))
    await plugins.refresh()
    return true
  }

  const run = async (work: () => Promise<boolean>) => {
    const attempt = ++attempts.current
    setBusy('connect')
    setError(null)
    try {
      const connected = await work()
      // The next Connect took its place, and says how it ends.
      if (attempt !== attempts.current) return
      if (connected) {
        finish('connected')
        setFailed(false)
        setSettingUp(false)
        done?.()
        // A chat's request is answered: back to the chat. From Extensions the page stays, now Connected.
        if (requestId) dismiss()
      } else {
        finish('cancelled')
      }
    } catch (e) {
      if (attempt !== attempts.current) return
      finish('failed', e instanceof StepFailed ? e.step : 'other')
      setFailed(true)
      setError(errorText(e))
    }
    setBusy(null)
  }

  const connect = () => {
    const action = connectAction(item, installed, option, settingUp, failed && installedHere)
    if (!action) return
    analytics.track({ event: 'connector_connect_tapped', from, step: tapStep(action) })
    if (action.kind === 'setUp') setSettingUp(true)
    else if (action.kind === 'settle') void run(() => settle(action.connector))
    else void run(async () => {
      const c = await step('install', () => plugins.installConnector(item, action.option.id, values))
      setInstalledHere(true)
      setValues({})
      return settle(c)
    })
  }

  const disconnect = async () => {
    if (!installed) return
    setBusy('disconnect')
    setError(null)
    try {
      await plugins.removeConnector(installed.id)
      done?.()
    } catch (e) {
      setError(errorText(e))
    }
    setBusy(null)
  }

  // Connected outside a chat's request: the one thing left to do is take it away.
  const disconnects = status.kind === 'connected' && !requestId
  const [head, detail] = statusLines({ status, busy, option, title: item.title, host: store.hostName, tr })
  const blocked = connectBlocked(status, option, values, settingUp, installed)
  return (
    <SheetPage className="connector-detail">
      <ModalHeader title="" />
      <CardForm>
        <ConnectorHero item={item} />
        <CardSection title="Connection">
          <HStack gap={12}>
            <VStack gap={2} grow>
              <Text weight="medium" tone="text">{head}</Text>
              <Text size="callout" tone="secondary">{detail}</Text>
            </VStack>
            {busy ? <Spinner /> : null}
          </HStack>
          {error ? <ErrorText text={error} /> : null}
        </CardSection>
        <Reveal show={settingUp && (!installed || failed)}>
          <VStack gap={24}>
            {item.options.length > 1 ? (
              <RunsSection
                item={item}
                selection={optionId}
                host={store.hostName}
                onChange={(id) => {
                  setOptionId(id)
                  setValues({})
                }}
              />
            ) : null}
            {option && option.inputs.length > 0 && !option.missing ? (
              <SetupSection option={option} values={values} host={store.hostName} onChange={(name, v) => setValues((old) => ({ ...old, [name]: v }))} />
            ) : null}
          </VStack>
        </Reveal>
      </CardForm>
      <HStack justify="center" className="connector-action">
        {disconnects ? (
          <Button kind="secondary" disabled={busy !== null} onClick={() => setDisconnecting(true)}>Disconnect</Button>
        ) : (
          // While its sign-in waits for the browser, Connect opens the page again, for whoever came back without finishing.
          <Button disabled={(busy !== null && busy !== 'signIn') || blocked} onClick={connect}>Connect</Button>
        )}
      </HStack>
      <Dialog
        open={disconnecting}
        title={fill(tr('Disconnect {name}?'), { name: item.title })}
        message={tr('Bots lose this connector, and the keys saved for it are deleted.')}
        actions={[{ title: 'Disconnect', destructive: true, action: () => void disconnect() }]}
        onClose={() => setDisconnecting(false)}
      />
    </SheetPage>
  )
}

function ConnectorHero({ item }: { item: MarketConnector }) {
  return (
    <VStack align="center" gap={8} className="connector-hero">
      <ServiceLogo website={item.website} name={item.title} registryName={item.name} size={72} />
      <Text as="h2" size="title2" weight="semibold" tone="text">{item.title}</Text>
      {item.description ? <Text tone="secondary" lines={4} className="connector-hero-text">{item.description}</Text> : null}
      {item.website && URL.canParse(item.website) ? <WebLink title={item.website} url={item.website} className="small truncate" /> : null}
    </VStack>
  )
}

/** Where it runs, when there is a choice: the service's own server or a package on computer `host`. */
function RunsSection({ item, selection, host, onChange }: { item: MarketConnector; selection: string; host: string; onChange: (id: string) => void }) {
  const tr = useTr()
  return (
    <CardSection title="Runs">
      <ChoiceList
        selection={selection}
        onChange={onChange}
        options={item.options.map((o) => ({
          id: o.id,
          // eslint-disable-next-line interface/text -- a package registry's name (npm)
          label: o.kind === 'remote' ? fill(tr('Hosted by {name}'), { name: item.title }) : fill(tr('On {name} ({kind})'), { name: host, kind: o.kind }),
          detail: o.missing ? fill(tr('Needs {runtime}'), { runtime: o.missing }) : null,
        }))}
      />
    </CardSection>
  )
}

/** The keys `option` asks for, saved on computer `host` only. */
function SetupSection({ option, values, host, onChange }: { option: InstallOption; values: Record<string, string>; host: string; onChange: (name: string, value: string) => void }) {
  const tr = useTr()
  return (
    <CardSection title="Setup" footer={fill(tr('Keys are saved on {name} only.'), { name: host })}>
      {option.inputs.map((input) => (
        <VStack key={`${option.id}/${input.name}`} gap={4}>
          <Field label={input.name} value={values[input.name] ?? ''} secret={input.secret} placeholder={input.secret ? input.name : (input.default ?? input.placeholder ?? input.name)} onChange={(v) => onChange(input.name, v)} />
          {input.description ? <Text size="caption" tone="secondary">{input.description + (input.required ? '' : tr(' (optional)'))}</Text> : null}
        </VStack>
      ))}
    </CardSection>
  )
}

/** The card's two lines: the connection's state, and what it means or what Connect does next. */
function statusLines({ status, busy, option, title, host, tr }: {
  status: ConnectorStatus
  busy: Busy
  option: InstallOption | undefined
  title: string
  host: string
  tr: (s: string) => string
}): [string, string] {
  const connecting = tr('Connecting…')
  if (busy === 'signIn') return [connecting, fill(tr('Finish signing in to {name} in the browser…'), { name: title })]
  const [head, detail] = ((): [string, string] => {
    switch (status.kind) {
      case 'connected': return [tr('Connected'), tr("A bot can use it once you turn it on in the bot's settings.")]
      case 'needsSignIn': return [tr('Not signed in'), tr('Sign in so bots can use it')]
      case 'needsRuntime': return [fill(tr('Needs {runtime}'), { runtime: status.runtime }), fill(tr("Runs with {runtime}, which isn't installed on {name}."), { runtime: status.runtime, name: host })]
      case 'notConnected': return [tr('Not connected'), setupNote(option, title, host, tr)]
    }
  })()
  return [busy === 'connect' ? connecting : head, detail]
}

/** What Connect asks for: keys (kept on the computer), a sign-in on the service's page, or nothing. */
function setupNote(option: InstallOption | undefined, title: string, host: string, tr: (s: string) => string) {
  if (option && option.inputs.length > 0) return fill(tr('Keys are saved on {name} only.'), { name: host })
  if (option?.kind === 'remote') return fill(tr('No keys needed here. If {name} wants you to sign in, its sign-in page opens next.'), { name: title })
  return tr('No setup needed.')
}
