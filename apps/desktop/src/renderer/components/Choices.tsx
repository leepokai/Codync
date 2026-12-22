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
    <Tabs.Root className="tab-strip" value={value} onValueChange={(id: T) => onChange(id)}>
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
    <Slider.Root className="file-card-progress" max={max} step={0.001} value={value} onValueChange={onChange} style={{ '--played': value / max } as CSSProperties}>
      <Slider.Control className="seek-control">
        <Slider.Track className="seek-track">
          <Slider.Thumb tabIndex={-1} className="seek-thumb" aria-label={label} />
        </Slider.Track>
      </Slider.Control>
    </Slider.Root>
  )
}

export function Tip({ children, content, below }: { children: ReactNode; content: ReactNode; below: boolean }) {
  return (
    <Tooltip.Root>
      <Tooltip.Trigger render={<span />} className="workflow-tip" delay={250}>{children}</Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Positioner className="workflow-tip-position" side={below ? 'bottom' : 'top'} sideOffset={8}>
          <Tooltip.Popup className="workflow-tip-bubble">{content}</Tooltip.Popup>
        </Tooltip.Positioner>
      </Tooltip.Portal>
    </Tooltip.Root>
  )
}
