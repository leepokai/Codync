// The design's values as a lint (docs/design/visual-language.md): in a stylesheet a padding, margin, gap, corner
// radius, type size and color is a token of src/renderer/styles/theme.css, never a number or a color of its own. Each
// finding names the token to use; `npm run lint:css -- --fix` writes the ones that have the very value.
import { readFileSync } from 'node:fs'
import stylelint from 'stylelint'

const THEME = new URL('../src/renderer/styles/theme.css', import.meta.url)

/** The theme's tokens of one kind (`space`, `radius`, `text`) that hold a length: `[{ token, px }]`, smallest first. */
export function tokens(kind, theme = readFileSync(THEME, 'utf8')) {
  const found = new Map()
  for (const [, name, px] of theme.matchAll(new RegExp(`(--${kind}-[\\w-]+): (?:calc\\()?([\\d.]+)px`, 'g'))) found.set(name, Number(px))
  return [...found].map(([name, px]) => ({ token: `var(${name})`, px })).sort((a, b) => a.px - b.px)
}

/** The tokens closest to `px`: the one with that very value, else the one below and the one above. */
export function nearest(list, px) {
  const same = list.filter((t) => t.px === px)
  if (same.length) return same
  return [list.findLast((t) => t.px < px), list.find((t) => t.px > px)].filter(Boolean)
}

const LENGTHS = {
  space: {
    // A scroller says its own gap and end padding to its edges (docs/guides/desktop-styles.md#pages).
    property: /^(?:(?:padding|margin|gap|row-gap|column-gap|scroll-margin|scroll-padding)(?:-|$)|--[\w-]*(?:gap|padding|margin|edge-end)$)/,
    list: tokens('space'),
    unit: 'px|rem|em|pt|ch',
    off: (px) => `${px} isn't on the spacing scale`,
    hint: 'A length that is measured, not chosen (the height of a header above, the width of an icon beside), is a custom property named for what it measures.',
  },
  radius: {
    property: /radius$/,
    list: tokens('radius').filter((t) => t.px < 999),
    unit: 'px|rem|em|pt',
    off: (px) => `${px} isn't a corner radius of the design`,
    hint: 'A circle is 50%, a capsule var(--radius-pill).',
  },
  type: {
    property: /^font(?:-size)?$/,
    list: tokens('text'),
    unit: 'px|rem|pt',
    off: (px) => `${px} isn't a step of the type ramp`,
    hint: 'The tokens also follow the reader\'s text size, which a number does not.',
  },
}

const COLOR = /#[\da-f]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color|color-mix)\(|(?<![\w-])(?:white|black|red|green|blue|gray|grey|orange|yellow|purple|pink)(?![\w-])/gi
// A mask's colors are only how much shows, never seen.
const MASK = /^(?:-webkit-)?mask/
const colorMessage = (literal) => `${literal.endsWith('(') ? `${literal}…)` : literal} is a color of its own: use a token of styles/theme.css, which has a light and a dark value (a hovered row var(--field), a pressed or chosen one var(--field-strong), white or black that must not follow the theme var(--white) / var(--black)). A color the design needs and lacks becomes a token there.`

/** Whether `index` of a value is inside math (`calc()`, `clamp()`, …), where a token can be multiplied as it is. */
function inMath(value, index) {
  const open = []
  for (const m of value.slice(0, index).matchAll(/([\w-]*)\(|\)/g)) m[0] === ')' ? open.pop() : open.push(m[1])
  return open.some((name) => /^(calc|min|max|clamp)$/.test(name))
}

/** What is wrong in a declaration: `[{ index, length, message, fix? }]`, `fix` the text to put there. */
export function problems(property, value) {
  const found = []
  for (const { property: own, list, unit, off, hint } of Object.values(LENGTHS)) {
    if (!own.test(property)) continue
    for (const m of value.matchAll(new RegExp(`(?<![\\w#.-])(-?)(\\d*\\.?\\d+)(${unit})\\b`, 'g'))) {
      const [text, minus, number, measure] = m
      if (Number(number) === 0) continue
      const near = measure === 'px' ? nearest(list, Number(number)) : list
      const signed = (token) => (!minus ? token : inMath(value, m.index) ? `-1 * ${token}` : `calc(-1 * ${token})`)
      if (near.length === 1 && near[0].px === Number(number)) {
        found.push({ index: m.index, length: text.length, message: `Write ${text} as ${signed(near[0].token)}, the token that holds it.`, fix: signed(near[0].token) })
      } else {
        const steps = near.map((t) => `${signed(t.token)} (${t.px}px)`).join(' or ')
        const past = measure === 'px' && Number(number) > list.at(-1).px
        found.push({ index: m.index, length: text.length, message: `${off(text)}${past ? `, which ends at ${steps}.` : `: use ${steps}.`} ${hint}` })
      }
    }
  }
  if (!MASK.test(property)) {
    const seen = value.replace(/url\([^)]*\)|"[^"]*"|'[^']*'/g, (text) => ' '.repeat(text.length))
    for (const m of seen.matchAll(COLOR)) found.push({ index: m.index, length: m[0].length, message: colorMessage(m[0]) })
  }
  return found
}

const ruleName = 'codync/design-values'
const { report, ruleMessages, validateOptions } = stylelint.utils
const messages = ruleMessages(ruleName, { rejected: (message) => message })

const rule = (on) => (root, result) => {
  if (!validateOptions(result, ruleName, { actual: on, possible: [true] })) return
  const theme = root.source?.input.file?.endsWith('/styles/theme.css')
  root.walkDecls((decl) => {
    // The theme is where a token gets its value.
    if (theme && decl.prop.startsWith('--')) return
    const at = decl.toString().indexOf(decl.value, decl.prop.length)
    // From the end, so a fix leaves the places before it where they were.
    for (const { index, length, message, fix } of problems(decl.prop, decl.value).sort((a, b) => b.index - a.index)) {
      report({
        result, ruleName, node: decl, index: at + index, endIndex: at + index + length, message: messages.rejected(message),
        fix: fix && (() => { decl.value = decl.value.slice(0, index) + fix + decl.value.slice(index + length) }),
      })
    }
  })
}
rule.ruleName = ruleName
rule.messages = messages
rule.meta = { url: 'https://github.com/leepokai/Codync/blob/dev/docs/design/visual-language.md', fixable: true }

export default stylelint.createPlugin(ruleName, rule)
