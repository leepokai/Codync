import { Action } from '../../components/Primitives'
import { useState } from 'react'
import { Icon } from '../../components/Icon'
import { AnchoredMenu, type MenuItem } from '../../components/Menu'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { usePref } from '../../lib/prefs'
import type { BotStore } from '../../store/bot-store'
import { pinWorkflow, workflowPins } from './pins'
import { summaryLine } from './workflow'

/** Pinned workflows above this computer's bots. The pin list is on this device only. */
export function WorkflowPins({ store, onOpen }: {
  store: BotStore
  onOpen: (id: string) => void
}) {
  useModel(store)
  const [ids] = usePref(workflowPins(store.computer.id))
  const [menu, setMenu] = useState<{ id: string; x: number; y: number } | null>(null)
  const rows = ids.flatMap((id) => {
    const summary = store.workflows.find((item) => item.id === id)
    return summary ? [{ id, summary }] : []
  })
  if (!rows.length) return null
  const items = (): MenuItem[] => menu ? [{ title: 'Unpin', action: () => pinWorkflow(store.computer.id, menu.id, false) }] : []
  return (
    <>
      {rows.map(({ id, summary }) => (
        <Action
          key={id}
          type="button"
          className="roster-row tw:w-full tw:py-0 tw:px-2 tw:[border-radius:var(--radius-m)] tw:flex tw:[transition:background-color_var(--hover)] tw:flex-none tw:[&.hovered]:[background:var(--bubble-agent)] tw:[&.selected]:[background:var(--roster-selected)] tw:[&.dimmed_>_*]:opacity-50 tw:[&.lifted]:opacity-0 workflow-pin tw:w-full"
          onClick={() => onOpen(id)}
          onContextMenu={(event) => {
            event.preventDefault()
            setMenu({ id, x: event.clientX, y: event.clientY })
          }}
        >
          <HStack gap={10}>
            <Icon name="flowchart" size={18} />
            <VStack gap={2}>
              <Text size="body" weight="medium" truncate>{summary.title}</Text>
              <Text size="caption" tone="tertiary" mono truncate>{summary.id.slice(0, 8)}</Text>
              {summaryLine(summary) ? <Text size="callout" tone="secondary" truncate>{summaryLine(summary)}</Text> : null}
            </VStack>
          </HStack>
        </Action>
      ))}
      <AnchoredMenu open={menu !== null} point={menu} items={items} onClose={() => setMenu(null)} />
    </>
  )
}
