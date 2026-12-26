// Swift and Kotlin read as text, for a check that needs no compiler: what is code, and where an argument ends.
import { parse } from './source-tree.mjs'

/** `text` with its comments, strings and characters blanked, every other character where it was. */
export function code(text, language) {
  const { root, bare } = parse(text, language)
  const strings = (node) => (node.kind === 'string' ? [node] : node.children.flatMap(strings))
  let out = ''
  for (const { start, end } of strings(root)) out += bare.slice(out.length, start) + text.slice(start, end).replace(/[^\n]/g, ' ')
  return (out + bare.slice(out.length)).replaceAll("'", ' ')
}

/** The `findings`, each with its `line`, that no `// <rule>-ok: <reason>` on that line of `text` or the one above lets stand. */
export function unexcused(findings, text, rule) {
  const excuse = new RegExp(`//.*${rule}-ok: \\S`)
  const lines = text.split('\n')
  return findings.filter(({ line }) => !excuse.test(lines[line - 1]) && !excuse.test(lines[line - 2] ?? ''))
}

/** The index of the bracket that closes the one at `open`. */
export function closing(source, open) {
  let depth = 0
  for (let i = open; i < source.length; i++) {
    if ('([{'.includes(source[i])) depth++
    else if (')]}'.includes(source[i]) && --depth === 0) return i
  }
  return source.length
}

/** The end of the expression that starts at `from`: the next comma or closing bracket of its own level, or its line's end. */
export function argumentEnd(source, from) {
  let depth = 0
  for (let i = from; i < source.length; i++) {
    if ('([{'.includes(source[i])) depth++
    else if (')]}'.includes(source[i]) && depth-- === 0) return i
    else if (source[i] === ',' && depth === 0) return i
    else if (source[i] === '\n' && depth === 0 && /[\w)\]}"]\s*$/.test(source.slice(from, i)) && !/^\s*(?:[.?:+\-*/&|]|else\b)/.test(source.slice(i))) return i
  }
  return source.length
}
