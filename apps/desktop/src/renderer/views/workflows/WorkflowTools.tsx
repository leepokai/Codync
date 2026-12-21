import { Action, ToolRow } from '../../components/Primitives'
import { useRef, useState } from 'react'
import { IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { useTr } from '../../lib/use-language'
import { WorkflowAddMenu } from './WorkflowAddMenu'
import { chord, WorkflowTip } from './WorkflowTip'
import type { Tool } from './keys'
import type { NodeKind } from './workflow'

const DRAWING: Tool[] = ['pen', 'marker', 'eraser']

export function WorkflowTools({ tool, onTool, searching, onSearch, onAdd }: {
  tool: Tool
  onTool: (tool: Tool) => void
  searching: boolean
  onSearch: () => void
  onAdd?: (kind: NodeKind) => void
}) {
  const tr = useTr()
  const addRef = useRef<HTMLButtonElement>(null)
  const [addOpen, setAddOpen] = useState(false)
  const drawing = DRAWING.includes(tool)
  return (
    <>
      {drawing ? (
        <ToolRow className="workflow-tools tw:absolute tw:[left:50%] tw:bottom-4 tw:[transform:translateX(-50%)] tw:flex tw:items-center tw:gap-0.5 tw:p-1 tw:bg-panel tw:rounded-full tw:[box-shadow:var(--shadow-m)] tw:[&_.icon-button.selected]:[background:rgba(var(--text-rgb),_0.1)] tw:[&_.icon-button.selected]:text-text tw:[&_.icon-button.selected:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)] tw:[&_.icon-button.selected:hover:not(:disabled)]:text-text workflow-tools-sub tw:bottom-15" aria-label={tr('Draw')}>
          <WorkflowTip label="Pen" keys="P"><IconButton title="Pen" systemTip={false} icon="pencil" selected={tool === 'pen'} onClick={() => onTool('pen')} /></WorkflowTip>
          <WorkflowTip label="Marker" keys="M"><IconButton title="Marker" systemTip={false} icon="square.and.pencil" selected={tool === 'marker'} onClick={() => onTool('marker')} /></WorkflowTip>
          <WorkflowTip label="Eraser" keys="E"><IconButton title="Eraser" systemTip={false} icon="eraser" selected={tool === 'eraser'} onClick={() => onTool('eraser')} /></WorkflowTip>
        </ToolRow>
      ) : null}
      <ToolRow className="workflow-tools tw:absolute tw:[left:50%] tw:bottom-4 tw:[transform:translateX(-50%)] tw:flex tw:items-center tw:gap-0.5 tw:p-1 tw:bg-panel tw:rounded-full tw:[box-shadow:var(--shadow-m)] tw:[&_.icon-button.selected]:[background:rgba(var(--text-rgb),_0.1)] tw:[&_.icon-button.selected]:text-text tw:[&_.icon-button.selected:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)] tw:[&_.icon-button.selected:hover:not(:disabled)]:text-text" aria-label={tr('Tools')}>
        <WorkflowTip label="Select" keys="V"><IconButton title="Select" systemTip={false} icon="cursorarrow" selected={tool === 'select'} onClick={() => onTool('select')} /></WorkflowTip>
        <WorkflowTip label="Pan the canvas" keys="H"><IconButton title="Pan the canvas" systemTip={false} icon="hand.raised" selected={tool === 'pan'} onClick={() => onTool('pan')} /></WorkflowTip>
        <span className="workflow-tools-sep tw:[width:1px] tw:self-stretch tw:my-1.5 tw:mx-1 tw:[background:color-mix(in_srgb,_var(--text)_16%,_transparent)]" />
        <WorkflowTip label="Pen" keys="P"><IconButton title="Pen" systemTip={false} icon="pencil" selected={drawing} onClick={() => onTool('pen')} /></WorkflowTip>
        <WorkflowTip label="Note" keys="N"><IconButton title="Note" systemTip={false} icon="doc.text" selected={tool === 'note'} onClick={() => onTool('note')} /></WorkflowTip>
        <WorkflowTip label="Shape" keys="R"><IconButton title="Shape" systemTip={false} icon="circle" selected={tool === 'shape'} onClick={() => onTool('shape')} /></WorkflowTip>
        <WorkflowTip label="Text" keys="T"><IconButton title="Text" systemTip={false} icon="doc.plaintext" selected={tool === 'text'} onClick={() => onTool('text')} /></WorkflowTip>
        <span className="workflow-tools-sep tw:[width:1px] tw:self-stretch tw:my-1.5 tw:mx-1 tw:[background:color-mix(in_srgb,_var(--text)_16%,_transparent)]" />
        <WorkflowTip label="Search" keys={chord('mod', 'F')}><IconButton title="Search" systemTip={false} icon="magnifyingglass" selected={searching} onClick={onSearch} /></WorkflowTip>
        {onAdd ? (
          <Action
            ref={addRef}
            type="button"
            className="styled-button tw:[font-size:var(--text-body)] tw:font-medium tw:[min-height:calc(32px_*_var(--scale))] tw:py-0 tw:px-3.5 tw:rounded-full tw:inline-flex tw:items-center tw:justify-center tw:gap-1.5 tw:[transition:transform_var(--press),_opacity_var(--press)] tw:[&.primary]:bg-accent-fill tw:[&.primary]:text-on-accent tw:[&.secondary]:bg-field tw:[&.secondary]:text-text tw:[&.destructive]:bg-danger-fill tw:[&.destructive]:text-on-danger tw:[&.link]:min-h-0 tw:[&.link]:py-0.5 tw:[&.link]:px-0 tw:[&.link]:[border-radius:0] tw:[&.link]:[font-size:inherit] tw:[&.link]:font-semibold tw:[&.link]:text-accent tw:[&:active:not(:disabled)]:[transform:scale(0.98)] tw:[&:active:not(:disabled)]:opacity-85 tw:disabled:opacity-40 tw:[&.welcome-button]:w-full tw:[&.welcome-button]:min-h-12.5 tw:[&.welcome-button]:[font-size:var(--text-body)] tw:[&.welcome-button]:font-bold tw:[&.work-row-button]:flex-none tw:[&.work-row-button]:[min-height:calc(24px_*_var(--scale))] tw:[&.work-row-button]:py-0 tw:[&.work-row-button]:px-2.5 tw:[&.work-row-button]:[font-size:var(--text-callout)] primary workflow-add tw:min-h-7 tw:ml-1 tw:py-0 tw:px-2.5 tw:[font-size:13px] tw:whitespace-nowrap"
            aria-expanded={addOpen}
            onClick={() => setAddOpen((open) => !open)}
          >
            <Icon name="plus" size={14} />
            <span>{tr('Add node')}</span>
          </Action>
        ) : null}
      </ToolRow>
      {onAdd ? (
        <WorkflowAddMenu
          open={addOpen}
          anchor={addRef}
          onAdd={(kind) => { setAddOpen(false); onAdd(kind) }}
          onClose={() => setAddOpen(false)}
        />
      ) : null}
    </>
  )
}
