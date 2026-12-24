import { Action } from '../../components/Primitives'
import { useContext, useEffect, useRef, useState, type ReactNode } from 'react'
import { agentEnabled, agentUninstallable, type Backend } from '@shared/models'
import { AgentIcon } from '../../components/AgentIcon'
import { Button, CardForm, CardSection, IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, ModalHeader, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { tileRadius } from '../../lib/design-values'
import { useStore } from '../../store/context'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'
import { errorText, market, type AgentAuth, type AuthMethod } from './market-models'
import { ErrorText, Field, OptionRow, ScreenHeader, SlideStack, WebLink, filled } from './pieces'
import { LoginProfileKeys } from './LoginProfileKeys'
import { CheckAgain, LoginProfiles } from './LoginProfiles'
import { AgentBrings } from './AgentBrings'
import { AgentSource } from './AgentSource'
import { SetupTerminalView } from './SetupTerminal'
import { InstallSheet } from './InstallSheet'
import { isLive, setupFor, setupStatus } from '@shared/agent-setups'
import { OpenExtensions } from '../NavRail'
import { SwitchRow } from '../bots/parts'
import { usePref } from '../../lib/prefs'
import { agentPins, pinAgent } from './agent-pins'

type SetupRoute = { kind: 'install' } | { kind: 'node' } | { kind: 'terminal'; method: AuthMethod | null; loginProfile?: string } | { kind: 'keys'; method: AuthMethod } | { kind: 'profileKeys'; loginProfile: string }

/** An agent's registry logo on a rounded tile. */
export function AgentTile({ registry, icon, tile }: { registry?: string | null; icon: number; tile: number }) {
  return (
    <div className="agent-tile" style={{ width: tile, height: tile, borderRadius: tileRadius(tile) }}>
      <AgentIcon registry={registry} size={icon} />
    </div>
  )
}

/**
 * Above the agents while some of them run on Node.js and the computer has none: one place to
 * add Codync's copy for all of them.
 */
export function NodeNotice({ onAdd }: { onAdd: () => void }) {
  const store = useStore()
  const tr = useTr()
  return (
    <div className="node-notice fade-in">
      <Icon name="shippingbox" size={15} color="var(--secondary)" />
      <VStack as="span" gap={2} grow>
        <Text size="subheadline" weight="semibold" tone="text">{tr("Node.js isn't on {name}").replaceAll('{name}', store.hostName)}</Text>
        <Text size="caption" tone="secondary">{tr(`Some agents need it to run. Codync can add a copy just for them.`)}</Text>
      </VStack>
      <Button onClick={onAdd}>Add Node.js</Button>
    </div>
  )
}

/**
 * Getting an agent ready on the computer: install it, add Node.js when it runs on Node and
 * the computer has none, then sign in. Sign-in
 * options come from the agent itself (ACP), plus Codync's own command for
 * CLIs it knows. Bots are made from New bot, not here.
 */
/** `recheck`: opened from a chat's sign-in request, whose agent refused a turn, so the agent is
 *  asked again however signed in it looked. `signInProfile`: the request is for that login profile,
 *  so its sign-in (an account) or its key form (an API key) opens, not a check of the computer's own login. */
export function AgentSheet({ initial, recheck = false, signInProfile, showInstall = false }: { initial: Backend; recheck?: boolean; signInProfile?: string | null; showInstall?: boolean }) {
  const store = useStore()
  const tr = useTr()
  const openExtensions = useContext(OpenExtensions)
  const asked = signInProfile ? initial.loginProfiles?.find((p) => p.id === signInProfile) : undefined
  const [route, setRoute] = useState<SetupRoute | null>(
    asked?.kind === 'apiKey' ? { kind: 'profileKeys', loginProfile: asked.id }
      : asked && initial.loginProfileSignIn !== 'browser' ? { kind: 'terminal', method: null, loginProfile: asked.id }
      // Opened from an install's row or notice: its progress, not the overview.
      : showInstall ? { kind: initial.node === 'missing' && !setupFor(store.agentSetups, initial.id, 'install') ? 'node' : 'install' }
      : null,
  )
  const [auth, setAuth] = useState<AgentAuth | null>(null)
  const [checking, setChecking] = useState(false)
  const [authenticating, setAuthenticating] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const checkingRef = useRef(false)

  // Live: an install or sign-in updates the host's list.
  const backend = store.hello?.backends.find((b) => b.id === initial.id) ?? initial
  const installed = backend.installed === true
  const curated = backend.curated === true
  const signedIn = auth?.signedIn ?? backend.signedIn ?? null
  const nodeMissing = backend.node === 'missing'
  // It has run on this computer: its CLI is there, or an earlier check started it. Until then, a
  // check can download it, so only Set up starts one.
  const setUp = installed || backend.signedIn != null || auth !== null
  const host = store.hostName
  const installing = setupFor(store.agentSetups, backend.id, 'install')
  const addingNode = setupFor(store.agentSetups, backend.id, 'node')
  // Managing this agent on the computer (an older host has neither the flag nor the methods).
  const manage = store.hello?.agentManagement === true
  const [pins] = usePref(agentPins(store.computer.id))
  const pinned = pins.includes(backend.id)
  const [confirmDisable, setConfirmDisable] = useState<string[] | null>(null)
  const [confirmUninstall, setConfirmUninstall] = useState(false)
  const [uninstalling, setUninstalling] = useState(false)

  const applyEnabled = async (on: boolean) => {
    const client = store.client
    if (!client) return
    try {
      await market.setAgentEnabled(client, backend.id, on)
      setError(null)
    } catch (e) {
      setError(errorText(e))
    }
    await store.refreshBackends()
  }

  // Turning an agent off is allowed while bots use it (they keep running on it), but says who they are first.
  const toggleEnabled = async (on: boolean) => {
    if (on) {
      void applyEnabled(true)
      return
    }
    const client = store.client
    if (!client) return
    try {
      const users = await market.agentUsage(client, backend.id)
      if (users.length > 0) {
        setConfirmDisable(users)
        return
      }
    } catch (e) {
      setError(errorText(e))
      return
    }
    void applyEnabled(false)
  }

  const uninstall = async () => {
    const client = store.client
    if (!client) return
    setUninstalling(true)
    try {
      await market.uninstallAgent(client, backend.id)
      setError(null)
    } catch (e) {
      setError(errorText(e))
    }
    setUninstalling(false)
    await store.refreshBackends()
  }

  const check = async () => {
    const client = store.client
    if (!client || checkingRef.current) return
    checkingRef.current = true
    setChecking(true)
    try {
      setAuth(await market.agentAuth(client, backend.id))
      setError(null)
    } catch (e) {
      setError(errorText(e))
    }
    checkingRef.current = false
    setChecking(false)
    await store.refreshBackends()
  }

  const authenticate = async (m: AuthMethod) => {
    const client = store.client
    if (!client) return
    setAuthenticating(m.id)
    try {
      setAuth(await market.agentAuthenticate(client, backend.id, m.id))
      setError(null)
    } catch (e) {
      setError(errorText(e))
    }
    setAuthenticating(null)
    await store.refreshBackends()
  }

  // A known "signed in" needs no agent start; one set up asks the agent (which can't start
  // without its Node.js). Opening never downloads one: that waits for Set up.
  useEffect(() => {
    if ((recheck || (setUp && backend.signedIn !== true)) && !nodeMissing) void check()
  }, [])

  /** Asks a login profile's agent whether its sign-in went through, and as whom. */
  const checkProfile = async (loginProfile: string) => {
    try {
      await store.checkLoginProfile(backend.id, loginProfile)
    } catch (e) {
      setError(errorText(e))
    }
  }

  // Back from a terminal or key form: see what changed, for the login it was about.
  const lastRoute = useRef<SetupRoute | null>(route)
  useEffect(() => {
    const last = lastRoute.current
    if (route === null && last?.kind === 'terminal' && last.loginProfile) void checkProfile(last.loginProfile)
    // A login profile's key form shows what it saved itself; an install still running has changed nothing yet (its
    // end reads the agents again).
    else if (route === null && last && last.kind !== 'profileKeys' && !(last.kind === 'install' && isLive(installing)) && !(last.kind === 'node' && isLive(addingNode))) void check()
    lastRoute.current = route
  }, [route])

  const back = () => setRoute(null)
  const routed = route === null ? null
    : route.kind === 'install' ? <InstallSheet backend={backend} step="install" back={back} />
    : route.kind === 'node' ? <InstallSheet backend={backend} step="node" back={back} />
    : route.kind === 'terminal' ? <SetupTerminalView backend={backend} method={route.method} loginProfile={route.loginProfile} back={back} />
    : route.kind === 'profileKeys' ? <LoginProfileKeys backend={backend} loginProfile={route.loginProfile} back={back} />
    : <AgentKeysForm backend={backend} method={route.method} saved={auth?.savedEnv ?? []} back={back} done={setAuth} />

  const statusText = checking
    ? (auth === null ? `Checking with ${backend.name}… The first check can download it.` : 'Checking…')
    : signedIn === true ? 'Signed in.'
    : nodeMissing ? 'Add Node.js first.'
    : !setUp ? (curated ? 'Install it first.' : `Not set up on ${host} yet.`)
    : signedIn === false ? 'Not signed in yet.'
    : `Couldn't tell. Skip this if you've already signed in on ${host}.`

  const optionRow = (key: string, title: string, detail: string, icon: string, action: () => void, busy = false) => (
    <OptionRow
      key={key}
      icon={icon}
      title={title}
      detail={detail}
      disabled={authenticating !== null}
      onClick={action}
      trailing={<>
        <span className="agent-row-gap" />
        {busy ? <ThinkingOrb size={16} color="var(--secondary)" /> : <Icon name="chevron.right" size={10} weight="semibold" color="var(--tertiary)" />}
      </>}
    />
  )

  const options: ReactNode[] = []
  // A registry agent downloads on its first start; an app's own CLI comes from Install above.
  if (!setUp && !curated && !checking && !nodeMissing) {
    options.push(optionRow('setup', 'Set up', `Downloads ${backend.name} on ${host} if it needs to, then checks its sign-in.`, 'arrow.down.circle', () => void check()))
  }
  // Some CLIs drop the current sign-in the moment a new one starts: no options once signed in.
  if (signedIn !== true && !checking) {
    if (auth?.login) options.push(optionRow('login', 'Sign in', `In a terminal on ${host}. Links open here.`, 'terminal', () => setRoute({ kind: 'terminal', method: null })))
    for (const m of auth?.methods ?? []) {
      if (m.kind === 'terminal') options.push(optionRow(m.id, m.name, m.description ?? `In a terminal on ${host}.`, 'terminal', () => setRoute({ kind: 'terminal', method: m })))
      else if (m.kind === 'envVar') options.push(optionRow(m.id, m.name, m.description ?? `Saved on ${host} only.`, 'key', () => setRoute({ kind: 'keys', method: m })))
      else {
        options.push(optionRow(
          m.id,
          m.name,
          authenticating === m.id ? `Finish signing in in the browser on ${host}…` : (m.description ?? `Opens a browser on ${host}.`),
          'safari',
          () => void authenticate(m),
          authenticating === m.id,
        ))
      }
    }
  }

  const signInDetail = signedIn !== true && auth?.detail ? <Text size="footnote" tone="secondary" className="selectable agent-auth-detail">{auth.detail}</Text> : null
  const browserNote = signedIn !== true && auth?.methods.some((m) => m.kind === 'agent')
    ? `Browser sign-ins open on ${host} itself. Away from it? Use Remote screen to finish there.`
    : null

  const overview = (
    <SheetPage>
      <ModalHeader
        icon={<AgentTile registry={backend.registry ?? backend.id} icon={18} tile={32} />}
        title={backend.name}
        subtitle={backend.description || undefined}
      />
      <CardForm>
        {curated ? (
          <CardSection>
            <SetupStepRow
              number={1}
              title="Install"
              detail={installed ? `Installed on ${host}.` : setupStatus(installing) ?? (backend.canInstall ? `Runs the official installer on ${host}.` : backend.installHint)}
              done={installed}
              action={installed || !backend.canInstall ? null : { label: isLive(installing) ? 'Show' : installing?.state === 'failed' ? 'Details' : 'Install', run: () => setRoute({ kind: 'install' }) }}
            />
          </CardSection>
        ) : null}
        <AgentSource backendId={backend.id} installed={installed} />
        <CardSection>
          {manage ? (
            <SwitchRow
              title={tr('Enabled')}
              detail={tr("When off, it's hidden from the agent pickers. Bots already set to it keep running it.")}
              on={agentEnabled(backend)}
              onChange={(on) => void toggleEnabled(on)}
            />
          ) : null}
          <OptionRow
            icon="pin"
            title={tr(pinned ? 'Unpin agent' : 'Pin agent')}
            detail={tr('Shown first in Extensions on this device.')}
            onClick={() => pinAgent(store.computer.id, backend.id, !pinned)}
            trailing={<Icon name="chevron.right" size={10} weight="semibold" color="var(--tertiary)" />}
          />
          {manage && agentUninstallable(backend) ? (
            <OptionRow
              icon="trash"
              title={tr('Uninstall')}
              detail={fill(tr('Removes what Codync installed for it on {host}. Sign-ins stay.'), { host })}
              disabled={uninstalling}
              onClick={() => setConfirmUninstall(true)}
              trailing={uninstalling ? <ThinkingOrb size={16} color="var(--secondary)" /> : <Icon name="chevron.right" size={10} weight="semibold" color="var(--tertiary)" />}
            />
          ) : null}
        </CardSection>
        {backend.node ? (
          <CardSection>
            <SetupStepRow
              number={curated ? 2 : 1}
              title="Node.js"
              detail={!nodeMissing ? `Added on ${host}.` : (isLive(addingNode) ? setupStatus(addingNode) : null) ?? `${backend.name} runs on Node.js. Codync adds its own copy.`}
              done={!nodeMissing}
              action={nodeMissing ? { label: isLive(addingNode) ? 'Show' : 'Add', run: () => setRoute({ kind: 'node' }) } : null}
            />
          </CardSection>
        ) : null}
        {backend.loginProfiles && asked ? (
          <LoginProfiles
            backend={backend}
            own={{ status: statusText, checking, check: () => void check() }}
            signIn={(loginProfile) => setRoute({ kind: 'terminal', method: null, loginProfile })}
            editKeys={(loginProfile) => setRoute({ kind: 'profileKeys', loginProfile })}
            signInNow={asked?.kind === 'account' ? asked.id : undefined}
          >
            {signInDetail}
            {options}
            {browserNote ? <Text size="footnote" tone="secondary">{browserNote}</Text> : null}
          </LoginProfiles>
        ) : (
          <CardSection footer={browserNote}>
            <HStack>
              <VStack grow>
                <SetupStepRow number={1 + Number(curated) + Number(Boolean(backend.node))} title="Sign in" detail={statusText} done={signedIn === true} action={null} />
              </VStack>
              <CheckAgain checking={checking} check={() => void check()} />
            </HStack>
            {signInDetail}
            {options}
          </CardSection>
        )}
        {backend.loginProfiles && !asked && openExtensions ? (
          <CardSection footer="Other accounts or API keys this agent can run on. A bot picks one under Agent in its settings.">
            <OptionRow
              icon="person.2"
              title={tr('Login profiles')}
              detail={fill(tr('{count} besides the default one'), { count: String(backend.loginProfiles.length) })}
              onClick={() => openExtensions(store.computer.id, { section: 'logins', agent: backend.id })}
              trailing={<Icon name="chevron.right" size={10} weight="semibold" color="var(--tertiary)" />}
            />
          </CardSection>
        ) : null}
        {/* An agent with login profiles shows what it brings under its default login, on Login profiles. */}
        {backend.loginProfiles ? null : <AgentBrings backendId={backend.id} />}
        {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
      </CardForm>
    </SheetPage>
  )

  return (
    <>
      <SlideStack base={overview} top={routed} />
      <Dialog
        open={confirmDisable !== null}
        title={fill(tr('Disable {name}?'), { name: backend.name })}
        message={confirmDisable
          ? fill(tr('{name} is still used by {users}. Bots already set to it keep running it.'), { name: backend.name, users: confirmDisable.join(', ') })
          : null}
        actions={confirmDisable ? [{ title: 'Disable', action: () => { setConfirmDisable(null); void applyEnabled(false) } }] : []}
        onClose={() => setConfirmDisable(null)}
      />
      <Dialog
        open={confirmUninstall}
        title={fill(tr('Uninstall {name}?'), { name: backend.name })}
        message={fill(tr('This removes what Codync installed for {name} on {host}. Its sign-ins stay on this computer.'), { name: backend.name, host })}
        actions={[{ title: 'Uninstall', destructive: true, action: () => { setConfirmUninstall(false); void uninstall() } }]}
        onClose={() => setConfirmUninstall(false)}
      />
    </>
  )
}

/** Keys an agent reads from its environment, kept on the computer. */
function AgentKeysForm({ backend, method, saved, back, done }: {
  backend: Backend
  method: AuthMethod
  saved: string[]
  back: () => void
  done: (auth: AgentAuth) => void
}) {
  const tr = useTr()
  const store = useStore()
  const [values, setValues] = useState<Record<string, string>>({})
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const vars = method.vars ?? []

  const save = async (vars: Record<string, string>) => {
    const client = store.client
    if (!client) return
    setSaving(true)
    try {
      done(await market.setAgentEnv(client, backend.id, vars))
      back()
    } catch (e) {
      setError(errorText(e))
    }
    setSaving(false)
  }

  const missing = vars.some((v) => !v.optional && !values[v.name] && !saved.includes(v.name))
  return (
    <SheetPage>
      <ScreenHeader
        title={method.name}
        onBack={back}
        trailing={saving ? <Spinner /> : <IconButton title="Save" icon="checkmark" disabled={missing} onClick={() => void save(filled(values))} />}
      />
      <CardForm>
        <VStack gap={6}>
          <CardSection title={method.name}>
            {vars.map((v) => (
              <VStack key={v.name} gap={4}>
                <Field
                  label={v.label}
                  value={values[v.name] ?? ''}
                  secret={v.secret}
                  placeholder={saved.includes(v.name) ? 'Saved (type to replace)' : v.name}
                  onChange={(x) => setValues((old) => ({ ...old, [v.name]: x }))}
                />
                <Text size="caption" tone="secondary">{v.label + (v.optional ? tr(` (optional)`) : '')}</Text>
              </VStack>
            ))}
          </CardSection>
          <VStack gap={6} className="agent-keys-notes">
            {method.description ? <span>{method.description}</span> : null}
            <span>{fill(tr('Saved on {name} only and given to {other} when it starts.'), { name: store.hostName, other: backend.name })}</span>
            {method.link && URL.canParse(method.link) ? <WebLink title="Get a key" url={method.link} /> : null}
          </VStack>
        </VStack>
        {saved.length ? (
          <CardSection>
            <Action className="market-danger-button" onClick={() => void save(Object.fromEntries(vars.map((v) => [v.name, ''])))}>
              {tr('Remove saved keys')}
            </Action>
          </CardSection>
        ) : null}
        {error ? <CardSection><ErrorText text={error} /></CardSection> : null}
      </CardForm>
    </SheetPage>
  )
}

function SetupStepRow({ number, title, detail, done, action }: {
  number: number
  title: string
  detail: string
  done: boolean
  action: { label: string; run: () => void } | null
}) {
  const tr = useTr()
  return (
    <HStack gap={12} className="agent-step-row" aria-label={`${tr(title)}. ${tr(detail)}${done ? `. ${tr('Done')}` : ''}`}>
      <span aria-hidden className={`agent-step-number${done ? ' done' : ''}`}>
        {done
          ? <Icon name="checkmark" size={10} weight="bold" color="var(--on-accent)" />
          : <Text size="caption" weight="semibold" tone="secondary">{number}</Text>}
      </span>
      <VStack as="span" gap={2} grow>
        <Text size="body" weight="medium" tone="text">{title}</Text>
        <Text size="subheadline" tone="secondary" className="selectable">{detail}</Text>
      </VStack>
      <span className="agent-row-gap" />
      {action ? (
        <Action className="capsule-action agent-step-action" onClick={action.run}>
          {tr(action.label)}
        </Action>
      ) : null}
    </HStack>
  )
}
