import { useState } from 'react'
import type { AccessLevel } from '@shared/network'
import { CardSection, ChoiceList, ChoicePicker, IconButton, Reveal, Spinner, ValueRow } from '../../components/Controls'
import { ModalHeader, useDismiss } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ANY, accessLevels, accessTable, readAccessGroups, withRow } from '../../lib/access-rules'
import type { BotStore } from '../../store/bot-store'
import { network } from '../../store/network'
import { errorText } from './parts'

/** A new rule for a cloud assistant or one of this computer's sessions: how far, who, which bot. Saves the whole table. */
export function AccessRuleSheet({ store }: { store: BotStore }) {
  const dismiss = useDismiss()
  const groups = readAccessGroups(store.network?.accessRules)
  // Cloud assistants first while they can reach this computer, else this computer's sessions.
  const [from, setFrom] = useState(store.network?.assistantsAvailable ? 'cloud:*' : 'session:*')
  const kind = from.startsWith('cloud:') ? 'cloud' : 'session'
  const levels = groups.find((g) => g.kind === kind)?.levels ?? []
  const [access, setAccess] = useState<AccessLevel>('deny')
  const [to, setTo] = useState(ANY)
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const senders = [
    { id: 'cloud:*', label: 'Any assistant' },
    ...(store.network?.cloudAssistants ?? []).map((a) => ({ id: `cloud:${a.clientId}`, label: `${a.address}@cloud` })),
    { id: 'session:*', label: 'Any session' },
    ...(store.network?.sessions ?? []).map((s) => ({ id: `session:${s.address}`, label: s.address })),
  ]
  const bots = [...store.bots.values()].filter((b) => !b.hidden && !b.plain).map((b) => ({ id: b.id, label: b.name }))

  const save = async () => {
    if (busy) return
    setBusy(true)
    setProblem(null)
    try {
      await network.setAccess(store, accessTable(withRow(groups, kind, { from, to, access })))
      dismiss()
    } catch (e) {
      setProblem(errorText(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <VStack className="network-sheet">
      <ModalHeader
        icon="list.bullet"
        title="Add rule"
        subtitle="Who may do what here"
        trailing={busy ? <Spinner /> : <IconButton title="Add rule" icon="checkmark" onClick={() => void save()} />}
      />
      <VStack gap={16} className="network-sheet-body">
        <CardSection>
          <ChoiceList selection={access} options={accessLevels.filter((l) => levels.includes(l.id))} onChange={setAccess} />
        </CardSection>
        <CardSection footer="The first rule that matches decides: a rule naming one sender or bot comes before the others.">
          <ValueRow label="From">
            <ChoicePicker selection={from} options={senders} onChange={setFrom} />
          </ValueRow>
          <ValueRow label="To bot">
            <ChoicePicker selection={to} options={[{ id: ANY, label: 'Any bot here' }, ...bots]} onChange={setTo} />
          </ValueRow>
        </CardSection>
        <Reveal show={problem !== null}>
          <Text size="caption" tone="danger">{problem}</Text>
        </Reveal>
      </VStack>
    </VStack>
  )
}
