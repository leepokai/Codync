import { useState } from 'react'
import type { AccessLevel } from '@shared/network'
import { CardSection, ChoiceList, ChoicePicker, IconButton, Reveal, Spinner, ValueRow } from '../../components/Controls'
import { ModalHeader, useDismiss } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ANY, accessGroupTitles, accessLevels, accessTable, readAccessGroups, withRow } from '../../lib/access-rules'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'
import { network } from '../../store/network'
import { errorText } from './parts'

/** The groups a rule can be added to here. */
export type NewRuleFor = 'cloud' | 'session'

/** A new rule for cloud assistants or this computer's sessions: who, which bot, how far. Saves the whole table. */
export function AccessRuleSheet({ store, kind }: { store: BotStore; kind: NewRuleFor }) {
  const dismiss = useDismiss()
  const tr = useTr()
  const groups = readAccessGroups(store.network?.accessRules)
  const levels = groups.find((g) => g.kind === kind)?.levels ?? []
  const [access, setAccess] = useState<AccessLevel>('deny')
  const [from, setFrom] = useState(ANY)
  const [to, setTo] = useState(ANY)
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const senders =
    kind === 'cloud'
      ? (store.network?.cloudAssistants ?? []).map((a) => ({ id: a.clientId, label: `${a.address}@cloud` }))
      : (store.network?.sessions ?? []).map((s) => ({ id: s.address, label: s.address }))
  const bots = [...store.bots.values()].filter((b) => !b.hidden && !b.plain).map((b) => ({ id: b.id, label: b.name }))

  const save = async () => {
    if (busy) return
    setBusy(true)
    setProblem(null)
    try {
      await network.setAccess(store, accessTable(withRow(groups, kind, { from: `${kind}:${from}`, to, access })))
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
        subtitle={tr(accessGroupTitles[kind] ?? '')}
        trailing={busy ? <Spinner /> : <IconButton title="Add rule" icon="checkmark" onClick={() => void save()} />}
      />
      <VStack gap={16} className="network-sheet-body">
        <CardSection>
          <ChoiceList selection={access} options={accessLevels.filter((l) => levels.includes(l.id))} onChange={setAccess} />
        </CardSection>
        <CardSection footer="The first rule that matches decides: a rule naming one sender or bot comes before the others.">
          <ValueRow label={kind === 'cloud' ? 'Assistant' : 'Session'}>
            <ChoicePicker selection={from} options={[{ id: ANY, label: kind === 'cloud' ? 'Any assistant' : 'Any session' }, ...senders]} onChange={setFrom} />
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
