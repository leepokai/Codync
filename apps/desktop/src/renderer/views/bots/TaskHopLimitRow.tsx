import { Switch, ValueRow } from '../../components/Controls'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'

/** A task handoff budget, independent of concurrent threads and bot messages. */
export function TaskHopLimitRow({ value, onChange }: { value: number | null; onChange: (value: number | null) => void }) {
  const tr = useTr()
  return <ValueRow label="Automatic task handoffs" detail="Tasks added or ended threads resumed without your message. Default: 8. Unlimited keeps stop, approvals and other limits.">
    <HStack gap={8}>
      {value !== null ? <input className="field-box task-hop-input" type="number" min={1} max={4294967295} step={1}
        aria-label={tr('Automatic task handoffs')} value={value} onChange={(event) => {
          const next = Number(event.target.value)
          if (Number.isInteger(next) && next >= 1 && next <= 4294967295) onChange(next)
        }} /> : null}
      <Text size="caption">{tr('Unlimited')}</Text>
      <Switch label="Unlimited automatic task handoffs" on={value === null} onChange={(on) => onChange(on ? null : 8)} />
    </HStack>
  </ValueRow>
}
