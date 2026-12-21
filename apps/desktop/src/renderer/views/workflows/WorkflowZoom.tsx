import { Action } from '../../components/Primitives'
import { IconButton } from '../../components/Controls'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { chord, WorkflowTip } from './WorkflowTip'

export function WorkflowZoom({ scale, onZoom, onFit, minimap, onMinimap, onFold }: {
  scale: number
  onZoom: (direction: 1 | -1 | 0) => void
  onFit: () => void
  minimap: boolean
  onMinimap: () => void
  /** Folds the bottom bars into one button. */
  onFold: () => void
}) {
  const tr = useTr()
  return (
    <div className="workflow-zoom tw:[&_.icon-button.selected]:[background:rgba(var(--text-rgb),_0.1)] tw:[&_.icon-button.selected]:text-text tw:[&_.icon-button.selected:hover:not(:disabled)]:[background:rgba(var(--text-rgb),_0.14)] tw:[&_.icon-button.selected:hover:not(:disabled)]:text-text tw:absolute tw:left-4 tw:bottom-4 tw:flex tw:items-center tw:gap-0.5 tw:p-1 tw:bg-panel tw:rounded-full tw:[box-shadow:var(--shadow-m)]">
      <WorkflowTip label="Zoom out" keys={chord('mod', '−')}>
        <IconButton title="Zoom out" systemTip={false} icon="minus.circle" onClick={() => onZoom(-1)} />
      </WorkflowTip>
      <WorkflowTip label="Actual size" keys={chord('mod', '0')}>
        <Action type="button" className="workflow-title tw:flex tw:items-center tw:gap-1.5 tw:max-w-70 tw:min-w-0 tw:py-1 tw:px-2.5 tw:rounded-full tw:bg-transparent tw:text-inherit tw:[font:inherit] tw:[transition:background-color_var(--hover)] tw:[&_.truncate]:min-w-0" onClick={() => onZoom(0)} aria-label={tr('Actual size')}>
          <Text size="caption">{Math.round(scale * 100)}%</Text>
        </Action>
      </WorkflowTip>
      <WorkflowTip label="Zoom in" keys={chord('mod', '+')}>
        <IconButton title="Zoom in" systemTip={false} icon="plus" onClick={() => onZoom(1)} />
      </WorkflowTip>
      <span className="workflow-tools-sep tw:[width:1px] tw:self-stretch tw:my-1.5 tw:mx-1 tw:[background:color-mix(in_srgb,_var(--text)_16%,_transparent)]" />
      <WorkflowTip label="Zoom to fit" keys={chord('⇧', '1')}>
        <IconButton title="Zoom to fit" systemTip={false} icon="viewfinder" onClick={onFit} />
      </WorkflowTip>
      <WorkflowTip label="Minimap">
        <IconButton title="Minimap" systemTip={false} icon="map" selected={minimap} onClick={onMinimap} />
      </WorkflowTip>
      <span className="workflow-tools-sep tw:[width:1px] tw:self-stretch tw:my-1.5 tw:mx-1 tw:[background:color-mix(in_srgb,_var(--text)_16%,_transparent)]" />
      <WorkflowTip label="Collapse">
        <IconButton title="Collapse" systemTip={false} icon="chevron.down" onClick={onFold} />
      </WorkflowTip>
    </div>
  )
}
