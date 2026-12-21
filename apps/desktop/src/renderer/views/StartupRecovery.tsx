import { isSSHConnecting } from '@shared/ssh-startup'
import { Button, Spinner } from '../components/Controls'
import { Icon } from '../components/Icon'
import { Text } from '../components/Text'
import { useApp } from '../store/context'
import { HostStateView } from './HostStateView'
import { SSHRow } from './settings/SSHRow'
import { useSSH } from './settings/ssh-model'
import { useTr } from '../lib/use-language'


/** Saved remote computers remain visible while no computer is ready for a chat. */
export function StartupRecovery({ manage }: { manage: () => void }) {
  const tr = useTr()
  const app = useApp()
  const ssh = useSSH()
  const connecting = ssh.state.profiles.some((p) => isSSHConnecting(ssh.status(p.id)))
  return (
    <div className="startup-recovery tw:h-full tw:overflow-y-auto tw:flex tw:[padding:44px_32px_32px] tw:[&_.local-recovery]:h-auto tw:[&_.local-recovery]:w-full tw:[&_.local-recovery]:items-start tw:[&_.local-recovery]:p-4.5 tw:[&_.local-recovery]:mt-3 tw:[&_.local-recovery]:[border-radius:var(--radius-l)] tw:[&_.local-recovery]:bg-surface">
      <div className="detail-drag tw:absolute tw:top-0 tw:left-0 tw:right-0 tw:h-13.5 drag" />
      <div className="startup-recovery-content tw:[width:min(560px,_100%)] tw:m-auto tw:flex tw:flex-col tw:items-start tw:gap-4">
        <div className="startup-recovery-title tw:flex tw:items-center tw:gap-2.5" role="status">
          {connecting ? <Spinner size={22} /> : <Icon name="desktopcomputer" size={22} color="var(--secondary)" />}
          <Text size="title2" weight="semibold">{connecting ? tr(`Connecting to your computers…`) : tr(`Your remote computers`)}</Text>
        </div>
        <Text as="div" tone="secondary">{tr(`Your bots will appear once a computer is connected.`)}</Text>
        <div className="startup-recovery-profiles tw:w-full tw:flex tw:flex-col tw:gap-2">
          {ssh.state.profiles.map((p) => (
            <SSHRow key={p.id} profile={p} status={ssh.status(p.id)} attached={ssh.state.attachments.some((a) => a.profileId === p.id)} edit={manage} />
          ))}
        </div>
        <Button kind="secondary" onClick={manage}>Manage computers</Button>
        {app.host.state.kind !== 'running' ? <HostStateView compact /> : null}
      </div>
    </div>
  )
}
