import { useCallback, useEffect, useState } from 'react'
import type { AccountApproval, PairingInfo } from '@shared/models'
import { newSSHProfile, type SSHProfile } from '@shared/ssh'
import { Button, CardSection, ChoicePicker, IconButton, Reveal, Switch, ValueRow } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, ModalHeader, Sheet, useDismiss } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { limitCloudName, offlineCloudStatus, placementLine, type StatusLine } from '../../lib/cloud-computer'
import { useModel } from '../../lib/observable'
import { useAccount } from '../../store/account'
import { analytics } from '../../store/analytics'
import type { CloudComputer } from '../../store/cloud'
import type { BotStore } from '../../store/bot-store'
import { keepChoices } from '../../store/older-threads'
import { StoreContext, useApp } from '../../store/context'
import { ComputerBadge } from '../ComputerBadge'
import { PairingCode } from '../PairingCode'
import { AuthorizedDevicesSection } from './AuthorizedDevicesSection'
import { McpAccessSection } from './McpAccessSection'
import { ResetSection } from './ResetSection'
import { ComputersUsedSection } from './ComputersUsedSection'
import { leavingRemovesText, withJoinRemoves } from '../../lib/account-copy'
import { useJoinRemoves, useLeaveRemoves } from '../use-join-removes'
import { cloudStatusLine } from '../../lib/relay-copy'
import { CodyncCloudSection } from './CodyncCloudSection'
import { CodyncVersionRow } from './CodyncVersionRow'
import { NameDialog, type Naming } from '../NameDialog'
import { useTr } from '../../lib/use-language'
import { errorText, liveClient, relativeDay, SectionHeader, statusText, thisMac } from './parts'
import { RelayAddressRow, RelayTokenRow } from './RelayFields'
import { useSSH } from './ssh-model'
import { SSHConfigSuggestions } from './SSHConfigSuggestions'
import { SSHRow } from './SSHRow'
import { VoiceChatSettingsView } from './VoiceChatSettingsView'

/**
 * Computers this app manages (itself and SSH), with their account, relay and authorized devices;
 * SSH profiles; and the account's other computers.
 */
export function ComputersView() {
  const tr = useTr()
  const app = useApp()
  const account = useAccount()
  const sshState = useSSH()
  const cloud = useModel(app.cloud)
  const [editing, setEditing] = useState<{ profile: SSHProfile; isNew: boolean } | null>(null)
  const [removing, setRemoving] = useState<CloudComputer | null>(null)
  const removingOlder = removing !== null && cloud.isOlderCopy(removing)
  const managed = app.managedStores
  // A computer this app reaches (an SSH one) can name what goes; any other gets the general warning.
  const removingNames = useLeaveRemoves(managed.find((store) => store.computer.id === removing?.computerId) ?? null, removing !== null)
  // Every computer in the account but this one, the SSH computers too: their cards above are about managing them.
  // Account computers this app isn't using (iOS `accountOnly`): the ones it uses have their own card or section.
  const others = cloud.computers.filter((c) => !app.store(c.computerId))
  const addSSH = (host: string) => setEditing({ profile: { ...newSSHProfile(window.codync.hostPort), host }, isNew: true })

  return (
    <div className="settings-computers">
      <VStack gap={44} className="settings-computers-content">
        {/* With this computer present, the SSH computers sit in its "can use" section. */}
        {managed.filter((store) => !app.local || store === app.local).map((store) => (
          <ManagedComputerCard key={store.computer.id} store={store} ssh={sshState.isSSH(store.computer.id)} />
        ))}

        <div className="settings-ssh">
          <SectionHeader title="Over SSH">
            {sshState.config?.access === 'denied' ? (
              <IconButton title="Find computers in your SSH config" icon="magnifyingglass" onClick={() => void sshState.answerConfig('allowed')} />
            ) : null}
            <IconButton title="Add SSH computer" icon="plus" onClick={() => addSSH('')} />
          </SectionHeader>
          <Reveal show={sshState.state.profiles.length === 0}>
            <Text as="div" size="callout" tone="secondary">
              {tr('Run bots on another computer you reach with SSH. It needs codync-host installed; your SSH keys stay on {name}.').replaceAll('{name}', tr(thisMac))}
            </Text>
          </Reveal>
          {sshState.state.profiles.map((profile) => (
            <SSHRow key={profile.id} profile={profile} status={sshState.status(profile.id)} edit={() => setEditing({ profile, isNew: false })} />
          ))}
          <SSHConfigSuggestions add={addSSH} />
        </div>

        <PairedFromLinkSection />

        <CodyncCloudSection />

        <div>
          <SectionHeader title="Other computers in your account">
            {account.isSignedIn ? <IconButton title="Refresh" icon="arrow.clockwise" onClick={() => void cloud.refresh()} /> : null}
          </SectionHeader>
          {!account.isSignedIn ? (
            <Text as="div" size="callout" tone="secondary">{tr(`Sign in to see the other computers in your account.`)}</Text>
          ) : others.length === 0 ? (
            <Text as="div" size="callout" tone="secondary">{tr(`No other computers in your account yet.`)}</Text>
          ) : null}
          {others.map((computer) => (
            <AccountComputerRow key={computer.computerId} computer={computer} olderCopy={cloud.isOlderCopy(computer)} onRemove={() => setRemoving(computer)} />
          ))}
        </div>
      </VStack>

      <Sheet open={editing !== null} onClose={() => setEditing(null)} width={460}>
        {editing ? <SSHProfileEditor key={editing.profile.id} profile={editing.profile} isNew={editing.isNew} /> : null}
      </Sheet>
      <Dialog
        open={removing !== null}
        title={tr(removingOlder ? 'Remove the older {name}?' : 'Remove {name} from the account?').replaceAll('{name}', removing?.name ?? 'computer')}
        message={removingOlder
          ? tr("It's an earlier identity of {name} and can't be reached anymore. Removing it only cleans up your account.").replaceAll('{name}', removing.name)
          // Offline may only mean asleep: removal unclaims it, and its own app won't add it back by itself.
          : `${leavingRemovesText(tr, account.user?.email, removingNames)} ${tr('Access comes back only when you add {name} to the account again on {name} itself.').replaceAll('{name}', () => removing?.name ?? tr('a computer'))}`}
        actions={removing ? [{ title: 'Remove', destructive: true, action: () => void cloud.removeFromAccount(removing.computerId) }] : []}
        onClose={() => setRemoving(null)}
      />
    </div>
  )
}

const isMacLabel = thisMac === 'this Mac' ? 'This Mac' : 'This computer'

/** This computer or an SSH computer: relay, account membership, the Codync it runs, pairing and authorized devices. */
function ManagedComputerCard({ store, ssh: overSSH, nested = false }: { store: BotStore; ssh: boolean; /** Shown under another computer's "can use": its own users aren't listed there. */ nested?: boolean }) {
  const tr = useTr()
  const app = useApp()
  const account = useAccount()
  useModel(store)
  const [busy, setBusy] = useState(false)
  const [showPairing, setShowPairing] = useState(false)
  const [showVoice, setShowVoice] = useState(false)
  const [confirmUnclaim, setConfirmUnclaim] = useState(false)
  const [confirmAutoApproval, setConfirmAutoApproval] = useState(false)
  const [askAccount, setAskAccount] = useState(false)
  const [naming, setNaming] = useState<Naming | null>(null)
  const cloud = store.cloud
  const owner = cloud?.owner ?? null
  const autoApproval = cloud?.approval === 'auto'
  const online = store.connection.kind === 'online'
  // A host that needs an update doesn't give its cloud status: nothing there to show or change.
  const manageable = online && !store.mismatch
  const name = store.hostName

  const run = <T,>(work: () => Promise<T>): Promise<T> => {
    setBusy(true)
    return work().finally(() => setBusy(false))
  }

  const setApproval = (approval: AccountApproval) =>
    run(async () => {
      try {
        await (await store.ready()).call('setApproval', { approval })
      } catch (e) {
        store.setError(errorText(e))
      }
    })

  // Turning it on asks to add a computer that would be in no account (`joinsAccountOnEnable`). Signed out there's no
  // account to add it to, and it stays in none; a saved session still restoring makes the switch wait.
  const asksAccount = cloud?.joinsAccountOnEnable === true
  const joinRemoves = useJoinRemoves(store, askAccount)
  const leaveRemoves = useLeaveRemoves(store, confirmUnclaim)
  const setReach = (on: boolean) => {
    if (on && asksAccount && account.isSignedIn) setAskAccount(true)
    else void run(() => app.cloud.setCloud(store, on))
  }

  // A private relay has no accounts: no claim, no access requests.
  const privateRelay = cloud?.relay === 'private'
  // The host's error is shown as it wrote it.
  const cloudLine = cloud?.enabled && cloud.lastError ? cloud.lastError : cloud ? tr(cloudStatusLine(cloud)) : ''

  const accountLine = (
    <HStack key="account" gap={8} className="settings-row settings-appear">
      <Icon name={owner ? 'person.crop.circle.badge.checkmark' : 'person.crop.circle.badge.plus'} size={13} color="var(--secondary)" />
      <Text size="callout" grow>
        {owner
          ? owner.userId === account.user?.userId
            ? tr(`In your account`)
            : tr('In {name} account').replaceAll('{name}', owner.email ?? tr('another'))
          : account.isSignedIn
            ? tr(`Not in your account`)
            : tr(`Sign in to add it to your account`)}
      </Text>
      {owner ? (
        <Button kind="secondary" onClick={() => setConfirmUnclaim(true)} disabled={busy || !manageable}>
          Remove from account
        </Button>
      ) : account.isSignedIn ? (
        <Button kind="secondary" onClick={() => app.cloud.requestJoin(store)} disabled={busy || !manageable}>
          Add to account
        </Button>
      ) : null}
    </HStack>
  )

  return (
    <VStack gap={16}>
      <CardSection>
        {[
          <div key="header" className="settings-row">
            <ComputerBadge computer={store.computer} size={26} />
            <VStack grow className="settings-stack">
              <Text size="headline">{name}</Text>
              <Text size="caption" tone="secondary">
                {`${tr(overSSH ? 'Over SSH' : isMacLabel)} · ${tr(statusText(store))}`}
              </Text>
            </VStack>
            {store.canRename ? (
              <IconButton title="Computer name" icon="pencil" onClick={() => setNaming({
                title: 'Computer name', name, message: 'Leave it empty to use the hostname.', save: (typed) => void store.setComputerName(typed),
              })} />
            ) : null}
            {overSSH ? (
              // This computer's voice settings are their own Settings page.
              <IconButton title="Voice chat" icon="waveform" selected={showVoice} disabled={!online} onClick={() => setShowVoice((s) => !s)} />
            ) : null}
            {store !== app.local && store.screen ? (
              <IconButton title="Screen" icon="display" disabled={!app.canOpenScreen(store)} onClick={() => app.openScreen(store.computer.id)} />
            ) : null}
            <IconButton title="Reconnect" icon="arrow.clockwise" onClick={() => store.restartStream()} />
            <IconButton title="Pair phone" icon="qrcode" selected={showPairing} disabled={!online} onClick={() => setShowPairing((s) => !s)} />
          </div>,
          // Until the host gives its cloud status, there's no way to tell its relay or account.
          ...(cloud
            ? [
                <Switch key="cloud" className="settings-appear" on={cloud.enabled} disabled={busy || !manageable || (asksAccount && !cloud.enabled && !account.isReady)} onChange={setReach}>
                  <span className="settings-stack">
                    <Text>{tr(`Reach from anywhere`)}</Text>
                    <Text size="caption" tone={cloud.lastError ? 'attention' : 'secondary'}>{cloudLine}</Text>
                  </span>
                </Switch>,
                // The relay's address shows only while it's on: off, the host reports no address, so the
                // field couldn't tell a saved private relay from none.
                ...(cloud.enabled
                  ? [<RelayAddressRow key="relay" url={cloud.url} disabled={busy || !manageable} save={(typed) => run(() => app.cloud.setCloudUrl(store, typed))} />]
                  : []),
                // Only a private relay asks for a token; the Codync cloud never does.
                privateRelay ? (
                  cloud.enabled ? (
                    <RelayTokenRow key="relay-token" tokenSet={cloud.tokenSet === true} disabled={busy || !manageable} save={(token) => void run(() => app.cloud.setRelayToken(store, token))} />
                  ) : null
                ) : (
                  accountLine
                ),
              ]
            : []),
          ...(owner
            ? [
                <Switch
                  key="approval"
                  on={autoApproval}
                  disabled={busy || !manageable}
                  onChange={(on) => (on ? setConfirmAutoApproval(true) : setApproval('code'))}
                >
                  <span className="settings-stack settings-appear">
                    <Text>{tr(`Skip the 6-digit check`)}</Text>
                    <Text size="caption" tone={autoApproval ? 'attention' : 'secondary'}>
                      {autoApproval ? tr(`Devices on your account get in on their own.`) : tr(`Each new device shows a code you approve here.`)}
                    </Text>
                  </span>
                </Switch>,
                // Hosts before 2.28.0 have no cloud assistants. The cloud reads these calls, so the computer decides.
                ...(cloud?.assistants != null
                  ? [
                      <Switch key="assistants" on={cloud.assistants} disabled={busy || !manageable} onChange={(on) => run(() => app.cloud.setAssistants(store, on))}>
                        <span className="settings-stack settings-appear">
                          <Text>{tr(`Cloud assistants`)}</Text>
                          <Text size="caption" tone={cloud.assistants ? 'attention' : 'secondary'}>
                            {cloud.assistants
                              ? tr(`ChatGPT or Claude in your Codync account can message this computer's bots. Codync's cloud can read these calls.`)
                              : tr(`Let ChatGPT or Claude message this computer's bots through your Codync account.`)}
                          </Text>
                        </span>
                      </Switch>,
                    ]
                  : []),
              ]
            : []),
          // Hosts before thread retention delete a thread a week after it ends, with no choice.
          online && store.threadKeepDays !== undefined ? (
            <ValueRow key="thread-keep" label="Delete old threads" detail="Counts from when a thread last finished. Its chat and its own folder are deleted with it.">
              <ChoicePicker
                selection={store.threadKeepDays}
                options={keepChoices(store.threadKeepDays).map((n) => ({ id: n, label: n === 0 ? 'Keep forever' : tr('After {count} days').replace('{count}', String(n)) }))}
                onChange={(days) => void store.setThreadKeepDays(days).catch((e: unknown) => store.setError(errorText(e)))}
              />
            </ValueRow>
          ) : null,
          // Hosts before it neither wait for a limit to reset nor send again.
          online && store.autoResend !== undefined ? (
            <Switch key="auto-resend" on={store.autoResend} onChange={(on) => void store.setAutoResend(on).catch((e: unknown) => store.setError(errorText(e)))}>
              <span className="settings-stack">
                <Text>{tr('Resend when the limit resets')}</Text>
                <Text size="caption" tone="secondary">{tr('When every agent of a bot is out of usage, its message waits and goes out again once the first limit resets. Off: it tries the agent that recovers first.')}</Text>
              </span>
            </Switch>
          ) : null,
          // On macOS and Windows this computer's Codync is this app: its version and update are on the Updates page.
          // Kept while an update asked from here restarts the computer: its spinner says it's updating.
          (online || store.isUpdating) && store.hello && !(store === app.local && window.codync.platform !== 'linux')
            ? <CodyncVersionRow key="codync" store={store} />
            : null,
        ]}
      </CardSection>

      {store === app.local ? (
        <ComputersUsedSection store={store} details={(computer) => <ManagedComputerCard store={computer} ssh nested />} />
      ) : null}

      {nested ? null : <AuthorizedDevicesSection store={store} />}

      {nested ? null : <McpAccessSection store={store} />}

      {store === app.local ? <ResetSection store={store} /> : null}

      <NameDialog naming={naming} placeholder="Name" limit={limitCloudName} clean={(typed) => typed.trim()} onClose={() => setNaming(null)} />
      <Sheet open={showVoice} onClose={() => setShowVoice(false)}>
        <StoreContext.Provider value={store}>
          <VoiceChatSettingsView />
        </StoreContext.Provider>
      </Sheet>
      <Sheet open={showPairing} onClose={() => setShowPairing(false)} width={340}>
        <ModalHeader icon="qrcode" title={tr('Pair phone with {name}').replaceAll('{name}', name)} />
        <PairingPanel store={store} />
      </Sheet>
      <Dialog
        open={confirmAutoApproval}
        title={tr('Let account devices in without a code?')}
        message={tr("Any device signed in to your account gets full control of {name}: its files, terminals and bots, with no check here. If someone gets into your account, or Codync's cloud is ever compromised, they could add their own device and you'd have no chance to stop it. Devices paired with a QR code aren't affected.").replaceAll('{name}', name)}
        actions={[{ title: 'Skip the check', destructive: true, action: () => setApproval('auto') }]}
        onClose={() => setConfirmAutoApproval(false)}
      />
      <Dialog
        open={askAccount}
        title={tr('Add {name} to your account first').replaceAll('{name}', () => name)}
        message={withJoinRemoves(tr, tr('Your phone reaches {name} from anywhere through your account. Adding it also turns this on.').replaceAll('{name}', () => name), joinRemoves)}
        actions={[
          // Not before it says which phones this removes.
          { title: 'Add to account', disabled: joinRemoves === undefined, action: () => void run(() => app.cloud.addFromReach(store)) },
          { title: 'Use your own relay', action: () => void run(() => app.cloud.useOwnRelay(store)) },
        ]}
        onCancel={() => analytics.track({ event: 'reach_account_answered', outcome: 'cancelled' })}
        onClose={() => setAskAccount(false)}
      />
      <Dialog
        open={confirmUnclaim}
        title={tr('Remove {name} from the account?').replaceAll('{name}', name)}
        message={leavingRemovesText(tr, owner?.email, leaveRemoves)}
        actions={[{ title: 'Remove from account', destructive: true, action: () => run(() => app.cloud.unclaim(store)) }]}
        onClose={() => setConfirmUnclaim(false)}
      />
    </VStack>
  )
}

/**
 * An account computer this app isn't authorized on, or one it uses under an earlier identity (`olderCopy`). An
 * offline one can be removed: a computer that was reset or given away never comes back under that identity. A
 * cloud computer says where it runs, sleeping isn't offline, and it is deleted in its own section instead.
 */
/**
 * Computers saved from a `codync://pair` link: reached over their own address, no account or SSH. Pairing happens
 * in the chat's empty state or from a link opened on this computer; here they can be removed.
 */
function PairedFromLinkSection() {
  const tr = useTr()
  const app = useApp()
  const remotes = app.host.remote
  const [removing, setRemoving] = useState<string | null>(null)
  // Always offered: a normal install (with its own host, or SSH computers) has no empty state to pair from.
  return (
    <div className="settings-ssh">
      <SectionHeader title="Paired from a link" />
      <Text as="div" size="callout" tone="secondary">
        {tr('Reached on their own address, with no account or SSH. Run codync-host pair on a computer, then paste its link here.')}
      </Text>
      <AddRemoteComputer />
      {remotes.map((remote) => (
        <div key={remote.id} className="settings-card settings-appear">
          <div className="settings-row">
            <ComputerBadge computer={{ id: remote.id, name: remote.name, signKey: remote.signKey, urls: remote.urls, device: remote.device ?? null }} size={22} />
            <div className="settings-stack">
              <Text size="callout" weight="medium">{remote.name}</Text>
              <Text size="caption" tone="secondary">{remote.urls.join(' · ')}</Text>
            </div>
            <Spacer />
            <IconButton title="Forget this computer" icon="trash" onClick={() => setRemoving(remote.id)} />
          </div>
        </div>
      ))}
      <Dialog
        open={removing !== null}
        title={tr('Forget {name}?').replaceAll('{name}', remotes.find((r) => r.id === removing)?.name ?? tr('this computer'))}
        message={tr("It leaves the sidebar. The computer keeps its own bots and data; pair it again with a new link to use it here.")}
        actions={removing ? [{
          title: 'Forget',
          destructive: true,
          action: () => {
            void window.codync.remote.remove(removing)
            setRemoving(null)
          },
        }] : []}
        onClose={() => setRemoving(null)}
      />
    </div>
  )
}

/** The pairing field: the only way to add one on an install that has a host of its own or no empty state showing. */
function AddRemoteComputer() {
  const tr = useTr()
  const app = useApp()
  const [link, setLink] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  // A link opened on this computer lands here too.
  useEffect(() => {
    if (app.pendingPairLink) setLink(app.pendingPairLink)
  }, [app.pendingPairLink])
  const add = async () => {
    if (!link.trim() || busy) return
    setBusy(true)
    setError(null)
    const problem = await app.pairFromLink(link)
    setError(problem)
    setBusy(false)
    // A failed attempt keeps the link, so a typo or a temporary network problem can be retried without pasting again.
    if (problem === null) setLink('')
  }
  return (
    <>
      <HStack gap={12} className="settings-row">
        <input
          className="settings-field"
          aria-label={tr('Pairing link')}
          placeholder="codync://pair?v=4&…"
          value={link}
          spellCheck={false}
          disabled={busy}
          onChange={(e) => setLink(e.target.value)}
          onKeyDown={(e) => e.key === 'Enter' && void add()}
        />
        <IconButton title={tr('Connect')} icon={busy ? 'hourglass' : 'checkmark'} onClick={() => void add()} disabled={busy || !link.trim()} />
      </HStack>
      {error ? <Text as="div" size="callout" tone="danger">{error}</Text> : null}
    </>
  )
}

function AccountComputerRow({ computer, olderCopy, onRemove }: { computer: CloudComputer; olderCopy: boolean; onRemove: () => void }) {
  const tr = useTr()
  const status = accountComputerStatus(computer, olderCopy)
  return (
    <div className="settings-card settings-appear">
      <div className="settings-row">
        <span className={olderCopy ? 'settings-off' : undefined}>
          <ComputerBadge computer={{ id: computer.computerId, name: computer.name, signKey: computer.signKey, urls: [], device: computer.device ?? null }} size={22} />
        </span>
        <div className="settings-stack">
          <Text size="callout" weight="medium" tone={olderCopy ? 'secondary' : undefined}>{computer.name}</Text>
          {computer.cloud ? <Text size="caption" tone="secondary">{placementLine(computer.cloud, tr)}</Text> : null}
          <Text size="caption" tone={status.error ? 'danger' : olderCopy ? 'tertiary' : 'secondary'}>{tr(status.text)}</Text>
        </div>
        <Spacer />
        {/* A cloud computer goes with Delete cloud computer, in its own section. */}
        {computer.online || computer.cloud ? null : <IconButton title="Remove from account" icon="trash" onClick={onRemove} />}
      </div>
    </div>
  )
}

/** "Older copy", not the phones' "Older copy of this computer": on the desktop "this computer" reads as this Mac. */
function accountComputerStatus(computer: CloudComputer, olderCopy: boolean): StatusLine {
  const line = (text: string) => ({ text, error: false })
  if (computer.online) return line('Online')
  if (!olderCopy) return offlineCloudStatus(computer.cloud) ?? line('Offline')
  return line(computer.lastSeenAt ? `Older copy · last seen ${relativeDay(new Date(computer.lastSeenAt))}` : 'Older copy')
}

/** "Pair phone" for a computer this app manages, through its store. */
function PairingPanel({ store }: { store: BotStore }) {
  useModel(store)
  const requestCode = useCallback(async () => {
    const client = liveClient(store)
    if (!client) throw new Error(`${store.hostName} isn't connected.`)
    return client.call<PairingInfo>('pairing')
  }, [store])
  return <PairingCode name={store.hostName} cloud={store.cloud} requestCode={requestCode} />
}

// MARK: SSH

/** Add or change an SSH computer. Only fields ssh takes as separate arguments; nothing goes through a shell. */
function SSHProfileEditor({ profile: initial, isNew }: { profile: SSHProfile; isNew: boolean }) {
  const tr = useTr()
  const dismiss = useDismiss()
  const [profile, setProfile] = useState(initial)
  const [port, setPort] = useState(initial.port?.toString() ?? '')
  const [remotePort, setRemotePort] = useState(String(initial.remotePort))
  const [user, setUser] = useState(initial.user ?? '')
  const [problem, setProblem] = useState<string | null>(null)
  const bridge = window.codync.ssh

  const save = async () => {
    const isInt = (s: string) => /^-?\d+$/.test(s)
    const portText = port.trim()
    if (portText && !isInt(portText)) return setProblem(tr('The SSH port must be a number.'))
    const remote = remotePort.trim()
    if (!isInt(remote)) return setProblem(tr('The Codync port must be a number.'))
    const u = user.trim()
    const p: SSHProfile = {
      ...profile,
      host: profile.host.trim(),
      name: profile.name.trim(),
      user: u || null,
      port: portText ? Number(portText) : null,
      remotePort: Number(remote),
    }
    const found = await bridge.save(p)
    if (found) return setProblem(tr(found))
    dismiss()
  }

  const field = (label: string, value: string, set: (v: string) => void, prompt: string) => (
    <HStack gap={12} className="settings-row">
      <Text tone="text">{label}</Text>
      <input className="settings-field" aria-label={label} placeholder={prompt} value={value} spellCheck={false} onChange={(e) => set(e.target.value)} />
    </HStack>
  )

  return (
    // Return in a field saves (the default action).
    <VStack className="settings-ssh-editor" onKeyDown={(e) => e.key === 'Enter' && e.target instanceof HTMLInputElement && void save()}>
      <ModalHeader icon="terminal" title={tr(isNew ? 'Add SSH computer' : 'Edit SSH computer')} trailing={<IconButton title={tr(isNew ? 'Add' : 'Save')} icon="checkmark" onClick={() => void save()} />} />
      <VStack gap={16} className="settings-ssh-editor-body">
        <CardSection>
          {field('Name', profile.name, (name) => setProfile({ ...profile, name }), tr('Optional'))}
          {field(tr('Host'), profile.host, (host) => setProfile({ ...profile, host }), tr('SSH alias or hostname'))}
          {field(tr('User'), user, setUser, tr('From SSH config'))}
          {field(tr('SSH port'), port, setPort, tr('From SSH config'))}
          <div className="settings-row">
            <span>{tr('Key')}</span>
            <Spacer />
            <Text tone="secondary">{profile.identityFile?.split(/[\\/]/).pop() ?? tr(`ssh-agent / SSH config`)}</Text>
            <IconButton
              title="Choose key file"
              icon="key"
              onClick={() => void bridge.chooseKey().then((path) => path && setProfile((p) => ({ ...p, identityFile: path })))}
            />
            {profile.identityFile ? (
              <HStack as="span" align="stretch" className="settings-appear">
                <IconButton title="Use ssh-agent" icon="xmark.circle" onClick={() => setProfile({ ...profile, identityFile: null })} />
              </HStack>
            ) : null}
          </div>
          {field(tr('Codync port'), remotePort, setRemotePort, '')}
        </CardSection>
        <Text size="caption" tone="secondary">
          {tr(`Codync opens an SSH tunnel to codync-host on that computer's loopback. It uses your SSH config and ssh-agent; agent forwarding stays off.`)}
        </Text>
        <Reveal show={problem !== null}>
          <Text size="caption" tone="danger">{problem}</Text>
        </Reveal>
      </VStack>
    </VStack>
  )
}
