import { TextArea, ToggleAction } from '../../components/Primitives'
import { useId, useLayoutEffect, useRef, type ReactNode } from 'react'
import { CharacterAvatar } from '../../components/Avatar'
import { RowLabel, Switch } from '../../components/Controls'
import { VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { AVATAR_COLORS, AVATAR_SHAPES } from '../../lib/theme'
import './bots.css'

/** A labeled input inside a section row: label (and an optional note) over the field, which they name. */
export function Field({ label, detail, children }: { label: string; detail?: string | null; children: ReactNode }) {
  const id = useId()
  return (
    <VStack gap={8} role="group" aria-labelledby={`${id}-label`} aria-describedby={detail ? `${id}-detail` : undefined}>
      <RowLabel label={label} detail={detail} labelId={`${id}-label`} detailId={`${id}-detail`} />
      {children}
    </VStack>
  )
}

/** An on/off row: title and a short note, the switch on the right. */
export function SwitchRow({ title, detail, on, disabled = false, onChange }: { title: string; detail?: string | null; on: boolean; disabled?: boolean; onChange: (on: boolean) => void }) {
  return (
    <Switch on={on} disabled={disabled} onChange={onChange}>
      <RowLabel label={title} detail={detail} />
    </Switch>
  )
}

/** Names a group of rows inside a card. */
export function GroupLabel({ title }: { title: string }) {
  const tr = useTr()
  return <Text as="div" size="footnote" weight="semibold" tone="secondary">{tr(title)}</Text>
}

/** A multi-line field that grows with its text between `minRows` and `maxRows` (`axis: .vertical`). */
export function AutoTextArea({ value, onChange, placeholder, minRows, maxRows, className, onKeyDown }: {
  value: string
  onChange: (v: string) => void
  placeholder?: string
  minRows: number
  maxRows: number
  className?: string
  onKeyDown?: (e: React.KeyboardEvent<HTMLTextAreaElement>) => void
}) {
  const tr = useTr()
  const ref = useRef<HTMLTextAreaElement>(null)
  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    const style = getComputedStyle(el)
    const line = parseFloat(style.lineHeight) || 15
    const pad = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom)
    el.style.height = '0px'
    el.style.height = `${Math.min(Math.max(el.scrollHeight, line * minRows + pad), line * maxRows + pad)}px`
  }, [value, minRows, maxRows])
  return <TextArea ref={ref} rows={minRows} className={className} value={value} placeholder={placeholder === undefined ? undefined : tr(placeholder)} onChange={(e) => onChange(e.target.value)} onKeyDown={onKeyDown} />
}

/** The avatar's shape and color: each a wrapping, centered row of choices, ringed when picked. */
export function AvatarPicker({ shape, color, onShape, onColor }: { shape: string; color: string; onShape: (s: string) => void; onColor: (c: string) => void }) {
  const tr = useTr()
  return (
    <VStack gap={12} className="avatar-picker tw:w-68">
      <div className="swatch-row tw:flex tw:flex-wrap tw:justify-center tw:gap-2.5">
        {AVATAR_SHAPES.map((s) => (
          <ToggleAction key={s} className={`swatch tw:p-1 tw:rounded-full tw:flex-none tw:flex tw:[box-shadow:inset_0_0_0_2px_transparent] tw:[transition:box-shadow_var(--hover)] tw:[&.on]:[box-shadow:inset_0_0_0_2px_var(--accent)] ${s === shape ? 'on' : ''}`} aria-label={tr('{shape} shape').replaceAll('{shape}', () => s)} pressed={s === shape} onClick={() => onShape(s)}>
            <CharacterAvatar shape={s} color={color} size={36} />
          </ToggleAction>
        ))}
      </div>
      <div className="swatch-row tw:flex tw:flex-wrap tw:justify-center tw:gap-2.5">
        {AVATAR_COLORS.map((c) => (
          <ToggleAction key={c.id} className={`swatch tw:p-1 tw:rounded-full tw:flex-none tw:flex tw:[box-shadow:inset_0_0_0_2px_transparent] tw:[transition:box-shadow_var(--hover)] tw:[&.on]:[box-shadow:inset_0_0_0_2px_var(--accent)] ${c.id === color ? 'on' : ''}`} aria-label={tr(c.label)} pressed={c.id === color} onClick={() => onColor(c.id)}>
            <span className="swatch-color tw:block tw:w-6.5 tw:h-6.5 tw:rounded-full" style={{ background: c.hex }} />
          </ToggleAction>
        ))}
      </div>
    </VStack>
  )
}

