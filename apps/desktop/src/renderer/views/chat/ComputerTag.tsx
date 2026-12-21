import './other-computers.css'
import { Icon } from '../../components/Icon'
import { Pill } from '../../components/Controls'
import { Text } from '../../components/Text'

/** Another computer's name in a small tag: beside a remote tool's name, or a new thread's folder there. */
export function ComputerTag({ name }: { name: string }) {
  return (
    <Pill fill="var(--field)" className="computer-tag">
      <Icon name="desktopcomputer" size={9} color="var(--secondary)" />
      <Text size="caption" tone="secondary" truncate>{name}</Text>
    </Pill>
  )
}
