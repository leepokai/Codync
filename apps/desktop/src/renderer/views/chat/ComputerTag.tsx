import { Icon } from '../../components/Icon'
import { Pill } from '../../components/Controls'
import { Text } from '../../components/Text'

/** Another computer's name in a small tag: beside a remote tool's name, or a new thread's folder there. */
export function ComputerTag({ name }: { name: string }) {
  return (
    <Pill fill="var(--field)" className="computer-tag tw:flex-none tw:gap-1 tw:max-w-35 tw:[padding:1px_6px]">
      <Icon name="desktopcomputer" size={9} color="var(--secondary)" />
      <Text size="caption" tone="secondary" truncate>{name}</Text>
    </Pill>
  )
}
