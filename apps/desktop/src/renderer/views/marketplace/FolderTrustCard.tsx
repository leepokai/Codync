import { useState } from 'react'
import type { Entry } from '@shared/models'
import { Button, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore } from '../../store/context'
import { useTr } from '../../lib/use-language'
import { ThreadLine } from '../chat/PermissionCard'
import { AgentTile } from './AgentSheet'
import { errorText, market, type ConnectionRequest } from './market-models'

/** An agent refused to start in a folder it doesn't trust: the host trusts it or not on the user's answer. */
export function FolderTrustCard({ entry, request }: { entry: Entry; request: ConnectionRequest }) {
  const tr = useTr()
  const store = useStore()
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const backend = store.hello?.backends.find((b) => b.id === request.backend)

  const answer = async (trust: boolean) => {
    const client = store.client
    if (!client) return
    setBusy(true)
    setError(null)
    try {
      await market.answerFolderTrust(client, entry.id, trust)
    } catch (e) {
      setError(errorText(e))
    }
    setBusy(false)
  }

  return (
    <VStack gap={12} className="request-card">
      <HStack gap={14}>
        <AgentTile registry={backend?.registry ?? request.backend} icon={26} tile={46} radius={12} />
        <VStack gap={2} grow>
          <Text size="body" weight="semibold" tone="text" truncate>{request.title}</Text>
          {entry.data.text ? <Text size="subheadline" tone="secondary">{entry.data.text}</Text> : null}
        </VStack>
        {request.status === 'pending' ? null : (
          <HStack as="span" gap={6} className="request-card-trailing request-card-status">
            {request.status === 'ready' ? <Icon name="checkmark" size={11} weight="semibold" /> : null}
            {tr(request.status === 'ready' ? 'Trusted' : 'Not trusted')}
          </HStack>
        )}
      </HStack>
      <ThreadLine entry={entry} />
      {request.status === 'pending' ? (
        <HStack gap={6} justify="flex-end">
          {busy ? <Spinner /> : null}
          <Button kind="secondary" disabled={busy} onClick={() => void answer(false)}>Not now</Button>
          <Button disabled={busy} onClick={() => void answer(true)}>Trust</Button>
        </HStack>
      ) : null}
      {error ? <Text size="footnote" tone="danger">{tr(error)}</Text> : null}
    </VStack>
  )
}
