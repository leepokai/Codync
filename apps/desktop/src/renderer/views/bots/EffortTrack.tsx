import { Option, Options } from '../../components/Choices'
import { useState, type CSSProperties, type PointerEvent } from 'react'
import type { ModelOption } from '@shared/agent-models'

/** Where the first and last steps' centers sit from the track's ends (half a step in from its padding). */
const INSET = 13

/**
 * The effort as a track of steps: a step is picked by a click, or by dragging the knob along the track.
 * A drag picks each step it passes once; the knob follows it before the pick comes back.
 */
export function EffortTrack({ option, chosen, onPick }: { option: ModelOption; chosen: string | undefined; onPick: (id: string) => void }) {
  const steps = option.values
  const [dragged, setDragged] = useState<number | null>(null)
  const at = dragged ?? Math.max(0, steps.findIndex((v) => v.id === chosen))
  const pickAt = (e: PointerEvent<HTMLDivElement>) => {
    const box = e.currentTarget.getBoundingClientRect()
    const ratio = Math.min(1, Math.max(0, (e.clientX - box.left - INSET) / (box.width - 2 * INSET)))
    const index = Math.round(ratio * (steps.length - 1))
    const step = steps[index]
    // Each step once per drag, the one shown too: the picker skips what is already saved.
    if (!step || index === dragged) return
    setDragged(index)
    onPick(step.id)
  }
  return (
    <Options
      className="model-effort tw:relative tw:flex tw:justify-between tw:h-7.5 tw:py-0 tw:px-1 tw:rounded-full tw:bg-field tw:touch-none tw:select-none"
      value={chosen ?? ''}
      onValueChange={onPick}
      label={option.name}
      style={{ '--at': at / (steps.length - 1), '--inset': `${INSET}px` } as CSSProperties}
      onPointerDown={(e) => {
        if (e.button !== 0) return
        e.currentTarget.setPointerCapture(e.pointerId)
        pickAt(e)
      }}
      onPointerMove={(e) => {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) pickAt(e)
      }}
      onLostPointerCapture={() => setDragged(null)}
    >
      <span className="model-effort-fill tw:absolute tw:[inset:0_auto_0_0] tw:[width:calc(var(--inset)_+_(100%_-_2_*_var(--inset))_*_var(--at))] tw:[border-radius:var(--radius-pill)_0_0_var(--radius-pill)] tw:[background-image:radial-gradient(circle,_rgba(var(--text-rgb),_0.22)_0.8px,_transparent_1px)] tw:[background-size:4px_4px] tw:[transition:width_var(--layout)]" />
      <span className="model-effort-knob tw:absolute tw:[top:3px] tw:[left:calc(var(--inset)_+_(100%_-_2_*_var(--inset))_*_var(--at))] tw:w-6 tw:h-6 tw:[margin-left:-12px] tw:z-2 tw:pointer-events-none tw:rounded-full tw:[background:#fff] tw:[box-shadow:0_1px_4px_rgba(0,_0,_0,_0.18)] tw:[transition:left_var(--layout)]" />
      {steps.map((v) => (
        // The pointer picks on the track; a click here is the keyboard's (Space or Enter).
        <Option key={v.id} value={v.id} title={v.name} className="model-effort-step tw:relative tw:z-1 tw:w-4.5 tw:grid tw:[place-items:center]">
          <span className="model-effort-dot tw:w-1 tw:h-1 tw:rounded-full tw:bg-tertiary" />
        </Option>
      ))}
    </Options>
  )
}
