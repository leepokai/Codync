import { useState } from 'react'
import type { Entry, EntryData } from '@shared/models'
import { Disclosure } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack, IconSlot, VStack } from '../../components/Stack'
import { Text, type Tone } from '../../components/Text'
import { ThinkingOrb, type OrbState } from '../../components/ThinkingOrb'
import type { Weight } from '../../lib/fonts'
import { MarkdownText } from './Markdown'
import { CodeBox, DiffView, ParamRows } from './PermissionCard'
import { ToolMark } from './ToolMark'
import { ComputerTag } from './ComputerTag'
import { toolComputer, toolParams, toolTitle } from './tool-labels'
import { subagentLine } from './steps'
import './step-row.css'
import { useTr } from '../../lib/use-language'

/** A step a subagent took, indented under the call that launched it. ponytail: one indent for any depth; Claude's
 * subagents launch none of their own. */
export function Nested({ depth, children }: { depth: number; children: React.ReactNode }) {
  return depth > 0 ? <div className="step-nested">{children}</div> : children
}

/** An icon centered on the first line of caption text beside it. */
function Label({ icon, weight, tone, children }: { icon: React.ReactNode; weight?: Weight; tone?: Tone; children: React.ReactNode }) {
  return (
    <HStack as="span" align="flex-start" gap={6}>
      <HStack as="span" className="step-label-icon">{icon}</HStack>
      <Text size="caption" weight={weight} tone={tone} className="step-label-text">{children}</Text>
    </HStack>
  )
}

/** One of the running turn's steps: narration, a thought (unfolded, so its reasoning reads as it comes in), a tool call
 * that opens to its arguments, diffs and output, or the plan. */
export function StepRow({ entry }: { entry: Entry }) {
  const tr = useTr()
  const [expanded, setExpanded] = useState(true)
  const d = entry.data
  switch (entry.kind) {
    case 'agent':
      return (
        <VStack gap={4}>
          <Text size="caption2" weight="semibold" tone="tertiary">{tr(`Said`)}</Text>
          <MarkdownText text={d.text ?? ''} />
        </VStack>
      )
    case 'thought':
      return (
        <Disclosure
          expanded={expanded}
          onToggle={() => setExpanded((x) => !x)}
          label={
            <HStack as="span" gap={6}>
              <ThinkingOrb size={16} color="var(--secondary)" animated={false} />
              <Text size="subheadline" tone="secondary">{tr(`Thinking`)}</Text>
            </HStack>
          }
        >
          <Text as="div" size="footnote" tone="secondary" className="selectable step-thought">{d.text ?? ''}</Text>
        </Disclosure>
      )
    case 'tool':
      return <ToolRow data={d} />
    case 'plan':
      return (
        <VStack gap={6}>
          <Label icon={<Icon name="checklist" size={11} weight="bold" />} weight="bold">
            {tr('Plan')}
          </Label>
          {(d.entries ?? []).map((item, i) => (
            <Label
              key={i}
              tone="text"
              icon={
                <Icon
                  name={item.status === 'completed' ? 'checkmark.circle.fill' : item.status === 'in_progress' ? 'circle.dotted' : 'circle'}
                  size={10}
                  color={item.status === 'completed' ? 'var(--accent)' : 'var(--tertiary)'}
                />
              }
            >
              <span className={item.status === 'completed' ? 'step-plan-done' : undefined}>{item.content}</span>
            </Label>
          ))}
        </VStack>
      )
    default:
      return null
  }
}

const toolIcon = (kind?: string) =>
  ({ read: 'doc.text', edit: 'pencil', delete: 'trash', move: 'arrow.right.doc.on.clipboard', search: 'magnifyingglass', execute: 'terminal', think: 'brain', fetch: 'globe' })[kind ?? ''] ?? 'wrench.and.screwdriver'

const toolOrb = (kind?: string): OrbState => ({ search: 'searching', fetch: 'connecting', edit: 'shaping' } as const)[kind ?? ''] ?? 'working'

function ToolRow({ data }: { data: EntryData }) {
  const tr = useTr()
  const [expanded, setExpanded] = useState(false)
  const params = toolParams(data)
  const hasBody = !!data.output || !!data.diffs?.length || !!params
  const title = toolTitle(data, tr) ?? data.title ?? 'Tool'
  const subagent = subagentLine(data.subagent, tr)
  const computer = toolComputer(data)
  const label = (
    <HStack as="span" gap={8} grow>
      <IconSlot width={18} tone="secondary">
        <ToolMark data={data} size={10} fallback={toolIcon(data.toolKind)} />
      </IconSlot>
      <VStack gap={2} grow>
        <HStack gap={6}>
          <Text size="subheadline" tone="text" lines={2}>{title === 'Tool' ? tr('Tool') : title}</Text>
          {/* A remote tool's computer, beside its name. */}
          {computer ? <ComputerTag name={computer} /> : null}
        </HStack>
        {subagent ? <Text size="footnote" tone="tertiary" truncate>{subagent}</Text> : null}
      </VStack>
      {data.status === 'completed' ? (
        <Icon name="checkmark" size={10} color="var(--accent)" />
      ) : data.status === 'failed' ? (
        <Icon name="xmark" size={10} color="var(--danger)" />
      ) : (
        <ThinkingOrb state={toolOrb(data.toolKind)} size={16} color="var(--secondary)" />
      )}
    </HStack>
  )
  if (!hasBody) return label
  return (
    <Disclosure expanded={expanded} onToggle={() => setExpanded((x) => !x)} label={label}>
      <VStack gap={8}>
        {params ? <ParamRows params={params} clamp={false} /> : null}
        {(data.diffs ?? []).map((diff, i) => <DiffView key={i} diff={diff} />)}
        {data.output ? <CodeBox text={data.output} /> : null}
      </VStack>
    </Disclosure>
  )
}
