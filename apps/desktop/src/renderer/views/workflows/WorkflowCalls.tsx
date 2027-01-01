import { useEffect, useRef, useState } from 'react'
import { AgentIcon, agentIconURL } from '../../components/AgentIcon'
import { IconButton, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Action } from '../../components/Primitives'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { ActivityLog, StepDuration, stepDuration } from './StepActivity'
import { runStatusLabel, stepTitle, type RunSummary, type WorkflowStep } from './workflow'

const marks: Record<string, string> = {
  done: 'checkmark', failed: 'xmark.circle', approval: 'hand.raised', stopped: 'stop.circle',
  skipped: 'minus.circle', lost: 'exclamationmark.triangle',
}

function Status({ status }: { status: string }) {
  const tr = useTr()
  const label = tr(runStatusLabel(status) || status)
  return <Text role="img" aria-label={label} title={label} className="workflow-call-status">
    {status === 'running' || status === 'stopping' ? <Spinner /> : <Icon name={marks[status] ?? 'circle'} size={14} />}
  </Text>
}

function Agents({ names }: { names: string[] }) {
  const store = useStore()
  const label = names.join(' → ')
  const backend = names.length === 1 && store.hello?.backends.find(b => b.name === names[0])
  const registry = backend && store.agentRegistry(backend.id)
  return registry && agentIconURL(registry)
    ? <Text title={label} role="img" aria-label={label}><AgentIcon registry={registry} size={15} /></Text>
    : <Text size="caption" tone="secondary" title={label}>{label}</Text>
}

interface Props {
  run: RunSummary | null
  calls: WorkflowStep[]
  unfolded: Set<string>
  toggle: (id: string) => void
  retry: (id: string) => void
  decide: (id: string, approved: boolean) => void
}

export function WorkflowCalls({ run, calls, unfolded, toggle, retry, decide }: Props) {
  const tr = useTr()
  const [collapsed, setCollapsed] = useState(false)
  const [activity, setActivity] = useState<string>()
  const list = useRef<HTMLDivElement>(null)
  const attention = calls.find(s => s.status === 'approval') ?? calls.find(s => s.canRetry)
    ?? calls.find(s => s.status === 'running') ?? (run?.status === 'failed' ? calls.find(s => s.status === 'failed') : undefined)
  useEffect(() => {
    const row = list.current?.querySelector<HTMLElement>('[data-attention]')
    row?.scrollIntoView({ block: 'nearest' })
  }, [collapsed, attention?.id])
  const status = attention?.status ?? run?.status ?? calls[calls.length - 1]!.status
  const heading = run ? tr('Run {number}').replaceAll('{number}', String(run.number)) : tr('Workflow')
  return <section className="workflow-calls" aria-label={heading}>
    <Action className="workflow-call-heading" aria-expanded={!collapsed} title={tr(collapsed ? 'Show more' : 'Show less')}
      onClick={() => setCollapsed(!collapsed)}>
      <Text weight="semibold">{heading}</Text>
      <Text tone="secondary" size="caption" truncate grow>{attention && stepTitle(attention, tr)}</Text>
      <Status status={status} />
      <Icon name={collapsed ? 'chevron.down' : 'chevron.up'} size={14} />
    </Action>
    <div hidden={collapsed} className="workflow-call-list" ref={list}>
      {calls.map((step, index) => {
        const open = activity === step.id
        const title = stepTitle(step, tr)
        const label = tr(runStatusLabel(step.status) || step.status)
        const counts = Object.entries(step.moreStates ?? {})
        const expanded = unfolded.has(step.id)
        const hasActivity = step.kind === 'agent' && step.supportsActivity
        const contents = <>
          <Status status={step.status} />
          <Text weight="medium" className="workflow-call-title">{title}</Text>
          {step.agents?.length ? <Agents names={step.agents} /> : null}
          <StepDuration step={step} />
          {hasActivity ? <Icon name={open ? 'chevron.down' : 'chevron.right'} size={12} /> : null}
        </>
        const cue = tr(open ? 'Show less' : 'Activity')
        return <div key={step.id} className="workflow-call" data-state={step.status} data-attention={attention === step || undefined}>
          {/* eslint-disable-next-line interface/text -- phase titles are workflow author content */}
          {step.phase && step.phase !== calls[index - 1]?.phase && <Text className="workflow-call-phase" size="caption" tone="secondary">{step.phase}</Text>}
          {hasActivity ? <Action className="workflow-call-row" title={cue} aria-expanded={open}
            aria-label={[cue, title, label, step.agents?.join(' → '), stepDuration(step)].filter(Boolean).join(' · ')}
            onClick={() => setActivity(open ? undefined : step.id)}>{contents}</Action>
            : <div className="workflow-call-row">{contents}</div>}
          {step.error && <Text className="workflow-call-note" tone="danger" size="caption">{tr(step.error)}</Text>}
          {step.status === 'approval' && step.input && step.input !== title && <Text className="workflow-call-note">{step.input}</Text>}
          {!!counts.length && <HStack gap={4}>
            <IconButton title={expanded ? 'Show less' : 'Show more'} icon={expanded ? 'chevron.down' : 'chevron.right'} onClick={() => toggle(step.id)} />
            {counts.map(([state, n]) => <HStack key={state} gap={4}><Text size="caption">{n}</Text><Status status={state} /></HStack>)}
          </HStack>}
          {step.canRetry && <IconButton title="Retry" icon="arrow.clockwise" onClick={() => retry(step.id)} />}
          {step.status === 'approval' && <HStack gap={8}>
            <IconButton title="Reject" icon="xmark" onClick={() => decide(step.id, false)} />
            <IconButton title="Approve" icon="checkmark" onClick={() => decide(step.id, true)} />
          </HStack>}
          {hasActivity && open && <ActivityLog step={step} paused={collapsed} />}
        </div>
      })}
    </div>
  </section>
}
