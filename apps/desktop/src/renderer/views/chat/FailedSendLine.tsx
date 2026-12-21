import { Button } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import type { MenuItem } from '../../components/Menu'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'

/** Under a message that didn't go: an error mark, why, and Try again as a text link (the maintainer's call: words,
 * not an icon, here; docs/design/ui-conventions.md), as the phones draw it. Without `retry` (a thread message the host
 * failed, its record) only the words. Delete is in the message's menu (`failedDeleteItem`). */
export function FailedSendLine({ retry, disabled }: { retry?: () => void; disabled?: boolean }) {
  const tr = useTr()
  return (
    <HStack as="span" gap={4} className="failed-send tw:[font-size:var(--text-caption)]">
      <Icon name="exclamationmark.circle" size={12} color="var(--danger)" />
      <Text size="caption" tone="secondary">{tr('Failed to send')}</Text>
      {retry ? (
        <>
          <Text size="caption" tone="secondary" aria-hidden>·</Text>
          <Button kind="link" disabled={disabled} onClick={retry}>Try again</Button>
        </>
      ) : null}
    </HStack>
  )
}

/** Delete, in a failed message's menu. */
export function failedDeleteItem(action: () => void): MenuItem {
  return { title: 'Delete', icon: 'trash', destructive: true, action }
}
