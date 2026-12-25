import type { ComponentPropsWithoutRef, CSSProperties, ReactNode, Ref } from 'react'
import { font, weights, type TextStyleName, type Weight } from '../lib/fonts'

/** The color tokens text takes (styles/theme.css). */
export type Tone = 'text' | 'secondary' | 'tertiary' | 'danger' | 'attention' | 'accent' | 'added' | 'removed'

/**
 * A run of text in a type style and tone (kit's `.appFont` + `.foregroundStyle`). Without `size`
 * it keeps the surrounding size; `truncate` ends one line with an ellipsis (`first`: before the texts beside it, and
 * hidden whole where a word has no room; `whole`: the app's own word, after them, whole or not at all), `lines` clamps
 * to n, `grow` takes a stack's free space like `HStack grow`, `tabular` lines digits up. What the app says otherwise
 * wraps: neither of them.
 */
export function Text({ as = 'span', size, weight, mono = false, tone, truncate = false, lines, grow = false, tabular = false, className, style, children, ref, ...rest }: {
  as?: 'span' | 'div' | 'h2' | 'h3'
  size?: TextStyleName
  weight?: Weight
  mono?: boolean
  tone?: Tone
  truncate?: boolean | 'first' | 'whole'
  lines?: number
  grow?: boolean | 'words'
  tabular?: boolean
  className?: string
  style?: CSSProperties
  children?: ReactNode
  ref?: Ref<HTMLElement>
} & Omit<ComponentPropsWithoutRef<'span'>, 'className' | 'style' | 'children'>) {
  const type = size !== undefined ? font(size, weight, mono) : { fontWeight: weight && weights[weight], fontFamily: mono ? 'var(--mono)' : undefined }
  // The element only changes the tag; the props are a span's either way.
  const Tag = as as 'span'
  const classes = [truncate === 'whole' ? 'truncate-whole' : truncate ? 'truncate' : '', truncate === 'first' ? 'truncate-first' : '', lines ? 'line-clamp' : '', grow === 'words' ? 'grow-words' : '', className ?? ''].filter(Boolean).join(' ')
  return (
    <Tag ref={ref as Ref<HTMLSpanElement>} className={classes || undefined} style={{ ...type, color: tone && `var(--${tone})`, ...(lines ? { '--lines': lines } : {}), ...(grow === true ? { flex: 1, minWidth: truncate ? undefined : 0 } : {}), fontVariantNumeric: tabular ? 'tabular-nums' : undefined, ...style }} {...rest}>
      {children}
    </Tag>
  )
}
