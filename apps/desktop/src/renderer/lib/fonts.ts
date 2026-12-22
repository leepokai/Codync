import type { CSSProperties } from 'react'

// macOS text styles (NSFont.preferredFont) mapped onto the type ramp in styles/theme.css, which
// scales with the app's text size preference like kit's `AppFont`.
const TextStyle = {
  /** A code compared between two devices. */
  display: 'display',
  largeTitle: 'large-title',
  title: 'title',
  title2: 'title2',
  title3: 'title3',
  headline: 'body',
  body: 'body',
  callout: 'callout',
  subheadline: 'caption',
  // macOS draws these at 10; 11 is the floor for text people read or click.
  footnote: 'caption',
  caption: 'caption',
  caption2: 'caption',
  /** Codync's compact desktop body and secondary text. */
  compactBody: 'callout',
  compactSecondary: 'caption',
} as const

export type TextStyleName = keyof typeof TextStyle

export type Weight = 'regular' | 'medium' | 'semibold' | 'bold' | 'black' | 'light'
export const weights: Record<Weight, number> = { light: 300, regular: 400, medium: 500, semibold: 600, bold: 700, black: 900 }

/** `.appFont(...)`: a text style with a weight, optionally monospaced. */
export function font(style: TextStyleName, weight?: Weight, mono = false): CSSProperties {
  const w = weight ?? (style === 'headline' ? 'bold' : 'regular')
  return {
    fontSize: `var(--text-${TextStyle[style]})`,
    fontWeight: weights[w],
    ...(mono ? { fontFamily: 'var(--mono)' } : {}),
  }
}
