// The Stylelint half of text that stays inside its box (text-fit.mjs).
import stylelint from 'stylelint'
import { problem } from './text-fit.mjs'

const ruleName = 'codync/text-fit'
const { report, ruleMessages, validateOptions } = stylelint.utils
const messages = ruleMessages(ruleName, { rejected: (message) => message })

const rule = (on) => (root, result) => {
  if (!validateOptions(result, ruleName, { actual: on, possible: [true] })) return
  // Where those classes are written.
  if (/[\\/]styles[\\/]theme\.css$/.test(root.source?.input.file)) return
  root.walkDecls((decl) => {
    const scrolls = decl.parent.some((other) => /^overflow(-x)?$/.test(other.prop) && /auto|scroll/.test(other.value))
    const message = problem(decl.prop.toLowerCase(), decl.value.toLowerCase(), scrolls)
    if (message) report({ result, ruleName, node: decl, message: messages.rejected(message) })
  })
}
rule.ruleName = ruleName
rule.messages = messages
rule.meta = { url: 'https://github.com/leepokai/Codync/blob/dev/docs/guides/desktop-styles.md' }

export default stylelint.createPlugin(ruleName, rule)
