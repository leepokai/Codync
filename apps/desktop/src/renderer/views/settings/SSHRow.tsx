import { fill } from '@shared/fill'
import { SSH_LINGER_COMMAND, isWindowsShell, type SSHProfile, type SSHStatus } from '@shared/ssh'
import { Button, IconButton, Reveal, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, IconSlot, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { analytics } from '../../store/analytics'
import { sshStatusDetail } from '@shared/ssh-startup'
import { useTr } from '../../lib/use-language'
import { useSSH } from './ssh-model'

export function SSHRow({ profile, status, edit, attached = true }: { profile: SSHProfile; status: SSHStatus; attached?: boolean; edit: () => void }) {
  const tr = useTr()
  const ssh = useSSH()
  const bridge = window.codync.ssh
  // There's no released development host to install.
  const dev = window.codync.appScheme === 'codync-dev'
  // On Windows the host ships inside the desktop app, so Codync can't install it over SSH.
  const windows = status.kind === 'notInstalled' && isWindowsShell(status.shell)
  const named = (text: string) => tr(text).replaceAll('{name}', profile.host)
  const target = `${profile.user ? `${profile.user}@` : ''}${profile.host}${profile.port !== null ? `:${profile.port}` : ''}`
  const line = (() => {
    switch (status.kind) {
      case 'idle':
      case 'confirmHostKey':
      case 'connected':
        return `${target} · ${sshStatusDetail(status, attached, tr)}`
      case 'notInstalled':
        if (dev) return named('Install Codync Dev on {name} and open it once. On Linux, install the development host as ~/.local/bin/codync-dev-host.')
        if (windows) return named('Install the Codync app on {name} and open it once: it brings codync-host with it.')
        return named(status.failure ? "Couldn't install codync-host on {name}." : "codync-host isn't installed on {name}.")
      default:
        return sshStatusDetail(status, attached, tr)
    }
  })()
  const problem = status.kind === 'retrying' || status.kind === 'failed' || status.kind === 'notInstalled'
  const active = status.kind === 'connected' || status.kind === 'connecting' || status.kind === 'retrying' || status.kind === 'installing'
  return (
    <div className="settings-card settings-appear">
      <div className="settings-row">
        <IconSlot width={22} tone="secondary">
          <Icon name="terminal" size={13} />
        </IconSlot>
        <VStack grow="words" className="settings-stack">
          <Text size="callout" weight="medium">{profile.name || profile.host}</Text>
          <Text size="caption" tone={problem ? 'attention' : 'secondary'}>{line}</Text>
        </VStack>
        <HStack gap={10}>
          {status.kind === 'installing' ? <Spinner /> : null}
          {active ? (
            <IconButton title="Disconnect" icon="stop.circle" onClick={() => bridge.disconnect(profile.id)} />
          ) : (
            <IconButton title="Connect" icon="arrow.clockwise" onClick={() => bridge.connect(profile.id)} />
          )}
          <IconButton title="Edit" icon="pencil" onClick={edit} />
          <IconButton title="Remove" icon="trash" onClick={() => bridge.remove(profile.id)} />
        </HStack>
      </div>
      <Reveal show={status.kind === 'confirmHostKey'}>
        {status.kind === 'confirmHostKey' ? (
          <VStack gap={6}>
            <FirstConnection name={status.name} />
            {status.fingerprints.map((f) => (
              <Text key={f} size="caption" mono className="selectable">{f}</Text>
            ))}
            <HStack align="stretch" gap={8}>
              <Button onClick={() => bridge.trustHostKey(profile.id)}>Trust and connect</Button>
              <Button kind="secondary" onClick={() => bridge.disconnect(profile.id)}>Cancel</Button>
            </HStack>
          </VStack>
        ) : null}
      </Reveal>
      <Reveal show={status.kind === 'notInstalled' && !dev && !windows}>
        <HStack gap={8} className="settings-row">
          {status.kind === 'notInstalled' && status.failure?.output ? (
            <span className="settings-code settings-output selectable">{status.failure.output}</span>
          ) : <Spacer />}
          <Button onClick={() => ssh.install(profile.id)}>Install</Button>
        </HStack>
      </Reveal>
      <Reveal show={ssh.state.needsLinger.includes(profile.id)}>
        <VStack gap={6}>
          <Text size="caption" tone="secondary">{named('To keep codync-host running on {name} after you log out, run this there:')}</Text>
          <HStack gap={6}>
            <code className="settings-code selectable">{SSH_LINGER_COMMAND}</code>
            <IconButton title="Copy command" icon="doc.on.doc" onClick={() => { analytics.track({ event: 'link_opened', link: 'install_command' }); window.codync.app.copy(SSH_LINGER_COMMAND) }} />
          </HStack>
        </VStack>
      </Reveal>
    </div>
  )
}

/** What to check before a computer is trusted, around the command that shows it there. */
function FirstConnection({ name }: { name: string }) {
  const tr = useTr()
  const [before, after] = tr("First connection to {name}. Check that its host key fingerprint matches what the computer's owner sees ({command}).").split('{command}')
    .map((part) => fill(part, { name }))
  return (
    <Text size="caption" tone="secondary">
      {before}<code className="settings-mono">ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub</code>{after}
    </Text>
  )
}
