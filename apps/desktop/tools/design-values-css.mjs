// The Stylelint half of the design's values (design-values.mjs): each finding names the token to use, and
// `npm run lint:css -- --fix` writes the ones that hold the very number.
import stylelint from 'stylelint'
import { colors, LENGTHS, nearest, offScale } from './design-values.mjs'

// A mask's colors are only how much shows, never seen.
const MASK = /^(?:-webkit-)?mask|^--[\w-]*mask$/
// A type size the reader's text size scales: the token does that by itself.
const SCALED = /calc\(\s*(?:([\d.]+)px\s*\*\s*var\(--scale\)|var\(--scale\)\s*\*\s*([\d.]+)px)\s*\)/g

/** Whether `index` of a value is inside math (`calc()`, `clamp()`, …), where a token can be multiplied as it is. */
function inMath(value, index) {
  const open = []
  for (const m of value.slice(0, index).matchAll(/([\w-]*)\(|\)/g)) m[0] === ')' ? open.pop() : open.push(m[1])
  return open.some((name) => /^(calc|min|max|clamp|round)$/.test(name))
}

/** The lengths a value spells out, `[{ index, text, px, math }]`: `px` is NaN in another unit. */
function lengths(kind, value) {
  const found = []
  if (kind === 'type') {
    for (const m of value.matchAll(SCALED)) found.push({ index: m.index, text: m[0], px: Number(m[1] ?? m[2]), math: false })
    value = value.replace(SCALED, (text) => ' '.repeat(text.length))
  }
  for (const m of value.matchAll(new RegExp(`(?<![\\w#.-])(-?\\d*\\.?\\d+)(${LENGTHS[kind].unit})(?![\\w-])`, 'gi'))) {
    // A circle and the inherited font size are relative to their surroundings.
    if (kind === 'radius' && m[0] === '50%' || kind === 'type' && /^(1em|100%)$/i.test(m[0])) continue
    if (Number(m[1]) !== 0) found.push({ index: m.index, text: m[0], px: m[2].toLowerCase() === 'px' ? Number(m[1]) : NaN, math: inMath(value, m.index) })
  }
  return found
}

/** What is wrong in a declaration: `[{ index, length, message, fix? }]`, `fix` the text to put there. */
export function problems(property, value) {
  const found = []
  for (const [kind, length] of Object.entries(LENGTHS)) {
    if (!length.property.test(property)) continue
    for (const { index, text, px, math } of lengths(kind, value)) {
      const signed = ({ token }) => (!(px < 0) ? token : math ? `-1 * ${token}` : `calc(-1 * ${token})`)
      const [near, ...more] = nearest(length.list, Math.abs(px))
      if (kind === 'type' && math) {
        found.push({ index, length: text.length, message: `${text} in a calculation: write the token alone (${near?.token ?? 'var(--text-…)'}), which follows the reader's text size by itself.` })
      } else if (near && !more.length && near.px === Math.abs(px)) {
        found.push({ index, length: text.length, message: `Write ${text} as ${signed(near)}, the token that holds it.`, fix: signed(near) })
      } else {
        found.push({ index, length: text.length, message: offScale(length, text, Math.abs(px), signed) })
      }
    }
  }
  return MASK.test(property) ? found : [...found, ...colors(value)]
}

const ruleName = 'codync/design-values'
const { report, ruleMessages, validateOptions } = stylelint.utils
const messages = ruleMessages(ruleName, { rejected: (message) => message })

const rule = (on) => (root, result) => {
  if (!validateOptions(result, ruleName, { actual: on, possible: [true] })) return
  const theme = /[\\/]styles[\\/]theme\.css$/.test(root.source?.input.file)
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
