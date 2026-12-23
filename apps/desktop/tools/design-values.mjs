// The design's values (docs/design/visual-language.md), as the lints read them: a padding, margin or gap, a corner
// radius, a type size and a color is a token of src/renderer/styles/theme.css, never a number or a color of its own.
// design-values-css.mjs checks the stylesheets with it (Stylelint), design-values-tsx.mjs the views (ESLint).
import colorNames from 'color-name'
import { readFileSync } from 'node:fs'

const THEME = new URL('../src/renderer/styles/theme.css', import.meta.url)

/** The theme's tokens of one kind (`space`, `radius`, `text`) that hold a length: `[{ name, token, px }]`, smallest first. */
export function tokens(kind, theme = readFileSync(THEME, 'utf8')) {
  const found = new Map()
  for (const [, name, px] of theme.matchAll(new RegExp(`--${kind}-([\\w-]+): (?:calc\\()?([\\d.]+)px`, 'g'))) found.set(name, Number(px))
  return [...found].map(([name, px]) => ({ name, token: `var(--${kind}-${name})`, px })).sort((a, b) => a.px - b.px)
}

/** The tokens closest to `px`: the one with that very value, else the one below and the one above. */
export function nearest(list, px) {
  const same = list.filter((t) => t.px === px)
  if (same.length) return same
  return [list.findLast((t) => t.px < px), list.find((t) => t.px > px)].filter(Boolean)
}

/** Each kind of length: the properties that take it, its tokens, what a number off them is called, and what else to know. */
export const LENGTHS = {
  space: {
    // A scroller says its own gap and end padding to its edges (docs/guides/desktop-styles.md#pages).
    property: /^(?:(?:padding|margin|gap|row-gap|column-gap|scroll-margin|scroll-padding)(?:-|$)|--[\w-]*(?:gap|padding|margin|edge-end)$)/,
    list: tokens('space'),
    unit: 'px|rem|em|pt|ch',
    off: "isn't on the spacing scale",
    hint: 'A length that is measured, not chosen (the height of a header above, the width of an icon beside), is a custom property named for what it measures.',
  },
  radius: {
    property: /radius$/,
    list: tokens('radius').filter((t) => t.name !== 'pill'),
    unit: 'px|rem|em|pt|%',
    off: "isn't a corner radius of the design",
    hint: 'A circle is 50%, a capsule var(--radius-pill).',
  },
  type: {
    property: /^font(?:-size)?$/,
    list: tokens('text'),
    unit: 'px|rem|em|pt|%',
    off: "isn't a step of the type ramp",
    hint: "The tokens also follow the reader's text size, which a number does not.",
  },
}

/** What to say about `text`, a length of `px` that isn't a token's: the steps on each side, or where the scale ends. */
export function offScale({ list, off, hint }, text, px, write = (t) => t.token) {
  const steps = (Number.isNaN(px) ? list : nearest(list, px)).map((t) => `${write(t)} (${t.px}px)`).join(' or ')
  return `${text} ${off}${px > list.at(-1).px ? `, which ends at` : ': use'} ${steps}. ${hint}`
}

const COLOR = new RegExp(String.raw`#[\da-f]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|color-mix)\(|(?<![\w-])(?:${Object.keys(colorNames).join('|')})(?![\w-])`, 'gi')
/** The colors of its own in a value, `[{ index, length, message }]`; quoted text and addresses are not read. */
export function colors(value) {
  const seen = value.replace(/url\([^)]*\)|"[^"]*"|'[^']*'/g, (text) => ' '.repeat(text.length))
  return [...seen.matchAll(COLOR)].map((m) => ({
    index: m.index,
    length: m[0].length,
    message: `${m[0].endsWith('(') ? `${m[0]}…)` : m[0]} is a color of its own: use a token of styles/theme.css, which has a light and a dark value (a hovered row var(--field), a pressed or chosen one var(--field-strong), white or black that must not follow the theme var(--white) / var(--black)). A color the design needs and lacks becomes a token there.`,
  }))
}
