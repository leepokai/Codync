import type { ComponentPropsWithoutRef, CSSProperties, ReactNode } from 'react'
import { space, type Space } from '../lib/design-values'
import type { Tone } from './Text'

type StackProps = {
  as?: 'div' | 'span'
  gap?: Space
  align?: CSSProperties['alignItems']
  justify?: CSSProperties['justifyContent']
  wrap?: boolean
  /** Takes the free space along the parent stack (and may shrink below its content); `words`, in one that wraps: what
   * stands after it goes to the next line rather than leave it less than a few words' room. */
  grow?: boolean | 'words'
  className?: string
  style?: CSSProperties
  children?: ReactNode
} & Omit<ComponentPropsWithoutRef<'div'>, 'className' | 'style' | 'children'>

function Stack({ direction, as = 'div', gap, align, justify, wrap = false, grow = false, className, style, children, ...rest }: StackProps & { direction: 'row' | 'column' }) {
  // The element only changes the tag; the props are a div's either way.
  const Tag = as as 'div'
  return (
    <Tag
      className={[direction === 'row' ? 'hstack' : 'vstack', grow === 'words' ? 'grow-words' : '', className ?? ''].filter(Boolean).join(' ')}
      style={{ gap: gap && space(gap), alignItems: align, justifyContent: justify, flexWrap: wrap ? 'wrap' : undefined, flex: grow === true ? 1 : undefined, minWidth: grow === true ? 0 : undefined, ...style }}
      {...rest}
    >
      {children}
    </Tag>
  )
}

/** Children side by side, centered vertically unless `align` says otherwise (SwiftUI's `HStack`). */
export function HStack({ align = 'center', ...props }: StackProps) {
  return <Stack direction="row" align={align} {...props} />
}

/** Children top to bottom, stretched across (SwiftUI's `VStack`). */
export function VStack(props: StackProps) {
  return <Stack direction="column" {...props} />
}

/** Pushes its neighbors apart in a stack, keeping at least `min` between them (SwiftUI's `Spacer`). */
export function Spacer({ min }: { min?: Space }) {
  return <span className="spacer" style={min ? { minWidth: space(min), minHeight: space(min) } : undefined} />
}

/** A fixed-width column that centers an icon, so the labels beside it line up (`width` in points). */
export function IconSlot({ width, tone, className, children, ...rest }: { width: number; tone?: Tone; className?: string; children: ReactNode } & Omit<ComponentPropsWithoutRef<'span'>, 'className' | 'children'>) {
  return (
    <HStack as="span" align="stretch" justify="center" className={`icon-slot ${className ? ` ${className}` : ''}`} style={{ width, color: tone && `var(--${tone})` }} {...rest}>
      {children}
    </HStack>
  )
}
