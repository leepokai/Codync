// Swift and Kotlin read as text, for a check that needs no compiler: what is code, and where an argument ends.

/** The index after the string or character literal that starts at `start`; an interpolation's own strings are followed. */
function literalEnd(text, start) {
  if (text[start] === "'") return /^'(?:\\u?\w+|\\.|[^\\'\n])'/.exec(text.slice(start, start + 9))?.[0].length + start || start + 1
  const quote = text.startsWith('"""', start) ? '"""' : '"'
  let i = start + quote.length
  while (i < text.length) {
    if (text.startsWith(quote, i)) return i + quote.length
    if (quote === '"' && text[i] === '\n') return i
    const opens = text.startsWith('\\(', i) || text.startsWith('${', i)
    if (opens) i = interpolationEnd(text, i + 1)
    else i += text[i] === '\\' ? 2 : 1
  }
  return i
}
/** The index after the bracket that closes the interpolation opening at `open`. */
function interpolationEnd(text, open) {
  let depth = 0
  for (let i = open; i < text.length;) {
    if (text[i] === '"') {
      i = literalEnd(text, i)
      continue
    }
    if ('({'.includes(text[i])) depth++
    else if (')}'.includes(text[i]) && --depth === 0) return i + 1
    i++
  }
  return text.length
}
/** The index after the comment at `start`; block comments nest in both languages. */
function commentEnd(text, start) {
  if (text.startsWith('//', start)) return text.indexOf('\n', start) < 0 ? text.length : text.indexOf('\n', start)
  let depth = 0
  for (let i = start; i < text.length;) {
    if (text.startsWith('/*', i)) depth++
    else if (text.startsWith('*/', i)) depth--
    else {
      i++
      continue
    }
    i += 2
    if (!depth) return i
  }
  return text.length
}

/** `text` with its comments, strings and characters blanked, every other character where it was. */
export function code(text) {
  let out = ''
  for (let i = 0; i < text.length;) {
    const comment = text.startsWith('//', i) || text.startsWith('/*', i)
    if (!comment && text[i] !== '"' && text[i] !== "'") {
      out += text[i++]
      continue
    }
    const end = comment ? commentEnd(text, i) : literalEnd(text, i)
    out += text.slice(i, end).replace(/[^\n]/g, ' ')
    i = end
  }
  return out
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
