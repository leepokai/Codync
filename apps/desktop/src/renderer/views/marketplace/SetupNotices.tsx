import { Button, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { NotificationDot } from '../../components/NotificationDot'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'
import type { AgentSetup } from '@shared/agent-setups'
import type { Backend } from '@shared/models'
import { AgentTile } from './AgentSheet'

/**
 * Above the agents: an install that ended or asks something while its sheet was closed, until the user opens it or
 * puts it away. Failing and asking bring the user back; a finished one just says so. A failed one carries the coral
 * notification dot (and so does the Extensions rail entry while it is up).
 */
export function SetupNotices({ agents, onOpen }: { agents: Backend[]; onOpen: (backend: Backend | null) => void }) {
  const store = useStore()
  const tr = useTr()
  return (
    <>
      {store.setupNotices.map((notice) => {
        const backend = notice.step === 'node' ? null : (agents.find((b) => b.id === notice.backend) ?? store.hello?.backends.find((b) => b.id === notice.backend) ?? null)
        if (notice.step === 'install' && !backend) return null
        const name = backend?.name ?? 'Node.js'
        const open = () => {
          store.dismissSetupNotice(notice.term)
          onOpen(backend)
        }
        return (
          <div key={notice.term} className="node-notice tw:flex tw:items-center tw:gap-3 tw:py-3 tw:px-3.5 tw:[border-radius:var(--radius-m)] tw:[background:var(--bubble-agent)] setup-notice tw:[padding:10px_10px_10px_12px] fade-in" role="status">
            {backend ? <AgentTile registry={backend.registry ?? backend.id} icon={16} tile={28} radius={8} /> : <Icon name="shippingbox" size={15} color="var(--secondary)" />}
            <VStack as="span" gap={2} grow shrink>
              <Text size="subheadline" weight="semibold" tone="text" truncate>{fill(tr(noticeTitle(notice)), { name })}</Text>
              <Text size="caption" tone="secondary" truncate>{fill(tr(noticeDetail(notice)), { computer: store.hostName })}</Text>
            </VStack>
            {notice.state === 'failed' ? <NotificationDot dot="failed" /> : null}
            {notice.state === 'done' ? null : <Button kind={notice.state === 'failed' ? 'secondary' : 'primary'} onClick={open}>{notice.state === 'failed' ? 'Details' : 'Answer'}</Button>}
            <IconButton title="Dismiss" icon="xmark" size={24} onClick={() => store.dismissSetupNotice(notice.term)} />
          </div>
        )
      })}
    </>
  )
}

const noticeTitle = (n: AgentSetup) => (n.state === 'done' ? '{name} is installed' : n.state === 'failed' ? "Couldn't install {name}" : '{name} needs your input')

const noticeDetail = (n: AgentSetup) => (n.state === 'done' ? 'Ready on {computer}.' : n.state === 'failed' ? 'Open it to see the log and try again.' : 'The installer on {computer} is asking something.')
