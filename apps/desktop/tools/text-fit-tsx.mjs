// The ESLint half of text that stays inside its box (text-fit.mjs): an inline style keeps no text on its line either.
import { inStyle } from './design-values-tsx.mjs'
import { problem } from './text-fit.mjs'

const dashed = (name) => name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)

/** The words an expression can come out as; one of nothing for what only runtime knows. */
function values(node) {
  if (node.type === 'Literal') return [String(node.value)]
  if (node.type === 'ConditionalExpression') return [...values(node.consequent), ...values(node.alternate)]
  if (node.type === 'LogicalExpression') return [...values(node.left), ...values(node.right)]
  return ['']
}

export const textFit = {
  meta: { type: 'problem', schema: [] },
  create(context) {
    return {
      Property(node) {
        if (!inStyle(node)) return
        const nameOf = (property) => dashed(String(property.key?.name ?? property.key?.value ?? ''))
        const scrolls = node.parent.properties.some((other) => /^overflow(-x)?$/.test(nameOf(other)) && values(other.value).some((value) => /auto|scroll/.test(value)))
        const message = values(node.value).map((value) => problem(nameOf(node), value, scrolls)).find(Boolean)
        if (message) context.report({ node, message })
      },
    }
  },
}
