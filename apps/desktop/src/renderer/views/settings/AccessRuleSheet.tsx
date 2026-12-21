import { useState } from 'react'
import type { AccessLevel } from '@shared/network'
import { CardSection, ChoiceList, ChoicePicker, IconButton, Reveal, Spinner, ValueRow } from '../../components/Controls'
import { ModalHeader, useDismiss } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ANY, defaultFor, levelChoices, levelLabel, ruleApps } from '../../lib/access-rules'
import { fill } from '@shared/fill'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'
import { network } from '../../store/network'
import { errorText } from './parts'

/** A new rule: how far, who, and which bot; from an outside app, which other app's threads. An app's level with a bot is
 * set with the app (MCP access). */
export function AccessRuleSheet({ store }: { store: BotStore }) {
  const dismiss = useDismiss()
  const tr = useTr()
  const groups = store.network?.accessRules ?? []
  // Cloud assistants first while they can reach this computer, else this computer's sessions.
  const [from, setFrom] = useState(store.network?.assistantsAvailable ? 'cloud:*' : 'session:*')
  const kind = from.slice(0, from.indexOf(':'))
  const apps = ruleApps(groups)
  const levels = groups.find((g) => g.kind === kind)?.levels ?? []
  const [access, setAccess] = useState<AccessLevel>('deny')
  const [to, setTo] = useState(ANY)
  const [busy, setBusy] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const otherApps = apps.filter((a) => a.id !== from)
  const senders = [
    { id: 'cloud:*', label: 'Any assistant' },
    ...(store.network?.cloudAssistants ?? []).map((a) => ({ id: `cloud:${a.clientId}`, label: `${a.address}@cloud` })),
    { id: 'session:*', label: 'Any session' },
    ...(store.network?.sessions ?? []).map((s) => ({ id: `session:${s.address}`, label: s.address })),
    ...apps,
  ]
  const bots = [...store.bots.values()].filter((b) => !b.hidden && !b.plain && !b.conversation).map((b) => ({ id: b.id, label: b.name }))

  const pickSender = (id: string) => {
    setFrom(id)
    const app = id.startsWith('app:')
    // A bot and an app never stand in the same place: each side keeps its own choices.
    if (app && (!to.startsWith('app:') || to === id)) setTo(apps.find((a) => a.id !== id)!.id)
    if (!app && to.startsWith('app:')) setTo(ANY)
  }

  const fallback = defaultFor(groups, kind)
  // A rule for any sender and any bot is the default itself.
  const without = fallback && !(from.endsWith(':*') && to === ANY)
    ? [' ', fill(tr('Without this rule, the default: {level}.'), { level: tr(levelLabel(fallback.access, fallback)) })]
    : []

  const save = async () => {
    if (busy) return
    setBusy(true)
    setProblem(null)
    try {
      await network.addAccessRow(store, kind, { from, to, access })
      dismiss()
    } catch (e) {
      setProblem(errorText(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <VStack className="network-sheet tw:w-110">
      <ModalHeader
        icon="list.bullet"
        title="Add rule"
        subtitle="Who may do what here"
        trailing={busy ? <Spinner /> : <IconButton title="Add rule" icon="checkmark" onClick={() => void save()} />}
      />
      <VStack gap={16} className="network-sheet-body tw:[padding:4px_20px_20px]">
        <CardSection>
          <ChoiceList selection={access} options={levelChoices(kind, levels)} onChange={setAccess} />
        </CardSection>
        <CardSection footer={[tr('The first rule that matches decides: a rule naming one sender or bot comes before the others.'), ...without].join('')}>
          <ValueRow label="From">
            <ChoicePicker selection={from} options={senders} onChange={pickSender} />
          </ValueRow>
          <ValueRow label={kind === 'app' ? 'To app' : 'To bot'}>
            <ChoicePicker selection={to} options={kind === 'app' ? otherApps : [{ id: ANY, label: 'Any bot here' }, ...bots]} onChange={setTo} />
          </ValueRow>
        </CardSection>
        <Reveal show={problem !== null}>
          <Text size="caption" tone="danger">{problem}</Text>
        </Reveal>
      </VStack>
    </VStack>
  )
}
