import type { Entry } from '@shared/models'
import { Button, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { useTr } from '../../lib/use-language'
import { ThreadLine } from '../chat/PermissionCard'
import { AgentTile } from './AgentSheet'
import type { ConnectionRequest } from './market-models'

/** An agent refused to start in a folder it doesn't trust: the host trusts it or not on the user's answer. */
export function FolderTrustCard({ entry, request }: { entry: Entry; request: ConnectionRequest }) {
  const tr = useTr()
  const store = useStore()
  const backend = store.hello?.backends.find((b) => b.id === request.backend)
  const busy = store.answering.has(entry.id)

  return (
    <VStack gap={12} className="request-card tw:w-full tw:max-w-100 tw:box-border tw:self-start tw:py-3.5 tw:px-4 tw:[border:1px_solid_var(--border)] tw:[border-radius:20px] tw:[&_.market-field]:[padding:7px_12px] tw:[&_.market-field]:[border-radius:var(--radius-s)] tw:[&_.market-field]:[background:var(--bubble-agent)] tw:[&_.market-field]:box-border">
      <HStack gap={14}>
        <AgentTile registry={backend?.registry ?? request.backend} icon={26} tile={46} radius={12} />
        <VStack gap={2} grow>
          <Text size="body" weight="semibold" tone="text" truncate>{request.title}</Text>
          {entry.data.text ? <Text size="subheadline" tone="secondary">{entry.data.text}</Text> : null}
        </VStack>
        {request.status === 'pending' ? null : (
          <HStack as="span" gap={6} className="request-card-trailing tw:flex-none request-card-status tw:[font-size:var(--text-caption)] tw:font-normal tw:text-secondary">
            {request.status === 'ready' ? <Icon name="checkmark" size={11} weight="semibold" /> : null}
            {tr(request.status === 'ready' ? 'Trusted' : 'Not trusted')}
          </HStack>
        )}
      </HStack>
      <ThreadLine entry={entry} />
      {request.status === 'pending' ? (
        <HStack gap={6} justify="flex-end">
          {busy ? <Spinner /> : null}
          <Button kind="secondary" disabled={busy} onClick={() => store.answerFolderTrust(entry, false)}>Not now</Button>
          <Button disabled={busy} onClick={() => store.answerFolderTrust(entry, true)}>Trust</Button>
        </HStack>
      ) : null}
    </VStack>
  )
}
