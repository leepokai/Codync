import { heldLevel } from '@shared/agent-mode'
import { Icon } from '../../components/Icon'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'

/** What a conversation is held to, as an icon and one word in quiet ink; nothing at Allow, the normal level. */
export function LevelMark({ level }: { level: string | null | undefined }) {
  const tr = useTr()
  const held = heldLevel(level)
  if (!held) return null
  return (
    <HStack as="span" gap={4} className="conversation-level">
      <Icon name={held.icon} size={11} color="var(--secondary)" />
      <Text size="footnote" weight="medium" tone="secondary">{tr(held.label)}</Text>
    </HStack>
  )
}
