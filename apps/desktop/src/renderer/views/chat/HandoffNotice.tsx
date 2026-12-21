import { Action } from '../../components/Primitives'
import { clockTime } from '@shared/clock-time'
import { fill } from '@shared/fill'
import { useState } from 'react'
import type { AgentSwitch, Entry, HandoffCard } from '@shared/models'
import { AgentIcon } from '../../components/AgentIcon'
import { Button, CardForm, CardSection, Disclosure, IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useStore as useLiveStore } from '../../store/context'
import { Field } from '../marketplace/pieces'
import './handoff.css'
import { useTr } from '../../lib/use-language'


function Line({ icon, text }: { icon: string; text?: string }) {
  return (
    <span className="handoff-line tw:inline-flex tw:items-center tw:gap-1.5 tw:[font-size:var(--text-callout)] tw:text-secondary tw:min-w-0 tw:[&_span]:wrap-anywhere">
      <Icon name={icon} size={11} />
      <span>{text}</span>
    </span>
  )
}

/** One side of a switch: the agent's logo and what the chat calls it. */
function SwitchSide({ backend, name }: { backend: string; name?: string }) {
  const store = useLiveStore()
  return (
    <span className="switch-side tw:min-w-0 tw:inline-flex tw:items-center tw:gap-1 tw:text-text">
      <AgentIcon registry={store.agentRegistry(backend)} size={12} />
      <span>{name}</span>
    </span>
  )
}

const SWITCH_STATE = { pending: 'Context handoff pending', handedOff: 'Context handed off', switched: 'Switched' } as const

/** Manual handoffs and automatic moves both unfold to what was carried. */
export function SwitchDivider({ change }: { change: AgentSwitch }) {
  const tr = useTr()
  const [expanded, setExpanded] = useState(false)
  const reset = !change.back && change.reason === 'usageLimit' && change.resetsAt != null
    ? fill(tr('Resets {time}'), { time: clockTime(change.resetsAt, Date.now()) }) : null
  const line = (
    <span className="switch-divider-line tw:flex-wrap tw:justify-center tw:wrap-anywhere tw:inline-flex tw:items-center tw:gap-1.5 tw:min-w-0">
      {change.manual ? <Icon name="arrow.left.arrow.right" size={11} /> : null}
      {change.state ? <span>{tr(change.resumed ? 'Same session' : SWITCH_STATE[change.state])}</span> : null}
      <SwitchSide backend={change.from} name={change.fromName} />
      <span className="switch-target tw:inline-flex tw:items-center tw:gap-1.5 tw:min-w-0">
        <Icon name="arrow.right" size={9} />
        <SwitchSide backend={change.to} name={change.toName} />
      </span>
      {change.label ? <span>({tr(change.label)}{reset ? ` · ${reset}` : ''})</span> : null}
      {change.carried ? <Icon name={expanded ? 'chevron.down' : 'chevron.right'} size={9} /> : null}
    </span>
  )
  return (
    <VStack gap={8}>
      <div className="switch-divider tw:flex tw:items-center tw:gap-3 tw:text-secondary tw:[font-size:var(--text-caption)]">
        {change.carried ? <Action className="switch-divider-toggle tw:min-w-0 tw:inline-flex tw:text-inherit tw:[font:inherit] tw:[background:none] tw:[border:0] tw:p-0 tw:cursor-pointer" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>{line}</Action> : line}
      </div>
      {expanded && change.carried ? <pre className="handoff-text tw:m-0 tw:[font-size:var(--text-callout)] tw:text-secondary tw:whitespace-pre-wrap tw:wrap-anywhere tw:select-text tw:[line-height:1.45] agent-switch-carried tw:[font-size:var(--text-caption)] tw:py-2.5 tw:px-3 tw:[border-radius:var(--radius-m)] tw:[background:var(--bubble-agent)] tw:max-h-80 tw:overflow-auto fade-in">{change.carried}</pre> : null}
    </VStack>
  )
}

/** Another agent of the bot's chain carried on, or its own is back: one line that unfolds to what the agent was told. */
export function AgentSwitchNotice({ entry, carried }: { entry: Entry; carried: string | null }) {
  const [expanded, setExpanded] = useState(false)
  const line = <Line icon="arrow.turn.down.right" text={entry.data.text} />
  return (
    <div className="handoff-folded tw:max-w-155">
      {carried ? (
        <Disclosure expanded={expanded} onToggle={() => setExpanded(!expanded)} label={line}>
          <pre className="handoff-text tw:m-0 tw:[font-size:var(--text-callout)] tw:text-secondary tw:whitespace-pre-wrap tw:wrap-anywhere tw:select-text tw:[line-height:1.45] agent-switch-carried tw:[font-size:var(--text-caption)] tw:py-2.5 tw:px-3 tw:[border-radius:var(--radius-m)] tw:[background:var(--bubble-agent)] tw:max-h-80 tw:overflow-auto fade-in">{carried}</pre>
        </Disclosure>
      ) : line}
    </div>
  )
}

/** The bot's chat starts over: what the new conversation carries, which the user can edit, or turn down to carry on. */
export function HandoffNotice({ entry, card }: { entry: Entry; card: HandoffCard }) {
  const tr = useTr()
  const store = useLiveStore()
  const [expanded, setExpanded] = useState(false)
  const [draft, setDraft] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)
  const carried = <pre className="handoff-text tw:m-0 tw:[font-size:var(--text-callout)] tw:text-secondary tw:whitespace-pre-wrap tw:wrap-anywhere tw:select-text tw:[line-height:1.45] handoff-carried tw:[font-family:var(--mono,_ui-monospace,_monospace)] tw:max-h-80 tw:overflow-auto">{card.text}</pre>
  if (card.status !== 'draft') {
    return (
      <div className="handoff-folded tw:max-w-155">
        <Disclosure expanded={expanded} onToggle={() => setExpanded(!expanded)} label={<Line icon="arrow.triangle.branch" text={entry.data.text} />}>
          {carried}
        </Disclosure>
      </div>
    )
  }
  const save = async () => {
    if (draft === null || !draft.trim()) return
    setSaving(true)
    if (await store.editHandoff(entry, draft.trim())) setDraft(null)
    setSaving(false)
  }
  return (
    <div className="handoff-card tw:flex tw:flex-col tw:gap-2.5 tw:p-3 tw:[border-radius:var(--radius-l)] tw:[background:var(--bubble-agent)] tw:max-w-140">
      <Line icon="arrow.triangle.branch" text={entry.data.text} />
      <Disclosure expanded={expanded} onToggle={() => setExpanded(!expanded)} label={<Text size="footnote" weight="medium">{tr(`What it carries`)}</Text>}>
        {carried}
      </Disclosure>
      <div className="handoff-actions tw:flex tw:items-center tw:gap-2">
        {store.answering.has(entry.id) ? <Spinner /> : <>
          <Button kind="secondary" onClick={() => store.keepConversation(entry)}>Keep this conversation</Button>
          <IconButton title="Edit what it carries" icon="pencil" onClick={() => setDraft(card.text ?? '')} />
        </>}
      </div>
      <Sheet open={draft !== null} onClose={() => setDraft(null)} width={620}>
        {draft !== null && <SheetPage>
          <ModalHeader
            title={tr(`Edit the handoff`)}
            trailing={saving ? <Spinner /> : <IconButton title="Save" icon="checkmark" disabled={!draft.trim()} onClick={() => { void save() }} />}
          />
          <CardForm>
            <CardSection footer="Your next message starts a fresh conversation that begins with this.">
              <Field value={draft} onChange={setDraft} label={tr('Handoff')} lines={[10, 24]} mono />
            </CardSection>
          </CardForm>
        </SheetPage>}
      </Sheet>
    </div>
  )
}
