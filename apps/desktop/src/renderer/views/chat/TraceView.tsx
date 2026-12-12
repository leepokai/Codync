import { useState } from 'react'
import { isWorkingIn, type Entry, type EntryData, type PlanItem } from '@shared/models'
import { CardSection, Disclosure } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, SheetPage } from '../../components/Overlay'
import { HStack, IconSlot, VStack } from '../../components/Stack'
import { Text, type Tone } from '../../components/Text'
import { ThinkingOrb, type OrbState } from '../../components/ThinkingOrb'
import type { Weight } from '../../lib/fonts'
import { useStore } from '../../store/context'
import { useScreenViewed } from '../../store/analytics'
import { MarkdownText } from './Markdown'
import { CodeBox, DiffView, ParamRows } from './PermissionCard'
import { ToolMark } from './ToolMark'
import { toolParams, toolTitle } from './tool-labels'
import { useFollowEnd } from './follow-end'
import { nestedSteps, planSummary, runningTurn, subagentLine, traceTurns } from './trace-turns'
import './trace.css'
import { useTr } from '../../lib/use-language'


/**
 * "Full conversation": everything the agent did (narration, thinking, tool calls with output
 * and diffs, plans) grouped by turn.
 */
export function TraceView({ botId }: { botId: string }) {
  const store = useStore()
  const bot = store.bots.get(botId)
  return <TracePage entries={store.allEntries(botId)} working={!!bot && isWorkingIn(bot, botId)} />
}

/** The same sheet for any transcript (`entries`), a chat's or a thread's; `working`: its last turn still runs. */
export function TracePage({ entries: all, working }: { entries: Entry[]; working: boolean }) {
  const tr = useTr()
  useScreenViewed('trace')
  const sorted = traceTurns(all)
  // The running turn's thoughts start unfolded.
  const running = runningTurn(all, working)
  const follow = useFollowEnd()
  return (
    <SheetPage>
      <ModalHeader title={tr(`Full conversation`)} />
      <div ref={follow.ref} className="chat-scroll" onScroll={follow.onScroll}>
        <VStack gap={14} className="trace-content">
          {sorted.length === 0 ? <Text tone="tertiary">{tr(`Nothing yet.`)}</Text> : null}
          {sorted.map(([turn, entries]) => (
            <VStack key={turn} gap={8}>
              <Text as="div" size="compactSecondary" weight="semibold" tone="text" truncate className="trace-turn-title">
                {entries.find((e) => e.kind === 'user')?.data.text ?? tr('Turn {turn}').replaceAll('{turn}', () => String(turn))}
              </Text>
              <CardSection>
                {nestedSteps(entries).map(({ entry, depth }) => (
                  <Nested key={entry.id} depth={depth}>
                    <TraceRow entry={entry} unfolded={turn === running} />
                  </Nested>
                ))}
              </CardSection>
            </VStack>
          ))}
        </VStack>
      </div>
    </SheetPage>
  )
}

/** A step a subagent took, indented under the call that launched it. ponytail: one indent for any depth; Claude's
 * subagents launch none of their own. */
export function Nested({ depth, children }: { depth: number; children: React.ReactNode }) {
  return depth > 0 ? <div className="trace-nested">{children}</div> : children
}

/** An icon centered on the first line of caption text beside it. */
function Label({ icon, weight, tone, children }: { icon: React.ReactNode; weight?: Weight; tone?: Tone; children: React.ReactNode }) {
  return (
    <HStack as="span" align="flex-start" gap={6}>
      <HStack as="span" className="trace-label-icon">{icon}</HStack>
      <Text size="caption" weight={weight} tone={tone} className="trace-label-text">{children}</Text>
    </HStack>
  )
}

export function PlanChecklist({ items, currentIndex, progress }: { items: PlanItem[]; currentIndex: number; progress?: string }) {
  const tr = useTr()
  return (
    <VStack gap={6}>
      <HStack as="span" align="flex-start" gap={6} className="plan-checklist-head">
        <HStack as="span" className="trace-label-icon"><Icon name="checklist" size={11} weight="bold" /></HStack>
        <Text size="caption" weight="bold" grow className="trace-label-text">{tr('Plan')}</Text>
        {progress ? <Text size="caption" tone="tertiary" tabular>{progress}</Text> : null}
      </HStack>
      <VStack gap={6} className="plan-checklist-items">
        {items.map((item, i) => {
          const completed = item.status === 'completed'
          const current = item.status === 'in_progress'
          return (
            <div key={i} className="plan-checklist-item" data-plan-status={item.status}>
              <Label
                tone="text"
                weight={i === currentIndex ? 'semibold' : undefined}
                icon={
                  <Icon
                    name={completed ? 'checkmark.circle.fill' : current ? 'circle.dotted' : 'circle'}
                    size={10}
                    color={completed ? 'var(--accent)' : 'var(--tertiary)'}
                  />
                }
              >
                <span className={completed ? 'trace-plan-done' : undefined}>{item.content}</span>
              </Label>
            </div>
          )
        })}
      </VStack>
    </VStack>
  )
}

/** The running turn's thoughts start `unfolded`, so its reasoning reads as it comes in. */
export function TraceRow({ entry, unfolded }: { entry: Entry; unfolded: boolean }) {
  const tr = useTr()
  const [expanded, setExpanded] = useState(unfolded)
  const d = entry.data
  switch (entry.kind) {
    case 'user':
      return (
        <Label icon={<Icon name="person.fill" size={11} color="var(--secondary)" />} tone="text">
          {d.text ?? ''}
        </Label>
      )
    case 'agent':
      return (
        <VStack gap={4}>
          <Text size="caption2" weight="semibold" tone="tertiary">{d.final ? tr(`Reply`) : tr(`Said`)}</Text>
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
          <Text as="div" size="footnote" tone="secondary" className="selectable trace-thought">{d.text ?? ''}</Text>
        </Disclosure>
      )
    case 'tool':
      return <ToolRow data={d} />
    case 'plan':
      return <PlanChecklist items={d.entries ?? []} currentIndex={planSummary(d.entries ?? []).currentIndex} />
    case 'permission':
      return (
        <Label icon={<Icon name="hand.raised" size={11} color="var(--secondary)" />} tone="secondary">
          {toolTitle(d, tr) ?? d.title ?? tr('Approval')}
        </Label>
      )
    case 'notice':
      return <Text size="footnote" tone="tertiary">{tr(d.text ?? '')}</Text>
    default:
      return <Text size="footnote" tone="tertiary">{d.text ?? ''}</Text>
  }
}

const toolIcon = (kind?: string) =>
  ({ read: 'doc.text', edit: 'pencil', delete: 'trash', move: 'arrow.right.doc.on.clipboard', search: 'magnifyingglass', execute: 'terminal', think: 'brain', fetch: 'globe' })[kind ?? ''] ?? 'wrench.and.screwdriver'

const toolOrb = (kind?: string): OrbState => ({ search: 'searching', fetch: 'connecting', edit: 'shaping' } as const)[kind ?? ''] ?? 'working'

export function ToolRow({ data }: { data: EntryData }) {
  const tr = useTr()
  const [expanded, setExpanded] = useState(false)
  const params = toolParams(data)
  const hasBody = !!data.output || !!data.diffs?.length || !!params
  const title = toolTitle(data, tr) ?? data.title ?? 'Tool'
  const subagent = subagentLine(data.subagent, tr)
  const label = (
    <HStack as="span" gap={8} grow>
      <IconSlot width={18} tone="secondary">
        <ToolMark data={data} size={10} fallback={toolIcon(data.toolKind)} />
      </IconSlot>
      <VStack gap={2} grow>
        <Text size="subheadline" tone="text" lines={2}>{title === 'Tool' ? tr('Tool') : title}</Text>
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
