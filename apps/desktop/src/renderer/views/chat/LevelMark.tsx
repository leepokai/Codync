import { levelOf } from '@shared/agent-mode'
import { Icon } from '../../components/Icon'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'

/** A level below Allow; nothing for Allow or one this app doesn't know. */
export const heldLevel = (level: string | null | undefined) => {
  const shown = levelOf(level)
  return shown?.label === 'Allow' ? null : shown
}

/** A level as an icon and one word, in quiet ink; nothing for a level this app doesn't know. */
export function LevelMark({ level }: { level: string | null }) {
  const tr = useTr()
  const shown = levelOf(level)
  if (!shown) return null
  return (
    <HStack as="span" gap={3} className="conversation-level">
      <Icon name={shown.icon} size={11} color="var(--secondary)" />
      <Text size="footnote" weight="medium" tone="secondary">{tr(shown.label)}</Text>
    </HStack>
  )
}
