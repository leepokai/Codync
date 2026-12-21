import type { RefObject } from 'react'
import { AnchoredMenu, type MenuItem } from '../../components/Menu'
import type { Branch, NodeKind, Point } from './workflow'

const GROUPS: { label: string; kinds: { kind: NodeKind; title: string; icon: string }[] }[] = [
  {
    label: 'Input',
    kinds: [
      { kind: 'trigger', title: 'Trigger', icon: 'bolt' },
      { kind: 'prompt', title: 'Prompt', icon: 'text.bubble' },
    ],
  },
  {
    label: 'Steps',
    kinds: [
      { kind: 'agent', title: 'Agent', icon: 'person.fill' },
    ],
  },
  {
    label: 'Flow',
    kinds: [
      { kind: 'condition', title: 'Condition', icon: 'arrow.triangle.branch' },
      { kind: 'approval', title: 'Approval', icon: 'person.crop.circle.badge.checkmark' },
      { kind: 'output', title: 'Output', icon: 'paperplane' },
    ],
  },
]

/** The kinds of node to add, by group, filtered by a search field. */
export function WorkflowAddMenu({ open, point, side, anchor, at, link, onAdd, onClose }: {
  open?: boolean
  point?: { x: number; y: number } | null
  side?: 'leading' | 'trailing'
  anchor?: RefObject<HTMLElement | null>
  at?: Point | null
  link?: { from: string; branch?: Branch | null; at: Point } | null
  onAdd: (kind: NodeKind, at: Point, link?: { from: string; branch?: Branch | null }) => void
  onClose: () => void
}) {
  const items = (): MenuItem[] => GROUPS.flatMap((group) => group.kinds.map((item, i) => ({
    title: item.title,
    icon: item.icon,
    heading: i === 0 ? group.label : undefined,
    action: () => onAdd(item.kind, link?.at ?? at ?? { x: 80, y: 80 }, link ?? undefined),
  })))
  return <AnchoredMenu open={open ?? point != null} point={point} side={side} anchor={anchor} onClose={onClose} width={260} search="Search nodes" items={items} className="workflow-add-menu tw:[&_.menu-panel]:[max-height:min(400px,_var(--available-height))]" />
}
