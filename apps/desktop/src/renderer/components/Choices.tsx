import { Radio } from '@base-ui/react/radio'
import { RadioGroup } from '@base-ui/react/radio-group'
import { Tabs } from '@base-ui/react/tabs'
import { Slider } from '@base-ui/react/slider'
import { Tooltip } from '@base-ui/react/tooltip'
import type { CSSProperties, ReactNode } from 'react'

type Group = { className: string; label: string; children: ReactNode; style?: CSSProperties }

export function TabStrip<T extends string>({ value, onChange, children, label, trailing, ...props }: Group & {
  trailing?: ReactNode
  value: T | null
  onChange: (value: T) => void
}) {
  return (
    <Tabs.Root className="tw:contents" value={value} onValueChange={(id: T) => onChange(id)}>
      <Tabs.List {...props} aria-label={label}>{children}</Tabs.List>
      {trailing}
    </Tabs.Root>
  )
}

export const Tab = Tabs.Tab

export function Options({ children, label, ...props }: Group & Pick<RadioGroup.Props<string>, 'value' | 'onValueChange' | 'onPointerDown' | 'onPointerMove' | 'onLostPointerCapture'>) {
  return <RadioGroup {...props} aria-label={label}>{children}</RadioGroup>
}

export function Option({ value, children, ...props }: { value: string; title?: string; className?: string; children: ReactNode }) {
  return <Radio.Root nativeButton render={<button />} value={value} {...props}>{children}</Radio.Root>
}

export function SeekBar({ value, max, label, onChange }: { value: number; max: number; label: string; onChange: (value: number) => void }) {
  return (
    <Slider.Root className="file-card-progress tw:appearance-none tw:h-3 tw:[margin:2px_0_-4px] tw:bg-transparent tw:cursor-pointer tw:[transition:--played_0.2s_linear] tw:active:[transition:none] tw:[&_.seek-thumb]:appearance-none tw:[&_.seek-thumb]:w-3 tw:[&_.seek-thumb]:h-3 tw:[&_.seek-thumb]:rounded-full tw:[&_.seek-thumb]:bg-text tw:[&_.seek-thumb]:opacity-0 tw:[&_.seek-thumb]:[transition:opacity_0.15s] tw:[&:hover_.seek-thumb]:opacity-100 tw:[&:active_.seek-thumb]:opacity-100 tw:motion-reduce:[transition:none] tw:motion-reduce:[&_.seek-thumb]:[transition:none]" max={max} step={0.001} value={value} onValueChange={onChange} style={{ '--played': value / max } as CSSProperties}>
      <Slider.Control className="tw:flex tw:h-full tw:items-center tw:touch-none">
        <Slider.Track className="seek-track tw:h-1 tw:[border-radius:2px] tw:[background:linear-gradient(to_right,_var(--text)_calc(var(--played)_*_100%),_color-mix(in_srgb,_var(--tertiary)_30%,_transparent)_0)] tw:w-full">
          <Slider.Thumb tabIndex={-1} className="seek-thumb tw:top-1/2" aria-label={label} />
        </Slider.Track>
      </Slider.Control>
    </Slider.Root>
  )
}

export function Tip({ children, content, below }: { children: ReactNode; content: ReactNode; below: boolean }) {
  return (
    <Tooltip.Root>
      <Tooltip.Trigger render={<span />} className="workflow-tip tw:flex" delay={250}>{children}</Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Positioner side={below ? 'bottom' : 'top'} sideOffset={8} className="tw:z-50 tw:pointer-events-none">
          <Tooltip.Popup className="workflow-tip-bubble tw:flex tw:items-center tw:gap-1.5 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:bg-accent-fill tw:text-on-accent tw:whitespace-nowrap tw:[transition:opacity_120ms_ease]">{content}</Tooltip.Popup>
        </Tooltip.Positioner>
      </Tooltip.Portal>
    </Tooltip.Root>
  )
}
