import { Action } from '../../components/Primitives'
import { useRef } from 'react'
import { Button, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { WorkflowFields } from './WorkflowFields'
import { readingOrder } from './outline'
import { fieldString, fixedHeight, isAnnotation, ports, splitJoinedInputs, type Branch, type Graph, type Node, type WorkflowStep } from './workflow'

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

export function WorkflowNodes({ graph, selected, steps, readOnly, now, onEdit, onRunFrom, onRunStep, onRetry, onDecide, onStopStep, onCopy, onLock, onDelete, onHeight }: {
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
        const step = steps.get(node.id)
        const alone = selected.size === 1 && selected.has(node.id)
        const kind = KIND[node.kind]
        const fed = graph.edges.some((edge) => edge.to === node.id)
        const mine = numbers.get(node.id)
        const parents = parentNumbers(graph, node.id, numbers)
        return (
          <article
            key={node.id}
            className={`workflow-node tw:absolute tw:top-0 tw:left-0 tw:flex tw:flex-col tw:gap-2.5 tw:p-3.5 tw:bg-sheet tw:[border-radius:var(--radius-l)] tw:[box-shadow:0_1px_2px_rgba(var(--text-rgb),_0.06),_0_10px_24px_-14px_rgba(var(--text-rgb),_0.22)] tw:text-text tw:[&.selected]:[box-shadow:0_0_0_1.5px_var(--text)] tw:[&_.workflow-run]:self-end tw:[&_.workflow-run]:[min-height:calc(28px_*_var(--scale))] tw:[&_.workflow-run]:bg-field tw:[&_.workflow-run]:text-text tw:[&_.workflow-run]:font-medium tw:[&.kind-prompt]:w-74 tw:[&.kind-agent]:w-87.5 tw:[&.kind-condition]:w-80 tw:[&.kind-trigger]:w-70 tw:[&.kind-approval]:w-70 tw:[&.kind-output]:w-70 tw:[&.kind-text]:w-70 tw:[&.kind-shape]:w-70 tw:[&_.card-row]:items-stretch tw:[&_.card-row]:min-h-0 tw:[&_>_.vstack]:min-w-0 tw:[&_.card-section]:min-w-0 tw:[&_.card-section-rows]:min-w-0 tw:[&_.card-row]:min-w-0 tw:[&_.labeled-row]:min-w-0 tw:[&_.labeled-row_>_.hstack]:min-w-0 tw:[&_.segmented]:min-w-0 tw:[&_.schedule-preview]:min-w-0 tw:[&_.schedule-preview_.hstack]:min-w-0 tw:[&_>_.vstack]:max-w-full tw:[&_.card-section]:max-w-full tw:[&_.card-section-rows]:max-w-full tw:[&_.card-row]:max-w-full tw:[&_.labeled-row]:max-w-full tw:[&_.labeled-row_>_.hstack]:max-w-full tw:[&_.segmented]:max-w-full tw:[&_.schedule-preview]:max-w-full tw:[&_.schedule-preview_.hstack]:max-w-full tw:[&_.card-section-rows]:overflow-hidden tw:[&_.card-section-rows]:[background:none] tw:[&_.card-section-rows]:[border-radius:0] tw:[&_.card-row]:py-2.5 tw:[&_.card-row]:px-0 tw:[&_.hairline.inset]:mx-0 tw:[&_.labeled-row]:flex-col tw:[&_.labeled-row]:gap-1.5 tw:[&_.labeled-row]:w-full tw:[&_.labeled-row-label]:w-auto tw:[&_.labeled-row_>_.hstack]:w-full tw:[&_.schedule-input]:w-full tw:[&_.schedule-input]:min-w-0 tw:[&_.schedule-input]:max-w-full tw:[&.kind-note]:w-55 tw:[&.kind-note]:min-h-35 tw:[&.tone-yellow]:[background:#ff9800] tw:[&.tone-green]:[background:#00c972] tw:[&.tone-blue]:[background:#1084fe] tw:[&.tone-blue]:[color:#fff] tw:[&.tone-violet]:[background:#9159fe] tw:[&.tone-violet]:[color:#fff] tw:[&.tone-orange]:[background:#ff6700] tw:[&.tone-orange]:[color:#fff] tw:[&.tone-gray]:[background:#777] tw:[&.tone-gray]:[color:#fff] tw:[&.tone-yellow_.workflow-input]:[background:rgba(255,_255,_255,_0.72)] tw:[&.tone-green_.workflow-input]:[background:rgba(255,_255,_255,_0.72)] tw:[&.tone-orange_.workflow-input]:[background:rgba(255,_255,_255,_0.72)] tw:[&.tone-gray_.workflow-input]:[background:rgba(255,_255,_255,_0.72)] tw:[&.tone-blue_.workflow-input]:[background:rgba(255,_255,_255,_0.72)] tw:[&.tone-violet_.workflow-input]:[background:rgba(255,_255,_255,_0.72)] tw:[&.tone-yellow_.workflow-input]:[color:#141414] tw:[&.tone-green_.workflow-input]:[color:#141414] tw:[&.tone-orange_.workflow-input]:[color:#141414] tw:[&.tone-gray_.workflow-input]:[color:#141414] tw:[&.tone-blue_.workflow-input]:[color:#141414] tw:[&.tone-violet_.workflow-input]:[color:#141414] kind-${node.kind} ${selected.has(node.id) ? 'selected' : ''} ${tone ? `tone-${tone}` : ''}`}
            data-node={node.id}
            style={{ transform: `translate(${node.at.x}px, ${node.at.y}px)`, width: node.size?.width, height: fixedHeight(node) }}
            ref={(el) => { if (el && el.offsetHeight) onHeight(node.id, el.offsetHeight) }}
          >
            {alone && !readOnly ? (
              <div className="workflow-toolbar tw:absolute tw:[left:50%] tw:[bottom:calc(100%_+_28px)] tw:[transform:translateX(-50%)] tw:flex tw:gap-0.5 tw:p-1 tw:bg-panel tw:rounded-full tw:[box-shadow:var(--shadow-m)]">
                <IconButton title="Copy" icon="doc.on.doc" onClick={() => onCopy(node.id)} />
                <IconButton title={node.locked ? 'Unlock' : 'Lock'} icon="lock.shield" selected={node.locked} onClick={() => onLock(node.id)} />
                <IconButton title="Delete" icon="trash" disabled={node.locked} onClick={() => onDelete(node.id)} />
              </div>
            ) : null}
            <div className="workflow-label tw:absolute tw:left-0.5 tw:right-0.5 tw:[bottom:calc(100%_+_6px)] tw:flex tw:items-center tw:gap-1 tw:text-secondary">
              {mine != null ? <Text size="caption" weight="semibold" mono>{mine}</Text> : null}
              <Icon name={kind?.icon ?? 'circle'} size={12} />
              <Text size="caption" weight="semibold">{tr(kind?.title ?? node.kind)}</Text>
              {parents ? <Text className="workflow-parent tw:ml-auto" size="caption" mono tone="tertiary">{parents}</Text> : null}
            </div>
            <WorkflowFields node={node} readOnly={readOnly || node.locked} onChange={onEdit} />
            <StepResult kind={node.kind} step={step} now={now} onRetry={onRetry} onDecide={onDecide} onStop={onStopStep} />
            {node.kind === 'trigger' && !readOnly ? (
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
            {!readOnly && !node.locked && (node.kind === 'trigger' || node.kind === 'condition' || node.kind === 'note') ? <div className="workflow-resize tw:absolute tw:top-0 tw:right-0 tw:w-2 tw:h-full tw:cursor-ew-resize" data-resize={node.id} /> : null}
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
        <Action key={`in-${type}`} type="button" className="workflow-port tw:absolute tw:w-5.5 tw:h-5.5 tw:[margin:-11px] tw:p-0 tw:grid tw:[place-items:center] tw:rounded-full tw:bg-sheet tw:text-secondary tw:[&.in]:[left:-14px] tw:[&.in]:[top:50%] tw:[&.out]:[right:-14px] tw:[&.out]:[top:50%] tw:[&.yes]:[right:-14px] tw:[&.yes]:[top:32%] tw:[&.no]:[right:-14px] tw:[&.no]:[top:72%] tw:[&.bad]:bg-danger tw:[&.bad]:[box-shadow:none] in" data-port="in" data-node={node.id} aria-label={tr('Input')}>
          <Icon name="arrow.right" size={12} weight="semibold" />
        </Action>
      ))}
      {outs.map((type) => node.kind === 'condition'
        ? (['yes', 'no'] as Branch[]).map((branch) => (
          <Action key={branch} type="button" className={`workflow-port tw:absolute tw:w-5.5 tw:h-5.5 tw:[margin:-11px] tw:p-0 tw:grid tw:[place-items:center] tw:rounded-full tw:bg-sheet tw:text-secondary tw:[&.in]:[left:-14px] tw:[&.in]:[top:50%] tw:[&.out]:[right:-14px] tw:[&.out]:[top:50%] tw:[&.yes]:[right:-14px] tw:[&.yes]:[top:32%] tw:[&.no]:[right:-14px] tw:[&.no]:[top:72%] tw:[&.bad]:bg-danger tw:[&.bad]:[box-shadow:none] out ${branch}`} data-port="out" data-node={node.id} data-branch={branch} aria-label={branch === 'yes' ? 'Yes' : 'No'}>
            <Text size="caption">{branch === 'yes' ? 'Y' : 'N'}</Text>
          </Action>
        ))
        : (
          <Action key={`out-${type}`} type="button" className="workflow-port tw:absolute tw:w-5.5 tw:h-5.5 tw:[margin:-11px] tw:p-0 tw:grid tw:[place-items:center] tw:rounded-full tw:bg-sheet tw:text-secondary tw:[&.in]:[left:-14px] tw:[&.in]:[top:50%] tw:[&.out]:[right:-14px] tw:[&.out]:[top:50%] tw:[&.yes]:[right:-14px] tw:[&.yes]:[top:32%] tw:[&.no]:[right:-14px] tw:[&.no]:[top:72%] tw:[&.bad]:bg-danger tw:[&.bad]:[box-shadow:none] out" data-port="out" data-node={node.id} aria-label={tr('Output')}>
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
      <HStack gap={8} className="workflow-result tw:pt-1">
        <Text size="caption" tone="secondary" grow>{tr('Waiting {seconds}s').replaceAll('{seconds}', String(seconds))}</Text>
        <Button kind="secondary" onClick={() => onStop(step.id)}>Stop</Button>
      </HStack>
    )
  }
  if (step.status === 'failed') {
    return (
      <VStack gap={4} className="workflow-result tw:pt-1">
        <Text size="caption" tone="danger">{step.error || 'Failed'}</Text>
        <Button kind="secondary" onClick={() => onRetry(step.id)}>Retry</Button>
      </VStack>
    )
  }
  if (step.status === 'approval') {
    return (
      <HStack gap={8} className="workflow-result tw:pt-1">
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
      <div className="workflow-done tw:flex tw:gap-2 tw:items-start tw:mt-2 tw:py-2 tw:px-2.5 tw:[border-radius:var(--radius-s)] tw:[background:color-mix(in_srgb,_var(--added)_14%,_var(--sheet))] tw:[color:var(--added)] tw:[&_.line-clamp]:flex-1 tw:[&_.line-clamp]:min-w-0 tw:[&_.line-clamp]:whitespace-pre-wrap">
        <Icon name="checkmark.circle.fill" size={14} />
        <Text size="caption" tone="added" lines={4}>{text}</Text>
      </div>
    )
  }
  return (
    <div className="workflow-outputs tw:flex tw:flex-col tw:gap-1.5 tw:mt-2 tw:[&_.workflow-done]:mt-0">
      {parts.map((part) => (
        <div key={part.label} className="workflow-done tw:flex tw:gap-2 tw:items-start tw:mt-2 tw:py-2 tw:px-2.5 tw:[border-radius:var(--radius-s)] tw:[background:color-mix(in_srgb,_var(--added)_14%,_var(--sheet))] tw:[color:var(--added)] tw:[&_.line-clamp]:flex-1 tw:[&_.line-clamp]:min-w-0 tw:[&_.line-clamp]:whitespace-pre-wrap">
          <Icon name="checkmark.circle.fill" size={14} />
          <VStack gap={2} className="workflow-output-copy tw:flex-1 tw:min-w-0">
            <Text size="caption" weight="semibold" tone="added">{part.label}</Text>
            <Text size="caption" tone="added" lines={3}>{part.body}</Text>
          </VStack>
        </div>
      ))}
    </div>
  )
}
