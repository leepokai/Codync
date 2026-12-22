/** The steps of the spacing scale (styles/theme.css, docs/design/visual-language.md#spacing). */
export type Space = 0 | 2 | 4 | 6 | 8 | 10 | 12 | 14 | 16 | 20 | 24 | 32 | 40

/** A step as its token. */
export const space = (step: Space) => (step ? `var(--space-${step})` : 0)

/** The corner of an icon's or a logo's tile: a share of its size, as an app icon's is. */
export const tileRadius = (size: number) => size * 0.28
