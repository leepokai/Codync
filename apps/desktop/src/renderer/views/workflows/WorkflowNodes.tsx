import { StepActivity, StepDuration } from './StepActivity'
import { Action } from '../../components/Primitives'
import { useRef } from 'react'
import { Button, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { WorkflowFields } from './WorkflowFields'
import { readingOrder } from './outline'
import { canRetryNode, fieldString, fixedHeight, isAnnotation, ports, splitJoinedInputs, type Branch, type Graph, type Node, type WorkflowStep } from './workflow'

const PREVIEW: Record<string, string> = {
  runtime: 'Determined at runtime', return: 'Return', stop: 'Stop', phase: 'Phase', catch: 'On error', workflow: 'Workflow',
}

const KIND: Record<string, { title: string; icon: string }> = {
  trigger: { title: 'Trigger', icon: 'bolt' },
  prompt: { title: 'Prompt', icon: 'text.bubble' },
  agent: { title: 'Agent', icon: 'person.fill' },
  condition: { title: 'Condition', icon: 'arrow.triangle.branch' },
  approval: { title: 'Approval', icon: 'person.crop.circle.badge.checkmark' },
  output: { title: 'Output', icon: 'paperplane' },
  text: { title: 'Text', icon: 'doc.plaintext' },
  note: { title: 'Note', icon: 'doc.text' },
  shape: { title: 'Shape', icon: 'circle' },
}

export function WorkflowNodes({ onTrigger, onSource, graph, selected, steps, readOnly, now, onEdit, onRunFrom, onRunStep, onRetry, onDecide, onStopStep, onCopy, onLock, onDelete, onHeight }: {
  onTrigger?: (node: Node) => void
  onSource?: (line: number) => void
  graph: Graph
  selected: Set<string>
  steps: Map<string, WorkflowStep>
  readOnly: boolean
  now: number
  onEdit: (node: Node) => void
  onRunFrom: (nodeId: string) => void
  onRunStep: (nodeId: string) => void
  onRetry: (stepId: string) => void
  onDecide: (stepId: string, approved: boolean) => void
  onStopStep: (stepId: string) => void
  onCopy: (id: string) => void
  onLock: (id: string) => void
  onDelete: (id: string) => void
  onHeight: (id: string, height: number) => void
}) {
  const tr = useTr()
  const numbers = stepNumberMap(graph)
  return (
    <>
      {graph.nodes.map((node) => {
        const tone = node.kind === 'note' ? fieldString(node.fields, 'tone') : node.kind === 'shape' ? fieldString(node.fields, 'fill') : ''
        const tag = onSource && fieldString(node.fields, 'previewKind')
        const step = tag ? undefined : steps.get(node.id)
        const line = node.fields.sourceLine
        const title = tag && PREVIEW[tag]
        const alone = selected.size === 1 && selected.has(node.id)
        const kind = KIND[node.kind]
        const fed = graph.edges.some((edge) => edge.to === node.id)
        const mine = numbers.get(node.id)
        const parents = parentNumbers(graph, node.id, numbers)
        return (
          <article
            key={node.id}
            className={`workflow-node kind-${node.kind} ${selected.has(node.id) ? 'selected' : ''} ${tone ? `tone-${tone}` : ''}`}
            data-node={node.id}
            style={{ transform: `translate(${node.at.x}px, ${node.at.y}px)`, width: node.size?.width, height: fixedHeight(node) }}
            ref={(el) => { if (el && el.offsetHeight) onHeight(node.id, el.offsetHeight) }}
          >
            {alone && !readOnly ? (
              <div className="workflow-toolbar">
                <IconButton title="Copy" icon="doc.on.doc" onClick={() => onCopy(node.id)} />
                <IconButton title={node.locked ? 'Unlock' : 'Lock'} icon="lock.shield" selected={node.locked} onClick={() => onLock(node.id)} />
                <IconButton title="Delete" icon="trash" disabled={node.locked} onClick={() => onDelete(node.id)} />
              </div>
            ) : null}
            <div className="workflow-label">
              {mine != null ? <Text size="caption" weight="semibold" mono>{mine}</Text> : null}
              <Icon name={kind?.icon ?? 'circle'} size={12} />
              <Text size="caption" weight="semibold">{tr(title || kind?.title || node.kind)}</Text>
              {parents ? <Text className="workflow-parent" size="caption" mono tone="tertiary">{parents}</Text> : null}
            </div>
            {tag && onSource ? (
              <Button kind="secondary" className="workflow-source" disabled={typeof line !== 'number'} onClick={() => { if (typeof line === 'number') onSource(line) }}>
                <Text>{fieldString(node.fields, 'label') || tr(title || kind?.title || node.kind)}</Text>
                {typeof line === 'number' ? <Text mono tone="secondary" size="caption">L{line}</Text> : null}
              </Button>
            ) : node.kind === 'trigger' && onTrigger ? (
              <WorkflowFields node={node} readOnly={!!node.locked} onChange={onTrigger} />
            ) : <WorkflowFields node={node} readOnly={readOnly || node.locked} onChange={onEdit} />}
            {step?.agents?.length ? <Text tone="secondary" size="caption">{step.agents.join(' → ')}</Text> : null}
            {step ? <StepDuration step={step} /> : null}
            <StepResult kind={node.kind} step={step} now={now} onRetry={onRetry} onDecide={onDecide} onStop={onStopStep} />
            {step?.kind === 'agent' ? <StepActivity key={step.id} step={step} /> : null}
            {node.kind === 'trigger' && (!readOnly || onSource) ? (
              <Button className="workflow-run" onClick={() => onRunFrom(node.id)}>
                <span>{tr('Run workflow')}</span>
                <Icon name="play.fill" size={12} />
              </Button>
            ) : null}
            {node.kind === 'agent' && !readOnly ? (
              <Button className="workflow-run" disabled={!fieldString(node.fields, 'botId') || !fieldString(node.fields, 'task').trim()} onClick={() => onRunStep(node.id)}>
                <span>{tr('Run step')}</span>
                <Icon name="play.fill" size={12} />
              </Button>
            ) : null}
            {node.kind === 'output' && !readOnly ? (
              <Button className="workflow-run" disabled={!fed} onClick={() => onRunStep(node.id)}>
                <span>{tr('Run')}</span>
                <Icon name="play.fill" size={12} />
              </Button>
            ) : null}
            <Ports node={node} />
            {!readOnly && !node.locked && (node.kind === 'trigger' || node.kind === 'condition' || node.kind === 'note') ? <div className="workflow-resize" data-resize={node.id} /> : null}
          </article>
        )
      })}
    </>
  )
}

function stepNumberMap(graph: Graph) {
  const numbers = new Map<string, number>()
  for (const id of readingOrder(graph)) {
    const node = graph.nodes.find((item) => item.id === id)
    if (!node || node.kind === 'trigger' || isAnnotation(node.kind)) continue
    numbers.set(id, numbers.size + 1)
  }
  return numbers
}

function parentNumbers(graph: Graph, id: string, numbers: Map<string, number>) {
  const seen = new Set<string>()
  const marks: number[] = []
  for (const edge of graph.edges) {
    if (edge.to !== id || seen.has(edge.from)) continue
    seen.add(edge.from)
    const number = numbers.get(edge.from)
    if (number != null) marks.push(number)
  }
  return marks.join('  ')
}

function Ports({ node }: { node: Node }) {
  const tr = useTr()
  const [ins, outs] = ports(node.kind)
  return (
    <>
      {ins.map((type) => (
        <Action key={`in-${type}`} type="button" className="workflow-port in" data-port="in" data-node={node.id} aria-label={tr('Input')}>
          <Icon name="arrow.right" size={12} weight="semibold" />
        </Action>
      ))}
      {outs.map((type) => node.kind === 'condition'
        ? (['yes', 'no'] as Branch[]).map((branch) => (
          <Action key={branch} type="button" className={`workflow-port out ${branch}`} data-port="out" data-node={node.id} data-branch={branch} aria-label={tr(branch === 'yes' ? 'Yes' : 'No')}>
            <Text size="caption">{branch === 'yes' ? 'Y' : 'N'}</Text>
          </Action>
        ))
        : (
          <Action key={`out-${type}`} type="button" className="workflow-port out" data-port="out" data-node={node.id} aria-label={tr('Output')}>
            <Icon name="arrow.right" size={12} weight="semibold" />
          </Action>
        ))}
    </>
  )
}

function StepResult({ kind, step, now, onRetry, onDecide, onStop }: {
  kind: string
  step: WorkflowStep | undefined
  now: number
  onRetry: (stepId: string) => void
  onDecide: (stepId: string, approved: boolean) => void
  onStop: (stepId: string) => void
}) {
  const tr = useTr()
  const seen = useRef<number | null>(null)
  if (!step || step.status !== 'running') seen.current = null
  else if (step.startedAt) seen.current = step.startedAt
  else if (seen.current == null) seen.current = now
  if (!step) return null
  if (step.status === 'running') {
    const started = step.startedAt ?? seen.current ?? now
    const seconds = Math.max(0, Math.round((now - started) / 1000))
    return (
      <HStack gap={8} className="workflow-result">
        <Text size="caption" tone="secondary" grow>{tr('Waiting {seconds}s').replaceAll('{seconds}', String(seconds))}</Text>
        <Button kind="secondary" onClick={() => onStop(step.id)}>Stop</Button>
      </HStack>
    )
  }
  if (step.status === 'failed') {
    return (
      <VStack gap={4} className="workflow-result">
        <Text size="caption" tone="danger">{tr(step.error || 'Failed')}</Text>
        {canRetryNode(step) ? <Button kind="secondary" onClick={() => onRetry(step.id)}>Retry</Button> : null}
      </VStack>
    )
  }
  if (step.status === 'approval') {
    return (
      <HStack gap={8} className="workflow-result">
        <Button onClick={() => onDecide(step.id, true)}>Approve</Button>
        <Button kind="secondary" onClick={() => onDecide(step.id, false)}>Reject</Button>
      </HStack>
    )
  }
  if (step.status === 'skipped') return <Text size="caption" tone="secondary">{tr('Skipped')}</Text>
  if (step.status === 'stopped') return <Text size="caption" tone="secondary">{tr('Stopped')}</Text>
  if (step.output && kind === 'output') return <OutputDone text={step.output} />
  if (step.output) return <Text size="caption" lines={4}>{step.output}</Text>
  return null
}

function OutputDone({ text }: { text: string }) {
  const parts = splitJoinedInputs(text)
  if (!parts) {
    return (
      <div className="workflow-done">
        <Icon name="checkmark.circle.fill" size={14} />
        <Text size="caption" tone="added" lines={4}>{text}</Text>
      </div>
    )
  }
  return (
    <div className="workflow-outputs">
      {parts.map((part) => (
        <div key={part.label} className="workflow-done">
          <Icon name="checkmark.circle.fill" size={14} />
          <VStack gap={2} className="workflow-output-copy">
            <Text size="caption" weight="semibold" tone="added">{part.label}</Text>
            <Text size="caption" tone="added" lines={3}>{part.body}</Text>
          </VStack>
        </div>
      ))}
    </div>
  )
}
