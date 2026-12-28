// The ESLint half of the design's values (design-values.mjs): the gap of a stack, the size of a text, an inline style
// and a color prop take what the stylesheets take.
import { colors, LENGTHS, nearest, offScale } from './design-values.mjs'

const SPACING = /^(?:gap|rowGap|columnGap|padding\w*|margin\w*|scrollMargin\w*|scrollPadding\w*)$/
const kindOf = (name) => (SPACING.test(name) ? 'space' : /Radius$/.test(name) ? 'radius' : name === 'fontSize' ? 'type' : null)
const PAINT = /^(?:color|fill|stroke|background|\w+Color)$/
const styleName = (token) => token.name.replace(/-(\w)/g, (_, letter) => letter.toUpperCase())

/**
 * The numbers an expression can come out as, `[{ node, px, step }]`: `step` when something known at runtime multiplies
 * it (`depth * 16`). A share of a size (`size * 0.28`) is a drawing's own proportion, not a length.
 */
function numbers(node, step = false) {
  switch (node?.type) {
    case 'Literal':
      if (typeof node.value === 'number') return [{ node, px: node.value, step }]
      return typeof node.value === 'string' ? [...node.value.matchAll(/-?[\d.]+(?=px\b)/g)].map((m) => ({ node, px: Number(m[0]), step })) : []
    case 'TemplateLiteral':
      return node.quasis.flatMap((q) => [...q.value.raw.matchAll(/(?<![\w.])-?[\d.]+(?=px\b)/g)].map((m) => ({ node: q, px: Number(m[0]), step })))
    case 'UnaryExpression':
      return numbers(node.argument, step).map((n) => ({ ...n, px: node.operator === '-' ? -n.px : n.px }))
    case 'ConditionalExpression':
      return [...numbers(node.consequent, step), ...numbers(node.alternate, step)]
    case 'LogicalExpression':
      return [...numbers(node.left, step), ...numbers(node.right, step)]
    case 'BinaryExpression':
      if (node.operator === '*') return [node.left, node.right].flatMap((side) => numbers(side, true)).filter((n) => Math.abs(n.px) >= 1)
      return /^[+-]$/.test(node.operator) ? [...numbers(node.left, step), ...numbers(node.right, step)] : []
    default:
      return []
  }
}

/** The colors of its own an expression can come out as. */
function paints(node) {
  if (node?.type === 'Literal' && typeof node.value === 'string') return colors(node.value)
  if (node?.type === 'TemplateLiteral') return node.quasis.flatMap((q) => colors(q.value.raw))
  if (node?.type === 'ConditionalExpression') return [...paints(node.consequent), ...paints(node.alternate)]
  if (node?.type === 'LogicalExpression') return [...paints(node.left), ...paints(node.right)]
  return []
}

/** Whether a node is part of an inline style. */
export function inStyle(node) {
  for (let at = node.parent; at; at = at.parent) if (at.type === 'JSXAttribute') return at.name.name === 'style'
  return false
}

export const designValues = {
  meta: { type: 'problem', schema: [] },
  create(context) {
    const report = (node, message) => context.report({ node, message })
    /** A number a prop takes (`gap={8}`, `size={13}`) that isn't a step: `write` says how the prop names one. */
    function steps(kind, node, write) {
      for (const { node: at, px } of numbers(node)) {
        if (px !== 0 && !LENGTHS[kind].list.some((t) => t.px === px && write(t) === String(px))) report(at, offScale(LENGTHS[kind], String(px), px, write))
      }
    }
    return {
      JSXAttribute(node) {
        const name = node.name.name
        const value = node.value?.expression ?? node.value
        const element = node.parent.name.name
        if (name === 'gap' || (name === 'min' && element === 'Spacer')) steps('space', value, (t) => String(t.px))
        if (name === 'size' && element === 'Text') steps('type', value, (t) => `size="${styleName(t)}"`)
        // A bot's avatar takes the id of a bot color (`blue`), not a color.
        if (PAINT.test(name) && element !== 'CharacterAvatar') for (const { message } of paints(value)) report(node, message)
      },
      Property(node) {
        const name = node.key.name ?? node.key.value
        const kind = kindOf(name)
        // Only a style's keys are read as such: `gap` and `color` name other things in other objects.
        if ((!kind && !PAINT.test(name)) || !inStyle(node)) return
        for (const { message } of PAINT.test(name) ? paints(node.value) : []) report(node.value, message)
        for (const { node: at, px, step } of kind ? numbers(node.value) : []) {
          const length = LENGTHS[kind]
          const on = nearest(length.list, Math.abs(px))
          if (px === 0 || (step && on.length === 1 && on[0].px === Math.abs(px))) continue
          report(at, on.length === 1 && on[0].px === Math.abs(px)
            ? `A fixed ${name} belongs in the view's stylesheet, as ${on[0].token}; an inline style is for what is computed at runtime.`
            : offScale(length, String(px), Math.abs(px)))
        }
      },
    }
  },
}
