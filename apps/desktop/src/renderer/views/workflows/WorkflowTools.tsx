import { styledButtonStyle, workflowToolsSepStyle } from '../../styles/shared'
import { Action, ToolRow } from '../../components/Primitives'
import { useRef, useState } from 'react'
import { IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { useTr } from '../../lib/use-language'
import { WorkflowAddMenu } from './WorkflowAddMenu'
import { chord, WorkflowTip } from './WorkflowTip'
import type { Tool } from './keys'
import type { NodeKind } from './workflow'

const workflowToolsStyle = [
  'workflow-tools tw:absolute tw:[left:50%] tw:bottom-4 tw:[transform:translateX(-50%)] tw:flex tw:items-center',
  'tw:gap-0.5 tw:p-1 tw:bg-panel tw:rounded-full tw:[box-shadow:var(--shadow-m)]',
  'tw:[&_.icon-button.selected]:[background:rgba(var(--text-rgb),_0.1)] tw:[&_.icon-button.selected]:text-text',
  'tw:[&_.icon-button.selected:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)]',
  'tw:[&_.icon-button.selected:hover:not(:disabled)]:text-text',
].join(' ')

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
        <ToolRow className={`${workflowToolsStyle} workflow-tools-sub tw:bottom-15`} aria-label={tr('Draw')}>
          <WorkflowTip label="Pen" keys="P"><IconButton title="Pen" systemTip={false} icon="pencil" selected={tool === 'pen'} onClick={() => onTool('pen')} /></WorkflowTip>
          <WorkflowTip label="Marker" keys="M"><IconButton title="Marker" systemTip={false} icon="square.and.pencil" selected={tool === 'marker'} onClick={() => onTool('marker')} /></WorkflowTip>
          <WorkflowTip label="Eraser" keys="E"><IconButton title="Eraser" systemTip={false} icon="eraser" selected={tool === 'eraser'} onClick={() => onTool('eraser')} /></WorkflowTip>
        </ToolRow>
      ) : null}
      <ToolRow className={workflowToolsStyle} aria-label={tr('Tools')}>
        <WorkflowTip label="Select" keys="V"><IconButton title="Select" systemTip={false} icon="cursorarrow" selected={tool === 'select'} onClick={() => onTool('select')} /></WorkflowTip>
        <WorkflowTip label="Pan the canvas" keys="H"><IconButton title="Pan the canvas" systemTip={false} icon="hand.raised" selected={tool === 'pan'} onClick={() => onTool('pan')} /></WorkflowTip>
        <span className={workflowToolsSepStyle} />
        <WorkflowTip label="Pen" keys="P"><IconButton title="Pen" systemTip={false} icon="pencil" selected={drawing} onClick={() => onTool('pen')} /></WorkflowTip>
        <WorkflowTip label="Note" keys="N"><IconButton title="Note" systemTip={false} icon="doc.text" selected={tool === 'note'} onClick={() => onTool('note')} /></WorkflowTip>
        <WorkflowTip label="Shape" keys="R"><IconButton title="Shape" systemTip={false} icon="circle" selected={tool === 'shape'} onClick={() => onTool('shape')} /></WorkflowTip>
        <WorkflowTip label="Text" keys="T"><IconButton title="Text" systemTip={false} icon="doc.plaintext" selected={tool === 'text'} onClick={() => onTool('text')} /></WorkflowTip>
        <span className={workflowToolsSepStyle} />
        <WorkflowTip label="Search" keys={chord('mod', 'F')}><IconButton title="Search" systemTip={false} icon="magnifyingglass" selected={searching} onClick={onSearch} /></WorkflowTip>
        {onAdd ? (
          <Action
            ref={addRef}
            type="button"
            className={`${styledButtonStyle} primary workflow-add tw:min-h-7 tw:ml-1 tw:py-0 tw:px-2.5 tw:[font-size:13px] tw:whitespace-nowrap`}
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
